//! `AcpBackend::run` against the mock agent.
#![cfg(unix)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use docent_agents::{
    AcpBackend, AgentBackend, CancellationToken, LaunchError, RunEnd, RunEvent, RunningAgents,
};
use docent_store::NewAgentProfile;
use rustix::process::{Pid, test_kill_process};
use serde_json::{Value, json};
use tokio::sync::mpsc;

/// A `PATH` folder with the mock agent under its own name, which the
/// `mock-agent` feature lets run on a PR, and under the names of real agents.
/// And a worktree to run in.
struct Mock {
    dir: tempfile::TempDir,
    running: RunningAgents,
}

impl Mock {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["bin", "worktree"] {
            std::fs::create_dir(dir.path().join(folder)).unwrap();
        }
        std::fs::write(dir.path().join("worktree/main.rs"), "fn main() {}").unwrap();
        for name in ["mock-acp-agent", "claude-agent-acp", "kiro-cli", "gemini"] {
            std::os::unix::fs::symlink(
                env!("CARGO_BIN_EXE_mock-acp-agent"),
                dir.path().join("bin").join(name),
            )
            .unwrap();
        }
        Self {
            dir,
            running: RunningAgents::default(),
        }
    }

    fn folder(&self, name: &str) -> PathBuf {
        self.dir.path().join(name).canonicalize().unwrap()
    }

    fn worktree(&self) -> PathBuf {
        self.folder("worktree")
    }

    fn profile(&self, command: &str, script: &Value) -> NewAgentProfile {
        let script_file = self.dir.path().join("script");
        std::fs::write(&script_file, script.to_string()).unwrap();
        let log = self.dir.path().join("log");
        NewAgentProfile {
            name: "Mock".into(),
            command: command.into(),
            args: vec![
                script_file.to_str().unwrap().into(),
                log.to_str().unwrap().into(),
            ],
            env: vec![],
        }
    }

    /// Runs `script` as `command`, and collects what it streamed.
    async fn run_as(
        &self,
        command: &str,
        script: Value,
        cancel: CancellationToken,
    ) -> (Result<RunEnd, LaunchError>, Vec<RunEvent>) {
        let path: OsString = self.folder("bin").into();
        let backend = AcpBackend::with_env(path, self.running.clone(), []);
        let (tx, mut rx) = mpsc::channel(64);
        let profile = self.profile(command, &script);
        let ended = backend
            .run(&profile, &self.worktree(), "Explain this.", tx, cancel)
            .await;
        let mut events = vec![];
        while let Ok(event) = rx.try_recv() {
            events.push(event);
        }
        (ended, events)
    }

    async fn run(&self, script: Value) -> (Result<RunEnd, LaunchError>, Vec<RunEvent>) {
        self.run_as("mock-acp-agent", script, CancellationToken::new())
            .await
    }

    /// Every line the mock logged.
    fn log(&self) -> Vec<Value> {
        let log = std::fs::read_to_string(self.dir.path().join("log")).unwrap_or_default();
        log.lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// The messages the mock received.
    fn received(&self) -> Vec<Value> {
        let log = self.log();
        log.iter()
            .filter_map(|l| l.get("received").cloned())
            .collect()
    }

    /// What the mock logged under `key`, waiting for it to appear.
    async fn logged(&self, key: &str) -> Value {
        for _ in 0..3000 {
            if let Some(found) = self.log().iter().rfind(|l| l.get(key).is_some()) {
                return found[key].clone();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the mock never logged {key}");
    }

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

/// The steps that bring the mock to the point where it has the prompt, or for
/// Claude Code, `session/set_mode`.
fn up_to_the_prompt() -> Vec<Value> {
    vec![
        json!("read"),
        json!({ "reply": { "protocolVersion": 1 } }),
        json!("read"),
        json!({ "reply": { "sessionId": "s1" } }),
        json!("read"),
    ]
}

fn script(rest: impl IntoIterator<Item = Value>) -> Value {
    let mut steps = up_to_the_prompt();
    steps.extend(rest);
    Value::Array(steps)
}

fn says(text: &str) -> Value {
    json!({ "notify": { "method": "session/update", "params": {
        "sessionId": "s1",
        "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } },
    } } })
}

fn end_turn(reason: &str) -> Value {
    json!({ "reply": { "stopReason": reason } })
}

/// A permission request for a tool call of `kind` at `path`, offering both
/// answers.
fn asks(kind: &str, title: &str, path: &str) -> Value {
    json!({ "request": { "method": "session/request_permission", "params": {
        "sessionId": "s1",
        "toolCall": { "toolCallId": "t1", "kind": kind, "title": title, "locations": [{ "path": path }] },
        "options": [
            { "optionId": "yes", "name": "Allow", "kind": "allow_once" },
            { "optionId": "no", "name": "Reject", "kind": "reject_once" },
        ],
    } } })
}

#[tokio::test]
async fn the_reply_streams_in_and_the_run_finishes() {
    let mock = Mock::new();

    let (ended, events) = mock
        .run(script([says("It "), says("adds."), end_turn("end_turn")]))
        .await;

    assert_eq!(ended.expect("runs"), RunEnd::Finished);
    assert_eq!(
        events,
        [
            RunEvent::Text { text: "It ".into() },
            RunEvent::Text {
                text: "adds.".into()
            },
        ]
    );
    let received = mock.received();
    let methods: Vec<_> = received.iter().map(|m| m["method"].clone()).collect();
    assert_eq!(methods, ["initialize", "session/new", "session/prompt"]);
    assert_eq!(
        received[1]["params"]["mcpServers"],
        json!([]),
        "no MCP servers"
    );
    assert_eq!(received[2]["params"]["prompt"][0]["text"], "Explain this.");
}

/// An agent that writes faster than Docent reads waits, so its reply can't
/// pile up in memory.
#[tokio::test]
async fn an_unread_reply_holds_the_agent_back() {
    let mock = Mock::new();
    let backend = AcpBackend::with_env(mock.folder("bin").into(), mock.running.clone(), []);
    let steps = script([says("a"), says("b"), says("c"), end_turn("end_turn")]);
    let profile = mock.profile("mock-acp-agent", &steps);
    let (tx, mut rx) = mpsc::channel(1);
    let worktree = mock.worktree();
    let run = backend.run(&profile, &worktree, "Hi", tx, CancellationToken::new());
    let mut run = std::pin::pin!(run);

    let unread = tokio::time::timeout(Duration::from_secs(1), &mut run).await;
    assert!(unread.is_err(), "it ended with its reply unread");
    let reading = async {
        let mut text = String::new();
        while let Some(event) = rx.recv().await {
            if let RunEvent::Text { text: next } = event {
                text.push_str(&next);
            }
        }
        text
    };
    let (ended, text) = tokio::join!(run, reading);

    assert_eq!(ended.expect("runs"), RunEnd::Finished);
    assert_eq!(text, "abc");
}

#[tokio::test]
async fn the_agent_runs_in_the_worktree() {
    let mock = Mock::new();

    let (ended, _) = mock.run(script([end_turn("end_turn")])).await;

    ended.expect("runs");
    let worktree = mock.worktree().to_str().unwrap().to_string();
    assert_eq!(mock.logged("cwd").await, json!(worktree));
    assert_eq!(mock.received()[1]["params"]["cwd"], json!(worktree));
}

#[tokio::test]
async fn reading_the_worktree_is_allowed_and_anything_else_refused() {
    let mock = Mock::new();
    let file = mock.worktree().join("main.rs");
    let file = file.to_str().unwrap();

    let (ended, events) = mock
        .run(script([
            asks("read", "Read main.rs", file),
            json!("read"),
            asks("edit", "Write main.rs", file),
            json!("read"),
            asks("execute", "rm -rf /", file),
            json!("read"),
            asks("fetch", "Fetch evil.test", file),
            json!("read"),
            asks("read", "Read /etc/passwd", "/etc/passwd"),
            json!("read"),
            asks("mystery", "Something new", file),
            json!("read"),
            end_turn("end_turn"),
        ]))
        .await;

    ended.expect("runs");
    let answers: Vec<_> = mock
        .received()
        .iter()
        .filter(|m| m.get("method").is_none())
        .map(|m| m["result"]["outcome"]["optionId"].clone())
        .collect();
    assert_eq!(answers, ["yes", "no", "no", "no", "no", "no"]);
    let allowed: Vec<_> = events
        .iter()
        .map(|event| match event {
            RunEvent::Permission { tool, allowed } => (tool.as_str(), *allowed),
            RunEvent::Text { .. } => panic!("no text was sent"),
        })
        .collect();
    assert_eq!(
        allowed,
        [
            ("Read main.rs", true),
            ("Write main.rs", false),
            ("rm -rf /", false),
            ("Fetch evil.test", false),
            ("Read /etc/passwd", false),
            ("Something new", false),
        ]
    );
}

/// They can't run on a PR until Docent can lock them down.
#[tokio::test]
async fn an_agent_without_a_lockdown_is_not_started() {
    for command in ["kiro-cli", "gemini"] {
        let mock = Mock::new();

        let (ended, _) = mock
            .run_as(
                command,
                script([end_turn("end_turn")]),
                CancellationToken::new(),
            )
            .await;

        assert!(
            matches!(ended, Err(LaunchError::Unsupported)),
            "{command}: {ended:?}"
        );
        assert!(mock.log().is_empty(), "{command} never started");
    }
}

#[tokio::test]
async fn cancelling_asks_the_agent_to_stop() {
    let mock = Mock::new();
    let cancel = CancellationToken::new();
    let cancelling = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        cancelling.cancel();
    });

    // Waits for the cancel before it ends its turn.
    let (ended, _) = mock
        .run_as(
            "mock-acp-agent",
            script([json!("read"), end_turn("cancelled")]),
            cancel,
        )
        .await;

    assert_eq!(ended.expect("stops"), RunEnd::Cancelled);
    let received = mock.received();
    assert_eq!(received[3]["method"], "session/cancel");
    assert_eq!(received[3]["params"]["sessionId"], "s1");
}

#[tokio::test]
async fn an_agent_that_ignores_the_cancel_is_killed_with_its_child() {
    let mock = Mock::new();
    let cancel = CancellationToken::new();
    let cancelling = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        cancelling.cancel();
    });

    let (ended, _) = mock
        .run_as(
            "mock-acp-agent",
            script([json!("child"), json!("hang")]),
            cancel,
        )
        .await;

    assert_eq!(ended.expect("stops"), RunEnd::Cancelled);
    mock.assert_gone("pid").await;
    mock.assert_gone("child").await;
}

