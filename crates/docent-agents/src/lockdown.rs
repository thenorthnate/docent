//! What keeps an agent read-only, and keeps the repo it runs in from
//! changing what it may do (PLAN §5.6). An agent without a lockdown never
//! runs on a PR.

use agent_client_protocol::v1::schema::Meta;
use serde_json::{Value, json};

use crate::LaunchError;

/// How an agent is locked down for a run on a PR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lockdown {
    ClaudeCode,
    /// None at all: the mock agent does only what its script says.
    #[cfg(feature = "mock-agent")]
    Mock,
}

impl Lockdown {
    /// Refuses arguments that would start the agent outside its lockdown.
    pub(crate) fn check_args(self, args: &[String]) -> Result<(), LaunchError> {
        // It makes the adapter run plain `claude`, which is sent none of the
        // options below and loads the repo's settings.
        if self == Self::ClaudeCode && args.iter().any(|arg| arg == "--cli") {
            return Err(LaunchError::Arguments("--cli".to_string()));
        }
        Ok(())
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
