//! Explain (PLAN §5.5): asks the repo's agent the user's question about one
//! hunk of a PR, and streams its answer. One runs at a time per PR.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use docent_agents::{AgentBackend, CancellationToken, Lens, RunEnd, RunEvent, profiles};
use docent_forge::Forge;
use docent_git::{DiffOptions, FileDiff, Hunk};
use docent_store::{AnswerScope, ExplainAnswer, LineChange, ProfileId, RepoId, Store};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::time::{MissedTickBehavior, interval};

use crate::agent_run::{RunRequest, run_agent};
use crate::changed_files::{FileBlobs, PullRange};
use crate::command_error::CommandError;
use crate::explain_prompt::{LineAt, Side, Subject, explain_prompt, hunk_text, line_text};
use crate::pull_profile::pull_profile;
use crate::review;
use crate::viewed::PullRef;
use crate::worktrees::Worktrees;

/// How often the webview gets what the agent has said since.
const BATCH_EVERY: Duration = Duration::from_millis(50);

/// The longest answer shown. A good one is a few thousand bytes.
const MAX_ANSWER_BYTES: usize = 256 * 1024;

/// The longest question sent: a few pages, for one with code pasted in.
const MAX_QUESTION_BYTES: usize = 16 * 1024;

/// The hunk to ask about, as the diff viewer names it, and the question.
#[derive(serde::Deserialize)]
pub struct ExplainRequest {
    pub range: PullRange,
    /// The file, as `changed_files` listed it.
    pub path: String,
    pub blobs: FileBlobs,
    pub hunk: Hunk,
    /// The line of the hunk that was clicked, if one was.
    pub line: Option<LineAt>,
    /// Blank to have the hunk explained.
    pub question: String,
}

/// An answer from an earlier Explain, as the diff shows it again.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct KeptAnswer {
    path: String,
    hunk: Hunk,
    line: Option<LineAt>,
    question: String,
    answer: String,
}

/// The answers kept for the commits `range` compares, from the profile the
/// repo uses now and the current Explain lens. Starts no agent.
pub async fn kept_answers(
    store: &Store,
    range: &PullRange,
) -> Result<Vec<KeptAnswer>, CommandError> {
    let used = pull_profile(store, &range.pr()).await?;
    let Some(profile) = used.profile_id else {
        return Ok(Vec::new());
    };
    let lens = Lens::explain()?;
    let kept = store
        .answers(&scope(range, used.repo_id, profile, &lens))
        .await?;
    Ok(kept.into_iter().map(KeptAnswer::from).collect())
}

/// What an answer about `range` counts as current for.
fn scope<'a>(
    range: &'a PullRange,
    repo: RepoId,
    profile: ProfileId,
    lens: &'a Lens,
) -> AnswerScope<'a> {
    AnswerScope {
        repo,
        number: range.number,
        base_sha: &range.base_sha,
        head_sha: &range.head_sha,
        profile,
        prompt: &lens.prompt,
    }
}

impl From<ExplainAnswer> for KeptAnswer {
    fn from(kept: ExplainAnswer) -> Self {
        let LineChange {
            old_start,
            old_lines,
            new_start,
            new_lines,
        } = kept.hunk;
        let line = kept.line.map(|(side, line)| {
            let side = match side {
                docent_store::Side::Left => Side::Old,
                docent_store::Side::Right => Side::New,
            };
            LineAt { side, line }
        });
        Self {
            path: kept.path,
            hunk: Hunk {
                old_start,
                old_lines,
                new_start,
                new_lines,
            },
            line,
            question: kept.question,
            answer: kept.answer,
        }
    }
}

/// `answer` to `request`, for the store.
fn to_keep(request: &ExplainRequest, answer: String) -> ExplainAnswer {
    let Hunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
    } = request.hunk;
    let line = request.line.map(|LineAt { side, line }| {
        let side = match side {
            Side::Old => docent_store::Side::Left,
            Side::New => docent_store::Side::Right,
        };
        (side, line)
    });
    ExplainAnswer {
        path: request.path.clone(),
        hunk: LineChange {
            old_start,
            old_lines,
            new_start,
            new_lines,
        },
        line,
        question: request.question.trim().to_string(),
        answer,
    }
}

/// Each PR's latest Explain, running or not.
#[derive(Default)]
pub struct Explains(Mutex<HashMap<(String, u64), Turn>>);

