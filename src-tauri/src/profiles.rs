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

    #[test]
    fn detected_agents_reach_the_ui_with_a_ready_made_profile_and_how_to_install_them() {
        let agents = serde_json::to_value(detect(OsStr::new(""))).unwrap();

        assert_eq!(
            agents[1],
            serde_json::json!({
                "agent": "kiro",
                "foundAt": null,
                "install": "Follow https://kiro.dev/docs/getting-started/installation/",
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

            assert_eq!(created.unwrap_err().kind, "invalid_profile", "{command:?}");
            assert_eq!(updated.unwrap_err().kind, "invalid_profile", "{command:?}");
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

            assert_eq!(created.unwrap_err().kind, "invalid_profile", "{refused:?}");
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
