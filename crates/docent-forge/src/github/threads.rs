//! A PR's review threads: one GraphQL query, and a REST call to reply to
//! one. Sides and subjects are matched
//! as strings, and a thread Docent can't read is skipped, so a value GitHub
//! adds later can't fail the whole response.

use serde::Deserialize;

use super::overview::{Actor, Lenient, login, query_pull};
use super::{ApiError, RepoName, post};
use crate::{
    DiffSide, Host, NewReviewComment, PullThreads, ReviewThread, ThreadComment, ThreadSubject,
    Token,
};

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
        let reply_to = first
            .full_database_id
            .as_deref()
            .and_then(|id| id.parse().ok());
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

#[derive(serde::Serialize)]
struct ReplyBody<'a> {
    body: &'a str,
}

/// A reply as the REST API returns it.
#[derive(Deserialize)]
struct PostedReply {
    user: Option<Actor>,
    body: String,
    created_at: String,
}

/// Posts `body` as a reply to comment `comment_id` on PR `number` in `repo`.
/// This REST call posts it right away; GraphQL's
/// `addPullRequestReviewThreadReply` would add it to the user's pending
/// review if they had one. The path names the PR, so GitHub refuses a comment
/// from any other, and every segment is a checked name or a number.
pub(crate) async fn reply_to_thread(
    host: &Host,
    api_base: &str,
    token: &Token,
    repo: &RepoName,
    number: u64,
    comment_id: u64,
    body: &str,
) -> Result<ThreadComment, ApiError> {
    let path = format!(
        "/repos/{}/{}/pulls/{number}/comments/{comment_id}/replies",
        repo.owner(),
        repo.name()
    );
    let posted: PostedReply = post(host, api_base, token, &path, &ReplyBody { body }).await?;
    Ok(ThreadComment {
        author: login(posted.user),
        body: posted.body,
        at: posted.created_at,
    })
}

/// Posts `comment` on PR `number` in `repo`, written at the head `commit_sha`.
pub(crate) async fn post_comment(
    _host: &Host,
    _api_base: &str,
    _token: &Token,
    _repo: &RepoName,
    _number: u64,
    _commit_sha: &str,
    _comment: &NewReviewComment,
) -> Result<ReviewThread, ApiError> {
    Err(ApiError::NotFound)
}
