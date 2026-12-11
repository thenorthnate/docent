//! Starting and stopping agent processes.

use std::collections::HashSet;
use std::io;
use std::process::ExitStatus;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, kill_process, kill_process_group, waitid,
};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};

use crate::LaunchError;

/// Every agent running now, so they can all be stopped when Docent quits.
/// Clones share one list.
#[derive(Debug, Clone, Default)]
pub struct RunningAgents(Arc<Mutex<Agents>>);

#[derive(Debug, Default)]
struct Agents {
    /// Each agent's process group, named by the agent's own process id.
    groups: HashSet<Pid>,
    quitting: bool,
}

impl RunningAgents {
    /// Stops every agent and its children, and lets no more start. For when
    /// Docent quits, which drops nothing.
    pub fn stop_all(&self) {
        let mut agents = self.lock();
        agents.quitting = true;
        for group in &agents.groups {
            kill(*group);
        }
    }

    /// Starts `command` in a process group of its own.
    pub(crate) fn spawn(&self, command: &mut Command) -> Result<AgentProcess, LaunchError> {
        // Held until the agent is listed, so `stop_all` can't miss it.
        let mut agents = self.lock();
        if agents.quitting {
            return Err(LaunchError::Stopped);
        }
        let child = command
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .map_err(LaunchError::Spawn)?;
        let group = child
            .id()
            .and_then(|id| Pid::from_raw(id.cast_signed()))
            .ok_or_else(|| LaunchError::Spawn(io::Error::other("it has no process id")))?;
        agents.groups.insert(group);
        drop(agents);
        Ok(AgentProcess {
            child,
            group,
            running: self.clone(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Agents> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A running agent. Dropping it kills the agent and the children in its
/// process group. A child that moved to a group of its own is the agent's to
/// stop, so ask the agent to exit first where there is time.
pub(crate) struct AgentProcess {
    child: Child,
    group: Pid,
    running: RunningAgents,
}

impl AgentProcess {
    /// Its input, output and error output, once.
    pub(crate) fn pipes(&mut self) -> Result<(ChildStdin, ChildStdout, ChildStderr), LaunchError> {
        let child = &mut self.child;
        match (child.stdin.take(), child.stdout.take(), child.stderr.take()) {
            (Some(stdin), Some(stdout), Some(stderr)) => Ok((stdin, stdout, stderr)),
            _ => Err(LaunchError::Spawn(io::Error::other("it has no pipes"))),
        }
    }

    /// Waits for the agent itself to exit, without collecting it. Until it
    /// is collected, its process id can't be given to another process, so
    /// its group is safe to kill.
    pub(crate) async fn exited(&self) {
        let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        while let Ok(None) = waitid(WaitId::Pid(self.group), options) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Kills what is left of the group, and says how the agent ended.
    pub(crate) async fn stop(mut self) -> io::Result<ExitStatus> {
        self.kill_group();
        self.child.wait().await
    }

    /// Kills the group, once. After that the agent may be collected, and its
    /// id reused.
    fn kill_group(&self) {
        let mut agents = self.running.lock();
        if agents.groups.remove(&self.group) {
            kill(self.group);
        }
    }
}

impl Drop for AgentProcess {
    fn drop(&mut self) {
        self.kill_group();
    }
}

fn kill(agent: Pid) {
    // Each fails if there is nothing left to kill. The agent is also killed
    // by its own id, in case it moved to another group.
    let _ = kill_process_group(agent, Signal::KILL);
    let _ = kill_process(agent, Signal::KILL);
}
