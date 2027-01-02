//! PR worktrees (PLAN §5.7): a PR's head, fetched into `refs/docent/*` and
//! checked out in detached HEAD in a folder Docent owns, and removed
//! again along with its pins.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::changed_files::is_full_sha;
use crate::runner::{NETWORK_TIMEOUT, NO_REPO_COMMANDS, TIMEOUT};
use crate::worktrees_root::{PrWorktreePath, resolve};
use crate::{Git, GitError};

/// Long enough to delete a very large worktree.
const REMOVE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// A PR's worktree, checked out at its head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrWorktree {
    pub path: PathBuf,
    pub head_sha: String,
}

impl Git {
    /// Fetches the head of `dest`'s PR from `remote` of `clone` and checks it
    /// out in detached HEAD at `dest`.
    pub async fn open_pr_worktree(
        &self,
        clone: &Path,
        remote: &str,
        dest: &PrWorktreePath,
    ) -> Result<PrWorktree, GitError> {
        let sha = self.fetch_pr_head(clone, remote, dest).await?;
        self.check_out_pr(clone, dest, &sha).await
    }

    /// Fetches the head of `dest`'s PR from `remote` of `clone`, and returns
    /// it. Leaves the PR's worktree, if it has one, at the commit it is at.
    pub async fn fetch_pr_head(
        &self,
        clone: &Path,
        remote: &str,
        dest: &PrWorktreePath,
    ) -> Result<String, GitError> {
        dest.check_inside()?;
        // A checkout there would fail, so don't fetch for one.
        utf8(dest.path())?;
        let number = dest.number();
        let head_ref = format!("{}head", pull_refs(remote, number));
        let refspec = format!("+refs/pull/{number}/head:{head_ref}");
        self.fetch_into(clone, remote, &refspec).await?;
        let sha = self
            .run_hardened(
                clone,
                &["rev-parse", "--verify", &format!("{head_ref}^{{commit}}")],
                TIMEOUT,
            )
            .await?
            .trim()
            .to_string();
        // Pin this head under its own name, so it stays reachable for
        // interdiffs after the PR is force-pushed.
        let pin = format!("{}{sha}", pull_refs(remote, number));
        self.run_hardened(clone, &["update-ref", &pin, &sha], TIMEOUT)
            .await?;
        Ok(sha)
    }

    /// The commit the worktree at `dest` is at, or `None` if `clone` has no
    /// worktree there.
    pub async fn worktree_head(
        &self,
        clone: &Path,
        dest: &PrWorktreePath,
    ) -> Result<Option<String>, GitError> {
        let worktree = match self.checked_worktree(clone, dest).await {
            Ok(worktree) => worktree,
            Err(GitError::WorktreeMissing(_)) => return Ok(None),
            Err(err) => return Err(err),
        };
        let head = ["rev-parse", "--verify", "HEAD^{commit}"];
        let head = self.run_hardened(worktree, &head, TIMEOUT).await?;
        Ok(Some(head.trim().to_string()))
    }

    /// Checks out `sha`, as [`Git::fetch_pr_head`] returned it, in detached
    /// HEAD at `dest`.
    pub async fn check_out_pr(
        &self,
        clone: &Path,
        dest: &PrWorktreePath,
        sha: &str,
    ) -> Result<PrWorktree, GitError> {
        if !is_full_sha(sha) {
            return Err(GitError::InvalidSha(sha.to_string()));
        }
        // Again, since the fetch can take minutes.
        dest.check_inside()?;
        let dest_str = utf8(dest.path())?;
        if self.is_worktree_of(clone, dest.path()).await? {
            // The worktree is Docent's and read-only, so `--force` throws away
            // anything written there rather than refusing to move.
            self.run_hardened(
                dest.path(),
                &["checkout", "--quiet", "--detach", "--force", sha],
                TIMEOUT,
            )
            .await?;
        } else {
            // A folder git doesn't list (say, from a crash mid-create) would
            // make `worktree add` fail with "already exists".
            dest.clear_stray()?;
            // `--force` re-adds a worktree whose folder was deleted but whose
            // registration remains.
            self.run_hardened(
                clone,
                &[
                    "worktree", "add", "--quiet", "--force", "--detach", dest_str, sha,
                ],
                TIMEOUT,
            )
            .await?;
        }
        Ok(PrWorktree {
            path: dest.path().to_path_buf(),
            head_sha: sha.to_string(),
        })
    }

    /// Removes the worktree at `dest` and its PR's
    /// `refs/docent/<remote>/pull/<number>/*` pins, for a PR that is done.
    pub async fn remove_pr_worktree(
        &self,
        clone: &Path,
        remote: &str,
        dest: &PrWorktreePath,
    ) -> Result<(), GitError> {
        self.evict_pr_worktree(clone, dest).await?;
        if !self.is_repo(clone).await? {
            return Ok(());
        }
        // The trailing slash matches whole path components, so PR 7's pins
        // never include PR 70's.
        let pins = pull_refs(remote, dest.number());
        let refs = self
            .run_hardened(
                clone,
                &["for-each-ref", "--format=%(refname)", &pins],
                TIMEOUT,
            )
            .await?;
        for name in refs.lines() {
            self.run_hardened(clone, &["update-ref", "-d", name], TIMEOUT)
                .await?;
        }
        Ok(())
    }

