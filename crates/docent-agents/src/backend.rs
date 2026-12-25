//! What Docent asks of an agent, whatever protocol it speaks (PLAN §3.2).

use std::future::Future;
use std::path::Path;
use std::time::Duration;

use docent_store::NewAgentProfile;
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

use crate::run::{RunEnd, RunEvent};

/// A way to run agents. ACP is the only one for now.
pub trait AgentBackend {
    /// Starts the profile's agent, asks who it is, and stops it. It runs in
    /// a new empty folder, never in a repo, and gets no prompt. `None` is an
    /// agent that works but doesn't name itself.
    fn test_launch(
        &self,
        profile: &NewAgentProfile,
    ) -> impl Future<Output = Result<Option<AgentInfo>, LaunchError>> + Send;

    /// Runs the profile's agent in `worktree`, a trusted PR's, sends it
    /// `prompt`, and streams the reply to `events` until it ends its turn.
    /// Every permission request gets the fixed read-only policy's answer.
    /// Cancelling asks the agent to stop, and kills it if it doesn't. While
    /// `events` is full the agent waits, so keep reading it until the run ends.
    ///
    /// Nothing here checks trust: the caller must have.
    fn run(
        &self,
        profile: &NewAgentProfile,
        worktree: &Path,
        prompt: &str,
        events: Sender<RunEvent>,
        cancel: CancellationToken,
    ) -> impl Future<Output = Result<RunEnd, LaunchError>> + Send;
}

/// What an agent says it is. The agent wrote this, so it is shown as text.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AgentInfo {
    pub name: String,
    pub version: String,
}

/// Why an agent couldn't be launched. The text in it that came from the
/// agent is already cut to a length that can be shown.
#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("Docent can't run this agent yet.")]
    Unsupported,
    #[error("{0} wasn't found, or isn't a program. Check the profile's command.")]
    NotFound(String),
    #[error("Docent couldn't make an empty folder outside any repo to test the agent in: {0}")]
    Folder(String),
    #[error("The agent couldn't be started: {0}")]
    Spawn(std::io::Error),
    /// Docent is quitting.
    #[error("Docent is quitting, so no agent was started.")]
    Stopped,
    #[error("The agent stopped before it answered ({how}).{}", printed(stderr))]
    Exited { how: String, stderr: String },
    #[error("The agent sent something that isn't a valid ACP message: {0}")]
    Malformed(String),
    #[error("The agent refused to connect: {0}")]
    Refused(String),
    #[error("The agent speaks version {0} of ACP. Docent needs version 1.")]
    Protocol(String),
    /// It would start the agent outside its lockdown.
    #[error(
        "Docent can't run this agent on a PR with the argument {0}. Remove it from the profile."
    )]
    Arguments(String),
    /// It isn't in the mode that keeps it read-only.
    #[error("The agent isn't in the mode Docent needs, so it was stopped: {0}")]
    Mode(String),
    /// Docent's own Kiro agent couldn't be put where Kiro looks for it.
    #[error("Docent couldn't install its read-only Kiro agent: {0}")]
    NotInstalled(String),
    /// Kiro would run some other agent, maybe one from the repo.
    #[error("Kiro didn't load Docent's read-only agent, so it was stopped: {0}")]
    NotLoaded(String),
    #[error("The agent failed: {0}")]
    Failed(String),
    #[error("The agent didn't answer within {} seconds, so it was stopped.", .0.as_secs())]
    TimedOut(Duration),
}

impl LaunchError {
    /// A stable name for the UI to branch on.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported_agent",
            Self::NotFound(_) => "agent_not_found",
            Self::Folder(_) => "agent_folder",
            Self::Spawn(_) => "agent_not_started",
            Self::Stopped => "agents_stopped",
            Self::Exited { .. } => "agent_exited",
            Self::Malformed(_) => "agent_malformed",
            Self::Refused(_) => "agent_refused",
            Self::Protocol(_) => "agent_protocol",
            Self::Arguments(_) => "agent_arguments",
            Self::Mode(_) => "agent_mode",
            Self::NotInstalled(_) => "agent_not_installed",
            Self::NotLoaded(_) => "agent_not_loaded",
            Self::Failed(_) => "agent_failed",
            Self::TimedOut(_) => "agent_timed_out",
        }
    }
}

fn printed(stderr: &str) -> String {
    if stderr.is_empty() {
        String::new()
    } else {
        format!(" It printed: {stderr}")
    }
}
