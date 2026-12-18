//! Settings → Agent profiles (PLAN §4): the agents found on this machine,
//! and the checks on a profile before it is saved. Nothing is launched here.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use docent_store::{AgentProfile, EnvVar, NewAgentProfile, ProfileId, Store, StoreError};

/// Why a profile couldn't be read or saved.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    /// It couldn't be launched as written.
    #[error("{0}")]
    Invalid(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl ProfileError {
    /// A stable name for the UI to branch on.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid_profile",
            Self::Store(err) => err.kind(),
        }
    }
}

/// An agent Docent knows how to run safely. Any other can be saved as a
/// profile, but doesn't start until it has a lockdown of its own.
struct KnownAgent {
    /// A stable name for the UI to match profiles to agents by.
    id: &'static str,
    name: &'static str,
    command: &'static str,
    args: &'static [&'static str],
    install: &'static str,
    /// Whether it may run on a PR: only once Docent can lock it down, so
    /// nothing in the repo changes what it may do.
    runs_on_prs: bool,
}

const KNOWN_AGENTS: [KnownAgent; 2] = [
    KnownAgent {
        id: "claude_code",
        name: "Claude Code",
        command: "claude-agent-acp",
        args: &[],
        install: "npm install -g @agentclientprotocol/claude-agent-acp",
        // Its lockdown is #141.
        runs_on_prs: false,
    },
    KnownAgent {
        id: "kiro",
        name: "Kiro",
        command: "kiro-cli",
        args: &["acp"],
        install: "https://kiro.dev/docs/getting-started/installation/",
        // Its restricted agent is #142.
        runs_on_prs: false,
    },
];

/// A known agent, and whether it is on this machine.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedAgent {
    agent: &'static str,
    /// `None` when it isn't on the `PATH`.
    found_at: Option<PathBuf>,
    /// A command to run, or a page to follow. Docent never installs an agent.
    install: &'static str,
    /// Ready to save. It names the command rather than `found_at`, so it
    /// outlives an upgrade that moves the program.
    profile: NewAgentProfile,
}

/// A saved profile, as the UI sees it.
#[derive(Debug, serde::Serialize)]
pub struct ListedProfile {
    #[serde(flatten)]
    profile: AgentProfile,
    /// The known agent its command starts. `None` can't run yet.
    agent: Option<&'static str>,
}

/// Looks for each known agent in the folders of `path`, without running any.
pub fn detect(path: &OsStr) -> Vec<DetectedAgent> {
    KNOWN_AGENTS
        .iter()
        .map(|known| DetectedAgent {
            agent: known.id,
            found_at: find_program(known.command, path),
            install: known.install,
            profile: NewAgentProfile {
                name: known.name.to_string(),
                command: known.command.to_string(),
                args: known.args.iter().map(ToString::to_string).collect(),
                env: vec![],
            },
        })
        .collect()
}

/// The program `command` names: a full path, or a name to look for in the
/// folders of `path`. A relative path or folder names nothing, since it would
/// resolve against the working directory.
pub(crate) fn find_program(command: &str, path: &OsStr) -> Option<PathBuf> {
    let whole = PathBuf::from(command);
    let files = if command.contains(['/', '\\']) {
        vec![whole]
    } else {
        std::env::split_paths(path)
            .map(|dir| dir.join(&whole))
            .collect()
    };
    files
        .into_iter()
        .find(|file| file.is_absolute() && is_executable(file))
}

fn is_executable(file: &Path) -> bool {
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    #[cfg(unix)]
    let runs = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let runs = true;
    metadata.is_file() && runs
}

/// Every saved profile, sorted by name.
pub async fn list(store: &Store) -> Result<Vec<ListedProfile>, ProfileError> {
    let profiles = store.agent_profiles().await?;
    Ok(profiles
        .into_iter()
        .map(|profile| ListedProfile {
            agent: known_agent(&profile.profile.command),
            profile,
        })
        .collect())
}

/// Saved profile `id`.
pub async fn find(store: &Store, id: ProfileId) -> Result<NewAgentProfile, ProfileError> {
    let profiles = store.agent_profiles().await?;
    let found = profiles.into_iter().find(|profile| profile.id == id);
    let found = found.ok_or(StoreError::ProfileNotFound(id))?;
    Ok(found.profile)
}

