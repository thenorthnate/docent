//! Explain (PLAN §5.5): asks the repo's agent about one hunk of a PR, and
//! streams its answer. One runs at a time per PR.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use docent_agents::{AgentBackend, CancellationToken, Lens, RunEnd, RunEvent};
use docent_forge::Forge;
use docent_git::{DiffOptions, FileDiff, Hunk};
use tokio::sync::mpsc::{Receiver, channel};

use crate::agent_run::{RunRequest, run_agent};
use crate::changed_files::{FileBlobs, PullRange};
use crate::command_error::CommandError;
use crate::explain_prompt::{Subject, explain_prompt, hunk_text};
use crate::pull_profile::pull_profile;
use crate::review;
use crate::viewed::PullRef;
use crate::worktrees::Worktrees;

/// How many events wait to be read before the agent is held back.
const EVENT_BUFFER: usize = 64;

/// How often the webview gets what the agent has said since.
const BATCH_EVERY: Duration = Duration::from_millis(50);

/// The longest answer shown. A good one is a few thousand bytes.
const MAX_ANSWER_BYTES: usize = 256 * 1024;

/// The hunk to explain, as the diff viewer names it.
pub struct ExplainRequest {
    pub range: PullRange,
    /// The file, as `changed_files` listed it.
    pub path: String,
    pub blobs: FileBlobs,
    pub hunk: Hunk,
}

/// Each PR's latest Explain, running or not.
#[derive(Default)]
pub struct Explains(Mutex<HashMap<(String, u64), Turn>>);

/// One Explain's place among its PR's.
#[derive(Clone, Default)]
pub struct Turn {
    cancel: CancellationToken,
    /// Locked while one of the PR's Explains runs.
    running: Arc<tokio::sync::Mutex<()>>,
}

impl Explains {
    /// Cancels the PR's Explain, if there is one, and takes its place.
    pub fn start(&self, pr: &PullRef) -> Turn {
        let mut latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let turn = latest.entry(key(pr)).or_default();
        turn.cancel.cancel();
        turn.cancel = CancellationToken::new();
        turn.clone()
    }

    /// Asks the PR's Explain to stop.
    pub fn cancel(&self, pr: &PullRef) {
        if let Some(turn) = self.latest(pr) {
            turn.cancel.cancel();
        }
    }

    /// Cancels the PR's Explain and waits until it has stopped.
    pub async fn stop(&self, pr: &PullRef) {
        if let Some(turn) = self.latest(pr) {
            turn.cancel.cancel();
            drop(turn.running.lock().await);
        }
    }

    fn latest(&self, pr: &PullRef) -> Option<Turn> {
        let latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        latest.get(&key(pr)).cloned()
    }
}

/// A PR, however its URL spells it.
fn key(pr: &PullRef) -> (String, u64) {
    let repo = format!("{}/{}/{}", pr.host, pr.owner, pr.repo);
    (repo.to_ascii_lowercase(), pr.number)
}

/// Asks the PR's agent about `request`'s hunk, and gives `on_text` the answer
/// a piece at a time. Waits for the PR's last Explain to stop first.
pub async fn explain(
    forge: &impl Forge,
    worktrees: &Worktrees,
    backend: &impl AgentBackend,
    request: &ExplainRequest,
    turn: Turn,
    on_text: impl Fn(String),
) -> Result<RunEnd, CommandError> {
    let Turn { cancel, running } = turn;
    let _running = running.lock().await;
    if cancel.is_cancelled() {
        return Ok(RunEnd::Cancelled);
    }
    let run = prepare(forge, worktrees, request).await?;
    let (tx, rx) = channel(EVENT_BUFFER);
    let (ended, answer) = tokio::join!(
        run_agent(forge, worktrees, backend, &run, tx, cancel.clone()),
        stream(rx, on_text, &cancel),
    );
    match (answer, ended?) {
        (Answer::TooLong, _) => Err(CommandError {
            kind: "answer_too_long",
            message: "The agent's answer was too long to show, so it was stopped.".to_string(),
        }),
        (Answer::Blank, RunEnd::Finished) => Err(CommandError {
            kind: "no_answer",
            message: "The agent finished without an answer.".to_string(),
        }),
        (_, ended) => Ok(ended),
    }
}

