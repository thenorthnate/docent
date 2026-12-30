//! A PR's review threads: one GraphQL query, and REST calls to start one and
//! to reply to one. Sides and subjects are matched as strings, and a thread
//! Docent can't read is skipped, so a value GitHub adds later can't fail the
//! whole response.

use octocrab::service::middleware::retry::RetryConfig;
use serde::Deserialize;

use super::overview::{Actor, Lenient, login, query_pull};
use super::submit::{names_pending_review, side_name};
use super::{ApiError, RepoName, api_error, client_retrying, post};
use crate::{
    CommentPlace, DiffSide, Host, NewReviewComment, PullThreads, ReviewThread, ThreadComment,
    ThreadSubject, Token,
};

/// The query. It fetches the first 100 threads and the first 100 comments in
/// each, GitHub's limit per connection.
const QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
    repository(owner: $owner, name: $name) { pullRequest(number: $number) { headRefOid \
    reviewThreads(first: 100) { pageInfo { hasNextPage } nodes { \
        path diffSide line startLine originalLine subjectType isResolved \
        comments(first: 100) { nodes { fullDatabaseId author { login } body createdAt diffHunk } } } } } } }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    head_ref_oid: String,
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
        head_sha: pull.head_ref_oid,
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

/// A comment on lines or a file, as the REST API takes it.
#[derive(serde::Serialize)]
struct CommentBody<'a> {
    path: &'a str,
    body: &'a str,
    commit_id: &'a str,
    #[serde(flatten)]
    place: PlaceBody,
}

#[derive(serde::Serialize)]
#[serde(untagged)]
enum PlaceBody {
    File {
        subject_type: &'static str,
    },
    Line {
        side: &'static str,
        line: u64,
    },
    Range {
        start_side: &'static str,
        start_line: u64,
        side: &'static str,
        line: u64,
    },
}

impl From<CommentPlace> for PlaceBody {
    fn from(place: CommentPlace) -> Self {
        let CommentPlace::Lines { side, start, end } = place else {
            return Self::File {
                subject_type: "file",
            };
        };
        let side = side_name(side);
        if start == end {
            Self::Line { side, line: end }
        } else {
            Self::Range {
                start_side: side,
                start_line: start,
                side,
                line: end,
            }
        }
    }
}

/// A comment as the REST API returns it. Only what a thread can't do without
/// is required: by the time this is read, the comment is posted.
#[derive(Deserialize)]
struct PostedComment {
    id: u64,
    user: Option<Actor>,
    body: String,
    created_at: String,
    line: Option<u32>,
    start_line: Option<u32>,
    original_line: Option<u32>,
    #[serde(default)]
    diff_hunk: String,
}

impl PostedComment {
    /// The thread this comment starts, having been sent as `sent`.
    fn into_thread(self, sent: &NewReviewComment) -> ReviewThread {
        let (side, subject) = match sent.place {
            CommentPlace::File => (DiffSide::Right, ThreadSubject::File),
            CommentPlace::Lines { side, .. } => (side, ThreadSubject::Line),
        };
        let on_lines = subject == ThreadSubject::Line;
        ReviewThread {
            reply_to: Some(self.id),
            path: sent.path.clone(),
            side,
            line: self.line.filter(|_| on_lines),
            start_line: self.start_line.filter(|_| on_lines),
            original_line: self.original_line.filter(|_| on_lines),
            subject,
            resolved: false,
            diff_hunk: self.diff_hunk,
            comments: vec![ThreadComment {
                author: login(self.user),
                body: self.body,
                at: self.created_at,
            }],
        }
    }
}

/// Whether GitHub refused a comment because you have a pending review on the
/// PR. Its message is only matched, never passed on.
fn is_pending_review(err: &octocrab::Error) -> bool {
    let octocrab::Error::GitHub { source, .. } = err else {
        return false;
    };
    let details = source.errors.iter().flatten().map(ToString::to_string);
    source.status_code.as_u16() == 422
        && details
            .chain([source.message.clone()])
            .any(|text| names_pending_review(&text))
}

/// Posts `comment` on PR `number` in `repo`, written at the head
/// `commit_sha`, and returns the thread it starts, or `None` if GitHub refused
/// it because you have a pending review there. GitHub may have posted it even
/// when it answers with an error, so it's never sent again.
pub(crate) async fn post_comment(
    host: &Host,
    api_base: &str,
    token: &Token,
    repo: &RepoName,
    number: u64,
    commit_sha: &str,
    comment: &NewReviewComment,
) -> Result<Option<ReviewThread>, ApiError> {
    let path = format!(
        "/repos/{}/{}/pulls/{number}/comments",
        repo.owner(),
        repo.name()
    );
    let body = CommentBody {
        path: &comment.path,
        body: &comment.body,
        commit_id: commit_sha,
        place: comment.place.into(),
    };
    let client =
        client_retrying(host, api_base, token, RetryConfig::None).map_err(ApiError::Connect)?;
    match client.post::<_, PostedComment>(path, Some(&body)).await {
        Ok(posted) => Ok(Some(posted.into_thread(comment))),
        Err(err) if is_pending_review(&err) => Ok(None),
        Err(err) => Err(api_error(host, err)),
    }
}