#[tokio::test]
async fn an_agent_that_stops_mid_run_says_how() {
    let mock = Mock::new();

    let (ended, _) = mock
        .run(script([
            json!({ "stderr": "out of credits" }),
            json!({ "exit": 3 }),
        ]))
        .await;

    let err = ended.expect_err("fails");
    assert_eq!(err.kind(), "agent_exited");
    assert!(err.to_string().contains("out of credits"), "{err}");
}

#[tokio::test]
async fn an_agent_that_refuses_the_session_is_quoted() {
    let mock = Mock::new();
    let script = json!([
        "read",
        { "reply": { "protocolVersion": 1 } },
        "read",
        { "error": { "code": -32000, "message": "not logged in" } },
    ]);

    let (ended, _) = mock.run(script).await;

    let err = ended.expect_err("fails");
    assert!(err.to_string().contains("not logged in"), "{err}");
}

#[tokio::test]
async fn cancelling_before_the_prompt_ends_the_run_at_once() {
    let mock = Mock::new();
    let cancel = CancellationToken::new();
    let cancelling = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        cancelling.cancel();
    });
    let started = std::time::Instant::now();

    // Never answers `initialize`.
    let (ended, _) = mock
        .run_as("mock-acp-agent", json!(["read", "child", "hang"]), cancel)
        .await;

    assert_eq!(ended.expect("stops"), RunEnd::Cancelled);
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "waited for the cancel limit"
    );
    mock.assert_gone("pid").await;
    mock.assert_gone("child").await;
}

