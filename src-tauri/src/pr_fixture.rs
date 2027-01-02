//! A PR in a temp git repo, for tests that read its open worktree
//! or run an agent in it.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use docent_agents::profiles;
use docent_forge::{CiStatus, FakeForge, HeadRepo, PullOrigin, PullOverview};
use docent_git::Git;
use docent_store::{NewAgentProfile, NewRepo, RepoId, Store};
use serde_json::{Value, json};

use crate::agent_answer::Turns;
use crate::changed_files::PullRange;
use crate::transcripts::{Known, Transcripts};
use crate::viewed::PullRef;
use crate::worktree;
use crate::worktrees::{Busy, InUse, Worktrees};

/// A watched repo bound to a clone that is its own forge, reached through
/// a stand-in for ssh, with PR 7 on branch `pr`.
pub struct Fixture {
    pub clone: tempfile::TempDir,
    pub data: tempfile::TempDir,
    pub store: Store,
    pub git: Git,
    pub repo: RepoId,
    /// How many commits `commit` has made.
    commits: AtomicU32,
}

impl Fixture {
    /// `main` has `files`, and `pr` starts there.
    pub async fn new(files: &[(&str, &str)]) -> Self {
        let store = Store::open_in_memory().await.unwrap();
        let account = store.upsert_account("github.com", "octocat").await.unwrap();
        let repo = NewRepo {
            owner: "octocat".into(),
            name: "Hello-World".into(),
            default_branch: "main".into(),
        };
        let repo = store.watch_repo(account, &repo).await.unwrap().id;
        let f = Self {
            clone: tempfile::tempdir().unwrap(),
            data: tempfile::tempdir().unwrap(),
            store,
            git: Git::new(std::env::var_os("PATH").expect("tests run with a PATH")),
            repo,
            commits: AtomicU32::new(0),
        };
        let path = f.clone.path().canonicalize().unwrap();
        let path = path.to_str().unwrap();
        f.sh_git(&["init", "--quiet", "-b", "main"]);
        f.commit(files);
        let url = "git@github.com:octocat/Hello-World.git";
        f.sh_git(&["remote", "add", "up", url]);
        let ssh = format!("sh -c 'exec git upload-pack {path}' ssh");
        f.sh_git(&["config", "core.sshCommand", &ssh]);
        f.sh_git(&["config", "ssh.variant", "simple"]);
        f.sh_git(&["checkout", "--quiet", "-b", "pr"]);
        f.store.bind_repo(repo, path).await.unwrap();
        f
    }

    pub fn worktrees(&self) -> Worktrees {
        Worktrees {
            in_use: InUse::default(),
            busy: Busy::default(),
            store: self.store.clone(),
            git: self.git.clone(),
            root: self.data.path().to_path_buf(),
            transcripts: Transcripts::new(self.data.path().join("transcripts"), Known::default()),
        }
    }

    pub fn sh_git(&self, args: &[&str]) -> String {
        let output = std::process::Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .args(args)
            .current_dir(self.clone.path())
            .output()
            .expect("run git");
        assert!(output.status.success(), "git {args:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    }

    /// Writes `files` on the current branch and commits everything;
    /// returns the SHA.
    pub fn commit(&self, files: &[(&str, &str)]) -> String {
        for (path, contents) in files {
            std::fs::write(self.clone.path().join(path), contents).unwrap();
        }
        self.sh_git(&["add", "--all"]);
        // Two commits with the same parent, files and message made in the same
        // second would be one commit, as a squashed branch and its copy on
        // `main` can be.
        let n = self.commits.fetch_add(1, Ordering::Relaxed).to_string();
        self.sh_git(&["commit", "--quiet", "--allow-empty", "-m", &n]);
        self.sh_git(&["rev-parse", "HEAD"])
    }

    /// Pushes the `pr` branch as it is and opens the PR; returns its head.
    pub async fn open(&self) -> String {
        self.sh_git(&["update-ref", "refs/pull/7/head", "pr"]);
        let root = self.data.path();
        worktree::open(
            &self.store,
            &self.git,
            root,
            "github.com",
            "octocat",
            "Hello-World",
            7,
        )
        .await
        .expect("opens");
        self.sh_git(&["rev-parse", "pr"])
    }

    /// Commits `files` to the PR and opens it at its new head.
    pub async fn push(&self, files: &[(&str, &str)]) -> String {
        self.commit(files);
        self.open().await
    }

    /// The PR at `head`, targeting branch `base` as it is now.
    pub fn range(&self, base: &str, head: &str) -> PullRange {
        PullRange {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number: 7,
            base_sha: self.sh_git(&["rev-parse", base]),
            head_sha: head.into(),
        }
    }
}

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
pub struct Pr {
    pub f: Fixture,
    pub head: String,
    pub worktrees: Worktrees,
    pub forge: FakeForge,
    pub explains: Turns,
}

impl Pr {
    pub async fn new(after_prompt: impl IntoIterator<Item = Value>) -> Self {
        Self::changing(&[], after_prompt).await
    }

    /// The PR, which changes `more` files too.
    pub async fn changing(
        more: &[(&str, &str)],
        after_prompt: impl IntoIterator<Item = Value>,
    ) -> Self {
        let f = Fixture::new(&[("a.txt", "one\ntwo\nthree\n")]).await;
        let head = f
            .push(&[&[("a.txt", "one\n2\nthree\n")], more].concat())
            .await;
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
        let worktrees = f.worktrees();
        let forge = FakeForge::with_overview(overview(&f)).and_origin(same_repo());
        Self {
            f,
            head,
            worktrees,
            forge,
            explains: Turns::default(),
        }
    }

    pub fn agent_started(&self) -> bool {
        self.f.data.path().join("log").exists()
    }

    /// The prompt the agent got.
    pub fn prompt(&self) -> String {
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

/// What the forge says about PR 7.
pub fn overview(f: &Fixture) -> PullOverview {
    PullOverview {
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
    }
}

/// A branch of the repo that is trusted.
pub fn same_repo() -> PullOrigin {
    PullOrigin {
        repo_id: "R_hello".into(),
        head_repo: HeadRepo::Same,
        branch: "pr".into(),
    }
}

/// Waits for `work`, but fails rather than hanging if it never comes.
pub async fn soon<T>(work: impl Future<Output = T>) -> T {
    let waited = tokio::time::timeout(Duration::from_secs(20), work).await;
    waited.expect("took over 20 seconds")
}

pub fn pull_ref() -> PullRef {
    PullRef {
        host: "github.com".into(),
        owner: "octocat".into(),
        repo: "Hello-World".into(),
        number: 7,
    }
}

pub fn says(text: &str) -> Value {
    json!({ "notify": { "method": "session/update", "params": {
        "sessionId": "s1",
        "update": { "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text } },
    } } })
}

pub fn end_turn(reason: &str) -> Value {
    json!({ "reply": { "stopReason": reason } })
}
