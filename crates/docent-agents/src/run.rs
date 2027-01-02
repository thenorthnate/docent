//! Running an agent on a PR: one session in its worktree, one prompt, the
//! reply streamed back, and a way to stop it (PLAN §5.5, §5.6).

use std::future::ready;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest, PromptRequest,
    RequestPermissionRequest, SessionModeId, SessionNotification, SessionUpdate,
    SetSessionModeRequest, StopReason, TextContent, ToolCallId, ToolCallStatus,
};
use agent_client_protocol::{Builder, Client, Lines, TransportFrame};
use docent_store::NewAgentProfile;
use futures_util::{SinkExt, StreamExt};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};
use tokio_util::sync::CancellationToken;

use crate::LaunchError;
use crate::acp::{AcpBackend, Failure, disconnected, shown, supervise};
use crate::lockdown::Lockdown;
use crate::policy;
use crate::profiles::lockdown;

/// How long an agent has to stop by itself once asked to cancel, before it
/// is killed.
const CANCEL_LIMIT: Duration = Duration::from_secs(5);

/// The longest line an agent may send. A reply chunk or tool call is far
/// shorter.
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

/// What happens during a run, as it happens. The agent wrote the text in it,
/// so it is shown as untrusted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunEvent {
    /// The next piece of the agent's reply.
    Text { text: String },
    /// The agent asked to use a tool, and Docent answered.
    Permission { tool: String, allowed: bool },
    /// The agent used a tool, or something about that call changed. `None`
    /// is what didn't.
    Tool {
        /// The same for every event about one call.
        id: String,
        title: Option<String>,
        status: Option<ToolStatus>,
    },
}

/// How far a tool call has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
}

impl ToolStatus {
    fn of(status: ToolCallStatus) -> Option<Self> {
        match status {
            ToolCallStatus::Pending => Some(Self::Pending),
            ToolCallStatus::InProgress => Some(Self::InProgress),
            ToolCallStatus::Completed => Some(Self::Completed),
            ToolCallStatus::Failed => Some(Self::Failed),
            _ => None,
        }
    }
}

/// The event for a tool call's `title` and `status`, unless it has neither.
fn tool_event(
    id: &ToolCallId,
    title: Option<&str>,
    status: Option<ToolCallStatus>,
) -> Option<RunEvent> {
    let title = title.map(shown);
    let status = status.and_then(ToolStatus::of);
    (title.is_some() || status.is_some()).then(|| RunEvent::Tool {
        id: shown(&id.0),
        title,
        status,
    })
}

/// How a run that didn't fail ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunEnd {
    Finished,
    /// It stopped before its answer was done, such as at a length limit.
    Unfinished,
    Cancelled,
}

impl AcpBackend {
    pub(crate) async fn run_session(
        &self,
        profile: &NewAgentProfile,
        worktree: &Path,
        prompt: &str,
        events: UnboundedSender<RunEvent>,
        cancel: CancellationToken,
    ) -> Result<RunEnd, LaunchError> {
        let lockdown = lockdown(&profile.command).ok_or(LaunchError::Unsupported)?;
        lockdown.check_args(&profile.args)?;
        let worktree = worktree
            .canonicalize()
            .map_err(|err| LaunchError::Folder(err.to_string()))?;
        lockdown.install(|name| self.variable(profile, name))?;
        let mut profile = profile.clone();
        let args = lockdown.args().iter().map(ToString::to_string);
        profile.args.extend(args);
        let mut agent = self.spawn(&profile, &worktree)?;
        let (stdin, stdout, stderr) = agent.pipes()?;
        let work = session(
            stdin,
            stdout,
            lockdown,
            &worktree,
            prompt,
            events,
            cancel.clone(),
        );
        // It ignored the cancel.
        let ignored = async {
            cancel.cancelled().await;
            tokio::time::sleep(CANCEL_LIMIT).await;
            Ok(RunEnd::Cancelled)
        };
        // Closing its output is how some agents end a cancelled turn.
        let closed = || cancel.is_cancelled().then_some(RunEnd::Cancelled);
        supervise(agent, stderr, work, ignored, closed).await
    }
}

