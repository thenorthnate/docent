//! Submitting a review: a query for the PR's ID and whether you already have
//! a pending review on it, then one `addPullRequestReview` mutation. GraphQL,
//! because REST's create-review can't carry file comments.

use serde::Deserialize;
use serde::de::IgnoredAny;

use super::overview::query_pull;
use super::{ApiError, RepoName, graphql_base, post};
use crate::{CommentPlace, DiffSide, Host, NewReview, ReviewEvent, Token};

/// GitHub shows a pending review to its author only, so any here is yours.
const PULL_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
    repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
    id reviews(states: PENDING) { totalCount } } } }";

const MUTATION: &str = "mutation($input: AddPullRequestReviewInput!) { \
    addPullRequestReview(input: $input) { pullRequestReview { id } } }";

/// How GitHub took a review.
pub(crate) enum Submitted {
    Accepted,
    /// You already have a pending review on the PR, which GitHub allows one of.
    PendingReview,
    /// Refused for another reason, which GitHub's message (not passed on) gives.
    Rejected,
}

#[derive(Deserialize)]
struct PullNode {
    id: String,
    reviews: Count,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: u64,
}

#[derive(serde::Serialize)]
struct Request<'a> {
    query: &'static str,
    variables: Variables<'a>,
}

#[derive(serde::Serialize)]
struct Variables<'a> {
    input: Input<'a>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Input<'a> {
    pull_request_id: &'a str,
    #[serde(rename = "commitOID")]
    commit_oid: &'a str,
    event: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a str>,
    threads: Vec<Thread<'a>>,
}

/// A `DraftPullRequestReviewThread`. A line thread leaves out `subjectType`,
/// which GitHub Enterprise versions older than file comments don't know.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Thread<'a> {
    path: &'a str,
    body: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    side: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_side: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_line: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject_type: Option<&'static str>,
}

#[derive(Deserialize)]
struct Response {
    data: Option<Data>,
    #[serde(default)]
    errors: Vec<GraphqlError>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    add_pull_request_review: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct GraphqlError {
    #[serde(default)]
    message: String,
}

fn event_name(event: ReviewEvent) -> &'static str {
    match event {
        ReviewEvent::Comment => "COMMENT",
        ReviewEvent::Approve => "APPROVE",
        ReviewEvent::RequestChanges => "REQUEST_CHANGES",
    }
}

fn side_name(side: DiffSide) -> &'static str {
    match side {
        DiffSide::Left => "LEFT",
        DiffSide::Right => "RIGHT",
    }
}

fn thread<'a>(path: &'a str, body: &'a str, place: CommentPlace) -> Thread<'a> {
    let mut thread = Thread {
        path,
        body,
        side: None,
        line: None,
        start_side: None,
        start_line: None,
        subject_type: None,
    };
    match place {
        CommentPlace::File => thread.subject_type = Some("FILE"),
        CommentPlace::Lines { side, start, end } => {
            thread.side = Some(side_name(side));
            thread.line = Some(end);
            if start != end {
                thread.start_side = Some(side_name(side));
                thread.start_line = Some(start);
            }
        }
    }
    thread
}

/// Submits `review` on PR `number` in `repo`. Nothing is sent if you already
/// have a pending review there.
pub(crate) async fn submit_review(
    host: &Host,
    api_base: &str,
    token: &Token,
    repo: &RepoName,
    number: u64,
    review: &NewReview,
) -> Result<Submitted, ApiError> {
    let pull = query_pull::<PullNode>(host, api_base, token, PULL_QUERY, repo, number).await?;
    if pull.reviews.total_count > 0 {
        return Ok(Submitted::PendingReview);
    }
    let request = Request {
        query: MUTATION,
        variables: Variables {
            input: Input {
                pull_request_id: &pull.id,
                commit_oid: &review.commit_sha,
                event: event_name(review.event),
                body: review.body.as_deref(),
                threads: review
                    .comments
                    .iter()
                    .map(|comment| thread(&comment.path, &comment.body, comment.place))
                    .collect(),
            },
        },
    };
    let response: Response =
        post(host, graphql_base(api_base), token, "/graphql", &request).await?;
    let added = response
        .data
        .is_some_and(|data| data.add_pull_request_review.is_some());
    if added && response.errors.is_empty() {
        return Ok(Submitted::Accepted);
    }
    // One started on the web since the check. The message is only matched,
    // never shown.
    let pending = response
        .errors
        .iter()
        .any(|err| err.message.to_ascii_lowercase().contains("pending review"));
    Ok(if pending {
        Submitted::PendingReview
    } else {
        Submitted::Rejected
    })
}
