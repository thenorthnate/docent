//! Asking a PR's agent one thing and streaming what it says (PLAN §5.5), for
//! Explain, the PR summary and review lenses. Each runs one at a time per PR.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use docent_agents::{AgentBackend, CancellationToken, RunEnd, RunEvent};
use docent_forge::Forge;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::{MissedTickBehavior, interval};

use crate::agent_run::{RunRequest, run_agent};
use crate::command_error::CommandError;
use crate::viewed::PullRef;
use crate::worktrees::Worktrees;

/// How often the webview gets what the agent has said since.
const BATCH_EVERY: Duration = Duration::from_millis(50);

/// The longest answer shown. A good one is a few thousand bytes.
pub const MAX_ANSWER_BYTES: usize = 256 * 1024;

/// Each PR's latest run of one kind, running or not. Explain, the summary and
/// each lens have their own, so none waits for another or cancels it.
#[derive(Default)]
pub struct Turns(Mutex<HashMap<(String, u64), Turn>>);

/// One run's go at the agent, after the PR's others of its kind.
#[derive(Clone, Default)]
pub struct Turn {
    pub cancel: CancellationToken,
    /// Shared by the PR's runs, and locked by the one that is running.
    pub running: Arc<tokio::sync::Mutex<()>>,
}

impl Turns {
    /// Cancels the PR's run, if there is one, and takes its place.
    pub fn start(&self, pr: &PullRef) -> Turn {
        let mut latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let turn = latest.entry(key(pr)).or_default();
        turn.cancel.cancel();
        turn.cancel = CancellationToken::new();
        turn.clone()
    }

    /// Asks the PR's run to stop.
    pub fn cancel(&self, pr: &PullRef) {
        if let Some(turn) = self.latest(pr) {
            turn.cancel.cancel();
        }
    }

    /// Whether the PR has a run that hasn't ended.
    pub fn is_running(&self, pr: &PullRef) -> bool {
        let latest = self.latest(pr);
        latest.is_some_and(|turn| turn.running.try_lock().is_err())
    }

    /// Cancels the PR's run and waits until it has stopped.
    pub async fn stop(&self, pr: &PullRef) {
        if let Some(turn) = self.latest(pr) {
            turn.cancel.cancel();
            drop(turn.running.lock().await);
        }
    }

    fn latest(&self, pr: &PullRef) -> Option<Turn> {
        let latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        latest.get(&key(pr)).cloned()
    }
}

/// A PR, however its URL spells it.
fn key(pr: &PullRef) -> (String, u64) {
    let repo = format!("{}/{}/{}", pr.host, pr.owner, pr.repo);
    (repo.to_ascii_lowercase(), pr.number)
}

/// How a run that didn't fail ended.
pub enum Answered {
    /// The whole answer, never blank. Markdown from the agent, so untrusted.
    Finished(String),
    Cancelled,
}

/// Runs the agent `run` names, and gives `on_text` its answer a piece at a
/// time. Anything but a whole answer, or a cancel, is an error.
pub async fn ask(
    forge: &impl Forge,
    worktrees: &Worktrees,
    backend: &impl AgentBackend,
    run: &RunRequest,
    cancel: CancellationToken,
    on_text: impl Fn(String),
) -> Result<Answered, CommandError> {
    let (tx, rx) = unbounded_channel();
    let (ended, answer) = tokio::join!(
        run_agent(forge, worktrees, backend, run, tx, cancel.clone()),
        stream(rx, on_text, &cancel),
    );
    let failed = |kind, message: &str| {
        let message = message.to_string();
        Err(CommandError { kind, message })
    };
    // However the run ended, this is why.
    if let Answer::TooLong = answer {
        let message = "The agent's answer was too long to show, so it was stopped.";
        return failed("answer_too_long", message);
    }
    match (ended?, answer) {
        (RunEnd::Cancelled, _) => Ok(Answered::Cancelled),
        // The cancel came too late for the agent, but the user was told.
        (RunEnd::Finished, _) if cancel.is_cancelled() => Ok(Answered::Cancelled),
        (RunEnd::Finished, Answer::Text(answer)) => Ok(Answered::Finished(answer)),
        (RunEnd::Finished, _) => failed("no_answer", "The agent finished without an answer."),
        (RunEnd::Unfinished, _) => failed(
            "answer_unfinished",
            "The agent stopped before its answer was finished.",
        ),
    }
}

/// What an agent's answer came to.
enum Answer {
    Blank,
    /// All of it.
    Text(String),
    TooLong,
}

/// Gives `on_text` what the agent says, a batch at a time. Reads each event
/// as soon as it comes, so none pile up, and cancels the run if the agent
/// says too much.
async fn stream(
    mut events: UnboundedReceiver<RunEvent>,
    on_text: impl Fn(String),
    cancel: &CancellationToken,
) -> Answer {
    let mut answer = String::new();
    let mut batch = String::new();
    let mut send = interval(BATCH_EVERY);
    send.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(RunEvent::Text { text }) => {
                    if answer.len() + text.len() > MAX_ANSWER_BYTES {
                        cancel.cancel();
                        return Answer::TooLong;
                    }
                    answer.push_str(&text);
                    batch.push_str(&text);
                }
                Some(RunEvent::Permission { .. } | RunEvent::Tool { .. }) => {}
                None => break,
            },
            _ = send.tick(), if !batch.is_empty() => on_text(std::mem::take(&mut batch)),
        }
    }
    if !batch.is_empty() {
        on_text(batch);
    }
    if answer.trim().is_empty() {
        return Answer::Blank;
    }
    Answer::Text(answer)
}