/// One Explain's go at running, after the PR's others.
#[derive(Clone, Default)]
pub struct Turn {
    cancel: CancellationToken,
    /// Shared by the PR's Explains, and locked by the one that is running.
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
/// a piece at a time. Waits for the PR's last Explain to stop first. A
/// finished answer is kept for [`kept_answers`].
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
    let lens = Lens::explain()?;
    let (repo, run) = prepare(forge, worktrees, request, &lens).await?;
    // Changed in Settings while the agent runs, it's no longer what answered.
    let ran = profiles::find(&worktrees.store, run.profile).await?;
    let (tx, rx) = unbounded_channel();
    let (ended, answer) = tokio::join!(
        run_agent(forge, worktrees, backend, &run, tx, cancel.clone()),
        stream(rx, on_text, &cancel),
    );
    let failed = |kind, message: &str| {
        let message = message.to_string();
        Err(CommandError { kind, message })
    };
    // However the run ended, this is why.
    if let Answer::TooLong = answer {
        let message = "The agent's answer was too long to show, so it was stopped.";
        return failed("answer_too_long", message);
    }
    match (ended?, answer) {
        (RunEnd::Unfinished, _) => failed(
            "answer_unfinished",
            "The agent stopped before its answer was finished.",
        ),
        (RunEnd::Finished, Answer::Blank) => {
            failed("no_answer", "The agent finished without an answer.")
        }
        (RunEnd::Finished, Answer::Text(answer)) => {
            let scope = scope(&request.range, repo, run.profile, &lens);
            let answer = to_keep(request, answer);
            let kept = worktrees.store.keep_answer(&scope, &ran, &answer).await;
            // The user has the answer all the same.
            if let Err(err) = kept {
                eprintln!("Could not keep an Explain answer: {err}");
            }
            Ok(RunEnd::Finished)
        }
        (ended, _) => Ok(ended),
    }
}

