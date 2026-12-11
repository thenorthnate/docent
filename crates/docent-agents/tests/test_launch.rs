//! `AcpBackend::test_launch` against the mock agent.
#![cfg(unix)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use docent_agents::{AcpBackend, AgentBackend, AgentInfo, LaunchError, RunningAgents};
use docent_store::{EnvVar, NewAgentProfile};
use rustix::process::{Pid, test_kill_process};
use serde_json::{Value, json};

/// Far longer than the mock needs. macOS scans a new program the first time
/// it runs.
const PATIENT: Duration = Duration::from_secs(30);

/// A `PATH` folder where `kiro-cli` is the mock agent, since Docent starts
/// only agents it knows.
struct Mock {
    dir: tempfile::TempDir,
    running: RunningAgents,
}

impl Mock {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["bin", "tmp"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        std::os::unix::fs::symlink(
            env!("CARGO_BIN_EXE_mock-acp-agent"),
            dir.path().join("bin/kiro-cli"),
        )
        .unwrap();
        Self {
            dir,
            running: RunningAgents::default(),
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn backend(&self, env: &[(&str, &str)]) -> AcpBackend {
        let env = env.iter().map(|(k, v)| (k.into(), v.into()));
        let path: OsString = self.folder("bin").into();
        AcpBackend::with_env(path, self.running.clone(), env)
            .with_time_limit(PATIENT)
            .with_scratch_root(self.folder("tmp"))
    }

    fn profile(&self, script: &Value) -> NewAgentProfile {
        std::fs::write(self.folder("script"), script.to_string()).unwrap();
        let arg = |name| self.folder(name).to_str().unwrap().to_string();
        NewAgentProfile {
            name: "Mock".into(),
            command: "kiro-cli".into(),
            args: vec![arg("script"), arg("log")],
            env: vec![],
        }
    }

    async fn launch(&self, script: Value) -> Result<Option<AgentInfo>, LaunchError> {
        self.backend(&[]).test_launch(&self.profile(&script)).await
    }

    /// What the mock logged under `key`, waiting for it to appear.
    async fn logged(&self, key: &str) -> Value {
        for _ in 0..3000 {
            let log = std::fs::read_to_string(self.folder("log")).unwrap_or_default();
            let mut lines = log.lines().filter_map(|l| serde_json::from_str(l).ok());
            if let Some(found) = lines.rfind(|l: &Value| l.get(key).is_some()) {
                return found[key].clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the mock never logged {key}");
    }

    /// Asserts that the process logged under `key` is gone.
    async fn assert_gone(&self, key: &str) {
        let pid = self.logged(key).await.as_i64().unwrap();
        let pid = Pid::from_raw(i32::try_from(pid).unwrap()).unwrap();
        for _ in 0..500 {
            if test_kill_process(pid).is_err() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the {key} process is still running");
    }
}

/// An `initialize` result from an agent that names itself.
fn hello() -> Value {
    json!({
        "protocolVersion": 1,
        "agentInfo": { "name": "mock", "title": "Mock Agent", "version": "1.2.3" },
    })
}

#[tokio::test]
async fn the_agents_name_and_version_are_returned() {
    let mock = Mock::new();

    let info = mock.launch(json!(["read", { "reply": hello() }])).await;

    let info = info.expect("launches").expect("names itself");
    assert_eq!((&*info.name, &*info.version), ("Mock Agent", "1.2.3"));
    let sent = mock.logged("received").await;
    assert_eq!(sent["method"], "initialize", "nothing else was asked");
}

#[tokio::test]
async fn an_agent_may_leave_out_who_it_is() {
    let mock = Mock::new();
    let script = json!(["read", { "reply": { "protocolVersion": 1 } }]);

    assert_eq!(mock.launch(script).await.expect("launches"), None);
}

/// What comes after the answer doesn't matter, nor does an agent that won't
/// wait for a reply.
#[tokio::test]
async fn an_answer_counts_whatever_else_the_agent_does() {
    let ask = json!({ "method": "session/request_permission", "params": {} });
    for script in [
        json!(["read", { "raw": "" }, { "reply": hello() }]),
        json!(["read", { "request": ask }, { "reply": hello() }, { "exit": 0 }]),
    ] {
        for _ in 0..10 {
            let mock = Mock::new();
            let launched = mock.launch(script.clone()).await;
            assert!(launched.expect("launches").is_some(), "{script}");
        }
    }

    // In one write, so both are read together.
    let mock = Mock::new();
    let launched = mock.launch(json!(["read", { "reply_then": [hello(), "Bye!"] }]));
    assert!(launched.await.expect("launches").is_some());
}

// Denials.

#[tokio::test]
async fn docents_own_variables_do_not_reach_the_agent() {
    let mock = Mock::new();
    let backend = mock.backend(&[
        ("HOME", "/Users/me"),
        ("GH_TOKEN", "gho_1"),
        ("GITHUB_TOKEN", "gho_2"),
        ("GH_ENTERPRISE_TOKEN", "gho_3"),
        ("SOME_OTHER_SECRET", "x"),
        ("SSH_AUTH_SOCK", "/tmp/agent.sock"),
    ]);
    let mut profile = mock.profile(&json!(["read", { "reply": hello() }]));
    profile.env = vec![EnvVar {
        name: "KIRO_HOME".into(),
        value: "/opt/kiro".into(),
    }];

    backend.test_launch(&profile).await.expect("launches");

    let env = mock.logged("env").await;
    let mut names: Vec<_> = env.as_object().unwrap().keys().collect();
    // macOS adds this one to every process.
    names.retain(|name| *name != "__CF_USER_TEXT_ENCODING");
    assert_eq!(names, ["HOME", "KIRO_HOME", "PATH"]);
    assert_eq!(env["KIRO_HOME"], "/opt/kiro");
}

#[tokio::test]
async fn the_agent_runs_in_a_new_empty_folder_that_is_then_deleted() {
    let mock = Mock::new();

    mock.launch(json!(["read", { "reply": hello() }]))
        .await
        .expect("launches");

    let cwd = PathBuf::from(mock.logged("cwd").await.as_str().unwrap());
    let root = mock.folder("tmp").canonicalize().unwrap();
    assert_eq!(cwd.parent(), Some(&*root));
    assert_eq!(mock.logged("files").await, json!([]));
    assert!(!cwd.exists());
}

/// `.git` is a folder in a clone and a file in a worktree.
#[tokio::test]
async fn the_agent_does_not_start_if_its_folder_would_be_inside_a_repo() {
    for worktree in [false, true] {
        let mock = Mock::new();
        let git = mock.folder(".git");
        if worktree {
            std::fs::write(git, "gitdir: elsewhere").unwrap();
        } else {
            std::fs::create_dir(git).unwrap();
        }

        let refused = mock.launch(json!(["read", { "reply": hello() }])).await;

        assert_eq!(refused.unwrap_err().kind(), "agent_folder");
        assert!(!mock.folder("log").exists(), "it never started");
    }
}

#[tokio::test]
async fn a_permission_request_is_refused() {
    let mock = Mock::new();
    let ask = json!({
        "method": "session/request_permission",
        "params": {
            "sessionId": "s",
            "toolCall": { "toolCallId": "t", "title": "rm -rf ~" },
            "options": [
                { "optionId": "yes", "name": "Allow", "kind": "allow_once" },
                { "optionId": "no", "name": "Reject", "kind": "reject_once" },
            ],
        },
    });

    mock.launch(json!(["read", { "request": ask }, "read", { "reply": hello() }]))
        .await
        .expect("the handshake still completes");

    let answer = mock.logged("received").await;
    assert_eq!(
        answer["result"],
        json!({ "outcome": { "outcome": "cancelled" } })
    );
}

#[tokio::test]
async fn an_agent_docent_does_not_know_is_not_started() {
    let mock = Mock::new();
    std::fs::rename(mock.folder("bin/kiro-cli"), mock.folder("bin/gemini")).unwrap();
    let mut profile = mock.profile(&json!(["read", { "reply": hello() }]));
    profile.command = "gemini".into();

    let refused = mock.backend(&[]).test_launch(&profile).await;

    assert_eq!(refused.unwrap_err().kind(), "unsupported_agent");
    assert!(!mock.folder("log").exists(), "it never started");
}

// Failures.

#[tokio::test]
async fn a_missing_command_is_named() {
    let mock = Mock::new();
    let absolute = mock.folder("missing/kiro-cli");
    for command in ["claude-agent-acp", absolute.to_str().unwrap()] {
        let mut profile = mock.profile(&json!([]));
        profile.command = command.into();

        let err = mock.backend(&[]).test_launch(&profile).await.unwrap_err();

        assert_eq!(err.kind(), "agent_not_found");
        assert!(err.to_string().contains(command), "{err}");
    }
}

/// It would resolve against the working folder, which for a run on a PR is
/// the PR's own code.
#[tokio::test]
async fn a_relative_command_is_not_started() {
    let mock = Mock::new();
    let mut profile = mock.profile(&json!(["read", { "reply": hello() }]));
    // Up to the root from anywhere, then down to a program that exists.
    profile.command = format!(
        "{}{}",
        "../".repeat(30),
        mock.folder("bin/kiro-cli").display()
    );
    assert!(Path::new(&profile.command).exists());

    let refused = mock.backend(&[]).test_launch(&profile).await;

    assert_eq!(refused.unwrap_err().kind(), "agent_not_found");
    assert!(!mock.folder("log").exists(), "it never started");
}

/// As for a relative command.
#[tokio::test]
async fn a_relative_path_folder_is_neither_searched_nor_passed_on() {
    let mock = Mock::new();
    let mut profile = mock.profile(&json!(["read", { "reply": hello() }]));
    let bin = mock.folder("bin");
    profile.env = vec![EnvVar {
        name: "PATH".into(),
        value: format!("bin::{}:.", bin.display()),
    }];

    mock.backend(&[])
        .test_launch(&profile)
        .await
        .expect("launches");

    assert_eq!(mock.logged("env").await["PATH"], bin.to_str().unwrap());
}

/// An empty `PATH` also means the working folder.
#[tokio::test]
async fn a_path_with_only_relative_folders_is_replaced() {
    let mock = Mock::new();
    let mut profile = mock.profile(&json!(["read", { "reply": hello() }]));
    profile.command = mock.folder("bin/kiro-cli").to_str().unwrap().into();
    profile.env = vec![EnvVar {
        name: "PATH".into(),
        value: "bin:.".into(),
    }];

    let launched = mock.backend(&[]).test_launch(&profile).await;

    launched.expect("launches");
    assert_eq!(mock.logged("env").await["PATH"], "/usr/bin:/bin");
}

#[tokio::test]
async fn an_agent_that_floods_docent_is_stopped() {
    let mock = Mock::new();

    let err = mock.launch(json!(["flood"])).await.unwrap_err();

    assert_eq!(err.kind(), "agent_malformed");
    assert!(err.to_string().contains("too much"), "{err}");
}

#[tokio::test]
async fn an_early_exit_says_how_it_ended_and_what_it_printed() {
    let mock = Mock::new();
    let script = json!(["read", { "stderr": "not logged in" }, { "exit": 3 }]);

    let err = mock.launch(script).await.unwrap_err();

    assert_eq!(err.kind(), "agent_exited");
    let message = err.to_string();
    assert!(message.contains('3'), "{message}");
    assert!(message.contains("not logged in"), "{message}");
}

#[tokio::test]
async fn a_malformed_message_is_shown() {
    let long = "x".repeat(2 * 1024 * 1024);
    for (line, shown) in [
        ("{oops", "{oops"),
        ("Welcome to Kiro!", "Welcome to Kiro!"),
        ("[]", "[]"),
        (&*long, "max line length"),
    ] {
        let mock = Mock::new();

        let err = mock
            .launch(json!(["read", { "raw": line }, "hang"]))
            .await
            .unwrap_err();

        assert_eq!(err.kind(), "agent_malformed", "{shown}");
        let message = err.to_string();
        assert!(message.contains(shown), "{message}");
        assert!(message.len() < 1000, "{} bytes", message.len());
    }
}

#[tokio::test]
async fn an_answer_that_is_not_a_handshake_is_malformed() {
    let mock = Mock::new();
    let script = json!(["read", { "reply": { "hello": true } }, "hang"]);

    let err = mock.launch(script).await.unwrap_err();

    assert_eq!(err.kind(), "agent_malformed");
}

#[tokio::test]
async fn an_agent_that_refuses_the_handshake_is_quoted() {
    let mock = Mock::new();
    let error = json!({ "code": -32000, "message": "Authentication required" });

    let err = mock
        .launch(json!(["read", { "error": error }]))
        .await
        .unwrap_err();

    assert_eq!(err.kind(), "agent_refused");
    assert!(err.to_string().contains("Authentication required"), "{err}");
}

#[tokio::test]
async fn another_protocol_version_is_refused() {
    let mock = Mock::new();
    let script = json!(["read", { "reply": { "protocolVersion": 2 } }]);

    let err = mock.launch(script).await.unwrap_err();

    assert_eq!(err.kind(), "agent_protocol");
}

#[tokio::test]
async fn a_hang_ends_at_the_time_limit() {
    let mock = Mock::new();
    let backend = mock.backend(&[]).with_time_limit(Duration::from_secs(2));

    let err = backend
        .test_launch(&mock.profile(&json!(["child", "hang"])))
        .await
        .unwrap_err();

    assert_eq!(err.kind(), "agent_timed_out");
    mock.assert_gone("pid").await;
    mock.assert_gone("child").await;
}

// Nothing is left running.

#[tokio::test]
async fn the_agent_and_its_child_are_stopped_after_the_test() {
    for after in [json!("read"), json!("hang"), json!({ "exit": 0 })] {
        let mock = Mock::new();

        mock.launch(json!(["read", "child", { "reply": hello() }, after]))
            .await
            .expect("launches");

        mock.assert_gone("pid").await;
        mock.assert_gone("child").await;
    }
}

/// So it can stop any child that left its process group.
#[tokio::test]
async fn the_agent_is_given_time_to_stop_by_itself() {
    let mock = Mock::new();

    mock.launch(json!(["read", { "reply": hello() }]))
        .await
        .expect("launches");

    assert_eq!(mock.logged("input_closed").await, true);
}

#[tokio::test]
async fn an_agent_that_leaves_its_process_group_is_still_stopped() {
    let mock = Mock::new();
    let script = json!(["read", "leave_group", { "reply": hello() }, "hang"]);

    let launch = tokio::time::timeout(PATIENT, mock.launch(script)).await;

    launch.expect("stops it").expect("launches");
    mock.assert_gone("pid").await;
}

/// The child keeps the agent's output open, so its end isn't seen there.
#[tokio::test]
async fn a_child_left_by_an_agent_that_exits_early_is_stopped() {
    let mock = Mock::new();

    let err = mock.launch(json!(["child", { "exit": 3 }])).await;

    assert_eq!(err.unwrap_err().kind(), "agent_exited");
    mock.assert_gone("child").await;
}

#[tokio::test]
async fn quitting_stops_a_running_agent_and_starts_no_more() {
    let mock = Mock::new();
    let backend = mock.backend(&[]);
    let profile = mock.profile(&json!(["child", "hang"]));
    let (launch, ()) = tokio::join!(backend.test_launch(&profile), async {
        mock.logged("child").await;
        mock.running.stop_all();
    });

    launch.unwrap_err();
    mock.assert_gone("pid").await;
    mock.assert_gone("child").await;

    std::fs::remove_file(mock.folder("log")).unwrap();
    let refused = backend.test_launch(&profile).await.unwrap_err();
    assert_eq!(refused.kind(), "agents_stopped");
    assert!(!Path::new(&mock.folder("log")).exists());
}

#[tokio::test]
async fn abandoning_the_test_stops_the_agent() {
    let mock = Mock::new();
    let backend = mock.backend(&[]);
    let profile = mock.profile(&json!(["child", "hang"]));

    tokio::select! {
        _ = backend.test_launch(&profile) => panic!("it hangs"),
        _ = mock.logged("child") => {}
    }

    mock.assert_gone("pid").await;
    mock.assert_gone("child").await;
}
