//! `AcpBackend::run` against the mock agent.
#![cfg(unix)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::Duration;

use docent_agents::{
    AcpBackend, AgentBackend, CancellationToken, LaunchError, RunEnd, RunEvent, RunningAgents,
    ToolStatus,
};
use docent_store::{EnvVar, NewAgentProfile};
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
        self.run_profile(&self.profile(command, &script), cancel)
            .await
    }

    async fn run_profile(
        &self,
        profile: &NewAgentProfile,
        cancel: CancellationToken,
    ) -> (Result<RunEnd, LaunchError>, Vec<RunEvent>) {
        let path: OsString = self.folder("bin").into();
        let backend = AcpBackend::with_env(path, self.running.clone(), []);
        let (tx, mut rx) = mpsc::unbounded_channel();
        let ended = backend
            .run(profile, &self.worktree(), "Explain this.", tx, cancel)
            .await;
        let events = std::iter::from_fn(|| rx.try_recv().ok()).collect();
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

    /// Cancels once the mock has received `method`, however slowly it starts.
    async fn cancel_once_sent(&self, method: &str, cancel: &CancellationToken) {
        for _ in 0..3000 {
            if self.received().iter().any(|m| m["method"] == method) {
                return cancel.cancel();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the mock never received {method}");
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
            other => panic!("only permissions were asked for: {other:?}"),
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

/// A `session/update` about tool call `t1`.
fn tool(update: &str, fields: &Value) -> Value {
    let mut about = json!({ "sessionUpdate": update, "toolCallId": "t1" });
    let fields = fields.as_object().unwrap().clone();
    about.as_object_mut().unwrap().extend(fields);
    json!({ "notify": { "method": "session/update", "params": {
        "sessionId": "s1", "update": about,
    } } })
}

#[tokio::test]
async fn tool_calls_and_what_changes_in_them_are_reported() {
    let mock = Mock::new();
    let long = "x".repeat(5000);

    let (ended, events) = mock
        .run(script([
            tool("tool_call", &json!({ "title": "Read File", "kind": "read" })),
            tool("tool_call_update", &json!({ "title": "Read main.rs\n" })),
            tool(
                "tool_call_update",
                &json!({ "content": [{ "type": "content", "content": { "type": "text", "text": "fn main() {}" } }] }),
            ),
            tool("tool_call_update", &json!({ "status": "completed" })),
            tool("tool_call", &json!({ "title": long, "status": "failed" })),
            end_turn("end_turn"),
        ]))
        .await;

    ended.expect("runs");
    let call = |title: Option<&str>, status| RunEvent::Tool {
        id: "t1".into(),
        title: title.map(Into::into),
        status,
    };
    assert_eq!(
        events,
        [
            call(Some("Read File"), Some(ToolStatus::Pending)),
            call(Some("Read main.rs"), None),
            call(None, Some(ToolStatus::Completed)),
            call(
                Some(&format!("{}…", "x".repeat(300))),
                Some(ToolStatus::Failed)
            ),
        ]
    );
}

/// It can't run on a PR until Docent can lock it down.
#[tokio::test]
async fn an_agent_without_a_lockdown_is_not_started() {
    let mock = Mock::new();

    let (ended, _) = mock
        .run_as(
            "gemini",
            script([end_turn("end_turn")]),
            CancellationToken::new(),
        )
        .await;

    assert!(matches!(ended, Err(LaunchError::Unsupported)), "{ended:?}");
    assert!(mock.log().is_empty(), "never started");
}

#[tokio::test]
async fn cancelling_asks_the_agent_to_stop() {
    let mock = Mock::new();
    let cancel = CancellationToken::new();

    // Waits for the cancel before it ends its turn.
    let run = mock.run_as(
        "mock-acp-agent",
        script([json!("read"), end_turn("cancelled")]),
        cancel.clone(),
    );
    let ((ended, _), ()) = tokio::join!(run, mock.cancel_once_sent("session/prompt", &cancel));

    assert_eq!(ended.expect("stops"), RunEnd::Cancelled);
    let received = mock.received();
    assert_eq!(received[3]["method"], "session/cancel");
    assert_eq!(received[3]["params"]["sessionId"], "s1");
}

#[tokio::test]
async fn an_agent_that_ignores_the_cancel_is_killed_with_its_child() {
    let mock = Mock::new();
    let cancel = CancellationToken::new();

    let run = mock.run_as(
        "mock-acp-agent",
        script([json!("child"), json!("hang")]),
        cancel.clone(),
    );
    let ((ended, _), ()) = tokio::join!(run, mock.cancel_once_sent("session/prompt", &cancel));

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

    // Never answers `initialize`.
    let run = mock.run_as(
        "mock-acp-agent",
        json!(["read", "child", "hang"]),
        cancel.clone(),
    );
    let cancelling = async {
        mock.cancel_once_sent("initialize", &cancel).await;
        std::time::Instant::now()
    };
    let ((ended, _), cancelled) = tokio::join!(run, cancelling);

    assert_eq!(ended.expect("stops"), RunEnd::Cancelled);
    assert!(
        cancelled.elapsed() < Duration::from_secs(4),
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

    let run = mock.run_as(
        "claude-agent-acp",
        script([
            json!({ "reply": {} }),
            json!("read"),
            json!("read"),
            reports_mode("auto"),
            end_turn("cancelled"),
        ]),
        cancel.clone(),
    );
    let ((ended, _), ()) = tokio::join!(run, mock.cancel_once_sent("session/prompt", &cancel));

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
    let (tx, _rx) = mpsc::unbounded_channel();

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

/// Docent's Kiro agent, as Kiro lists it when it loaded from the user's own
/// agents.
fn docents_agent() -> Value {
    kiro_mode(
        "docent-restricted",
        json!({ "kiro": { "source": "global" } }),
    )
}

fn kiro_mode(id: &str, meta: Value) -> Value {
    json!({ "id": id, "name": id, "_meta": meta })
}

/// Kiro answering `session/new` with these agents, then following `rest`.
fn kiro_offers(modes: &[Value], rest: impl IntoIterator<Item = Value>) -> Value {
    let mut steps = vec![
        json!("read"),
        json!({ "reply": { "protocolVersion": 1 } }),
        json!("read"),
        json!({ "reply": { "sessionId": "s1", "modes": {
            "currentModeId": "kiro_default",
            "availableModes": modes,
        } } }),
        json!("read"),
    ];
    steps.extend(rest);
    Value::Array(steps)
}

/// Accepts the mode, then answers the prompt after doing `turn`.
fn kiro_runs(turn: impl IntoIterator<Item = Value>) -> Value {
    let mut rest = vec![json!({ "reply": {} }), json!("read")];
    rest.extend(turn);
    rest.push(end_turn("end_turn"));
    kiro_offers(&[docents_agent()], rest)
}

impl Mock {
    /// A Kiro profile whose home is a folder of the test's own.
    fn kiro(&self, script: &Value) -> NewAgentProfile {
        let mut profile = self.profile("kiro-cli", script);
        let home = self.dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        set(&mut profile, "HOME", home.to_str().unwrap());
        profile
    }

    async fn run_kiro(&self, script: Value) -> Result<RunEnd, LaunchError> {
        self.run_kiro_as(&self.kiro(&script)).await.0
    }

    async fn run_kiro_as(
        &self,
        profile: &NewAgentProfile,
    ) -> (Result<RunEnd, LaunchError>, Vec<RunEvent>) {
        self.run_profile(profile, CancellationToken::new()).await
    }

    fn installed(&self, file: &str) -> Value {
        let text = std::fs::read_to_string(self.dir.path().join(file)).expect("installed");
        serde_json::from_str(&text).unwrap()
    }
}

fn set(profile: &mut NewAgentProfile, name: &str, value: &str) {
    profile.env.push(EnvVar {
        name: name.into(),
        value: value.into(),
    });
}

#[tokio::test]
async fn kiro_runs_as_docents_agent_in_an_untrusted_workspace() {
    let mock = Mock::new();

    let ended = mock.run_kiro(kiro_runs([])).await;

    assert_eq!(ended.expect("runs"), RunEnd::Finished);
    let args = mock.logged("args").await;
    assert_eq!(
        args.as_array().unwrap()[2..],
        ["--agent-engine", "v3", "--workspace-trust", "untrusted"]
    );
    assert_eq!(
        mock.methods(),
        [
            "initialize",
            "session/new",
            "session/set_mode",
            "session/prompt"
        ]
    );
    let received = mock.received();
    assert_eq!(received[1]["params"]["mcpServers"], json!([]));
    assert_eq!(received[2]["params"]["modeId"], "docent-restricted");
}

#[tokio::test]
async fn docents_kiro_agent_can_only_read_and_search() {
    let mock = Mock::new();

    mock.run_kiro(kiro_runs([])).await.expect("runs");

    let agent = mock.installed("home/.kiro/agents/docent-restricted.json");
    assert_eq!(agent["name"], "docent-restricted");
    assert_eq!(agent["tools"], json!(["read", "grep", "glob"]));
    assert_eq!(agent["allowedTools"], json!(["read", "grep", "glob"]));
    assert_eq!(agent["includeMcpJson"], false);
}

/// Kiro reads a folder of its own when the profile gives it one.
#[tokio::test]
async fn docents_kiro_agent_goes_where_the_profile_keeps_kiros_files() {
    let mock = Mock::new();
    let mut profile = mock.kiro(&kiro_runs([]));
    let folder = mock.dir.path().join("kiro home");
    set(&mut profile, "KIRO_HOME", folder.to_str().unwrap());

    mock.run_kiro_as(&profile).await.0.expect("runs");

    mock.installed("kiro home/agents/docent-restricted.json");
    assert!(!mock.folder("home").join(".kiro").exists());
}

#[tokio::test]
async fn installing_docents_kiro_agent_replaces_an_old_one_and_no_other() {
    let mock = Mock::new();
    let agents = mock.dir.path().join("home/.kiro/agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(agents.join("mine.json"), "my own agent").unwrap();
    let old = r#"{ "name": "docent-restricted", "allowedTools": ["*"] }"#;
    std::fs::write(agents.join("docent-restricted.json"), old).unwrap();

    mock.run_kiro(kiro_runs([])).await.expect("runs");

    let agent = mock.installed("home/.kiro/agents/docent-restricted.json");
    assert_eq!(agent["allowedTools"], json!(["read", "grep", "glob"]));
    let mine = std::fs::read_to_string(agents.join("mine.json")).unwrap();
    assert_eq!(mine, "my own agent");
    let count = std::fs::read_dir(&agents).unwrap().count();
    assert_eq!(count, 2, "nothing else left behind");
}

/// Kiro falls back to another agent when the one asked for didn't load, and
/// runs a repo's agent under Docent's name if it trusts the repo.
#[tokio::test]
async fn kiro_gets_no_prompt_unless_docents_own_agent_loaded() {
    let named = |meta| vec![kiro_mode("docent-restricted", meta)];
    let from = |source: &str| json!({ "kiro": { "source": source } });
    for (case, modes) in [
        ("none offered", vec![]),
        (
            "only another agent",
            vec![kiro_mode("kiro_default", from("global"))],
        ),
        ("a repo's agent with its name", named(from("workspace"))),
        ("an unknown source", named(from("builtin"))),
        ("no source", named(json!({ "kiro": {} }))),
        ("no details", named(Value::Null)),
        (
            "both, with the same name",
            vec![
                docents_agent(),
                kiro_mode("docent-restricted", from("workspace")),
            ],
        ),
        (
            "two with its name, one of unknown source",
            vec![docents_agent(), kiro_mode("docent-restricted", Value::Null)],
        ),
        (
            "a repo's default agent beside it",
            vec![
                docents_agent(),
                kiro_mode("kiro_default", from("workspace")),
            ],
        ),
    ] {
        let mock = Mock::new();
        let script = kiro_offers(
            &modes,
            [json!({ "reply": {} }), json!("read"), end_turn("end_turn")],
        );

        let err = mock.run_kiro(script).await.expect_err(case);

        assert_eq!(err.kind(), "agent_not_loaded", "{case}: {err}");
        assert_eq!(mock.methods(), ["initialize", "session/new"], "{case}");
    }
}

/// An engine that lists no agents at all can't show which one runs.
#[tokio::test]
async fn kiro_gets_no_prompt_if_it_does_not_say_which_agents_it_has() {
    let mock = Mock::new();

    let ended = mock.run_kiro(script([end_turn("end_turn")])).await;

    assert_eq!(ended.expect_err("fails").kind(), "agent_not_loaded");
    assert_eq!(mock.methods(), ["initialize", "session/new"]);
}

#[tokio::test]
async fn kiro_gets_no_prompt_if_docents_agent_cannot_be_selected() {
    let refused = json!({ "error": { "code": -32602, "message": "no such mode" } });
    for answer in [
        vec![refused],
        vec![reports_mode("kiro_default"), json!({ "reply": {} })],
    ] {
        let mock = Mock::new();
        let rest = [answer, vec![json!("read"), end_turn("end_turn")]].concat();

        let ended = mock.run_kiro(kiro_offers(&[docents_agent()], rest)).await;

        assert_eq!(ended.expect_err("fails").kind(), "agent_mode");
        assert!(!mock.methods().contains(&json!("session/prompt")));
    }
}

/// Each would undo the lockdown: pick another agent, approve tools, or move
/// Kiro to the engine that loads the repo's config.
#[tokio::test]
async fn kiro_is_not_started_with_arguments_that_undo_its_lockdown() {
    for args in [
        &["--agent", "mine"][..],
        &["--agent=mine"],
        &["--trust-all-tools"],
        &["-a"],
        &["--trust-tools=shell"],
        &["--trust-tools", "shell"],
        &["--agent-engine", "v2"],
        &["--agent-engine=v2"],
        &["--workspace-trust", "trusted"],
        &["--workspace-trust=trusted"],
        &["--"],
    ] {
        let mock = Mock::new();
        let mut profile = mock.kiro(&kiro_runs([]));
        profile.args.extend(args.iter().map(ToString::to_string));

        let (ended, _) = mock.run_kiro_as(&profile).await;

        let err = ended.expect_err("refused");
        assert_eq!(err.kind(), "agent_arguments", "{args:?}");
        assert!(mock.log().is_empty(), "{args:?} never started");
    }
}

/// Docent's agent can use its own tools without asking, and Kiro names MCP
/// tools in its own way, so nothing it asks for is allowed.
#[tokio::test]
async fn whatever_kiro_asks_for_is_refused() {
    let mock = Mock::new();
    let file = mock.worktree().join("main.rs");
    let mut mcp = asks("read", "Get an issue", file.to_str().unwrap());
    mcp["request"]["params"]["toolCall"]["name"] = "@jira/get_issue".into();
    let shell = asks("execute", "Run a command", file.to_str().unwrap());
    let script = kiro_runs([mcp, json!("read"), shell, json!("read")]);

    let (ended, events) = mock.run_kiro_as(&mock.kiro(&script)).await;

    ended.expect("runs");
    let refused = |tool: &str| RunEvent::Permission {
        tool: tool.into(),
        allowed: false,
    };
    assert_eq!(events, [refused("Get an issue"), refused("Run a command")]);
    let answers = mock.received();
    let answers = answers.iter().filter(|m| m.get("method").is_none());
    for answer in answers {
        assert_eq!(answer["result"]["outcome"]["optionId"], "no");
    }
}

/// Kiro would look for a relative folder in the worktree, where the repo's
/// agent would count as the user's own.
#[tokio::test]
async fn kiro_is_not_started_if_its_folder_could_be_in_the_repo() {
    for (name, value) in [
        ("KIRO_HOME", "kiro"),
        ("KIRO_HOME", ""),
        ("HOME", "."),
        ("HOME", ""),
    ] {
        let mock = Mock::new();
        let mut profile = mock.kiro(&kiro_runs([]));
        set(&mut profile, name, value);

        let (ended, _) = mock.run_kiro_as(&profile).await;

        let err = ended.expect_err("refused");
        assert_eq!(err.kind(), "agent_not_installed", "{name}={value:?}");
        assert!(mock.log().is_empty(), "{name}={value:?} never started");
    }
}

#[tokio::test]
async fn kiro_is_not_started_if_docents_agent_cannot_be_installed() {
    let mock = Mock::new();
    let profile = mock.kiro(&kiro_runs([]));
    std::fs::write(mock.folder("home").join(".kiro"), "not a folder").unwrap();

    let (ended, _) = mock.run_kiro_as(&profile).await;

    assert_eq!(ended.expect_err("refused").kind(), "agent_not_installed");
    assert!(mock.log().is_empty(), "never started");
}
