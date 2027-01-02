//! Opening and reading PR worktrees, and evicting them or removing those of
//! closed PRs, without one undoing the other.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use docent_forge::Forge;
use docent_git::{ChangedFile, DiffOptions, FileDiff, Git, GitError, PrMovedBlock, WorktreesRoot};
use docent_store::{Draft, RecordedWorktree, RepoId, Store};
use tauri::async_runtime::JoinHandle;
use tokio::sync::RwLock;

use crate::agent_answer::Turns;
use crate::changed_files::{self, FileBlobs, PullRange};
use crate::closed;
use crate::command_error::CommandError;
use crate::drafts::{self, DraftInput};
use crate::evict::{self, evict};
use crate::moves::MovesCache;
use crate::reanchor;
use crate::transcripts::Transcripts;
use crate::viewed::PullRef;
use crate::worktree::{self, Found, OpenedPr};

/// Read while a PR's worktree is being opened, its files listed, diffed or
/// searched for moves, or its comments saved or re-anchored; written while worktrees
/// are evicted, or removed by the user or once their PRs close. So one is never removed while
/// it is in use.
/// Whatever reads it must end with `evict_soon`.
pub type InUse = Arc<RwLock<()>>;

/// The PR worktrees with an agent running in them, and how many agents each.
/// Added to only under the `InUse` write lock, so that no agent starts while
/// anything holds it, or a read of it. One can finish at any time.
pub type Busy = Arc<Mutex<HashMap<(RepoId, u64), usize>>>;

/// Docent's worktrees folder, and what working in it needs.
#[derive(Clone)]
pub struct Worktrees {
    pub in_use: InUse,
    pub busy: Busy,
    pub store: Store,
    pub git: Git,
    pub root: PathBuf,
    /// Where each agent run in a worktree is recorded.
    pub transcripts: Transcripts,
}

impl Worktrees {
    /// Opens a PR in its worktree, then enforces the disk cap in the
    /// background, so the PR shows without waiting for it. Evicts after a
    /// failed open too: an eviction may have been left to this one.
    ///
    /// An agent can go on working while its PR is opened at the head it is
    /// reading. At a new one, the PR's run in `lenses` is stopped first, and
    /// any other agent in the worktree refuses the open.
    pub async fn open(
        &self,
        pr: &PullRef,
        lenses: &Turns,
    ) -> (Result<OpenedPr, CommandError>, JoinHandle<()>) {
        let opened = self.open_pr(pr, lenses).await;
        (opened, self.evict_soon())
    }

    async fn open_pr(&self, pr: &PullRef, lenses: &Turns) -> Result<OpenedPr, CommandError> {
        let Self {
            store, git, root, ..
        } = self;
        let mut stopped = false;
        loop {
            let opening = self.in_use.read().await;
            let fetched = match worktree::fetch(store, git, root, pr).await? {
                Found::Unbound(repo) => return Ok(OpenedPr::Unbound { repo }),
                Found::Fetched(fetched) => fetched,
            };
            if fetched.at_head {
                // No agent starts while `opening` is held.
                let agent_in_it = self.agents_in(fetched.repo, pr.number) > 0;
                return worktree::show(store, git, &fetched, agent_in_it).await;
            }
            if stopped || !lenses.is_running(pr) {
                let doing = "opening the PR at its new commits";
                self.refuse_if_agent_running(fetched.repo, pr.number, doing)?;
                return worktree::show(store, git, &fetched, false).await;
            }
            // Let go of meanwhile: a run that is still getting ready waits for
            // the worktrees before it can see that it was stopped. Anything
            // may happen to this one until then, so start over after.
            drop(opening);
            lenses.stop(pr).await;
            stopped = true;
        }
    }

    /// Runs `read`, which reads a PR's open worktree, then enforces the disk
    /// cap in the background, as a listing does.
    pub async fn reading<T>(
        &self,
        read: impl Future<Output = Result<T, CommandError>>,
    ) -> Result<T, CommandError> {
        let found = {
            let _reading = self.in_use.read().await;
            read.await
        };
        drop(self.evict_soon());
        found
    }

    /// Lists the files a PR changes from its open worktree, then enforces the
    /// disk cap in the background. An eviction may have been left to this
    /// listing, so it evicts after a failed one too.
    pub async fn changed_files(
        &self,
        range: &PullRange,
    ) -> (Result<Vec<ChangedFile>, CommandError>, JoinHandle<()>) {
        let files = {
            let _listing = self.in_use.read().await;
            changed_files::changed_files(&self.store, &self.git, &self.root, range).await
        };
        (files, self.evict_soon())
    }

    /// Diffs one of a PR's files in its open worktree, then enforces the disk
    /// cap in the background, as a listing does.
    pub async fn file_diff(
        &self,
        range: &PullRange,
        blobs: &FileBlobs,
        options: DiffOptions,
    ) -> (Result<FileDiff, CommandError>, JoinHandle<()>) {
        let diff = {
            let _diffing = self.in_use.read().await;
            changed_files::file_diff(&self.store, &self.git, &self.root, range, blobs, options)
                .await
        };
        (diff, self.evict_soon())
    }