/// The known agent `command` starts, going by its file name.
pub(crate) fn known_agent(command: &str) -> Option<&'static str> {
    let file = Path::new(command).file_name()?;
    KNOWN_AGENTS
        .iter()
        .find(|known| file == known.command)
        .map(|known| known.id)
}

/// Whether `command` starts an agent that may run on a PR, going by its file
/// name.
pub(crate) fn runs_on_prs(command: &str) -> bool {
    let Some(file) = Path::new(command).file_name() else {
        return false;
    };
    #[cfg(feature = "mock-agent")]
    if file == "mock-acp-agent" {
        return true;
    }
    KNOWN_AGENTS
        .iter()
        .any(|known| file == known.command && known.runs_on_prs)
}

/// Saves a new profile, once it is checked.
pub async fn create(store: &Store, profile: NewAgentProfile) -> Result<(), ProfileError> {
    store.create_agent_profile(&checked(profile)?).await?;
    Ok(())
}

/// Replaces profile `id`, once the new one is checked.
pub async fn update(
    store: &Store,
    id: ProfileId,
    profile: NewAgentProfile,
) -> Result<(), ProfileError> {
    Ok(store.update_agent_profile(id, &checked(profile)?).await?)
}

/// `profile` without the spaces around its name and command, if it could be
/// launched as written.
fn checked(profile: NewAgentProfile) -> Result<NewAgentProfile, ProfileError> {
    let refuse = |message: String| Err(ProfileError::Invalid(message));
    let name = profile.name.trim();
    let command = profile.command.trim();
    if name.is_empty() || command.is_empty() {
        return refuse("A profile needs a name and a command.".to_string());
    }
    // Agents run in a PR's worktree, where a relative path could name a
    // program the PR supplies.
    let bare = !command.contains(['/', '\\']);
    if !bare && !Path::new(command).is_absolute() {
        return refuse(format!(
            "{command} is a relative path. Give the command's name or its full path."
        ));
    }
    if bare && command.contains(char::is_whitespace) {
        return refuse(format!(
            "{command} has a space in it. Put the command's arguments under Arguments."
        ));
    }
    if let Some(var) = profile.env.iter().find(|var| !is_variable_name(var)) {
        return refuse(format!(
            "{:?} can't be an environment variable's name. Use letters, digits and _, \
             not starting with a digit.",
            var.name
        ));
    }
    Ok(NewAgentProfile {
        name: name.to_string(),
        command: command.to_string(),
        ..profile
    })
}

