//! A PR in a temp git repo, for tests that read its open worktree.

use std::sync::atomic::{AtomicU32, Ordering};

use docent_git::Git;
use docent_store::{NewRepo, RepoId, Store};

use crate::changed_files::PullRange;
use crate::worktree;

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