    /// Finds the blocks moved across a PR's files in its open worktree, or
    /// in `cache`, then
    /// enforces the disk cap in the background, as a listing does.
    pub async fn moved_blocks(
        &self,
        range: &PullRange,
        cache: &MovesCache,
    ) -> (Result<Vec<PrMovedBlock>, CommandError>, JoinHandle<()>) {
        let moves = {
            let _reading = self.in_use.read().await;
            changed_files::moved_blocks(&self.store, &self.git, &self.root, range, cache).await
        };
        (moves, self.evict_soon())
    }

    /// Moves a PR's pending comments to its current head, read in its open
    /// worktree, then enforces the disk cap in the background, as a listing
    /// does.
    pub async fn reanchor_drafts(
        &self,
        range: &PullRange,
    ) -> (Result<Vec<Draft>, CommandError>, JoinHandle<()>) {
        let drafts = {
            let _reading = self.in_use.read().await;
            reanchor::reanchor_drafts(&self.store, &self.git, &self.root, range).await
        };
        (drafts, self.evict_soon())
    }

    /// Adds a pending comment to a PR, reading what its diff was compared with
    /// in its open worktree, then enforces the disk cap in the background, as
    /// a listing does.
    pub async fn create_draft(
        &self,
        range: &PullRange,
        draft: DraftInput,
    ) -> (Result<Draft, CommandError>, JoinHandle<()>) {
        let created = {
            let _reading = self.in_use.read().await;
            drafts::create_draft(&self.store, &self.git, &self.root, range, draft).await
        };
        (created, self.evict_soon())
    }

    /// Removes the worktrees and pins of PRs the forge says are closed or
    /// merged. The forge is asked first, so nothing waits on it; the removal
    /// then waits for any open, listing or eviction to finish.
    pub async fn remove_done(&self, forge: &impl Forge) {
        let done = match closed::done_pulls(forge, &self.store).await {
            Ok(done) => done,
            Err(err) => {
                eprintln!("Could not check for closed PRs: {}", err.message);
                return;
            }
        };
        if done.is_empty() {
            return;
        }
        let _removing = self.in_use.write().await;
        // Read again under the lock, in case a PR was reopened from another
        // clone, or already removed, while the forge was asked.
        let recorded = match self.store.recorded_pulls().await {
            Ok(recorded) => recorded,
            Err(err) => {
                eprintln!("Could not check for closed PRs: {err}");
                return;
            }
        };
        let is_done = |pull: &docent_store::RecordedPull| {
            done.iter().any(|d| {
                d.worktree.repo_id == pull.worktree.repo_id
                    && d.worktree.number == pull.worktree.number
            })
        };
        // One with an agent in it goes at the next check after.
        let busy = self.busy_now();
        let is_idle = |pull: &docent_store::RecordedPull| {
            !busy.contains_key(&(pull.worktree.repo_id, pull.worktree.number))
        };
        let done: Vec<_> = recorded
            .into_iter()
            .filter(|pull| is_done(pull) && is_idle(pull))
            .collect();
        closed::remove(&self.store, &self.git, &self.root, &done).await;
    }

    /// Removes a PR's worktree because the user asked, as eviction does: its
    /// pins, pending comments, Viewed ticks and Explain answers stay for when
    /// it is opened again. Waits for any open, listing or eviction to finish.
    /// Stops the PR's run in `lenses`, and is refused while any other agent is
    /// in the worktree. One already gone is fine.
    pub async fn remove(&self, pr: &PullRef, lenses: &Turns) -> Result<(), CommandError> {
        // Don't stop a lens for a removal that another agent refuses anyway.
        if let Some(worktree) = self.recorded(pr).await?
            && self.agents_in(worktree.repo_id, pr.number) > 1
        {
            let doing = "removing its worktree";
            self.refuse_if_agent_running(worktree.repo_id, pr.number, doing)?;
        }
        lenses.stop(pr).await;
        let _removing = self.in_use.write().await;
        let Some(worktree) = self.recorded(pr).await? else {
            return Ok(());
        };
        self.refuse_if_agent_running(worktree.repo_id, pr.number, "removing its worktree")?;
        let root = WorktreesRoot::new(&self.root);
        evict::remove(&self.store, &self.git, &root, &worktree).await
    }

    /// The record of `pr`'s worktree. Not looked up in the watched repos: a PR
    /// stays in Open reviews after its repo is unwatched, and can't be opened
    /// then.
    async fn recorded(&self, pr: &PullRef) -> Result<Option<RecordedWorktree>, CommandError> {
        let recorded = self.store.recorded_pulls().await?;
        let found = recorded.into_iter().find(|pull| {
            pull.worktree.number == pr.number
                && pull.host.eq_ignore_ascii_case(&pr.host)
                && pull.owner.eq_ignore_ascii_case(&pr.owner)
                && pull.name.eq_ignore_ascii_case(&pr.repo)
        });
        Ok(found.map(|pull| pull.worktree))
    }

    /// The bytes a PR's worktree takes up. Takes no lock, as walking a big
    /// worktree is slow: a removal or an agent would wait for it, and every
    /// diff would wait behind them. A worktree that changes meanwhile only
    /// makes the number wrong.
    pub async fn disk_use(
        &self,
        host: &str,
        owner: &str,
        name: &str,
        number: u64,
    ) -> Result<u64, CommandError> {
        let repo = self.store.watched_repo_named(host, owner, name).await?;
        evict::measure(&WorktreesRoot::new(&self.root), repo.id, number).await
    }

