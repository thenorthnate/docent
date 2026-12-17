//! Running an agent on a PR: one session in its worktree, one prompt, the
//! reply streamed back, and a way to stop it (PLAN §5.5, §5.6).

use std::future::ready;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::time::Duration;

use agent_client_protocol::schema::ProtocolVersion;
use agent_client_protocol::v1::schema::{
    CancelNotification, ContentBlock, InitializeRequest, NewSessionRequest, PromptRequest,
    RequestPermissionRequest, SessionNotification, SessionUpdate, StopReason, TextContent,
};
use agent_client_protocol::{Builder, Client, Lines, TransportFrame};
use docent_store::NewAgentProfile;
use futures_util::{SinkExt, StreamExt};
use tokio::process::{ChildStdin, ChildStdout};
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::codec::{FramedRead, FramedWrite, LinesCodec};
use tokio_util::sync::CancellationToken;

use crate::LaunchError;
use crate::acp::{AcpBackend, DRAIN_LIMIT, EXIT_LIMIT, Tail, shown};
use crate::policy;
use crate::profiles::runs_on_prs;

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
}

/// How a run that didn't fail ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RunEnd {
    Finished,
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
        if !runs_on_prs(&profile.command) {
            return Err(LaunchError::Unsupported);
        }
        let worktree = worktree
            .canonicalize()
            .map_err(|err| LaunchError::Folder(err.to_string()))?;
        let mut agent = self.spawn(profile, &worktree)?;
        let (stdin, stdout, stderr) = agent.pipes()?;
        let printed = Tail::of(stderr);

        let ended = tokio::select! {
            ended = session(stdin, stdout, &worktree, prompt, events, cancel.clone()) => ended,
            // A child can hold its output open.
            () = async {
                agent.exited().await;
                tokio::time::sleep(DRAIN_LIMIT).await;
            } => Err(Failure::Closed),
            // It ignored the cancel.
            () = async {
                cancel.cancelled().await;
                tokio::time::sleep(CANCEL_LIMIT).await;
            } => Ok(RunEnd::Cancelled),
        };
        // Its input is closed now, which asks it to exit.
        let by_itself = tokio::time::timeout(EXIT_LIMIT, agent.exited()).await;
        let status = agent.stop().await;
        match ended {
            Ok(end) => Ok(end),
            Err(Failure::Launch(err)) => Err(err),
            Err(Failure::Closed) if cancel.is_cancelled() => Ok(RunEnd::Cancelled),
            Err(Failure::Closed) => Err(LaunchError::Exited {
                how: match (by_itself, status) {
                    (Ok(()), Ok(status)) => status.to_string(),
                    _ => "it closed its output".to_string(),
                },
                stderr: shown(&printed.finish().await),
            }),
        }
    }
}

/// Why a session ended without an answer.
enum Failure {
    /// The agent closed its output. Its process says why.
    Closed,
    Launch(LaunchError),
}

/// Starts a session in `worktree`, sends `prompt`, and streams the reply to
/// `events` until the agent ends its turn. Returning closes the agent's
/// input.
async fn session(
    stdin: ChildStdin,
    stdout: ChildStdout,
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

    let worktree: PathBuf = worktree.to_path_buf();
    let asked = worktree.clone();
    let told = events.clone();
    let prompt = prompt.to_string();
    let connection = Builder::new(Client)
        .on_receive_request(
            async move |request: RequestPermissionRequest, responder, _| {
                let (response, allowed) = policy::answer(&request, &asked);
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
                if let SessionUpdate::AgentMessageChunk(chunk) = notification.update
                    && let ContentBlock::Text(TextContent { text, .. }) = chunk.content
                {
                    let _ = events.send(RunEvent::Text { text });
                }
                Ok(())
            },
            agent_client_protocol::on_receive_notification!(),
        )
        .connect_with(Lines::new(input, lines), async move |agent| {
            let hello = agent
                .send_request(InitializeRequest::new(ProtocolVersion::V1))
                .block_task()
                .await?;
            if hello.protocol_version != ProtocolVersion::V1 {
                return Ok(Err(LaunchError::Protocol(
                    hello.protocol_version.to_string(),
                )));
            }
            // No MCP servers: Docent offers the agent none.
            let session = agent
                .send_request(NewSessionRequest::new(worktree))
                .block_task()
                .await?;
            let id = session.session_id;
            let text = ContentBlock::Text(TextContent::new(prompt));
            let mut reply = pin!(
                agent
                    .send_request(PromptRequest::new(id.clone(), vec![text]))
                    .block_task()
            );
            let reply = tokio::select! {
                reply = &mut reply => reply?,
                () = cancel.cancelled() => {
                    agent.send_notification(CancelNotification::new(id))?;
                    reply.await?
                }
            };
            Ok(Ok(match reply.stop_reason {
                StopReason::Cancelled => RunEnd::Cancelled,
                _ => RunEnd::Finished,
            }))
        });

    let ended = connection.await;
    if let Ok(line) = malformed.try_recv() {
        return Err(Failure::Launch(LaunchError::Malformed(line)));
    }
    match ended {
        Ok(Ok(end)) => Ok(end),
        Ok(Err(err)) => Err(Failure::Launch(err)),
        Err(err)
            if agent_client_protocol::is_incoming_transport_closed(&err)
                || agent_client_protocol::is_connection_terminated(&err) =>
        {
            Err(Failure::Closed)
        }
        Err(err) => Err(Failure::Launch(LaunchError::Failed(shown(
            &err.to_string(),
        )))),
    }
}