fn is_variable_name(var: &EnvVar) -> bool {
    let name = var.name.as_bytes();
    name.first().is_some_and(|first| !first.is_ascii_digit())
        && name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    fn file(dir: &Path, name: &str, mode: u32) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, "").expect("write file");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("chmod");
        path
    }

    fn profile(command: &str) -> NewAgentProfile {
        NewAgentProfile {
            name: "Agent".into(),
            command: command.into(),
            args: vec![],
            env: vec![],
        }
    }

    fn with_variable(name: &str) -> NewAgentProfile {
        NewAgentProfile {
            env: vec![EnvVar {
                name: name.into(),
                value: "x".into(),
            }],
            ..profile("kiro-cli")
        }
    }

    /// Each agent's command and where it was found.
    fn found(path: &OsStr) -> Vec<(String, Option<PathBuf>)> {
        let agents = detect(path);
        agents
            .into_iter()
            .map(|agent| (agent.profile.command, agent.found_at))
            .collect()
    }

    #[test]
    fn an_agent_is_found_in_the_first_path_folder_that_can_run_it() {
        let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        // Neither a file that can't be run nor a folder is the agent.
        file(first.path(), "kiro-cli", 0o644);
        std::fs::create_dir(first.path().join("claude-agent-acp")).unwrap();
        let kiro = file(second.path(), "kiro-cli", 0o755);
        let path = std::env::join_paths([first.path(), second.path()]).unwrap();

        assert_eq!(
            found(&path),
            [
                ("claude-agent-acp".to_string(), None),
                ("kiro-cli".to_string(), Some(kiro)),
            ]
        );
    }

    /// It would resolve against the app's working directory.
    #[test]
    fn a_relative_path_folder_is_not_searched() {
        let here = std::env::current_dir().unwrap();
        let dir = tempfile::tempdir_in(&here).unwrap();
        file(dir.path(), "kiro-cli", 0o755);
        let relative = dir.path().strip_prefix(&here).unwrap();

        assert_eq!(found(relative.as_os_str())[1].1, None);
    }

    #[test]
    fn detected_agents_reach_the_ui_with_a_ready_made_profile_and_how_to_install_them() {
        let agents = serde_json::to_value(detect(OsStr::new(""))).unwrap();

        assert_eq!(
            agents[1],
            serde_json::json!({
                "agent": "kiro",
                "foundAt": null,
                "install": "https://kiro.dev/docs/getting-started/installation/",
                "profile": { "name": "Kiro", "command": "kiro-cli", "args": ["acp"], "env": [] },
            })
        );
    }

    #[tokio::test]
    async fn only_claude_code_and_kiro_are_marked_as_agents_docent_can_run() {
        let store = Store::open_in_memory().await.unwrap();
        for (name, command) in [
            ("a", "claude-agent-acp"),
            ("b", "/opt/kiro/kiro-cli"),
            ("c", "gemini"),
            ("d", "/opt/kiro-cli/wrapper"),
        ] {
            let profile = NewAgentProfile {
                name: name.into(),
                ..profile(command)
            };
            create(&store, profile).await.expect("saves any agent");
        }

        let agents: Vec<_> = list(&store)
            .await
            .unwrap()
            .into_iter()
            .map(|listed| listed.agent)
            .collect();

        assert_eq!(agents, [Some("claude_code"), Some("kiro"), None, None]);
    }

    #[tokio::test]
    async fn a_saved_profile_is_found_by_its_id() {
        let store = Store::open_in_memory().await.unwrap();
        create(&store, profile("kiro-cli")).await.unwrap();
        let id = list(&store).await.unwrap()[0].profile.id;

        assert_eq!(find(&store, id).await.unwrap(), profile("kiro-cli"));
        let missing = find(&store, id + 1).await;
        assert_eq!(missing.unwrap_err().kind(), "profile_not_found");
    }

    /// Agents will run in a PR's worktree, so a relative command would let
    /// the PR supply the program.
    #[tokio::test]
    async fn a_command_that_is_neither_a_name_nor_an_absolute_path_is_refused() {
        let store = Store::open_in_memory().await.unwrap();
        create(&store, profile("kiro-cli")).await.unwrap();
        let id = list(&store).await.unwrap()[0].profile.id;

        for command in [
            "",
            "  ",
            "./kiro-cli",
            "bin/kiro-cli",
            "../kiro-cli",
            "~/kiro-cli",
            "kiro-cli acp",
        ] {
            let created = create(&store, profile(command)).await;
            let updated = update(&store, id, profile(command)).await;

            assert_eq!(
                created.unwrap_err().kind(),
                "invalid_profile",
                "{command:?}"
            );
            assert_eq!(
                updated.unwrap_err().kind(),
                "invalid_profile",
                "{command:?}"
            );
        }
        let saved = list(&store).await.unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].profile.profile.command, "kiro-cli");
    }

    #[tokio::test]
    async fn a_profile_needs_a_name_and_well_formed_variables() {
        let store = Store::open_in_memory().await.unwrap();
        let unnamed = NewAgentProfile {
            name: " ".into(),
            ..profile("kiro-cli")
        };

        for refused in [
            unnamed,
            with_variable(""),
            with_variable("1ST"),
            with_variable("MY VAR"),
            with_variable("A=B"),
        ] {
            let created = create(&store, refused.clone()).await;

            assert_eq!(
                created.unwrap_err().kind(),
                "invalid_profile",
                "{refused:?}"
            );
        }
        create(&store, with_variable("_KIRO_HOME2"))
            .await
            .expect("saves a well-formed variable");
    }

    #[tokio::test]
    async fn spaces_around_the_name_and_command_are_dropped() {
        let store = Store::open_in_memory().await.unwrap();
        let spaced = NewAgentProfile {
            name: " My agent ".into(),
            ..profile(" /opt/My Agents/kiro-cli ")
        };

        create(&store, spaced).await.expect("saves");

        let saved = list(&store).await.unwrap().remove(0).profile.profile;
        assert_eq!(saved.name, "My agent");
        assert_eq!(saved.command, "/opt/My Agents/kiro-cli");
    }
}
