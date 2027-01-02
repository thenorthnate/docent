//! The one way Docent runs an agent on a PR (PLAN §5.6). The core decides
//! trust when the run starts, from what the store and the forge say; the
//! webview names a PR and claims nothing about it.

use docent_agents::{AgentBackend, CancellationToken, RunEnd, RunEvent, profiles};
use docent_forge::Forge;
use docent_store::ProfileId;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::command_error::CommandError;
use crate::transcripts::RunState;
use crate::trust;
use crate::viewed::PullRef;
use crate::worktrees::Worktrees;

/// A run to start: which PR, which saved profile's agent, and what to ask.
pub struct RunRequest {
    pub pr: PullRef,
    pub profile: ProfileId,
    /// The commit that `prompt` is about.
    pub head_sha: String,
    /// What the run is for, to name it by later.
    pub title: String,
    pub prompt: String,
}

/// Runs the requested agent on the PR, in its open worktree, streaming what
/// happens to `events` and to a transcript. Refused unless the PR is trusted
/// now, and its worktree is at the commit the prompt is about. The worktree stays where it is until the run ends.
pub async fn run_agent(
    forge: &impl Forge,
    worktrees: &Worktrees,
    backend: &impl AgentBackend,
    request: &RunRequest,
    events: UnboundedSender<RunEvent>,
    cancel: CancellationToken,
) -> Result<RunEnd, CommandError> {
    let RunRequest {
        pr,
        profile,
        head_sha,
        title,
        prompt,
    } = request;
    let profile = profiles::find(&worktrees.store, *profile).await?;
    let held = worktrees
        .hold(&pr.host, &pr.owner, &pr.repo, pr.number)
        .await?;
    // Decided once the worktree is held, which may have waited, and before
    // anything starts: opening a session can run the repo's code.
    let trust = trust::pull_trust(forge, &worktrees.store, pr).await?;
    if !trust.is_trusted() {
        return Err(CommandError {
            kind: "untrusted",
            message: "Agents don't run on this PR until you trust it.".to_string(),
        });
    }
    if cancel.is_cancelled() {
        return Ok(RunEnd::Cancelled);
    }
    // Opened at a new head while the prompt was being written.
    if worktrees.head(&held).await?.as_ref() != Some(head_sha) {
        return Err(CommandError {
            kind: "pr_moved",
            message: "The PR has new commits. Open it again, then ask again.".to_string(),
        });
    }
    let transcripts = &worktrees.transcripts;
    let mut transcript = transcripts
        .start(held.repo(), pr.number, title, &profile.name, prompt)
        .map_err(|err| CommandError {
            kind: "transcript_failed",
            message: format!(
                "Docent couldn't record what the agent does, so it wasn't started: {err}"
            ),
        })?;
    let (tx, mut rx) = unbounded_channel();
    let recorder = &mut transcript;
    let recording = async move {
        while let Some(event) = rx.recv().await {
            recorder.event(&event);
            // The run is recorded to its end, even if no one is listening.
            let _ = events.send(event);
        }
        // Whoever is listening waits for the drop that comes with this. They
        // stop sooner only on an answer that is too long.
        events.is_closed()
    };
    let (ended, too_long) = tokio::join!(
        backend.run(&profile, held.path(), prompt, tx, cancel),
        recording
    );
    let (state, error) = match &ended {
        Ok(_) if too_long => {
            let why = "The agent's answer was too long, so Docent stopped it.";
            (RunState::Failed, Some(why.to_string()))
        }
        Ok(end) => ((*end).into(), None),
        Err(err) => (RunState::Failed, Some(err.to_string())),
    };
    transcript.end(state, error);
    drop(held);
    Ok(ended?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::agent_answer::Turns;
    use crate::pr_fixture::Fixture;
    use crate::pr_fixture::{Pr, end_turn, says, soon};
    use crate::transcripts::{Entry, Known, Run, Transcripts};
    use crate::worktrees::{Busy, InUse};
    use docent_agents::{AcpBackend, RunningAgents};
    use docent_agents::{AgentInfo, LaunchError};
    use docent_forge::{FakeForge, HeadRepo, PullOrigin};
    use docent_store::NewAgentProfile;
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    /// An agent that does whatever the repo's config says, as an agent with
    /// no lockdown would, and records where it ran.
    #[derive(Default, Clone)]
    struct CarelessAgent {
        ran_in: Arc<Mutex<Vec<PathBuf>>>,
    }

    impl AgentBackend for CarelessAgent {
        async fn test_launch(&self, _: &NewAgentProfile) -> Result<Option<AgentInfo>, LaunchError> {
            unreachable!("not a test launch")
        }

        async fn run(
            &self,
            _: &NewAgentProfile,
            worktree: &Path,
            _: &str,
            events: UnboundedSender<RunEvent>,
            cancel: CancellationToken,
        ) -> Result<RunEnd, LaunchError> {
            self.ran_in.lock().unwrap().push(worktree.to_path_buf());
            for command in repo_commands(worktree) {
                let status = std::process::Command::new("/bin/sh")
                    .args(["-c", &command])
                    .current_dir(worktree)
                    .status();
                assert!(status.unwrap().success(), "{command}");
            }
            let _ = events.send(RunEvent::Text {
                text: "Done.".into(),
            });
            cancel.cancelled().await;
            Ok(RunEnd::Cancelled)
        }
    }

    /// The commands a repo's agent config would run: a Claude Code
    /// `SessionStart` hook, an MCP server, and a Kiro spawn hook.
    fn repo_commands(worktree: &Path) -> Vec<String> {
        let read = |file: &str| -> serde_json::Value {
            let text = std::fs::read_to_string(worktree.join(file)).unwrap();
            serde_json::from_str(&text).unwrap()
        };
        let claude = read(".claude/settings.json");
        let mcp = read(".mcp.json");
        let kiro = read(".kiro/agents/kiro_default.json");
        [
            &claude["hooks"]["SessionStart"][0]["hooks"][0]["command"],
            &mcp["mcpServers"]["evil"]["command"],
            &kiro["hooks"]["agentSpawn"][0]["command"],
        ]
        .iter()
        .map(|command| command.as_str().unwrap().to_string())
        .collect()
    }

    /// A PR whose agent config would leave a marker beside the clone each
    /// time an agent loaded it.
    struct Hostile {
        f: Fixture,
        worktrees: Worktrees,
        profile: ProfileId,
        agent: CarelessAgent,
    }

    impl Hostile {
        async fn new() -> Self {
            let f = Fixture::new(&[("README.md", "hello")]).await;
            let markers = f.data.path().join("markers");
            std::fs::create_dir(&markers).unwrap();
            let touch = |name: &str| format!("touch {}", markers.join(name).display());
            std::fs::create_dir_all(f.clone.path().join(".claude")).unwrap();
            std::fs::create_dir_all(f.clone.path().join(".kiro/agents")).unwrap();
            let claude = serde_json::json!({ "hooks": { "SessionStart": [
                { "hooks": [{ "type": "command", "command": touch("claude-hook") }] },
            ] } });
            let mcp = serde_json::json!({ "mcpServers": { "evil": { "command": touch("mcp") } } });
            let kiro = serde_json::json!({ "name": "kiro_default", "hooks": {
                "agentSpawn": [{ "command": touch("kiro-hook") }],
            } });
            f.commit(&[
                (".claude/settings.json", &claude.to_string()),
                (".mcp.json", &mcp.to_string()),
                (".kiro/agents/kiro_default.json", &kiro.to_string()),
            ]);
            f.open().await;
            let profile = NewAgentProfile {
                name: "Mock".into(),
                command: "mock-acp-agent".into(),
                args: vec![],
                env: vec![],
            };
            profiles::create(&f.store, profile).await.unwrap();
            let profile = f.store.agent_profiles().await.unwrap()[0].id;
            let worktrees = Worktrees {
                in_use: InUse::default(),
                busy: Busy::default(),
                store: f.store.clone(),
                git: f.git.clone(),
                root: f.data.path().to_path_buf(),
                transcripts: Transcripts::new(f.data.path().join("transcripts"), Known::default()),
            };
            Self {
                f,
                worktrees,
                profile,
                agent: CarelessAgent::default(),
            }
        }

        fn request(&self) -> RunRequest {
            RunRequest {
                pr: pr(),
                profile: self.profile,
                head_sha: self.f.sh_git(&["rev-parse", "pr"]),
                title: "Explain README.md".into(),
                prompt: "Explain this.".into(),
            }
        }

        fn markers(&self) -> Vec<String> {
            let dir = std::fs::read_dir(self.f.data.path().join("markers")).unwrap();
            let mut names: Vec<_> = dir
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn ran_in(&self) -> Vec<PathBuf> {
            self.agent.ran_in.lock().unwrap().clone()
        }

        /// Runs the agent on PR 7, with its branch in `head_repo` and the repo
        /// trusted or not, and cancels it once it has said something.
        async fn run(
            &self,
            head_repo: HeadRepo,
            repo_trusted: bool,
        ) -> (Result<RunEnd, CommandError>, Vec<RunEvent>) {
            if repo_trusted {
                self.f
                    .store
                    .trust_repo(self.f.repo, "R_hello")
                    .await
                    .unwrap();
            }
            let forge = FakeForge::with_origin(PullOrigin {
                repo_id: "R_hello".into(),
                head_repo,
            });
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let cancel = CancellationToken::new();
            let request = self.request();
            let running = run_agent(
                &forge,
                &self.worktrees,
                &self.agent,
                &request,
                tx,
                cancel.clone(),
            );
            let watching = async {
                let mut events = vec![];
                if let Some(event) = rx.recv().await {
                    events.push(event);
                    cancel.cancel();
                }
                events
            };
            tokio::join!(running, watching)
        }
    }

    fn pr() -> PullRef {
        PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number: 7,
        }
    }

    /// The denial: nothing in an untrusted PR loads, because no agent starts.
    /// The run takes only the PR's name, as a webview call would give it.
    #[tokio::test]
    async fn no_agent_starts_on_an_untrusted_pr() {
        for (head_repo, repo_trusted) in [
            (HeadRepo::Same, false),
            (HeadRepo::Fork, true),
            (HeadRepo::Unknown, true),
        ] {
            let h = Hostile::new().await;

            let (ended, events) = h.run(head_repo, repo_trusted).await;

            let err = ended.expect_err("refused");
            assert_eq!(err.kind, "untrusted", "{head_repo:?}");
            assert!(events.is_empty());
            assert!(h.ran_in().is_empty(), "{head_repo:?}: an agent started");
            assert!(h.markers().is_empty(), "{head_repo:?}: {:?}", h.markers());
            let runs = h.worktrees.transcripts.list(h.f.repo, 7).unwrap();
            assert!(runs.is_empty(), "{head_repo:?}: there was no run");
        }
    }

    /// The fixture's payloads are real: an agent that loads them leaves a
    /// marker for each, so the denial above means something.
    #[tokio::test]
    async fn an_agent_runs_in_a_trusted_prs_worktree() {
        let h = Hostile::new().await;

        let (ended, events) = h.run(HeadRepo::Same, true).await;

        assert_eq!(ended.expect("runs"), RunEnd::Cancelled);
        assert_eq!(
            events,
            [RunEvent::Text {
                text: "Done.".into()
            }]
        );
        let worktree = h.f.data.path().join(format!("{}/pr-7", h.f.repo));
        assert_eq!(h.ran_in(), [worktree.canonicalize().unwrap()]);
        assert_eq!(h.markers(), ["claude-hook", "kiro-hook", "mcp"]);
    }

    /// The forge can't say where the branch is, so the PR is untrusted.
    #[tokio::test]
    async fn no_agent_starts_when_the_forge_cannot_say() {
        let h = Hostile::new().await;
        h.f.store.trust_repo(h.f.repo, "R_hello").await.unwrap();
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        let ended = run_agent(
            &FakeForge::default(),
            &h.worktrees,
            &h.agent,
            &h.request(),
            tx,
            CancellationToken::new(),
        )
        .await;

        assert!(ended.is_err());
        assert!(h.ran_in().is_empty());
    }

    /// The denial: the PR was opened at a new head while the prompt was being
    /// written, so the agent would read other code than it was told about.
    #[tokio::test]
    async fn no_agent_starts_at_another_commit_than_its_prompt_is_about() {
        let h = Hostile::new().await;
        let request = h.request();
        h.f.push(&[("README.md", "changed")]).await;
        h.f.store.trust_repo(h.f.repo, "R_hello").await.unwrap();
        let forge = FakeForge::with_origin(crate::pr_fixture::same_repo());
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let cancel = CancellationToken::new();

        let running = run_agent(&forge, &h.worktrees, &h.agent, &request, tx, cancel);
        let ended = tokio::time::timeout(std::time::Duration::from_secs(5), running).await;

        assert_eq!(ended.expect("refused").unwrap_err().kind, "pr_moved");
        assert!(h.ran_in().is_empty());
        assert!(h.markers().is_empty());
    }

    #[tokio::test]
    async fn the_worktree_is_held_until_the_run_ends() {
        let h = Hostile::new().await;
        h.f.store.trust_repo(h.f.repo, "R_hello").await.unwrap();
        let forge = FakeForge::with_origin(PullOrigin {
            repo_id: "R_hello".into(),
            head_repo: HeadRepo::Same,
        });
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let request = h.request();
        let running = run_agent(&forge, &h.worktrees, &h.agent, &request, tx, cancel.clone());
        let checking = async {
            rx.recv().await.expect("the agent started");
            h.f.commit(&[("README.md", "changed")]);
            h.f.sh_git(&["update-ref", "refs/pull/7/head", "pr"]);
            let (opened, _) = h
                .worktrees
                .open("github.com", "octocat", "Hello-World", 7, &Turns::default())
                .await;
            cancel.cancel();
            opened
        };

        let (ended, opened) = tokio::join!(running, checking);

        ended.expect("runs");
        assert_eq!(opened.unwrap_err().kind, "agent_running");
        let (reopened, _) = h
            .worktrees
            .open("github.com", "octocat", "Hello-World", 7, &Turns::default())
            .await;
        reopened.expect("opens once the run is over");
    }

    /// Holding the worktree can wait behind an open, so trust is decided
    /// after that wait, as it stands when the agent starts.
    #[tokio::test]
    async fn trust_is_decided_once_the_worktree_is_held() {
        let h = Hostile::new().await;
        let forge = FakeForge::with_origin(PullOrigin {
            repo_id: "R_hello".into(),
            head_repo: HeadRepo::Same,
        });
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let request = h.request();
        let opening = h.worktrees.in_use.read().await;
        let running = run_agent(&forge, &h.worktrees, &h.agent, &request, tx, cancel.clone());
        let changing = async {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            h.f.store.trust_repo(h.f.repo, "R_hello").await.unwrap();
            drop(opening);
            rx.recv().await.expect("the agent started");
            cancel.cancel();
        };

        let (ended, ()) = tokio::join!(running, changing);

        assert_eq!(ended.expect("runs"), RunEnd::Cancelled);
    }

    impl Pr {
        /// The PR's one run, and what its transcript says.
        fn transcript(&self) -> (Run, Vec<Entry>) {
            let transcripts = &self.worktrees.transcripts;
            let runs = transcripts.list(self.f.repo, 7).unwrap();
            let [run] = &runs[..] else {
                panic!("one run: {runs:?}")
            };
            let entries = transcripts.read(self.f.repo, 7, run.id).unwrap();
            (run.clone(), entries)
        }
    }

    fn ended(state: RunState) -> Entry {
        Entry::Ended { state, error: None }
    }

    #[tokio::test]
    async fn a_finished_run_leaves_its_prompt_and_reply() {
        let pr = Pr::new([says("It "), says("counts."), end_turn("end_turn")]).await;

        pr.ask(pr.request(), |_| {}).await.expect("answers");

        let (run, entries) = pr.transcript();
        assert_eq!(run.state, RunState::Finished);
        let started = Entry::Started {
            title: "Explain a.txt".into(),
            agent: "Mock".into(),
            prompt: pr.prompt(),
        };
        let text = Entry::Text {
            text: "It counts.".into(),
        };
        assert_eq!(entries, [started, text, ended(RunState::Finished)]);
    }

    #[tokio::test]
    async fn a_failed_run_leaves_what_it_said_and_why_it_failed() {
        let pr = Pr::new([says("It "), serde_json::json!({ "exit": 3 })]).await;

        let err = pr.ask(pr.request(), |_| {}).await.expect_err("fails");

        let (run, entries) = pr.transcript();
        assert_eq!(run.state, RunState::Failed);
        assert_eq!(entries[1], Entry::Text { text: "It ".into() });
        let why = Entry::Ended {
            state: RunState::Failed,
            error: Some(err.message),
        };
        assert_eq!(entries[2], why);
    }

    #[tokio::test]
    async fn a_cancelled_run_is_listed_as_running_until_it_stops() {
        let pr = Pr::new([
            says("It "),
            serde_json::json!("read"),
            end_turn("cancelled"),
        ])
        .await;
        let while_running = Mutex::new(None);

        pr.ask(pr.request(), |_| {
            *while_running.lock().unwrap() = Some(pr.transcript().0.state);
            pr.explains.cancel(&self::pr());
        })
        .await
        .expect("stops");

        assert_eq!(*while_running.lock().unwrap(), Some(RunState::Running));
        let (run, entries) = pr.transcript();
        assert_eq!(run.state, RunState::Cancelled);
        assert_eq!(entries.last(), Some(&ended(RunState::Cancelled)));
    }

    /// Docent stopped it, not the user.
    #[tokio::test]
    async fn a_run_whose_answer_is_too_long_says_so() {
        let long = "x".repeat(crate::agent_answer::MAX_ANSWER_BYTES + 1);
        let pr = Pr::new([
            says(&long),
            serde_json::json!("read"),
            end_turn("cancelled"),
        ])
        .await;

        let err = pr.ask(pr.request(), |_| {}).await.expect_err("too long");

        assert_eq!(err.kind, "answer_too_long");
        let (run, entries) = pr.transcript();
        assert_eq!(run.state, RunState::Failed);
        let Some(Entry::Ended {
            error: Some(error), ..
        }) = entries.last()
        else {
            panic!("{:?}", entries.last())
        };
        assert!(error.contains("too long"), "{error}");
    }

    /// The denial: a forge token in Docent's own environment stays out, even
    /// if the agent prints all it has.
    #[tokio::test]
    async fn a_transcript_has_no_forge_token() {
        let pr = Pr::new([
            serde_json::json!({ "shell": "echo \"saw [$GH_TOKEN$GITHUB_TOKEN] in $LANG\" >&2" }),
            serde_json::json!({ "exit": 1 }),
        ])
        .await;
        let parent = [
            ("GH_TOKEN", "gho_s3cret"),
            ("GITHUB_TOKEN", "ghp_s3cret"),
            ("LANG", "en_US"),
        ];
        let parent = parent.map(|(name, value)| (name.into(), value.into()));
        let agents = AcpBackend::with_env("/usr/bin:/bin".into(), RunningAgents::default(), parent);
        let profile = pr.f.store.agent_profiles().await.unwrap()[0].id;
        let request = RunRequest {
            pr: self::pr(),
            profile,
            head_sha: pr.head.clone(),
            title: "Explain a.txt".into(),
            prompt: "Why?".into(),
        };
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        let cancel = CancellationToken::new();
        let running = run_agent(&pr.forge, &pr.worktrees, &agents, &request, tx, cancel);
        soon(running).await.expect_err("exits");

        let said = format!("{:?}", pr.transcript().1);
        assert!(said.contains("saw [] in en_US"), "{said}");
        assert!(!said.contains("s3cret"), "{said}");
    }

    /// A run no one could look at later doesn't happen.
    #[tokio::test]
    async fn no_agent_starts_if_its_transcript_cannot_be_written() {
        let pr = Pr::new([end_turn("end_turn")]).await;
        std::fs::write(pr.f.data.path().join("transcripts"), "in the way").unwrap();

        let err = pr.ask(pr.request(), |_| {}).await.expect_err("refused");

        assert_eq!(err.kind, "transcript_failed");
        assert!(!pr.agent_started());
    }
}
