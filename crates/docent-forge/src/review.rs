//! A review to submit: the user's pending comments, sent together with a
//! verdict and an optional summary (PLAN §5.8).

use crate::DiffSide;

/// What the review says about the PR as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewEvent {
    Comment,
    Approve,
    RequestChanges,
}

/// A review of a PR, as the user submits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReview {
    /// The head the comments' lines were read at.
    pub commit_sha: String,
    pub event: ReviewEvent,
    /// The summary, or `None` for none.
    pub body: Option<String>,
    pub comments: Vec<NewReviewComment>,
}

/// One comment in a [`NewReview`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReviewComment {
    pub path: String,
    /// Markdown.
    pub body: String,
    pub place: CommentPlace,
}

/// Where a comment sits in its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentPlace {
    /// On the file as a whole.
    File,
    /// On lines `start..=end` of one side, counting from 1.
    Lines {
        side: DiffSide,
        start: u64,
        end: u64,
    },
}