    /// Marks `number` of `host:owner/name`'s worktree as having an agent in
    /// it, until the returned `Held` is dropped. Until then it isn't evicted,
    /// removed or moved to another commit. Waits for any open, listing or eviction in progress to finish first. Refused
    /// unless the PR's worktree is open, in Docent's worktrees folder itself.
    pub async fn hold(
        &self,
        host: &str,
        owner: &str,
        name: &str,
        number: u64,
    ) -> Result<Held, CommandError> {
        let repo = self.store.watched_repo_named(host, owner, name).await?;
        let _marking = self.in_use.write().await;
        let recorded = self.store.worktrees().await?;
        let dest = WorktreesRoot::new(&self.root).pr(repo.id, number);
        let missing = || GitError::WorktreeMissing(dest.path().display().to_string());
        if !recorded
            .iter()
            .any(|w| w.repo_id == repo.id && w.number == number)
        {
            return Err(missing().into());
        }
        // A link anywhere below the root could lead the agent elsewhere.
        let expected = self
            .root
            .canonicalize()
            .map(|root| root.join(repo.id.to_string()).join(format!("pr-{number}")));
        let path = match (dest.path().canonicalize(), expected) {
            (Ok(path), Ok(expected)) if path == expected && path.is_dir() => path,
            _ => return Err(missing().into()),
        };
        let key = (repo.id, number);
        *self.lock_busy().entry(key).or_default() += 1;
        Ok(Held {
            busy: self.busy.clone(),
            key,
            path,
        })
    }

    /// The commit that `held`'s worktree is at, and stays at while it's held.
    pub async fn head(&self, held: &Held) -> Result<Option<String>, CommandError> {
        let (repo, number) = held.key;
        let recorded = self.store.worktrees().await?;
        let worktree = recorded
            .iter()
            .find(|w| w.repo_id == repo && w.number == number);
        let Some(worktree) = worktree else {
            return Ok(None);
        };
        let dest = WorktreesRoot::new(&self.root).pr(repo, number);
        let clone = Path::new(&worktree.clone_path);
        Ok(self.git.worktree_head(clone, &dest).await?)
    }

    /// Refuses with "… before `doing`." if an agent is in the PR's worktree.
    fn refuse_if_agent_running(
        &self,
        repo: RepoId,
        number: u64,
        doing: &str,
    ) -> Result<(), CommandError> {
        if self.agents_in(repo, number) > 0 {
            return Err(CommandError {
                kind: "agent_running",
                message: format!(
                    "An agent is working on this PR. Cancel it, or wait for it to finish, \
                     before {doing}."
                ),
            });
        }
        Ok(())
    }

    /// How many agents are in the PR's worktree.
    fn agents_in(&self, repo: RepoId, number: u64) -> usize {
        self.lock_busy().get(&(repo, number)).copied().unwrap_or(0)
    }

    fn busy_now(&self) -> HashMap<(RepoId, u64), usize> {
        self.lock_busy().clone()
    }

    fn lock_busy(&self) -> std::sync::MutexGuard<'_, HashMap<(RepoId, u64), usize>> {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Runs `evict_if_idle` in the background.
    fn evict_soon(&self) -> JoinHandle<()> {
        let worktrees = self.clone();
        tauri::async_runtime::spawn(async move { worktrees.evict_if_idle().await })
    }

    /// Enforces the disk cap, unless a PR is being opened, its files are being
    /// listed, or worktrees are already being evicted. Opening and listing end
    /// by evicting, so it is left to them.
    async fn evict_if_idle(&self) {
        let Ok(_evicting) = self.in_use.try_write() else {
            return;
        };
        let busy = self.busy_now();
        let is_busy = |repo, number| busy.contains_key(&(repo, number));
        if let Err(err) = evict(&self.store, &self.git, &self.root, is_busy).await {
            eprintln!("Could not enforce the worktree disk cap: {}", err.message);
        }
    }
}

/// An agent's claim on a PR's worktree, given up when dropped.
#[derive(Debug)]
pub struct Held {
    busy: Busy,
    key: (RepoId, u64),
    /// The worktree, with no link in it.
    path: PathBuf,
}

