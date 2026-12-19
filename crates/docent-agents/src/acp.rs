//! Agents that speak the Agent Client Protocol over stdin and stdout.

use std::ffi::{OsStr, OsString};
use std::future::ready;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    InitializeRequest, InitializeResponse, RequestPermissionOutcome, RequestPermissionRequest,
    RequestPermissionResponse,
};
use agent_client_protocol::{Builder, Client, Lines, TransportFrame, UntypedMessage};
use docent_store::NewAgentProfile;
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{ChildStderr, ChildStdin, ChildStdout, Command};
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};

use crate::backend::{AgentBackend, AgentInfo, LaunchError};
use crate::process::{AgentProcess, RunningAgents};
use crate::profiles::{find_program, known_agent, lockdown};
use crate::run::{RunEnd, RunEvent};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;

/// Parent variables passed on to agents, so they find the user's login and
/// settings. Anything else, forge tokens included, is dropped: a list of
/// tokens to strip would miss some.
const ALLOWED: [&str; 7] = [
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "LANG",
    "TZ",
    "XDG_CONFIG_HOME",
];

/// Long enough for an agent that starts slowly, such as on first use.
const TIME_LIMIT: Duration = Duration::from_secs(30);

/// How long an agent has to stop by itself once its input closes, and its
/// children with it, before it is killed.
const EXIT_LIMIT: Duration = Duration::from_secs(2);

/// How long to wait for what an agent printed just before it exited.
const DRAIN_LIMIT: Duration = Duration::from_millis(200);

/// How much an agent may send before it answers. An answer is a few hundred
/// bytes.
const MAX_HANDSHAKE_BYTES: usize = 1024 * 1024;

/// The system's own folders, for a profile whose `PATH` has none to use. An
/// empty `PATH` would mean the working folder.
const SYSTEM_PATH: &str = "/usr/bin:/bin";

/// How many characters of an agent's text an error shows.
const MAX_SHOWN: usize = 300;

/// Runs agents over ACP.
#[derive(Debug, Clone)]
pub struct AcpBackend {
    /// The `PATH` to find agents on, unless a profile sets its own.
    path: OsString,
    env: Vec<(OsString, OsString)>,
    running: RunningAgents,
    time_limit: Duration,
    /// Where the empty folders for test launches are made.
    scratch_root: PathBuf,
}

impl AcpBackend {
    /// `path` is the `PATH` to find agents on, normally the login shell's.
    pub fn new(path: OsString, running: RunningAgents) -> Self {
        Self::with_env(path, running, std::env::vars_os())
    }