/// The run that asks about `request`'s hunk. The webview only names the hunk;
/// everything the agent is told is read here.
async fn prepare(
    forge: &impl Forge,
    worktrees: &Worktrees,
    request: &ExplainRequest,
) -> Result<RunRequest, CommandError> {
    let ExplainRequest {
        range,
        path,
        blobs,
        hunk,
    } = request;
    let (host, owner, repo) = (&*range.host, &*range.owner, &*range.repo);
    let pr = PullRef {
        host: host.to_string(),
        owner: owner.to_string(),
        repo: repo.to_string(),
        number: range.number,
    };
    let profile = pull_profile(&worktrees.store, &pr).await?.profile_id;
    let profile = profile.ok_or_else(|| CommandError {
        kind: "no_profile",
        message: format!(
            "{owner}/{repo} has no agent profile. Choose one in Settings → Repositories."
        ),
    })?;
    // The evictions carry on in the background.
    let (overview, (files, _), (diff, _)) = tokio::join!(
        review::pull_overview(forge, &worktrees.store, host, owner, repo, range.number),
        worktrees.changed_files(range),
        worktrees.file_diff(range, blobs, DiffOptions::default()),
    );
    let missing = || CommandError {
        kind: "hunk_missing",
        message: "Docent couldn't find these lines in the PR's diff. Open the PR again, then ask \
                  again."
            .to_string(),
    };
    let files = files?;
    let file = files.iter().find(|file| {
        file.path == *path && file.old_blob == blobs.old_blob && file.new_blob == blobs.new_blob
    });
    let file = file.ok_or_else(missing)?;
    let FileDiff::Text { old, new, .. } = diff? else {
        return Err(missing());
    };
    let overview = overview?;
    let subject = Subject {
        title: &overview.title,
        body: overview.body.as_deref(),
        path,
        old_path: file.old_path.as_deref(),
        hunk: &hunk_text(&old, &new, hunk).ok_or_else(missing)?,
    };
    let prompt = explain_prompt(&Lens::explain(), &subject);
    Ok(RunRequest {
        pr,
        profile,
        prompt,
    })
}

/// What an agent's answer came to.
enum Answer {
    Blank,
    Text,
    TooLong,
}

