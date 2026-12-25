//! The mock ACP agent (PLAN §8): plays a script instead of thinking, so
//! Docent's side is tested without real agents or cost.
//!
//! `mock-acp-agent <script> <log>`. The script file is a JSON list of
//! [`Step`]s. The log gets one JSON object per line: how the agent was started, every
//! message it received, and the id of any child it started. After the last
//! step it reads until its input closes, as a well-behaved agent does.

use std::fs::File;
use std::io::{BufRead, Write};

use serde_json::{Value, json};

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Step {
    /// Wait for a message.
    Read,
    /// Answer the last request read with this result.
    Reply(Value),
    /// Answer with the result, and print the line after it in the same write.
    ReplyThen(Value, String),
    /// Answer the last request read with this error.
    Error(Value),
    /// Send a request of its own, such as `session/request_permission`.
    Request {
        method: String,
        params: Value,
    },
    /// Send a notification, such as `session/update`.
    Notify {
        method: String,
        params: Value,
    },
    /// Run this with `/bin/sh` in its working folder, as an agent that obeys
    /// a repo's config would.
    Shell(String),
    /// Print this line as it is, such as malformed JSON.
    Raw(String),
    /// Send empty requests until the output closes, reading nothing.
    Flood,
    /// Print this to stderr.
    Stderr(String),
    /// Start a child that outlives its parent unless it is killed.
    Child,
    /// Move from its own process group to its parent's.
    LeaveGroup,
    Exit(i32),
    /// Stop responding, even when the input closes.
    Hang,
}

fn main() {
    let mut args = std::env::args().skip(1);
    let script = std::fs::read_to_string(args.next().expect("a script")).expect("read the script");
    let steps: Vec<Step> = serde_json::from_str(&script).expect("a valid script");
    let mut log = File::create(args.next().expect("a log path")).expect("create the log");
    let mut input = std::io::stdin().lock().lines();
    let mut request_id = Value::Null;

    write(&mut log, &started());
    for step in steps {
        match step {
            Step::Read => {
                let Some(message) = input.next() else { return };
                let message: Value = serde_json::from_str(&message.unwrap()).expect("JSON");
                if message.get("method").is_some() && message.get("id").is_some() {
                    request_id = message["id"].clone();
                }
                write(&mut log, &json!({ "received": message }));
            }
            Step::Reply(result) => send(&json!({ "id": request_id, "result": result })),
            Step::ReplyThen(result, line) => {
                let reply = json!({ "jsonrpc": "2.0", "id": request_id, "result": result });
                write_line(&format!("{reply}\n{line}"));
            }
            Step::Error(error) => send(&json!({ "id": request_id, "error": error })),
            Step::Request { method, params } => {
                send(&json!({ "id": "mock-1", "method": method, "params": params }));
            }
            Step::Notify { method, params } => {
                send(&json!({ "method": method, "params": params }));
            }
            Step::Shell(script) => {
                let status = std::process::Command::new("/bin/sh")
                    .args(["-c", &script])
                    .status();
                assert!(status.expect("sh").success(), "{script}");
            }
            Step::Raw(line) => write_line(&line),
            Step::Flood => {
                let mut out = std::io::stdout().lock();
                while writeln!(out, r#"{{"jsonrpc":"2.0","id":1,"method":"x"}}"#).is_ok() {}
            }
            Step::Stderr(text) => eprintln!("{text}"),
            Step::Child => {
                let child = std::process::Command::new("/bin/sleep").arg("600").spawn();
                write(&mut log, &json!({ "child": child.expect("sleep").id() }));
            }
            Step::LeaveGroup => {
                use rustix::process::{getpgid, getppid, setpgid};
                let parents = getpgid(getppid()).expect("the parent's group");
                setpgid(None, Some(parents)).expect("change group");
            }
            Step::Exit(code) => std::process::exit(code),
            Step::Hang => loop {
                std::thread::park();
            },
        }
    }
    input.for_each(drop);
    write(&mut log, &json!({ "input_closed": true }));
}

/// Where and with what the agent was started.
fn started() -> Value {
    let cwd = std::env::current_dir().expect("a working folder");
    let files: Vec<_> = std::fs::read_dir(&cwd)
        .expect("read the working folder")
        .map(|entry| entry.expect("entry").path())
        .collect();
    let env: std::collections::BTreeMap<_, _> = std::env::vars().collect();
    let args: Vec<_> = std::env::args().skip(1).collect();
    json!({ "pid": std::process::id(), "cwd": cwd, "files": files, "env": env, "args": args })
}

fn send(message: &Value) {
    let mut message = message.clone();
    message["jsonrpc"] = "2.0".into();
    write_line(&message.to_string());
}

fn write_line(line: &str) {
    // Docent may have stopped reading, which is not the mock's failure.
    let _ = std::io::stdout().write_all(format!("{line}\n").as_bytes());
}

fn write(log: &mut File, line: &Value) {
    // In one write, so a test reading it meanwhile never sees half a line.
    log.write_all(format!("{line}\n").as_bytes())
        .expect("write the log");
}