    /// Like [`AcpBackend::new`], but filters `parent` instead of this
    /// process's environment. For tests.
    #[doc(hidden)]
    pub fn with_env(
        path: OsString,
        running: RunningAgents,
        parent: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Self {
        let allowed = |name: &OsStr| {
            name.to_str()
                .is_some_and(|name| ALLOWED.contains(&name) || name.starts_with("LC_"))
        };
        Self {
            path,
            env: parent.into_iter().filter(|(k, _)| allowed(k)).collect(),
            running,
            time_limit: TIME_LIMIT,
            scratch_root: std::env::temp_dir(),
        }
    }

    /// Replaces how long an agent has to answer. For tests.
    #[doc(hidden)]
    pub fn with_time_limit(mut self, limit: Duration) -> Self {
        self.time_limit = limit;
        self
    }

    /// Replaces where test folders are made. For tests.
    #[doc(hidden)]
    pub fn with_scratch_root(mut self, root: PathBuf) -> Self {
        self.scratch_root = root;
        self
    }

    /// The profile's command, ready to start in `cwd`. The agent gets only
    /// the allowed variables, the `PATH`, and the profile's own variables.
    fn command(&self, profile: &NewAgentProfile, cwd: &Path) -> Result<Command, LaunchError> {
        if known_agent(&profile.command).is_none() && lockdown(&profile.command).is_none() {
            return Err(LaunchError::Unsupported);
        }
        let own_path = profile.env.iter().rfind(|var| var.name == "PATH");
        let path = own_path.map_or(&*self.path, |var| OsStr::new(&var.value));
        // A relative folder would resolve against `cwd`.
        let folders = std::env::split_paths(path).filter(|dir| dir.is_absolute());
        // Only fails on a `:` inside a folder, which `split_paths` can't give.
        let mut path = std::env::join_paths(folders).unwrap_or_default();
        if path.is_empty() {
            path = SYSTEM_PATH.into();
        }
        let program = find_program(&profile.command, &path)
            .ok_or_else(|| LaunchError::NotFound(profile.command.clone()))?;

        let mut command = Command::new(program);
        command
            .args(&profile.args)
            .current_dir(cwd)
            .env_clear()
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .envs(profile.env.iter().map(|var| (&var.name, &var.value)))
            .env("PATH", path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(command)
    }

    /// What the profile's agent will have as variable `name`, other than
    /// `PATH`.
    pub(crate) fn variable(&self, profile: &NewAgentProfile, name: &str) -> Option<PathBuf> {
        let own = profile.env.iter().rfind(|var| var.name == name);
        let inherited = || self.env.iter().rfind(|(key, _)| key == name);
        own.map(|var| PathBuf::from(&var.value))
            .or_else(|| inherited().map(|(_, value)| PathBuf::from(value)))
    }

    /// Starts the profile's agent in `cwd`.
    pub(crate) fn spawn(
        &self,
        profile: &NewAgentProfile,
        cwd: &Path,
    ) -> Result<AgentProcess, LaunchError> {
        self.running.spawn(&mut self.command(profile, cwd)?)
    }

    async fn launch(&self, profile: &NewAgentProfile) -> Result<Option<AgentInfo>, LaunchError> {
        let folder = empty_folder(&self.scratch_root)?;
        let mut agent = self.spawn(profile, folder.path())?;
        let (stdin, stdout, stderr) = agent.pipes()?;
        let limit = self.time_limit;
        let timed_out = async move {
            tokio::time::sleep(limit).await;
            Err(Failure::Launch(LaunchError::TimedOut(limit)))
        };
        supervise(agent, stderr, handshake(stdin, stdout), timed_out, || None).await
    }
}

/// Why an agent's work gave no answer.
pub(crate) enum Failure {
    /// The agent closed its output. Its process says why.
    Closed,
    Launch(LaunchError),
}

/// Waits for `work`, until the agent exits or `give_up` ends first, then
/// stops the agent and says how it went. `work` returning closes the
/// agent's input, which asks it to exit; it is killed if it doesn't. An
/// agent that closed its output fails, unless `closed` gives an answer.
pub(crate) async fn supervise<T>(
    agent: AgentProcess,
    stderr: ChildStderr,
    work: impl Future<Output = Result<T, Failure>>,
    give_up: impl Future<Output = Result<T, Failure>>,
    closed: impl FnOnce() -> Option<T>,
) -> Result<T, LaunchError> {
    let printed = Tail::of(stderr);
    let answer = tokio::select! {
        answer = work => answer,
        // It may have answered first. A child can hold its output open.
        () = async {
            agent.exited().await;
            tokio::time::sleep(DRAIN_LIMIT).await;
        } => Err(Failure::Closed),
        answer = give_up => answer,
    };
    let by_itself = tokio::time::timeout(EXIT_LIMIT, agent.exited()).await;
    let status = agent.stop().await;
    match answer {
        Ok(answer) => Ok(answer),
        Err(Failure::Launch(err)) => Err(err),
        Err(Failure::Closed) => match closed() {
            Some(answer) => Ok(answer),
            None => Err(LaunchError::Exited {
                how: match (by_itself, status) {
                    (Ok(()), Ok(status)) => status.to_string(),
                    _ => "it closed its output".to_string(),
                },
                stderr: shown(&printed.finish().await),
            }),
        },
    }
}

impl AgentBackend for AcpBackend {
    async fn test_launch(
        &self,
        profile: &NewAgentProfile,
    ) -> Result<Option<AgentInfo>, LaunchError> {
        let result = self.launch(profile).await;
        if let Err(err) = &result {
            // Not its arguments, environment or output, which may hold secrets.
            eprintln!("Test launch of {} failed: {}", profile.command, err.kind());
        }
        result
    }

    async fn run(
        &self,
        profile: &NewAgentProfile,
        worktree: &Path,
        prompt: &str,
        events: UnboundedSender<RunEvent>,
        cancel: CancellationToken,
    ) -> Result<RunEnd, LaunchError> {
        let result = self
            .run_session(profile, worktree, prompt, events, cancel)
            .await;
        if let Err(err) = &result {
            // Not the prompt or the reply, which may hold secrets.
            eprintln!("A run of {} failed: {}", profile.command, err.kind());
        }
        result
    }
}

/// Connects to a started agent and asks who it is. Returning closes the
/// agent's input.
async fn handshake(stdin: ChildStdin, stdout: ChildStdout) -> Result<Option<AgentInfo>, Failure> {
    let malformed = Arc::new(OnceLock::new());
    let seen = malformed.clone();
    let lines = FramedRead::new(stdout, LinesCodec::new_with_max_length(MAX_HANDSHAKE_BYTES));
    // Ends at the first line that isn't a message, which the connection would
    // otherwise skip, leaving the request unanswered. It ends as if the agent
    // had closed its output, so an answer before that line still counts.
    let lines = lines.scan(MAX_HANDSHAKE_BYTES, move |left, line| {
        let bad = match line {
            Ok(line) if line.len() >= *left => "it sent too much before it answered".to_string(),
            Ok(line) => {
                *left -= line.len() + 1;
                match TransportFrame::parse_json(&line) {
                    TransportFrame::Malformed { .. } if !line.trim().is_empty() => line,
                    _ => return ready(Some(Ok(line))),
                }
            }
            Err(err) => err.to_string(),
        };
        let _ = seen.set(shown(&bad));
        ready(None)
    });
    // An agent that stops reading may still have answered, so a failed write
    // is ignored. If it has gone, its output closes too.
    let input = FramedWrite::new(stdin, LinesCodec::new());
    let input = futures_util::sink::unfold(input, async |mut input, line: String| {
        let _ = input.send(line).await;
        Ok(input)
    });

    let (answered, answer) = tokio::sync::oneshot::channel();
    let connection = Builder::new(Client)
        .on_receive_request(
            // Nothing here was asked for, so nothing is allowed. `Cancelled`
            // picks none of the options the agent offers.
            async move |_: RequestPermissionRequest, responder, _| {
                responder.respond(RequestPermissionResponse::new(
                    RequestPermissionOutcome::Cancelled,
                ))
            },
            agent_client_protocol::on_receive_request!(),
        )
        .connect_with(Lines::new(input, lines), async move |agent| {
            // Untyped, so an answer that doesn't fit can be told apart from
            // an error the agent sent.
            let ask = InitializeRequest::new(ProtocolVersion::V1);
            let ask = UntypedMessage::new("initialize", ask)?;
            let _ = answered.send(agent.send_request(ask).block_task().await);
            std::future::pending::<Result<(), _>>().await
        });
    let answer = tokio::select! {
        answer = answer => answer.ok(),
        _ = connection => None,
    };

    match (answer, malformed.get()) {
        (Some(Ok(answer)), _) => agent_info(answer).map_err(Failure::Launch),
        (_, Some(line)) => Err(Failure::Launch(LaunchError::Malformed(line.clone()))),
        (Some(Err(err)), None) if !disconnected(&err) => {
            let refused = LaunchError::Refused(shown(&err.to_string()));
            Err(Failure::Launch(refused))
        }
        _ => Err(Failure::Closed),
    }
}

/// Whether a request failed because the agent has gone.
pub(crate) fn disconnected(err: &agent_client_protocol::Error) -> bool {
    agent_client_protocol::is_incoming_transport_closed(err)
        || agent_client_protocol::is_connection_terminated(err)
}

/// Who answered `initialize`, if it speaks the same protocol version.
fn agent_info(answer: serde_json::Value) -> Result<Option<AgentInfo>, LaunchError> {
    let answer: InitializeResponse = serde_json::from_value(answer)
        .map_err(|err| LaunchError::Malformed(shown(&err.to_string())))?;
    if answer.protocol_version != ProtocolVersion::V1 {
        let version = answer.protocol_version.to_string();
        return Err(LaunchError::Protocol(version));
    }
    Ok(answer.agent_info.map(|info| AgentInfo {
        name: shown(&info.title.unwrap_or(info.name)),
        version: shown(&info.version),
    }))
}

/// A new, private, empty folder in `root`, deleted when dropped. Refused if
/// it would be inside a repo, whose files and agent settings an agent might
/// look for in its parent folders.
fn empty_folder(root: &Path) -> Result<tempfile::TempDir, LaunchError> {
    let failed = |err: std::io::Error| LaunchError::Folder(err.to_string());
    let root = root.canonicalize().map_err(failed)?;
    if let Some(repo) = root.ancestors().find(|dir| dir.join(".git").exists()) {
        let inside = format!("{} is inside the repo {}", root.display(), repo.display());
        return Err(LaunchError::Folder(inside));
    }
    // Only this user can open it, whatever their umask.
    let mut folder = tempfile::Builder::new();
    folder.prefix("docent-agent-test-");
    folder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
    folder.tempdir_in(root).map_err(failed)
}

/// Text from an agent, on one line and cut to a length that can be shown.
pub(crate) fn shown(text: &str) -> String {
    let text = text.trim();
    let mut shown: String = text
        .chars()
        .take(MAX_SHOWN)
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if text.chars().nth(MAX_SHOWN).is_some() {
        shown.push('…');
    }
    shown
}

/// The last of what an agent printed to stderr, read as it arrives so the
/// agent is never blocked on it.
struct Tail {
    kept: Arc<Mutex<Vec<u8>>>,
    reading: tokio::task::JoinHandle<()>,
}

impl Tail {
    fn of(mut output: impl AsyncRead + Unpin + Send + 'static) -> Self {
        let kept = Arc::new(Mutex::new(Vec::new()));
        let keep = kept.clone();
        let reading = tokio::spawn(async move {
            let mut chunk = [0; 4096];
            while let Ok(n @ 1..) = output.read(&mut chunk).await {
                let mut kept = keep.lock().unwrap_or_else(PoisonError::into_inner);
                kept.extend_from_slice(&chunk[..n]);
                let extra = kept.len().saturating_sub(MAX_SHOWN * 4);
                kept.drain(..extra);
            }
        });
        Self { kept, reading }
    }

    async fn finish(mut self) -> String {
        // A child that left the agent's process group may hold it open.
        let _ = tokio::time::timeout(DRAIN_LIMIT, &mut self.reading).await;
        self.reading.abort();
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&kept).into_owned()
    }
}
