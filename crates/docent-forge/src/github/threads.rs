//! A PR's review threads: one GraphQL query. Sides and subjects are matched
//! as strings, and a thread Docent can't read is skipped, so a value GitHub
//! adds later can't fail the whole response.

use serde::Deserialize;

use super::overview::{Actor, Lenient, login, query_pull};
use super::{ApiError, RepoName};
use crate::{DiffSide, Host, PullThreads, ReviewThread, ThreadComment, ThreadSubject, Token};

/// The query. It fetches the first 100 threads and the first 100 comments in
/// each, GitHub's limit per connection.
const QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
    repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
    reviewThreads(first: 100) { pageInfo { hasNextPage } nodes { \
        path diffSide line startLine originalLine subjectType isResolved \
        comments(first: 100) { nodes { fullDatabaseId author { login } body createdAt diffHunk } } } } } } }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    review_threads: Threads,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Threads {
    page_info: PageInfo,
    nodes: Vec<Lenient<ThreadNode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ThreadNode {
    path: String,
    diff_side: String,
    line: Option<u32>,
    start_line: Option<u32>,
    original_line: Option<u32>,
    /// Missing on GitHub Enterprise versions older than file comments.
    subject_type: Option<String>,
    is_resolved: bool,
    comments: Comments,
}

#[derive(Deserialize)]
struct Comments {
    nodes: Vec<CommentNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentNode {
    /// A `BigInt`, which GitHub sends as a string.
    full_database_id: Option<String>,
    author: Option<Actor>,
    body: String,
    created_at: String,
    diff_hunk: String,
}

impl ThreadNode {
    /// The thread, or `None` when it has no comments left to show.
    fn into_thread(self) -> Option<ReviewThread> {
        let first = self.comments.nodes.first()?;
        let diff_hunk = first.diff_hunk.clone();
        let reply_to = first.full_database_id.as_deref().and_then(|id| id.parse().ok());
        Some(ReviewThread {
            reply_to,
            path: self.path,
            side: match self.diff_side.as_str() {
                "LEFT" => DiffSide::Left,
                _ => DiffSide::Right,
            },
            line: self.line,
            start_line: self.start_line,
            original_line: self.original_line,
            subject: match self.subject_type.as_deref() {
                Some("FILE") => ThreadSubject::File,
                _ => ThreadSubject::Line,
            },
            resolved: self.is_resolved,
            diff_hunk,
            comments: self
                .comments
                .nodes
                .into_iter()
                .map(|comment| ThreadComment {
                    author: login(comment.author),
                    body: comment.body,
                    at: comment.created_at,
                })
                .collect(),
        })
    }
}

/// The review threads on PR `number` in `repo`.
pub(crate) async fn review_threads(
    host: &Host,
    api_base: &str,
    token: &Token,
    repo: &RepoName,
    number: u64,
) -> Result<PullThreads, ApiError> {
    let pull = query_pull::<PullNode>(host, api_base, token, QUERY, repo, number).await?;
    Ok(PullThreads {
        threads: pull
            .review_threads
            .nodes
            .into_iter()
            .filter_map(Lenient::known)
            .filter_map(ThreadNode::into_thread)
            .collect(),
        truncated: pull.review_threads.page_info.has_next_page,
    })
}