    /// Fetches `refspec` from `remote`, writing only the ref it names.
    pub(crate) async fn fetch_into(
        &self,
        repo: &Path,
        remote: &str,
        refspec: &str,
    ) -> Result<(), GitError> {
        let args = [
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            // An empty refmap stops the remote's configured refspecs (say,
            // `refs/pull/*` into `refs/remotes/`) updating the user's refs.
            "--refmap=",
            "--end-of-options",
            remote,
            refspec,
        ];
        self.run_hardened(repo, &args, NETWORK_TIMEOUT).await?;
        Ok(())
    }

    /// Removes the worktree at `dest` to free its space. Its PR's pins stay,
    /// so old heads are still there for interdiffs (PLAN §5.7).
    pub async fn evict_pr_worktree(
        &self,
        clone: &Path,
        dest: &PrWorktreePath,
    ) -> Result<(), GitError> {
        dest.check_inside()?;
        let dest_str = utf8(dest.path())?;
        // A deleted clone took its registration and pins with it. A moved one
        // keeps them where Docent can't find them, but the disk space is freed.
        if !self.is_repo(clone).await? || !self.lists_worktree(clone, dest.path()).await? {
            return dest.clear_stray();
        }
        // `--force` twice: the worktree is Docent's, so anything written there
        // goes with it, even if a crash left it locked.
        let remove = ["worktree", "remove", "--force", "--force", dest_str];
        if self
            .run_hardened(clone, &remove, REMOVE_TIMEOUT)
            .await
            .is_err()
        {
            // git won't remove a damaged worktree, but it will drop the
            // registration of one whose folder is gone.
            dest.clear_stray()?;
            self.run_hardened(clone, &remove, TIMEOUT).await?;
        }
        Ok(())
    }

    /// Whether `clone` is still there and still a git repo.
    async fn is_repo(&self, clone: &Path) -> Result<bool, GitError> {
        let exists = clone
            .try_exists()
            .map_err(|err| GitError::Failed(format!("{}: {err}", clone.display())))?;
        if !exists {
            return Ok(false);
        }
        match self
            .run_hardened(clone, &["rev-parse", "--git-dir"], TIMEOUT)
            .await
        {
            Ok(_) => Ok(true),
            Err(GitError::Failed(why)) if why.contains("not a git repository") => Ok(false),
            Err(err) => Err(err),
        }
    }

    /// Runs `git <args>` with [`NO_REPO_COMMANDS`] in front.
    pub(crate) async fn run_hardened(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<String, GitError> {
        self.run_for(cwd, &hardened(args), timeout).await
    }

    /// Like [`Git::run_hardened`], for output that may not be UTF-8.
    pub(crate) async fn run_hardened_bytes(
        &self,
        cwd: &Path,
        args: &[&str],
        timeout: Duration,
    ) -> Result<Vec<u8>, GitError> {
        self.run_bytes_for(cwd, &hardened(args), timeout).await
    }

    /// Whether `dest` is an existing worktree folder of `clone`.
    pub(crate) async fn is_worktree_of(&self, clone: &Path, dest: &Path) -> Result<bool, GitError> {
        Ok(dest.is_dir() && self.lists_worktree(clone, dest).await?)
    }

    /// Whether `clone` lists a worktree at `dest`, even one whose folder is
    /// gone.
    async fn lists_worktree(&self, clone: &Path, dest: &Path) -> Result<bool, GitError> {
        let Some(dest) = resolve(dest) else {
            return Ok(false);
        };
        let list = self
            .run_hardened(clone, &["worktree", "list", "--porcelain"], TIMEOUT)
            .await?;
        Ok(list
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .any(|path| resolve(Path::new(path)).is_some_and(|p| p == dest)))
    }
}

/// `args` with [`NO_REPO_COMMANDS`] in front.
fn hardened<'a>(args: &[&'a str]) -> Vec<&'a str> {
    NO_REPO_COMMANDS.iter().chain(args).copied().collect()
}

/// The folder of refs Docent keeps for PR `number` of `remote`, with its
/// trailing slash.
pub(crate) fn pull_refs(remote: &str, number: u64) -> String {
    format!("refs/docent/{remote}/pull/{number}/")
}

/// `path` as a `&str`, since git's arguments here must be UTF-8.
fn utf8(path: &Path) -> Result<&str, GitError> {
    path.to_str()
        .ok_or_else(|| GitError::InvalidPath(path.display().to_string()))
}