impl Held {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn repo(&self) -> RepoId {
        self.key.0
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(count) = busy.get_mut(&self.key) {
            *count -= 1;
            if *count == 0 {
                busy.remove(&self.key);
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::pr_fixture::soon;
    use crate::transcripts::Known;
    use docent_git::WorktreesRoot;
    use docent_store::NewRepo;
    use std::path::Path;
    use std::process::Command;
    use std::time::Duration;

    /// A watched repo bound to a clone that is its own forge, reached through
    /// a stand-in for ssh, so a test can hold a fetch open or fail it.
    struct Fixture {
        dir: tempfile::TempDir,
        worktrees: Worktrees,
        repo: i64,
    }

    impl Fixture {
        async fn new() -> Self {
            let dir = tempfile::tempdir().expect("temp dir");
            let base = dir.path().canonicalize().expect("canonicalize");
            let clone = base.join("clone");
            std::fs::create_dir(&clone).expect("clone folder");
            let store = Store::open_in_memory().await.unwrap();
            let account = store.upsert_account("github.com", "octocat").await.unwrap();
            let repo = NewRepo {
                owner: "octocat".into(),
                name: "Hello-World".into(),
                default_branch: "main".into(),
            };
            let repo = store.watch_repo(account, &repo).await.unwrap().id;
            store
                .bind_repo(repo, clone.to_str().unwrap())
                .await
                .unwrap();
            let worktrees = Worktrees {
                in_use: InUse::default(),
                busy: Busy::default(),
                store,
                git: Git::new(std::env::var_os("PATH").expect("tests run with a PATH")),
                root: base.join("worktrees"),
                transcripts: Transcripts::new(base.join("transcripts"), Known::default()),
            };
            let f = Self {
                dir,
                worktrees,
                repo,
            };
            f.sh_git(&["init", "--quiet", "-b", "main"]);
            f.sh_git(&["commit", "--quiet", "--allow-empty", "-m", "x"]);
            let url = "git@github.com:octocat/Hello-World.git";
            f.sh_git(&["remote", "add", "origin", url]);
            f.sh_git(&["config", "ssh.variant", "simple"]);
            for number in [1, 2, 8] {
                f.sh_git(&["update-ref", &format!("refs/pull/{number}/head"), "main"]);
            }
            f.ssh_runs(&format!("exec git upload-pack {}", clone.display()));
            f
        }

        fn sh_git(&self, args: &[&str]) {
            let status = Command::new("git")
                .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
                .args(args)
                .current_dir(self.dir.path().join("clone"))
                .status();
            assert!(status.expect("run git").success(), "git {args:?}");
        }

        /// What the next fetch runs in place of ssh.
        fn ssh_runs(&self, script: &str) {
            self.sh_git(&[
                "config",
                "core.sshCommand",
                &format!("sh -c '{script}' ssh"),
            ]);
        }

        /// Gives a PR a new head, with `a.txt` saying `text`.
        fn push(&self, number: u64, text: &str) {
            std::fs::write(self.dir.path().join("clone/a.txt"), text).expect("write");
            self.sh_git(&["add", "a.txt"]);
            self.sh_git(&["commit", "--quiet", "-m", text]);
            self.sh_git(&["update-ref", &format!("refs/pull/{number}/head"), "HEAD"]);
        }

        /// What `a.txt` says in a PR's worktree.
        fn text(&self, number: u64) -> String {
            std::fs::read_to_string(self.folder(number).join("a.txt")).expect("read")
        }

        fn marker(&self, name: &str) -> PathBuf {
            self.dir.path().join(name)
        }

        fn folder(&self, number: u64) -> PathBuf {
            let dest = WorktreesRoot::new(&self.worktrees.root).pr(self.repo, number);
            dest.path().to_path_buf()
        }

        /// The clone's `refs/docent/*` refs for a PR.
        fn pins(&self, number: u64) -> String {
            let refs = format!("refs/docent/origin/pull/{number}/");
            let output = Command::new("git")
                .args(["for-each-ref", &refs])
                .current_dir(self.dir.path().join("clone"))
                .output()
                .expect("run git");
            String::from_utf8(output.stdout).expect("UTF-8")
        }

        /// Opens a PR and waits for the eviction after it.
        async fn open(&self, number: u64) -> Result<OpenedPr, CommandError> {
            let worktrees = self.worktrees.clone();
            open(worktrees, number).await
        }

        async fn cap(&self, bytes: u64) {
            self.worktrees.store.set_worktree_cap(bytes).await.unwrap();
        }
    }

    async fn open(worktrees: Worktrees, number: u64) -> Result<OpenedPr, CommandError> {
        open_over(worktrees, number, &Turns::default()).await
    }

    /// Opens a PR that `lenses` may be running on.
    async fn open_over(
        worktrees: Worktrees,
        number: u64,
        lenses: &Turns,
    ) -> Result<OpenedPr, CommandError> {
        let (opened, evicting) = worktrees.open(&pr(number), lenses).await;
        evicting.await.expect("eviction finishes");
        opened
    }

    /// Lists PR 1's files from a base its clone doesn't have, so it is fetched,
    /// and waits for the eviction after it.
    async fn list(worktrees: Worktrees) -> Result<Vec<ChangedFile>, CommandError> {
        let range = PullRange {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number: 1,
            base_sha: "1".repeat(40),
            head_sha: "2".repeat(40),
        };
        let (files, evicting) = worktrees.changed_files(&range).await;
        evicting.await.expect("eviction finishes");
        files
    }

    async fn wait_for(path: &Path) {
        for _ in 0..600 {
            if path.exists() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{} never appeared", path.display());
    }

    #[tokio::test]
    async fn opening_a_pr_evicts_older_ones_over_the_cap() {
        let f = Fixture::new().await;
        f.cap(0).await;
        f.open(1).await.expect("opens");

        f.open(2).await.expect("opens");

        assert!(!f.folder(1).exists());
        assert!(f.folder(2).exists());
    }

    /// The denial: while PR 8 is being fetched, nothing is removed, even far
    /// over the cap. The skipped eviction then runs once that open is done,
    /// though it fails.
    #[tokio::test]
    async fn nothing_is_evicted_while_a_pr_is_being_opened_only_after() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        f.open(2).await.expect("opens");
        f.cap(0).await;
        let (started, go) = (f.marker("started"), f.marker("go"));
        f.ssh_runs(&format!(
            "touch {}; while [ ! -e {} ]; do sleep 0.05; done; exit 1",
            started.display(),
            go.display()
        ));
        let opening = tokio::spawn(open(f.worktrees.clone(), 8));
        wait_for(&started).await;

        f.worktrees.evict_if_idle().await;

        assert!(f.folder(1).exists(), "evicted during an open");
        assert!(f.folder(2).exists(), "evicted during an open");
        std::fs::write(&go, "").expect("let the fetch go on");
        opening.await.unwrap().expect_err("the fetch fails");
        assert!(!f.folder(1).exists(), "the skipped eviction never ran");
        assert!(f.folder(2).exists(), "the newest stays");
    }

    /// The other half of the denial: an open that arrives during an eviction
    /// waits for it before touching anything.
    #[tokio::test]
    async fn an_open_waits_for_an_eviction_to_finish() {
        let f = Fixture::new().await;
        let evicting = f.worktrees.in_use.write().await;
        let opening = tokio::spawn(open(f.worktrees.clone(), 1));

        tokio::time::sleep(Duration::from_millis(500)).await;

        assert!(!opening.is_finished(), "opened during an eviction");
        assert!(f.worktrees.store.worktrees().await.unwrap().is_empty());
        drop(evicting);
        opening.await.unwrap().expect("opens");
        assert!(f.folder(1).exists());
    }

    /// The denial: while PR 1's files are being listed, nothing is removed,
    /// even far over the cap. The skipped eviction then runs once the listing
    /// is done, though it fails.
    #[tokio::test]
    async fn nothing_is_evicted_while_files_are_being_listed_only_after() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        f.open(2).await.expect("opens");
        f.cap(0).await;
        let (started, go) = (f.marker("started"), f.marker("go"));
        f.ssh_runs(&format!(
            "touch {}; while [ ! -e {} ]; do sleep 0.05; done; exit 1",
            started.display(),
            go.display()
        ));
        let listing = tokio::spawn(list(f.worktrees.clone()));
        wait_for(&started).await;

        f.worktrees.evict_if_idle().await;

        assert!(f.folder(1).exists(), "evicted during a listing");
        std::fs::write(&go, "").expect("let the fetch go on");
        listing.await.unwrap().expect_err("the fetch fails");
        assert!(!f.folder(1).exists(), "the skipped eviction never ran");
        assert!(f.folder(2).exists(), "the newest stays");
    }

    /// The other half of the denial. The worktree is gone by the time the
    /// listing may start, so it says to reopen the PR.
    #[tokio::test]
    async fn a_listing_waits_for_an_eviction_and_says_if_its_worktree_went() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        f.open(2).await.expect("opens");
        f.cap(0).await;
        let evicting = f.worktrees.in_use.write().await;
        let listing = tokio::spawn(list(f.worktrees.clone()));

        tokio::time::sleep(Duration::from_millis(500)).await;

        assert!(!listing.is_finished(), "listed during an eviction");
        evict(
            &f.worktrees.store,
            &f.worktrees.git,
            &f.worktrees.root,
            |_, _| false,
        )
        .await
        .expect("evicts");
        assert!(!f.folder(1).exists());
        drop(evicting);
        let err = listing.await.unwrap().expect_err("nothing to list");
        assert_eq!(err.kind, "worktree_missing");
        assert!(err.message.contains("Reopen the PR"), "{}", err.message);
    }