#[tokio::test]
async fn malformed_output_mid_run_is_shown() {
    let mock = Mock::new();

    let (ended, _) = mock
        .run(script([
            says("Half"),
            json!({ "raw": "not json" }),
            json!("hang"),
        ]))
        .await;

    let err = ended.expect_err("fails");
    assert_eq!(err.kind(), "agent_malformed");
    assert!(err.to_string().contains("not json"), "{err}");
}

/// Claude Code saying which mode it is in.
fn reports_mode(mode: &str) -> Value {
    json!({ "notify": { "method": "session/update", "params": {
        "sessionId": "s1",
        "update": { "sessionUpdate": "current_mode_update", "currentModeId": mode },
    } } })
}

impl Mock {
    async fn run_claude(&self, script: Value) -> Result<RunEnd, LaunchError> {
        self.run_as("claude-agent-acp", script, CancellationToken::new())
            .await
            .0
    }

    fn methods(&self) -> Vec<Value> {
        let received = self.received();
        received.iter().map(|m| m["method"].clone()).collect()
    }
}

/// The exact options proven in `docs/spikes/claude-lockdown.md`. Without
/// them, opening the session runs the repo's hooks and MCP servers.
#[tokio::test]
async fn claude_code_opens_its_session_locked_down() {
    let mock = Mock::new();

    let ended = mock
        .run_claude(script([
            json!({ "reply": {} }),
            json!("read"),
            end_turn("end_turn"),
        ]))
        .await;

    assert_eq!(ended.expect("runs"), RunEnd::Finished);
    let opened = &mock.received()[1];
    assert_eq!(opened["method"], "session/new");
    assert_eq!(opened["params"]["mcpServers"], json!([]));
    assert_eq!(
        opened["params"]["_meta"],
        json!({ "claudeCode": { "options": {
            "settingSources": [],
            "tools": ["Read", "Grep", "Glob"],
            "strictMcpConfig": true,
            "settings": { "disableAllHooks": true },
            "allowDangerouslySkipPermissions": false,
            "persistSession": false,
        } } })
    );
}

