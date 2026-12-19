//! Docent's own Kiro agent: what it may do, where Kiro finds it, and
//! checking that Kiro loaded it and not a repo's (PLAN §5.6). Proven in
//! `docs/spikes/work-laptop-proof.md`, round 2.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use agent_client_protocol::v1::schema::{SessionMode, SessionModeState};
use serde_json::json;

use crate::LaunchError;
use crate::acp::shown;

/// Its name, and the id of the mode that selects it.
pub(crate) const AGENT: &str = "docent-restricted";

/// Keeps Kiro on the engine that has workspace trust, and from trusting the
/// worktree. Otherwise a repo can replace any agent by name. The engine is
/// named although it is the default, because on the other one the repo's
/// config loads before Docent could tell.
pub(crate) const ARGS: [&str; 4] = ["--agent-engine", "v3", "--workspace-trust", "untrusted"];

/// The first of `args` that would undo the lockdown: pick another agent,
/// approve tools, or override [`ARGS`].
pub(crate) fn refused_arg(args: &[String]) -> Option<&String> {
    args.iter().find(|arg| {
        let name = arg.split('=').next().unwrap_or_default();
        match name.strip_prefix("--") {
            // After a bare `--`, `ARGS` wouldn't be read as flags.
            Some(name) => {
                ["", "agent", "agent-engine", "workspace-trust"].contains(&name)
                    || name.starts_with("trust-")
            }
            // `-a` is short for `--trust-all-tools`, alone or among others.
            None => name.starts_with('-') && name.contains('a'),
        }
    })
}

/// Writes Docent's agent where Kiro looks for the user's own agents, leaving
/// those alone. `variable` gives what the agent's environment will hold.
pub(crate) fn install(variable: impl Fn(&str) -> Option<PathBuf>) -> Result<(), LaunchError> {
    let failed = |err: io::Error| LaunchError::NotInstalled(err.to_string());
    let (name, folder) = match variable("KIRO_HOME") {
        Some(folder) => ("KIRO_HOME", folder.join("agents")),
        None => {
            let home = variable("HOME").unwrap_or_default();
            ("HOME", home.join(".kiro/agents"))
        }
    };
    // Kiro would look for it in the worktree, and count the repo's agents as
    // the user's.
    if !folder.is_absolute() {
        let reason = format!("{name} has to be a full path");
        return Err(LaunchError::NotInstalled(reason));
    }
    write(&folder).map_err(failed)
}

/// Replaces the file in one step, so a Kiro starting now never reads half.
fn write(folder: &Path) -> io::Result<()> {
    // `tools` is what the agent has, and `allowedTools` what it may use
    // without asking. Docent refuses whatever it asks for.
    let tools = ["read", "grep", "glob"];
    let agent = json!({
        "name": AGENT,
        "description": "Docent's read-only reviewer. Docent replaces this file whenever it runs Kiro.",
        "prompt": "You are a read-only code reviewer. Never modify files or run commands.",
        "tools": tools,
        "allowedTools": tools,
        "includeMcpJson": false,
        "mcpServers": {},
        "resources": [],
        "hooks": {},
    });
    std::fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(format!("{agent:#}\n").as_bytes())?;
    file.persist(folder.join(format!("{AGENT}.json")))?;
    Ok(())
}

/// Fails unless Kiro loaded Docent's agent from the user's own agents. A
/// missing agent isn't enough to look for: a repo's agent can take its name.
pub(crate) fn check_loaded(modes: Option<&SessionModeState>) -> Result<(), LaunchError> {
    let modes = modes.map_or(&[][..], |modes| &modes.available_modes);
    let refuse = |why: String| Err(LaunchError::NotLoaded(why));
    // The workspace isn't trusted, so Kiro should have loaded none of these.
    if let Some(mode) = modes.iter().find(|mode| source(mode) == Some("workspace")) {
        let name = shown(&mode.id.0);
        return refuse(format!("it loaded the repo's own agent {name}"));
    }
    let mut named = modes.iter().filter(|mode| &*mode.id.0 == AGENT).peekable();
    if named.peek().is_none() {
        return refuse(format!("it has no agent named {AGENT}"));
    }
    if !named.all(|mode| source(mode) == Some("global")) {
        return refuse(format!(
            "it doesn't say that {AGENT} is one of your own agents"
        ));
    }
    Ok(())
}

/// Where Kiro says it loaded an agent from.
fn source(mode: &SessionMode) -> Option<&str> {
    mode.meta.as_ref()?.get("kiro")?.get("source")?.as_str()
}