    /// The denial: a closed PR's worktree isn't removed while a PR is being
    /// opened, only once the open is done.
    #[tokio::test]
    async fn removing_closed_prs_waits_for_an_open_to_finish() {
        use docent_forge::{FakeForge, PullRef, PullState, PullStates};

        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let closed = PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number: 1,
        };
        let forge = FakeForge::with_states(PullStates {
            states: vec![(closed, PullState::Closed)],
            failures: vec![],
        });
        let opening = f.worktrees.in_use.read().await;
        let worktrees = f.worktrees.clone();
        let removing = tokio::spawn(async move { worktrees.remove_done(&forge).await });

        tokio::time::sleep(Duration::from_millis(500)).await;

        assert!(!removing.is_finished(), "removed during an open");
        assert!(f.folder(1).exists());
        drop(opening);
        removing.await.unwrap();
        assert!(!f.folder(1).exists());
    }

    /// PR 1's folder is a symlink, so evicting it is refused.
    #[tokio::test]
    async fn a_failed_eviction_does_not_fail_the_open() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        f.cap(0).await;
        let mine = f.marker("mine");
        std::fs::rename(f.folder(1), &mine).expect("move away");
        std::os::unix::fs::symlink(&mine, f.folder(1)).expect("symlink");

        let opened = f.open(2).await.expect("opens");