/// Starts a session in `worktree` under `lockdown`, sends `prompt`, and streams the reply to
/// `events` until the agent ends its turn. Returning closes the agent's
/// input.
async fn session(
    stdin: ChildStdin,
    stdout: ChildStdout,
    lockdown: Lockdown,
    worktree: &Path,
    prompt: &str,
    events: UnboundedSender<RunEvent>,
    cancel: CancellationToken,
) -> Result<RunEnd, Failure> {
    let (malformed_tx, mut malformed) = tokio::sync::oneshot::channel();
    let mut malformed_tx = Some(malformed_tx);
    let lines = FramedRead::new(stdout, LinesCodec::new_with_max_length(MAX_LINE_BYTES));
    // Ends at the first line that isn't a message, which the connection would
    // otherwise skip.
    let lines = lines.scan((), move |(), line| {
        let bad = match line {
            Ok(line) => match TransportFrame::parse_json(&line) {
                TransportFrame::Malformed { .. } if !line.trim().is_empty() => line,
                _ => return ready(Some(Ok(line))),
            },
            Err(err) => err.to_string(),
        };
        if let Some(tx) = malformed_tx.take() {
            let _ = tx.send(shown(&bad));
        }
        ready(None)
    });
    // A failed write means the agent has gone, and its output closes too.
    let input = FramedWrite::new(stdin, LinesCodec::new());
    let input = futures_util::sink::unfold(input, async |mut input, line: String| {
        let _ = input.send(line).await;
        Ok(input)
    });

    // Each mode the agent says it is in.
    let (mode_reported, mut mode_reports) = unbounded_channel::<SessionModeId>();

    let worktree: PathBuf = worktree.to_path_buf();
    let asked = worktree.clone();
    let told = events.clone();
    let prompt = prompt.to_string();
    let connection = Builder::new(Client)
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _| {
                let (response, allowed) = policy::answer(&request, &asked, lockdown.may_allow());
                let fields = &request.tool_call.fields;
                let tool = fields.title.as_ref().or(fields.name.as_ref());
                let tool = tool.map_or_else(|| "a tool".to_string(), |tool| shown(tool));
                let _ = told.send(RunEvent::Permission { tool, allowed });
                responder.respond(response)
            },
            agent_client_protocol::on_receive_request!(),
        )
        .on_receive_notification(
            async move |notification: SessionNotification, _| {
                match notification.update {
                    SessionUpdate::AgentMessageChunk(chunk) => {
                        if let ContentBlock::Text(TextContent { text, .. }) = chunk.content {
                            let _ = events.send(RunEvent::Text { text });
                        }
                    }
                    SessionUpdate::ToolCall(call) => {
                        let (id, title) = (&call.tool_call_id, &*call.title);
                        let event = tool_event(id, Some(title), Some(call.status));
                        event.map(|event| events.send(event));
                    }
                    SessionUpdate::ToolCallUpdate(call) => {
                        let (id, fields) = (&call.tool_call_id, &call.fields);
                        let event = tool_event(id, fields.title.as_deref(), fields.status);
                        event.map(|event| events.send(event));
                    }
                    SessionUpdate::CurrentModeUpdate(update) => {
                        let _ = mode_reported.send(update.current_mode_id);
                    }
                    _ => {}
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(Lines::new(input, lines), async move |agent| {
            let setup = async {
                let hello = agent
                    .send_request(InitializeRequest::new(ProtocolVersion::V1))
                    .block_task()
                    .await?;
                if hello.protocol_version != ProtocolVersion::V1 {
                    let version = hello.protocol_version.to_string();
                    return Ok(Err(LaunchError::Protocol(version)));
                }
                // No MCP servers: Docent offers the agent none.
                let open = NewSessionRequest::new(worktree).meta(lockdown.session_meta());
                let opened = agent.send_request(open).block_task().await?;
                if let Err(err) = lockdown.check_modes(opened.modes.as_ref()) {
                    return Ok(Err(err));
                }
                let id = opened.session_id;
                if let Some(wanted) = lockdown.mode() {
                    // Which mode it started in doesn't matter.
                    while mode_reports.try_recv().is_ok() {}
                    let set = SetSessionModeRequest::new(id.clone(), wanted);
                    match agent.send_request(set).block_task().await {
                        Err(err) if !disconnected(&err) => {
                            let refusal = shown(&err.to_string());
                            return Ok(Err(LaunchError::Mode(refusal)));
                        }
                        answer => answer?,
                    };
                    // It can accept the mode and still be in another.
                    let reports = std::iter::from_fn(|| mode_reports.try_recv().ok());
                    if let Some(mode) = reports.last()
                        && &*mode.0 != wanted
                    {
                        return Ok(Err(wrong_mode(&mode)));
                    }
                }
                Ok::<_, agent_client_protocol::Error>(Ok(id))
            };
            // Before there is a session, there is nothing to cancel in it.
            let id = tokio::select! {
                id = setup => match id? {
                    Ok(id) => id,
                    Err(err) => return Ok(Err(err)),
                },
                () = cancel.cancelled() => return Ok(Ok(RunEnd::Cancelled)),
            };
            let mut other_mode = pin!(other_mode(&mut mode_reports, lockdown.mode()));
            let text = ContentBlock::Text(TextContent::new(prompt));
            let mut reply = pin!(
                agent
                    .send_request(PromptRequest::new(id.clone(), vec![text]))
                    .block_task()
            );
            let reply = tokio::select! {
                // First, so a turn that ends in another mode still fails.
                biased;
                err = &mut other_mode => return Ok(Err(err)),
                reply = &mut reply => reply?,
                () = cancel.cancelled() => {
                    agent.send_notification(CancelNotification::new(id))?;
                    // It can still act while it is stopping.
                    tokio::select! {
                        biased;
                        err = &mut other_mode => return Ok(Err(err)),
                        reply = &mut reply => reply?,
                    }
                }
            };
            Ok(Ok(match reply.stop_reason {
                StopReason::Cancelled => RunEnd::Cancelled,
                StopReason::EndTurn => RunEnd::Finished,
                _ => RunEnd::Unfinished,
            }))
        });

    let ended = connection.await;
    if let Ok(line) = malformed.try_recv() {
        return Err(Failure::Launch(LaunchError::Malformed(line)));
    }
    match ended {
        Ok(Ok(end)) => Ok(end),
        Ok(Err(err)) => Err(Failure::Launch(err)),
        Err(err) if disconnected(&err) => Err(Failure::Closed),
        Err(err) => Err(Failure::Launch(LaunchError::Failed(shown(
            &err.to_string(),
        )))),
    }
}

/// Waits until the agent says it is in a mode other than `wanted`, however
/// briefly. Never returns if it doesn't, or if any mode will do.
async fn other_mode(
    reports: &mut UnboundedReceiver<SessionModeId>,
    wanted: Option<&str>,
) -> LaunchError {
    while let Some(mode) = reports.recv().await {
        if wanted.is_some_and(|wanted| wanted != &*mode.0) {
            return wrong_mode(&mode);
        }
    }
    // The connection is gone, which ends the run by itself.
    std::future::pending().await
}

fn wrong_mode(mode: &SessionModeId) -> LaunchError {
    LaunchError::Mode(format!("it is in {} mode", shown(&mode.0)))
}
