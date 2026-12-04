//! The blocks moved across a whole PR, for the viewer (PLAN §5.14).

use std::path::Path;

use crate::{
    DiffOptions, FileDiff, FileSides, Git, GitError, LineRange, MoveKind, PrWorktreePath,
    pr_moved_blocks,
};

/// One end of a moved block: the changed file, by its `path` in
/// [`Git::changed_files`]'s listing, and its lines on the side the block
/// left (for the old end) or arrived on (for the new end). The path came
/// from the PR, so it's untrusted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct MoveEnd {
    pub path: String,
    #[serde(flatten)]
    pub range: LineRange,
}

/// A block moved within or between a PR's files.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PrMovedBlock {
    pub old: MoveEnd,
    pub new: MoveEnd,
    pub kind: MoveKind,
}

impl Git {
    /// The blocks moved within and between the files that change from the
    /// merge base of `base_sha` to `head_sha`, read in `clone`'s open
    /// worktree at `dest`. Lines count in each file's diff with the default
    /// [`DiffOptions`]; binary and too-large files have none.
    pub async fn pr_moved_blocks(
        &self,
        clone: &Path,
        remote: &str,
        dest: &PrWorktreePath,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<Vec<PrMovedBlock>, GitError> {
        let listed = self
            .changed_files(clone, remote, dest, base_sha, head_sha)
            .await?;
        let mut paths = Vec::new();
        let mut texts = Vec::new();
        for file in listed {
            let diff = self
                .file_diff(
                    clone,
                    dest,
                    file.old_blob.as_deref(),
                    file.new_blob.as_deref(),
                    DiffOptions::default(),
                )
                .await?;
            if let FileDiff::Text { old, new, hunks } = diff {
                paths.push(file.path);
                texts.push((old, new, hunks));
            }
        }
        let files: Vec<FileSides> = texts
            .iter()
            .map(|(old, new, hunks)| FileSides { old, new, hunks })
            .collect();
        let end = |file: usize, range| MoveEnd {
            path: paths[file].clone(),
            range,
        };
        Ok(pr_moved_blocks(&files)
            .into_iter()
            .map(|moved| PrMovedBlock {
                old: end(moved.old_file, moved.old),
                new: end(moved.new_file, moved.new),
                kind: moved.kind,
            })
            .collect())
    }
}
