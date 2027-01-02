//! A PR's review threads, for showing them in the diff. Every string here
//! came from the forge, so the UI treats it as untrusted.

/// The review threads on a PR, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct PullThreads {
    /// The PR's head when they were fetched, which the forge counts their
    /// lines at. A worktree can be behind it.
    pub head_sha: String,
    pub threads: Vec<ReviewThread>,
    /// There are more threads than Docent fetched.
    pub truncated: bool,
}

/// A conversation on a line, a range of lines or a whole file.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ReviewThread {
    /// The first comment's ID, which a reply goes under, or `None` when the
    /// forge didn't give one, so the thread can't be replied to.
    pub reply_to: Option<u64>,
    /// The file's path in the PR's head, as the forge gives it.
    pub path: String,
    /// The side of the diff its lines are on: the base or the head.
    pub side: DiffSide,
    /// The line it's on in the current diff, counted from 1, or `None` when
    /// the forge no longer places it (it's outdated) or it's on the file.
    pub line: Option<u32>,
    /// The first line of a range comment, or `None` for one line.
    pub start_line: Option<u32>,
    /// The line it was written on, in the diff it was written against.
    pub original_line: Option<u32>,
    pub subject: ThreadSubject,
    pub resolved: bool,
    /// The first comment's diff hunk, which ends at the line it was written
    /// on; empty for a file comment.
    pub diff_hunk: String,
    /// Oldest first.
    pub comments: Vec<ThreadComment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffSide {
    /// The base: deleted and unchanged lines.
    Left,
    /// The head: added and unchanged lines.
    Right,
}

/// What a thread is attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadSubject {
    Line,
    File,
}

/// One comment in a thread.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ThreadComment {
    /// The author's login, or `ghost` for a deleted account.
    pub author: String,
    /// Markdown.
    pub body: String,
    /// When it was written, as the forge's RFC 3339 timestamp.
    pub at: String,
}
