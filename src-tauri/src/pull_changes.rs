//! What a PR changes, read from its open worktree for what Docent tells an
//! agent about the whole PR (PLAN §5.5).

use docent_git::ChangedFile;

use crate::changed_files::{PullRange, pr_worktree};
use crate::command_error::CommandError;
use crate::worktrees::Worktrees;

/// The most of the diff that goes in a prompt. A PR within the limits for
/// summarizing by itself is rarely half of this.
pub const MAX_DIFF_BYTES: usize = 256 * 1024;

/// A file with more changed lines than this has its diff left out.
const MAX_FILE_LINES: u64 = 5000;

/// A file the PR changes, and whether anyone wrote it by hand.
pub struct PullFile {
    pub file: ChangedFile,
    /// A lockfile or generated.
    pub generated: bool,
}

/// Why a file's changes aren't in the diff an agent is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftOut {
    /// A lockfile or generated.
    Generated,
    Binary,
    /// It has too many changed lines.
    TooLarge,
    /// The diff was full.
    NoRoom,
    /// Its name isn't UTF-8, so git can't be asked for its patch.
    UnreadableName,
}

/// A file whose changes an agent wasn't given.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LeftOutFile {
    pub path: String,
    pub why: LeftOut,
}

impl PullFile {
    /// Git doesn't count a binary file's.
    pub fn changed_lines(&self) -> u64 {
        let lines = self.file.lines;
        lines.map_or(0, |lines| lines.added + lines.deleted)
    }

    /// Why its patch never goes in a prompt, or `None` if it may.
    pub fn left_out(&self) -> Option<LeftOut> {
        if self.generated {
            Some(LeftOut::Generated)
        } else if self.file.lines.is_none() {
            Some(LeftOut::Binary)
        } else {
            (self.changed_lines() > MAX_FILE_LINES).then_some(LeftOut::TooLarge)
        }
    }
}

/// The commit the PR's changes start from.
pub async fn merge_base(worktrees: &Worktrees, range: &PullRange) -> Result<String, CommandError> {
    let Worktrees {
        store, git, root, ..
    } = worktrees;
    let read = async {
        let (clone, dest) = pr_worktree(store, git, root, range).await?;
        let (base, head) = (&range.base_sha, &range.head_sha);
        let found = git.merge_base(&clone.path, &clone.remote, &dest, base, head);
        Ok(found.await?)
    };
    worktrees.reading(read).await
}

/// The files the PR changes, each marked if it's generated.
pub async fn files(
    worktrees: &Worktrees,
    range: &PullRange,
) -> Result<Vec<PullFile>, CommandError> {
    let Worktrees {
        store, git, root, ..
    } = worktrees;
    let read = async {
        let (clone, dest) = pr_worktree(store, git, root, range).await?;
        let (base, head) = (&range.base_sha, &range.head_sha);
        let files = git
            .changed_files(&clone.path, &clone.remote, &dest, base, head)
            .await?;
        let generated = git.generated(&clone.path, &dest, &files).await?;
        let marked = files.into_iter().zip(generated);
        Ok(marked
            .map(|(file, generated)| PullFile { file, generated })
            .collect())
    };
    worktrees.reading(read).await
}

/// How `file` changes in the PR, as a unified diff. Holds the worktrees for
/// this file only, so that an agent that is starting needn't wait while the
/// whole PR is read.
pub async fn patch(
    worktrees: &Worktrees,
    range: &PullRange,
    merge_base: &str,
    file: &ChangedFile,
) -> Result<String, CommandError> {
    let Worktrees {
        store,
        git,
        root,
        in_use,
        ..
    } = worktrees;
    let _reading = in_use.read().await;
    // Looked up each time, as it may have been removed since the last.
    let (clone, dest) = pr_worktree(store, git, root, range).await?;
    let patch = git.file_patch(&clone.path, &dest, merge_base, &range.head_sha, file);
    Ok(patch.await?)
}
