//! Explain's finished answers (PLAN §5.5), kept so none is asked for twice.

use crate::{LineChange, ProfileId, RepoId, Side, Store, StoreError, pr_number};

/// What an answer was asked with. It counts as current only while all of it
/// is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerScope<'a> {
    pub repo: RepoId,
    pub number: u64,
    pub base_sha: &'a str,
    pub head_sha: &'a str,
    pub profile: ProfileId,
    /// The lens's instructions.
    pub prompt: &'a str,
}

/// A finished answer, and what it's about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplainAnswer {
    pub path: String,
    pub hunk: LineChange,
    /// The line asked about; `None` for the whole hunk.
    pub line: Option<(Side, u64)>,
    /// Empty when the hunk was just to be explained.
    pub question: String,
    /// Markdown from the agent, so untrusted.
    pub answer: String,
}

impl Store {
    /// Keeps `answer`, in place of the last one to the same question about
    /// the same line or hunk. A PR with no worktree on record closed while the
    /// agent ran, so its answer is dropped: nothing would remove it later.
    pub async fn keep_answer(
        &self,
        scope: &AnswerScope<'_>,
        answer: &ExplainAnswer,
    ) -> Result<(), StoreError> {
        todo!()
    }

    /// The answers kept for exactly `scope`, in the order first asked.
    pub async fn answers(&self, scope: &AnswerScope<'_>) -> Result<Vec<ExplainAnswer>, StoreError> {
        todo!()
    }
}
