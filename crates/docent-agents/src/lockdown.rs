//! What keeps an agent read-only, and keeps the repo it runs in from
//! changing what it may do (PLAN §5.6). An agent without a lockdown never
//! runs on a PR.

use std::path::PathBuf;

use agent_client_protocol::v1::schema::{Meta, SessionModeState};
use serde_json::{Value, json};

use crate::{LaunchError, kiro};

/// How an agent is locked down for a run on a PR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lockdown {
    ClaudeCode,
    Kiro,
    /// None at all: the mock agent does only what its script says.
    #[cfg(feature = "mock-agent")]
    Mock,
}

impl Lockdown {
    /// Refuses arguments that would start the agent outside its lockdown.
    pub(crate) fn check_args(self, args: &[String]) -> Result<(), LaunchError> {
        let refused = match self {
            // It makes the adapter run plain `claude`, which is sent none of
            // the options below and loads the repo's settings.
            Self::ClaudeCode => args.iter().find(|arg| *arg == "--cli"),
            Self::Kiro => kiro::refused_arg(args),
            #[cfg(feature = "mock-agent")]
            Self::Mock => None,
        };
        refused.map_or(Ok(()), |arg| Err(LaunchError::Arguments(arg.clone())))
    }

    /// Arguments to start the agent with, after the profile's own.
    pub(crate) fn args(self) -> &'static [&'static str] {
        match self {
            Self::Kiro => &kiro::ARGS,
            Self::ClaudeCode => &[],
            #[cfg(feature = "mock-agent")]
            Self::Mock => &[],
        }
    }

    /// Puts in place what the agent loads as it starts. `variable` gives
    /// what its environment will hold.
    pub(crate) fn install(
        self,
        variable: impl Fn(&str) -> Option<PathBuf>,
    ) -> Result<(), LaunchError> {
        match self {
            Self::Kiro => kiro::install(variable),
            Self::ClaudeCode => Ok(()),
            #[cfg(feature = "mock-agent")]
            Self::Mock => Ok(()),
        }
    }

    /// Checks the modes a new session offers, before one is selected.
    pub(crate) fn check_modes(self, modes: Option<&SessionModeState>) -> Result<(), LaunchError> {
        match self {
            Self::Kiro => kiro::check_loaded(modes),
            Self::ClaudeCode => Ok(()),
            #[cfg(feature = "mock-agent")]
            Self::Mock => Ok(()),
        }
    }

    /// Whether the read-only policy may allow what the agent asks for. Kiro
    /// needs nothing allowed: its agent's tools all run without asking. It
    /// names MCP tools in its own way, so the policy might take one for a
    /// read.
    pub(crate) fn may_allow(self) -> bool {
        match self {
            Self::Kiro => false,
            Self::ClaudeCode => true,
            #[cfg(feature = "mock-agent")]
            Self::Mock => true,
        }
    }

    /// The `_meta` to open the session with. Opening it is what loads a
    /// repo's settings, so nothing sent later can replace this.
    pub(crate) fn session_meta(self) -> Option<Meta> {
        match self {
            Self::ClaudeCode => {
                let options = claude_code_options();
                let meta = json!({ "options": options });
                Some(Meta::from_iter([("claudeCode".to_string(), meta)]))
            }
            Self::Kiro => None,
            #[cfg(feature = "mock-agent")]
            Self::Mock => None,
        }
    }

    /// The mode the session must be in before it gets a prompt, and stay in.
    pub(crate) fn mode(self) -> Option<&'static str> {
        match self {
            // Asks before it acts. Sessions start in `auto`, where Claude
            // approves actions itself.
            Self::ClaudeCode => Some("default"),
            Self::Kiro => Some(kiro::AGENT),
            #[cfg(feature = "mock-agent")]
            Self::Mock => None,
        }
    }
}

/// Proven together in `docs/spikes/claude-lockdown.md`. No single one of them
/// is enough, so change them only with that check repeated.
fn claude_code_options() -> Value {
    json!({
        // No settings files. "project" and "local" are the repo's.
        "settingSources": [],
        // Claude Code never asks about some shell commands and web fetches,
        // so refusing permission doesn't stop them.
        "tools": ["Read", "Grep", "Glob"],
        "strictMcpConfig": true,
        "settings": { "disableAllHooks": true },
        "allowDangerouslySkipPermissions": false,
        // Its own transcript, which Docent couldn't clear.
        "persistSession": false,
    })
}