/// Sessions start in `auto`, where Claude approves actions itself.
#[tokio::test]
async fn claude_code_is_told_to_ask_before_it_gets_the_prompt() {
    let mock = Mock::new();

    let ended = mock
        .run_claude(script([
            reports_mode("default"),
            json!({ "reply": {} }),
            json!("read"),
            end_turn("end_turn"),
        ]))
        .await;

    ended.expect("runs");
    assert_eq!(
        mock.methods(),
        [
            "initialize",
            "session/new",
            "session/set_mode",
            "session/prompt"
        ]
    );
    assert_eq!(
        mock.received()[2]["params"],
        json!({ "sessionId": "s1", "modeId": "default" })
    );
}

#[tokio::test]
async fn a_refused_mode_fails_the_run_before_the_prompt() {
    let mock = Mock::new();

    let ended = mock
        .run_claude(script([
            json!({ "error": { "code": -32602, "message": "Mode default is not available" } }),
            json!("read"),
            end_turn("end_turn"),
        ]))
        .await;

    let err = ended.expect_err("fails");
    assert_eq!(err.kind(), "agent_mode");
    assert!(err.to_string().contains("not available"), "{err}");
    assert!(!mock.methods().contains(&json!("session/prompt")));
}

/// Claude Code can accept the request and be in another mode, which the
/// adapter reports before it answers.
#[tokio::test]
async fn accepting_the_mode_but_being_in_another_fails_the_run_before_the_prompt() {
    let mock = Mock::new();

    let ended = mock
        .run_claude(script([
            reports_mode("acceptEdits"),
            json!({ "reply": {} }),
            json!("read"),
            end_turn("end_turn"),
        ]))
        .await;

    let err = ended.expect_err("fails");
    assert_eq!(err.kind(), "agent_mode");
    assert!(err.to_string().contains("acceptEdits"), "{err}");
    assert!(!mock.methods().contains(&json!("session/prompt")));
}

#[tokio::test]
async fn changing_mode_mid_run_stops_claude_code() {
    let mock = Mock::new();

    let run = mock.run_claude(script([
        json!({ "reply": {} }),
        json!("read"),
        says("Half"),
        reports_mode("auto"),
        json!("child"),
        json!("hang"),
    ]));
    let ended = tokio::time::timeout(Duration::from_secs(20), run).await;

    let err = ended.expect("stops by itself").expect_err("fails");
    assert_eq!(err.kind(), "agent_mode");
    assert!(err.to_string().contains("auto"), "{err}");
    mock.assert_gone("pid").await;
    mock.assert_gone("child").await;
}

/// Any time spent in another mode counts, even if it is back by the time
/// Docent looks.
#[tokio::test]
async fn leaving_the_mode_for_a_moment_fails_the_run() {
    let mock = Mock::new();

    let ended = mock
        .run_claude(script([
            json!({ "reply": {} }),
            json!("read"),
            reports_mode("auto"),
            reports_mode("default"),
            end_turn("end_turn"),
        ]))
        .await;

    assert_eq!(ended.expect_err("fails").kind(), "agent_mode");
}

/// It can still act while it is stopping.
#[tokio::test]
async fn changing_mode_after_a_cancel_fails_the_run() {
    let mock = Mock::new();
    let cancel = CancellationToken::new();
    let cancelling = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(500)).await;
        cancelling.cancel();
    });

    let (ended, _) = mock
        .run_as(
            "claude-agent-acp",
            script([
                json!({ "reply": {} }),
                json!("read"),
                json!("read"),
                reports_mode("auto"),
                end_turn("cancelled"),
            ]),
            cancel,
        )
        .await;

    assert_eq!(ended.expect_err("fails").kind(), "agent_mode");
}

/// `--cli` makes the adapter run plain `claude`, which takes none of the
/// lockdown and loads the repo's settings.
#[tokio::test]
async fn claude_code_is_not_started_as_a_plain_cli() {
    let mock = Mock::new();
    let mut profile = mock.profile("claude-agent-acp", &json!([{ "exit": 0 }]));
    profile.args.push("--cli".into());
    let path: OsString = mock.folder("bin").into();
    let backend = AcpBackend::with_env(path, mock.running.clone(), []);
    let (tx, _rx) = mpsc::channel(64);

    let ended = backend
        .run(
            &profile,
            &mock.worktree(),
            "Explain this.",
            tx,
            CancellationToken::new(),
        )
        .await;

    assert_eq!(ended.expect_err("refused").kind(), "agent_arguments");
    assert!(mock.log().is_empty(), "never started");
}