        assert!(matches!(opened, OpenedPr::Ready { .. }), "{opened:?}");
        assert!(f.folder(2).exists());
        assert!(f.folder(1).is_symlink() && mine.exists());
    }

    async fn hold(f: &Fixture, number: u64) -> Result<Held, CommandError> {
        f.worktrees
            .hold("github.com", "octocat", "Hello-World", number)
            .await
    }

    /// A forge that says PR 1 is closed.
    fn pr_1_closed() -> docent_forge::FakeForge {
        use docent_forge::{FakeForge, PullRef, PullState, PullStates};
        let closed = PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number: 1,
        };
        FakeForge::with_states(PullStates {
            states: vec![(closed, PullState::Closed)],
            failures: vec![],
        })
    }

    /// The denial: an agent's worktree stays however far over the cap, and
    /// goes once the agent is done.
    #[tokio::test]
    async fn a_worktree_with_an_agent_in_it_is_not_evicted() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        f.open(2).await.expect("opens");
        f.cap(0).await;
        let held = hold(&f, 1).await.expect("holds");
        assert_eq!(held.path(), f.folder(1).canonicalize().unwrap());

        f.worktrees.evict_if_idle().await;

        assert!(f.folder(1).exists(), "evicted with an agent in it");
        drop(held);
        f.worktrees.evict_if_idle().await;
        assert!(!f.folder(1).exists());
    }

    /// The denial: a closed PR's worktree stays while an agent is in it, and
    /// goes at the next check after.
    #[tokio::test]
    async fn a_closed_prs_worktree_with_an_agent_in_it_is_not_removed() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let held = hold(&f, 1).await.expect("holds");

        f.worktrees.remove_done(&pr_1_closed()).await;

        assert!(f.folder(1).exists(), "removed with an agent in it");
        drop(held);
        f.worktrees.remove_done(&pr_1_closed()).await;
        assert!(!f.folder(1).exists());
    }

    /// The denial: opening the PR at its new head would move the worktree to
    /// another commit under the agent.
    #[tokio::test]
    async fn a_pr_with_an_agent_in_it_is_not_opened_at_a_new_head() {
        let f = Fixture::new().await;
        f.push(1, "first");
        f.open(1).await.expect("opens");
        let held = hold(&f, 1).await.expect("holds");
        f.push(1, "second");

        let err = f.open(1).await.expect_err("refused");

        assert_eq!(err.kind, "agent_running");
        assert_eq!(f.text(1), "first");
        f.open(2).await.expect("other PRs open");
        drop(held);
        f.open(1).await.expect("opens once the agent is done");
        assert_eq!(f.text(1), "second");
    }

    /// The agent is reading it, so not even a change that doesn't belong
    /// there is undone under it.
    #[tokio::test]
    async fn a_pr_opens_again_at_the_same_head_without_touching_its_agents_worktree() {
        let f = Fixture::new().await;
        f.push(1, "first");
        let first = f.open(1).await.expect("opens");
        let held = hold(&f, 1).await.expect("holds");
        std::fs::write(f.folder(1).join("a.txt"), "changed").unwrap();

        let again = f.open(1).await.expect("opens again");

        let head = |opened: &OpenedPr| match opened {
            OpenedPr::Ready { head_sha, .. } => head_sha.clone(),
            OpenedPr::Unbound { .. } => panic!("unbound"),
        };
        assert_eq!(head(&again), head(&first));
        assert_eq!(f.text(1), "changed");
        drop(held);
        f.open(1).await.expect("opens");
        assert_eq!(f.text(1), "first", "put back with no agent in it");
    }

    #[tokio::test]
    async fn two_agents_in_one_worktree_both_keep_it() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let (first, second) = (hold(&f, 1).await.unwrap(), hold(&f, 1).await.unwrap());
        f.push(1, "moved on");

        drop(first);

        assert_eq!(f.open(1).await.unwrap_err().kind, "agent_running");
        drop(second);
        f.open(1).await.expect("opens");
    }

    /// A lens running on PR 1 until it is told to stop.
    async fn lens_running(f: &Fixture, lenses: &Turns) -> JoinHandle<()> {
        let turn = lenses.start(&pr(1));
        let held = hold(f, 1).await.expect("holds");
        let (started, running) = tokio::sync::oneshot::channel();
        let lens = tauri::async_runtime::spawn(async move {
            let _running = turn.running.lock().await;
            started.send(()).unwrap();
            turn.cancel.cancelled().await;
            drop(held);
        });
        running.await.unwrap();
        lens
    }

    fn pr(number: u64) -> PullRef {
        PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number,
        }
    }

    #[tokio::test]
    async fn opening_a_pr_stops_its_lens_only_if_the_head_is_new() {
        let f = Fixture::new().await;
        f.push(1, "first");
        f.open(1).await.expect("opens");
        let lenses = Turns::default();
        let lens = lens_running(&f, &lenses).await;
        let open = || open_over(f.worktrees.clone(), 1, &lenses);

        open().await.expect("opens at the same head");
        assert!(!lens.inner().is_finished(), "stopped by the same head");
        f.ssh_runs("exit 1");
        open().await.expect_err("the fetch fails");
        assert!(!lens.inner().is_finished(), "stopped by a failed open");
        let clone = f.dir.path().canonicalize().unwrap().join("clone");
        f.ssh_runs(&format!("exec git upload-pack {}", clone.display()));
        f.push(1, "second");

        soon(open()).await.expect("opens at the new head");

        lens.await.unwrap();
        assert_eq!(f.text(1), "second");
    }

    /// The worktree can go while the lens is stopping. The PR opens all the
    /// same, and is known to be open.
    #[tokio::test]
    async fn a_worktree_evicted_while_its_lens_stops_opens_again() {
        let f = Fixture::new().await;
        f.push(1, "first");
        f.open(1).await.expect("opens");
        f.open(2).await.expect("opens");
        let lenses = Turns::default();
        let turn = lenses.start(&pr(1));
        let evicting = f.worktrees.clone();
        let (started, running) = tokio::sync::oneshot::channel();
        let lens = tokio::spawn(async move {
            let _running = turn.running.lock().await;
            started.send(()).unwrap();
            turn.cancel.cancelled().await;
            evicting.store.set_worktree_cap(0).await.unwrap();
            evicting.evict_if_idle().await;
        });
        running.await.unwrap();
        f.push(1, "second");

        let opened = soon(f.worktrees.open(&pr(1), &lenses)).await.0;

        opened.expect("opens");
        lens.await.unwrap();
        assert_eq!(f.text(1), "second");
        assert!(open_reviews(&f).await.contains(&1));
        hold(&f, 1).await.expect("an agent can run in it");
    }

    /// The removal is refused all the same, so the lens needn't be lost.
    #[tokio::test]
    async fn a_lens_goes_on_when_another_agent_refuses_the_removal() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let lenses = Turns::default();
        let lens = lens_running(&f, &lenses).await;
        let _explain = hold(&f, 1).await.expect("holds");

        let removed = soon(f.worktrees.remove(&pr(1), &lenses)).await;
        let refused = removed.expect_err("refused");

        assert_eq!(refused.kind, "agent_running");
        assert!(!lens.inner().is_finished());
        lenses.cancel(&pr(1));
        lens.await.unwrap();
    }

    #[tokio::test]
    async fn removing_a_worktree_stops_the_lens_in_it() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let lenses = Turns::default();
        let lens = lens_running(&f, &lenses).await;

        let removed = soon(f.worktrees.remove(&pr(1), &lenses)).await;
        removed.expect("removes");

        lens.await.unwrap();
        assert!(!f.folder(1).exists());
    }

    /// An agent never runs in a folder Docent didn't open, or no longer has.
    #[tokio::test]
    async fn an_agent_needs_the_prs_worktree_to_be_open() {
        let f = Fixture::new().await;

        assert_eq!(hold(&f, 1).await.unwrap_err().kind, "worktree_missing");
        f.open(1).await.expect("opens");
        f.open(2).await.expect("opens");
        f.cap(0).await;
        f.worktrees.evict_if_idle().await;
        assert_eq!(hold(&f, 1).await.unwrap_err().kind, "worktree_missing");
    }

    /// A PR's folder could be swapped for a link to somewhere else.
    #[tokio::test]
    async fn an_agent_does_not_run_in_a_worktree_that_is_a_link() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let mine = f.marker("mine");
        std::fs::rename(f.folder(1), &mine).expect("move away");
        std::os::unix::fs::symlink(&mine, f.folder(1)).expect("symlink");

        assert_eq!(hold(&f, 1).await.unwrap_err().kind, "worktree_missing");
    }

    /// An open in progress may be about to move the worktree, so an agent
    /// waits for it.
    #[tokio::test]
    async fn an_agent_waits_for_an_open_to_finish() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let opening = f.worktrees.in_use.read().await;
        let worktrees = f.worktrees.clone();
        let holding = tokio::spawn(async move {
            worktrees
                .hold("github.com", "octocat", "Hello-World", 1)
                .await
        });

        tokio::time::sleep(Duration::from_millis(500)).await;

        assert!(!holding.is_finished(), "held during an open");
        drop(opening);
        holding.await.unwrap().expect("holds");
    }

    async fn remove(f: &Fixture, number: u64) -> Result<(), CommandError> {
        f.worktrees.remove(&pr(number), &Turns::default()).await
    }

    /// The numbers of the PRs in the Review drawer's Open reviews.
    async fn open_reviews(f: &Fixture) -> Vec<u64> {
        let reviews = f.worktrees.store.open_reviews().await.expect("lists");
        reviews.iter().map(|r| r.number).collect()
    }

    /// Removing frees the disk only: opening the PR again picks up where the
    /// user left off, with its old heads still there for interdiffs.
    #[tokio::test]
    async fn a_removed_pr_opens_again_with_its_comments_and_ticks() {
        use docent_store::{Anchor, NewDraft};
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        f.open(2).await.expect("opens");
        let store = &f.worktrees.store;
        let draft = NewDraft {
            path: "a.rs".into(),
            anchor: Anchor::File,
            body: "Why?".into(),
            head_sha: "2".repeat(40),
            merge_base_sha: None,
        };
        store.create_draft(f.repo, 1, &draft).await.unwrap();
        store
            .set_viewed(f.repo, 1, "a.rs", Some("blob"))
            .await
            .unwrap();
        let pins = f.pins(1);
        assert!(!pins.is_empty());

        remove(&f, 1).await.expect("removes");

        assert!(!f.folder(1).exists());
        assert!(f.folder(2).exists(), "removed another PR's worktree");
        assert_eq!(open_reviews(&f).await, [2]);
        assert_eq!(f.pins(1), pins);

        let opened = f.open(1).await.expect("opens again");

        assert!(
            matches!(
                opened,
                OpenedPr::Ready {
                    last_opened: Some(_),
                    ..
                }
            ),
            "{opened:?}"
        );
        assert!(f.folder(1).exists());
        assert_eq!(open_reviews(&f).await, [1, 2]);
        assert_eq!(store.drafts(f.repo, 1).await.unwrap().len(), 1);
        assert_eq!(store.viewed_files(f.repo, 1).await.unwrap().len(), 1);
    }

    /// The denial: the agent would lose the code it is reading.
    #[tokio::test]
    async fn a_worktree_with_an_agent_in_it_is_not_removed_by_the_user() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        f.open(2).await.expect("opens");
        let held = hold(&f, 1).await.expect("holds");

        let err = remove(&f, 1).await.expect_err("refused");

        assert_eq!(err.kind, "agent_running");
        assert!(err.message.contains("removing"), "{}", err.message);
        assert!(f.folder(1).exists(), "removed with an agent in it");
        assert_eq!(open_reviews(&f).await, [2, 1]);
        remove(&f, 2).await.expect("other PRs' worktrees go");
        drop(held);
        remove(&f, 1).await.expect("goes once the agent is done");
        assert!(!f.folder(1).exists());
    }

    /// The denial: a PR's folder swapped for a link would lead the delete to
    /// the user's own files.
    #[tokio::test]
    async fn removing_never_follows_a_link_out_of_the_worktrees_folder() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let mine = f.marker("mine");
        std::fs::rename(f.folder(1), &mine).expect("move away");
        std::fs::write(mine.join("notes"), "keep").expect("write");
        std::os::unix::fs::symlink(&mine, f.folder(1)).expect("symlink");

        let err = remove(&f, 1).await.expect_err("refused");

        assert_eq!(err.kind, "outside_worktrees");
        assert_eq!(std::fs::read(mine.join("notes")).unwrap(), b"keep");
        assert!(f.folder(1).is_symlink());
        assert_eq!(open_reviews(&f).await, [1], "it wasn't removed");
    }

    /// The denial: an open, a listing or a diff in progress is reading it.
    #[tokio::test]
    async fn removing_waits_for_work_in_progress() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let reading = f.worktrees.in_use.read().await;
        let worktrees = f.worktrees.clone();
        let removing =
            tokio::spawn(async move { worktrees.remove(&pr(1), &Turns::default()).await });

        tokio::time::sleep(Duration::from_millis(500)).await;

        assert!(!removing.is_finished() && f.folder(1).exists());
        drop(reading);
        removing.await.unwrap().expect("removes");
        assert!(!f.folder(1).exists());
    }

    /// Eviction may have got there first.
    #[tokio::test]
    async fn removing_a_worktree_that_is_already_gone_succeeds() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");

        remove(&f, 1).await.expect("removes");
        remove(&f, 1).await.expect("nothing to remove");
        remove(&f, 2).await.expect("nothing to remove");
    }

    /// Open reviews still lists such a PR, though it can't be opened.
    #[tokio::test]
    async fn a_worktree_goes_even_if_its_repo_is_no_longer_watched() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        f.worktrees.store.unwatch_repo(f.repo).await.unwrap();
        assert_eq!(f.open(1).await.unwrap_err().kind, "not_watched");
        let shouted = PullRef {
            host: "GitHub.com".into(),
            owner: "OctoCat".into(),
            repo: "hello-world".into(),
            number: 1,
        };

        f.worktrees
            .remove(&shouted, &Turns::default())
            .await
            .expect("removes, whatever case the PR is named in");

        assert!(!f.folder(1).exists());
        assert!(open_reviews(&f).await.is_empty());
    }

    /// The denial: an agent can outlast the watching of its repo.
    #[tokio::test]
    async fn an_unwatched_repos_worktree_with_an_agent_in_it_is_not_removed() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let _held = hold(&f, 1).await.expect("holds");
        f.worktrees.store.unwatch_repo(f.repo).await.unwrap();

        let err = remove(&f, 1).await.expect_err("refused");

        assert_eq!(err.kind, "agent_running");
        assert!(f.folder(1).exists());
    }

    async fn disk_use(f: &Fixture, number: u64) -> Result<u64, CommandError> {
        f.worktrees
            .disk_use("github.com", "octocat", "Hello-World", number)
            .await
    }

    /// Measuring takes no lock: a remove queued behind it would hold up every
    /// diff.
    #[tokio::test]
    async fn disk_use_is_measured_without_waiting() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let empty = disk_use(&f, 1).await.expect("measures");
        std::fs::write(f.folder(1).join("big"), vec![1; 1_000_000]).expect("write");
        let _evicting = f.worktrees.in_use.write().await;

        let used = disk_use(&f, 1).await.expect("measures");

        let grown = used - empty;
        assert!((1_000_000..1_100_000).contains(&grown), "{grown}");
    }

    #[tokio::test]
    async fn disk_use_of_a_folder_that_is_a_link_is_refused() {
        let f = Fixture::new().await;
        f.open(1).await.expect("opens");
        let mine = f.marker("mine");
        std::fs::rename(f.folder(1), &mine).expect("move away");
        std::os::unix::fs::symlink(&mine, f.folder(1)).expect("symlink");

        assert_eq!(disk_use(&f, 1).await.unwrap_err().kind, "outside_worktrees");
    }
}