/// The run that asks about `request`'s hunk, and the repo it's in. The webview names the hunk and
/// passes on the user's question; everything else the agent is told is read
/// here.
async fn prepare(
    forge: &impl Forge,
    worktrees: &Worktrees,
    request: &ExplainRequest,
    lens: &Lens,
) -> Result<(RepoId, RunRequest), CommandError> {
    let ExplainRequest {
        range,
        path,
        blobs,
        hunk,
        line,
        question,
    } = request;
    if question.len() > MAX_QUESTION_BYTES {
        return Err(CommandError {
            kind: "question_too_long",
            message: "That question is too long to send. Shorten it, then ask again.".to_string(),
        });
    }
    let (host, owner, repo) = (&*range.host, &*range.owner, &*range.repo);
    let pr = range.pr();
    let used = pull_profile(&worktrees.store, &pr).await?;
    let profile = used.profile_id.ok_or_else(|| CommandError {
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
    let line = match *line {
        Some(at) => Some((at, line_text(&old, &new, hunk, at).ok_or_else(missing)?)),
        None => None,
    };
    let overview = overview?;
    let subject = Subject {
        title: &overview.title,
        body: overview.body.as_deref(),
        path,
        old_path: file.old_path.as_deref(),
        hunk: &hunk_text(&old, &new, hunk).ok_or_else(missing)?,
        line: line.as_ref().map(|(at, text)| (*at, text.as_str())),
        question: question.trim(),
    };
    let prompt = explain_prompt(lens, &subject);
    let run = RunRequest {
        pr,
        profile,
        prompt,
    };
    Ok((used.repo_id, run))
}

/// What an agent's answer came to.
enum Answer {
    Blank,
    /// All of it.
    Text(String),
    TooLong,
}

/// Gives `on_text` what the agent says, a batch at a time. Reads each event
/// as soon as it comes, so none pile up, and cancels the run if the agent
/// says too much.
async fn stream(
    mut events: UnboundedReceiver<RunEvent>,
    on_text: impl Fn(String),
    cancel: &CancellationToken,
) -> Answer {
    let mut answer = String::new();
    let mut batch = String::new();
    let mut send = interval(BATCH_EVERY);
    send.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(RunEvent::Text { text }) => {
                    if answer.len() + text.len() > MAX_ANSWER_BYTES {
                        cancel.cancel();
                        return Answer::TooLong;
                    }
                    answer.push_str(&text);
                    batch.push_str(&text);
                }
                Some(RunEvent::Permission { .. }) => {}
                None => break,
            },
            _ = send.tick(), if !batch.is_empty() => on_text(std::mem::take(&mut batch)),
        }
    }
    if !batch.is_empty() {
        on_text(batch);
    }
    if answer.trim().is_empty() {
        return Answer::Blank;
    }
    Answer::Text(answer)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::pr_fixture::Fixture;
    use crate::worktrees::{Busy, InUse};
    use docent_agents::{AcpBackend, RunningAgents};
    use docent_forge::{CiStatus, FakeForge, HeadRepo, PullOrigin, PullOverview};
    use docent_store::NewAgentProfile;
    use serde_json::{Value, json};
    use std::path::{Path, PathBuf};
    use std::sync::LazyLock;

    /// The mock agent, which `cargo test --workspace` builds. Built here when
    /// only this crate's tests run. How deep under it this test's own program
    /// is depends on cargo's version, so each folder above is looked in.
    fn mock_agent() -> PathBuf {
        static MOCK: LazyLock<PathBuf> = LazyLock::new(|| {
            let test = std::env::current_exe().unwrap();
            let find = || {
                let mocks = test.ancestors().map(|dir| dir.join("mock-acp-agent"));
                mocks.into_iter().find(|mock| mock.is_file())
            };
            find().unwrap_or_else(|| {
                let built = std::process::Command::new(env!("CARGO"))
                    .args(["build", "-p", "docent-agents", "--bin", "mock-acp-agent"])
                    .status();
                assert!(built.unwrap().success(), "the mock agent doesn't build");
                find().expect("the mock agent is built above this test's program")
            })
        });
        MOCK.clone()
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
                is_open: true,
                is_draft: false,
                ci: CiStatus::Passing,
                checks: vec![],
                timeline: vec![],
                timeline_truncated: false,
                your_review: None,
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
                line: Some(LineAt {
                    side: Side::New,
                    line: 2,
                }),
                question: " Why a digit?\n".into(),
            }
        }

        async fn ask(
            &self,
            request: ExplainRequest,
            on_text: impl Fn(String),
        ) -> Result<RunEnd, CommandError> {
            let agents = AcpBackend::new("/usr/bin:/bin".into(), RunningAgents::default());
            let turn = self.explains.start(&pull_ref());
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

        /// What the webview is given of the answers kept for the PR.
        async fn kept(&self) -> Value {
            let kept = kept_answers(&self.f.store, &self.request().range).await;
            serde_json::to_value(kept.unwrap()).unwrap()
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

    fn pull_ref() -> PullRef {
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
        assert!(
            prompt.starts_with(&Lens::explain().unwrap().prompt),
            "{prompt}"
        );
        for part in [
            ">\nUse digits\n</untrusted-",
            ">\nWords are slow to read.\n</untrusted-",
            ">\na.txt\n</untrusted-",
            ">\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n</untrusted-",
            "line 2 of the new file",
            ">\n+2\n</untrusted-",
        ] {
            assert!(prompt.contains(part), "no {part} in {prompt}");
        }
        assert!(prompt.ends_with("\nWhy a digit?\n"), "{prompt}");
    }

    /// The text comes while the agent is still working, not at the end.
    #[tokio::test]
    async fn text_arrives_before_the_agent_has_finished() {
        let pr = Pr::new([says("So far"), json!("read"), end_turn("cancelled")]).await;

        // The agent only ends once cancelled, which only its text brings on.
        let on_text = |_| pr.explains.cancel(&pull_ref());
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
            pr.ask(pr.request(), |_| pr.explains.cancel(&pull_ref()))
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
        let turn = explains.start(&pull_ref());

        explains.cancel(&PullRef {
            number: 8,
            ..pull_ref()
        });
        assert!(!turn.cancel.is_cancelled());
        explains.cancel(&PullRef {
            repo: "hello-world".into(),
            ..pull_ref()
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
            pr.explains.stop(&pull_ref()).await;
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
        let mut other_line = pr.request();
        other_line.line = Some(LineAt {
            side: Side::New,
            line: 1,
        });

        for request in [other_file, other_blob, other_lines, other_line] {
            let ended = pr.ask(request, |_| {}).await;

            assert_eq!(ended.unwrap_err().kind, "hunk_missing");
        }
        assert!(!pr.agent_started());
    }

    #[tokio::test]
    async fn a_question_too_long_to_send_is_refused() {
        let pr = Pr::new([says("Hi"), end_turn("end_turn")]).await;
        let mut request = pr.request();
        request.question = "x".repeat(MAX_QUESTION_BYTES + 1);

        let ended = pr.ask(request, |_| {}).await;

        assert_eq!(ended.unwrap_err().kind, "question_too_long");
        assert!(!pr.agent_started());
    }

    #[tokio::test]
    async fn a_repo_with_no_profile_has_no_agent_to_ask() {
        let pr = Pr::new([end_turn("end_turn")]).await;
        pr.f.store.set_repo_profile(pr.f.repo, None).await.unwrap();

        let (ended, _) = pr.answer().await;

        assert_eq!(ended.unwrap_err().kind, "no_profile");
    }

    /// Shown later by the same core after a restart, which has no agent to
    /// start: `kept_answers` isn't given one.
    #[tokio::test]
    async fn a_finished_answer_is_kept() {
        let pr = Pr::new([says("It counts"), says(" up."), end_turn("end_turn")]).await;
        assert_eq!(pr.kept().await, json!([]));

        let (ended, _) = pr.answer().await;

        assert_eq!(ended, Ok(RunEnd::Finished));
        assert_eq!(
            pr.kept().await,
            json!([{
                "path": "a.txt",
                "hunk": { "old_start": 2, "old_lines": 1, "new_start": 2, "new_lines": 1 },
                "line": { "side": "new", "line": 2 },
                "question": "Why a digit?",
                "answer": "It counts up.",
            }])
        );
    }

    #[tokio::test]
    async fn an_answer_is_not_kept_for_other_commits_or_another_profile() {
        let pr = Pr::new([says("Hi"), end_turn("end_turn")]).await;
        pr.answer().await.0.unwrap();
        let other = |base: &str, head: &str| PullRange {
            base_sha: base.into(),
            head_sha: head.into(),
            ..pr.request().range
        };
        let now = pr.request().range;

        for range in [other(&now.base_sha, "h2"), other("b2", &now.head_sha)] {
            let kept = kept_answers(&pr.f.store, &range).await.unwrap();
            assert_eq!(kept, []);
        }
        pr.f.store.set_repo_profile(pr.f.repo, None).await.unwrap();
        assert_eq!(pr.kept().await, json!([]));
    }

    /// The profile is another agent by the time the old one has answered.
    #[tokio::test]
    async fn an_answer_is_not_kept_when_its_profile_was_changed_meanwhile() {
        let pr = Pr::new([]).await;
        let changed = pr.f.data.path().join("changed");
        let script = json!([
            "read", { "reply": { "protocolVersion": 1 } },
            "read", { "reply": { "sessionId": "s1" } },
            "read",
            says("Hi"),
            { "shell": format!("until test -e {}; do sleep 0.05; done", changed.display()) },
            end_turn("end_turn"),
        ]);
        std::fs::write(pr.f.data.path().join("script"), script.to_string()).unwrap();
        let (spoke, spoken) = tokio::sync::oneshot::channel();
        let spoke = Mutex::new(Some(spoke));
        let asking = pr.ask(pr.request(), |_| {
            if let Some(spoke) = spoke.lock().unwrap().take() {
                let _ = spoke.send(());
            }
        });
        let changing = async {
            soon(spoken).await.unwrap();
            let saved = pr.f.store.agent_profiles().await.unwrap().remove(0);
            let mut other = saved.profile;
            other.args.push("--model=other".into());
            let updated = pr.f.store.update_agent_profile(saved.id, &other).await;
            updated.unwrap();
            std::fs::write(&changed, "").unwrap();
        };

        let (ended, ()) = tokio::join!(asking, changing);

        assert_eq!(ended, Ok(RunEnd::Finished));
        assert_eq!(pr.kept().await, json!([]));
    }

    #[tokio::test]
    async fn an_answer_that_did_not_finish_is_not_kept() {
        let endings = [
            vec![says("It"), json!({ "exit": 3 })],
            vec![says("It"), end_turn("max_tokens")],
            vec![says(" \n"), end_turn("end_turn")],
        ];
        for ending in endings {
            let pr = Pr::new(ending).await;
            pr.answer().await.0.unwrap_err();
            assert_eq!(pr.kept().await, json!([]));
        }

        let pr = Pr::new([says("It"), json!("read"), end_turn("cancelled")]).await;
        let on_text = |_| pr.explains.cancel(&pull_ref());
        let ended = pr.ask(pr.request(), on_text).await;
        assert_eq!(ended, Ok(RunEnd::Cancelled));
        assert_eq!(pr.kept().await, json!([]));
    }
}