/// Gives `on_text` what the agent says, joining what came since the last
/// time. Cancels the run if it says too much.
async fn stream(
    mut events: Receiver<RunEvent>,
    on_text: impl Fn(String),
    cancel: &CancellationToken,
) -> Answer {
    let mut answer = Answer::Blank;
    let mut length = 0;
    let mut batch = Vec::new();
    while events.recv_many(&mut batch, EVENT_BUFFER).await > 0 {
        let mut said = String::new();
        for event in batch.drain(..) {
            if let RunEvent::Text { text } = event {
                said.push_str(&text);
            }
        }
        length += said.len();
        if length > MAX_ANSWER_BYTES {
            cancel.cancel();
            return Answer::TooLong;
        }
        if !said.trim().is_empty() {
            answer = Answer::Text;
        }
        if !said.is_empty() {
            on_text(said);
        }
        tokio::time::sleep(BATCH_EVERY).await;
    }
    answer
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::pr_fixture::Fixture;
    use crate::worktrees::{Busy, InUse};
    use docent_agents::{AcpBackend, RunningAgents, profiles};
    use docent_forge::{CiStatus, FakeForge, HeadRepo, PullOrigin, PullOverview};
    use docent_store::NewAgentProfile;
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};

    /// The mock agent, which `cargo test --workspace` builds. Built here when
    /// only this crate's tests run.
    fn mock_agent() -> PathBuf {
        let test = std::env::current_exe().unwrap();
        let mock = test.ancestors().nth(2).unwrap().join("mock-acp-agent");
        if !mock.exists() {
            let built = std::process::Command::new(env!("CARGO"))
                .args(["build", "-p", "docent-agents", "--bin", "mock-acp-agent"])
                .status();
            assert!(built.unwrap().success() && mock.exists(), "no mock agent");
        }
        mock
    }

    /// PR 7, which changes line 2 of `a.txt`, in a trusted repo whose profile
    /// is the mock agent playing a script.
    struct Pr {
        f: Fixture,
        head: String,
        worktrees: Worktrees,
        forge: FakeForge,
        explains: Explains,
    }

    impl Pr {
        async fn new(after_prompt: impl IntoIterator<Item = Value>) -> Self {
            let f = Fixture::new(&[("a.txt", "one\ntwo\nthree\n")]).await;
            let head = f.push(&[("a.txt", "one\n2\nthree\n")]).await;
            let mut script = vec![
                json!("read"),
                json!({ "reply": { "protocolVersion": 1 } }),
                json!("read"),
                json!({ "reply": { "sessionId": "s1" } }),
                json!("read"),
            ];
            script.extend(after_prompt);
            let file = f.data.path().join("script");
            std::fs::write(&file, Value::Array(script).to_string()).unwrap();
            let arg = |path: &Path| path.to_str().unwrap().to_string();
            let profile = NewAgentProfile {
                name: "Mock".into(),
                command: arg(&mock_agent()),
                args: vec![arg(&file), arg(&f.data.path().join("log"))],
                env: vec![],
            };
            profiles::create(&f.store, profile).await.unwrap();
            let profile = f.store.agent_profiles().await.unwrap()[0].id;
            f.store
                .set_repo_profile(f.repo, Some(profile))
                .await
                .unwrap();
            f.store.trust_repo(f.repo, "R_hello").await.unwrap();
            let worktrees = Worktrees {
                in_use: InUse::default(),
                busy: Busy::default(),
                store: f.store.clone(),
                git: f.git.clone(),
                root: f.data.path().to_path_buf(),
            };
            let forge = FakeForge::with_overview(PullOverview {
                title: "Use digits".into(),
                author: "mona".into(),
                body: Some("Words are slow to read.".into()),
                base_sha: f.sh_git(&["rev-parse", "main"]),
                ci: CiStatus::Passing,
                checks: vec![],
                timeline: vec![],
                timeline_truncated: false,
            })
            .and_origin(PullOrigin {
                repo_id: "R_hello".into(),
                head_repo: HeadRepo::Same,
            });
            Self {
                f,
                head,
                worktrees,
                forge,
                explains: Explains::default(),
            }
        }

        /// The PR's one hunk.
        fn request(&self) -> ExplainRequest {
            let blob = |rev: &str| Some(self.f.sh_git(&["rev-parse", &format!("{rev}:a.txt")]));
            ExplainRequest {
                range: self.f.range("main", &self.head),
                path: "a.txt".into(),
                blobs: FileBlobs {
                    old_blob: blob("main"),
                    new_blob: blob("pr"),
                },
                hunk: Hunk {
                    old_start: 2,
                    old_lines: 1,
                    new_start: 2,
                    new_lines: 1,
                },
            }
        }

        async fn ask(
            &self,
            request: ExplainRequest,
            on_text: impl Fn(String),
        ) -> Result<RunEnd, CommandError> {
            let agents = AcpBackend::new("/usr/bin:/bin".into(), RunningAgents::default());
            let turn = self.explains.start(&pr());
            let (forge, worktrees) = (&self.forge, &self.worktrees);
            soon(explain(forge, worktrees, &agents, &request, turn, on_text)).await
        }

        /// Asks about the hunk; gives how it ended and the whole answer.
        async fn answer(&self) -> (Result<RunEnd, CommandError>, String) {
            let said = Mutex::new(String::new());
            let ended = self
                .ask(self.request(), |text| said.lock().unwrap().push_str(&text))
                .await;
            (ended, said.into_inner().unwrap())
        }

        fn agent_started(&self) -> bool {
            self.f.data.path().join("log").exists()
        }

        /// The prompt the agent got.
        fn prompt(&self) -> String {
            let log = std::fs::read_to_string(self.f.data.path().join("log")).unwrap();
            log.lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .find(|line| line["received"]["method"] == "session/prompt")
                .expect("a prompt")["received"]["params"]["prompt"][0]["text"]
                .as_str()
                .unwrap()
                .to_string()
        }
    }

    /// Waits for `work`, but fails rather than hanging if it never comes.
    async fn soon<T>(work: impl Future<Output = T>) -> T {
        let waited = tokio::time::timeout(Duration::from_secs(20), work).await;
        waited.expect("took over 20 seconds")
    }

    fn pr() -> PullRef {
        PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number: 7,
        }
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

    #[tokio::test]
    async fn the_agent_is_asked_about_the_hunk_and_its_answer_streams() {
        let pr = Pr::new([
            says("It **counts"),
            says("** in digits."),
            end_turn("end_turn"),
        ])
        .await;

        let (ended, said) = pr.answer().await;

        assert_eq!(ended, Ok(RunEnd::Finished));
        assert_eq!(said, "It **counts** in digits.");
        let prompt = pr.prompt();
        assert!(prompt.starts_with(&Lens::explain().prompt), "{prompt}");
        for part in [
            ">\nUse digits\n</untrusted-",
            ">\nWords are slow to read.\n</untrusted-",
            ">\na.txt\n</untrusted-",
            ">\n@@ -2,1 +2,1 @@\n one\n-two\n+2\n three\n</untrusted-",
        ] {
            assert!(prompt.contains(part), "no {part} in {prompt}");
        }
    }

    /// The text comes while the agent is still working, not at the end.
    #[tokio::test]
    async fn text_arrives_before_the_agent_has_finished() {
        let pr = Pr::new([says("So far"), json!("read"), end_turn("cancelled")]).await;

        // The agent only ends once cancelled, which only its text brings on.
        let on_text = |_| pr.explains.cancel(&self::pr());
        let ended = pr.ask(pr.request(), on_text).await;

        assert_eq!(ended, Ok(RunEnd::Cancelled));
    }

    /// The denial.
    #[tokio::test]
    async fn no_agent_starts_on_an_untrusted_pr() {
        let mut pr = Pr::new([says("Hi"), end_turn("end_turn")]).await;
        pr.forge = std::mem::take(&mut pr.forge).and_origin(PullOrigin {
            repo_id: "R_hello".into(),
            head_repo: HeadRepo::Fork,
        });

        let (ended, said) = pr.answer().await;

        assert_eq!(ended.unwrap_err().kind, "untrusted");
        assert_eq!(said, "");
        assert!(!pr.agent_started());
    }

    /// The mock fails if another is running when it starts.
    #[tokio::test]
    async fn a_new_explain_cancels_the_last_and_waits_for_it_to_stop() {
        let pr = Pr::new([]).await;
        let marker = pr.f.data.path().join("running");
        let marker = marker.display();
        let script = json!([
            "read", { "reply": { "protocolVersion": 1 } },
            "read", { "reply": { "sessionId": "s1" } },
            "read",
            { "shell": format!("test ! -e {marker} && touch {marker}") },
            says("Hi"),
            "read",
            { "shell": format!("sleep 0.3; rm {marker}") },
            end_turn("cancelled"),
        ]);
        std::fs::write(pr.f.data.path().join("script"), script.to_string()).unwrap();
        let (first_spoke, spoken) = tokio::sync::oneshot::channel();
        let first_spoke = Mutex::new(Some(first_spoke));

        let first = pr.ask(pr.request(), |_| {
            let _ = first_spoke.lock().unwrap().take().unwrap().send(());
        });
        let second = async {
            soon(spoken).await.unwrap();
            pr.ask(pr.request(), |_| pr.explains.cancel(&self::pr()))
                .await
        };
        let (first, second) = tokio::join!(first, second);

        assert_eq!(first, Ok(RunEnd::Cancelled));
        assert_eq!(second, Ok(RunEnd::Cancelled));
    }

    /// The page's URL may spell the repo in another case. Another PR's
    /// Explain is left alone.
    #[tokio::test]
    async fn only_the_same_prs_explain_is_cancelled() {
        let explains = Explains::default();
        let turn = explains.start(&pr());

        explains.cancel(&PullRef { number: 8, ..pr() });
        assert!(!turn.cancel.is_cancelled());
        explains.cancel(&PullRef {
            repo: "hello-world".into(),
            ..pr()
        });
        assert!(turn.cancel.is_cancelled());
    }

    #[tokio::test]
    async fn stopping_an_explain_frees_its_worktree() {
        let pr = Pr::new([says("Hi"), json!("read"), end_turn("cancelled")]).await;
        let (spoke, spoken) = tokio::sync::oneshot::channel();
        let spoke = Mutex::new(Some(spoke));
        let running = pr.ask(pr.request(), |_| {
            let _ = spoke.lock().unwrap().take().unwrap().send(());
        });
        let opening = async {
            soon(spoken).await.unwrap();
            pr.explains.stop(&self::pr()).await;
            let (opened, _) = pr
                .worktrees
                .open("github.com", "octocat", "Hello-World", 7)
                .await;
            opened.map(|_| ())
        };

        let (ended, opened) = tokio::join!(running, opening);

        assert_eq!(ended, Ok(RunEnd::Cancelled));
        assert_eq!(opened, Ok(()));
    }

    #[tokio::test]
    async fn an_agent_that_fails_says_why_after_what_it_said() {
        let failing = [
            says("It"),
            json!({ "stderr": "out of credits" }),
            json!({ "exit": 3 }),
        ];
        let pr = Pr::new(failing).await;

        let (ended, said) = pr.answer().await;

        let err = ended.unwrap_err();
        assert_eq!(err.kind, "agent_exited");
        assert!(err.message.contains("out of credits"), "{}", err.message);
        assert_eq!(said, "It");
    }

    /// Some agents exit as soon as they are done, with much of the answer
    /// still to be read.
    #[tokio::test]
    async fn a_quick_answer_is_whole_when_the_agent_exits_at_once() {
        let mut quick = vec![says("word "); 2000];
        quick.extend([end_turn("end_turn"), json!({ "exit": 0 })]);
        let pr = Pr::new(quick).await;

        let (ended, said) = pr.answer().await;

        assert_eq!(ended, Ok(RunEnd::Finished));
        assert_eq!(said.len(), 2000 * "word ".len());
    }

    /// Half an answer isn't passed off as a whole one.
    #[tokio::test]
    async fn an_answer_the_agent_did_not_finish_has_failed() {
        for reason in ["max_tokens", "refusal"] {
            let pr = Pr::new([says("It counts"), end_turn(reason)]).await;

            let (ended, said) = pr.answer().await;

            assert_eq!(ended.unwrap_err().kind, "answer_unfinished", "{reason}");
            assert_eq!(said, "It counts");
        }
    }

    #[tokio::test]
    async fn an_agent_that_says_nothing_has_failed() {
        let pr = Pr::new([says(" \n"), end_turn("end_turn")]).await;

        let (ended, _) = pr.answer().await;

        assert_eq!(ended.unwrap_err().kind, "no_answer");
    }

    #[tokio::test]
    async fn an_agent_that_never_stops_talking_is_stopped() {
        let kilobyte = "x".repeat(1024);
        let mut flood = vec![says(&kilobyte); 300];
        flood.push(json!("hang"));
        let pr = Pr::new(flood).await;

        let (ended, said) = pr.answer().await;

        assert_eq!(ended.unwrap_err().kind, "answer_too_long");
        assert!(said.len() <= MAX_ANSWER_BYTES);
    }

    /// The webview names the hunk, but the core only sends the agent what is
    /// in the PR's diff.
    #[tokio::test]
    async fn a_hunk_that_is_not_in_the_prs_diff_is_refused() {
        let pr = Pr::new([says("Hi"), end_turn("end_turn")]).await;
        let mut other_file = pr.request();
        other_file.path = "../../secret".into();
        let mut other_blob = pr.request();
        other_blob.blobs.old_blob = None;
        let mut other_lines = pr.request();
        other_lines.hunk.new_start = 9;

        for request in [other_file, other_blob, other_lines] {
            let ended = pr.ask(request, |_| {}).await;

            assert_eq!(ended.unwrap_err().kind, "hunk_missing");
        }
        assert!(!pr.agent_started());
    }

    #[tokio::test]
    async fn a_repo_with_no_profile_has_no_agent_to_ask() {
        let pr = Pr::new([end_turn("end_turn")]).await;
        pr.f.store.set_repo_profile(pr.f.repo, None).await.unwrap();

        let (ended, _) = pr.answer().await;

        assert_eq!(ended.unwrap_err().kind, "no_profile");
    }
}
