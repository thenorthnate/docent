//! Submitting a review over GraphQL: a query for the PR's ID and whether you
//! already have a pending review on it, then the review.
//!
//! `addPullRequestReview` sends a review of line comments in one step, but it
//! can't carry file comments, and neither can REST. Only
//! `addPullRequestReviewThread` takes those, on a pending review. So a review
//! with any is started as pending, filled, then submitted.

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Serialize};

use super::overview::query_pull;
use super::{ApiError, RepoName, graphql_base, post};
use crate::{CommentPlace, DiffSide, Host, NewReview, NewReviewComment, ReviewEvent, Token};

/// GitHub shows a pending review to its author only, so any here is yours.
const PULL_QUERY: &str = "query($owner: String!, $name: String!, $number: Int!) { \
    repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
    id reviews(states: PENDING) { totalCount } } } }";

const ADD_REVIEW: &str = "mutation($input: AddPullRequestReviewInput!) { \
    addPullRequestReview(input: $input) { pullRequestReview { id } } }";

const ADD_THREAD: &str = "mutation($input: AddPullRequestReviewThreadInput!) { \
    addPullRequestReviewThread(input: $input) { thread { id } } }";

const SUBMIT_REVIEW: &str = "mutation($input: SubmitPullRequestReviewInput!) { \
    submitPullRequestReview(input: $input) { pullRequestReview { id } } }";

const DELETE_REVIEW: &str = "mutation($input: DeletePullRequestReviewInput!) { \
    deletePullRequestReview(input: $input) { pullRequestReview { id } } }";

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

#[derive(Serialize)]
struct Request<'a, I> {
    query: &'static str,
    variables: Variables<'a, I>,
}

#[derive(Serialize)]
struct Variables<'a, I> {
    input: &'a I,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AddReview<'a> {
    pull_request_id: &'a str,
    #[serde(rename = "commitOID")]
    commit_oid: &'a str,
    /// Without one, the review stays pending.
    #[serde(skip_serializing_if = "Option::is_none")]
    event: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a str>,
    threads: Vec<LineThread<'a>>,
}

/// A `DraftPullRequestReviewThread`, which is always on lines.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LineThread<'a> {
    path: &'a str,
    body: &'a str,
    side: &'static str,
    line: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_side: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    start_line: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AddFileThread<'a> {
    pull_request_review_id: &'a str,
    path: &'a str,
    body: &'a str,
    subject_type: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SubmitReview<'a> {
    pull_request_review_id: &'a str,
    event: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    body: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeleteReview<'a> {
    pull_request_review_id: &'a str,
}

#[derive(Deserialize)]
#[serde(bound = "P: DeserializeOwned")]
struct Response<P> {
    data: Option<Data<P>>,
    #[serde(default)]
    errors: Vec<GraphqlError>,
}

/// The one mutation's payload, whichever it was.
#[derive(Deserialize)]
#[serde(bound = "P: DeserializeOwned")]
struct Data<P> {
    #[serde(
        alias = "addPullRequestReview",
        alias = "addPullRequestReviewThread",
        alias = "submitPullRequestReview",
        alias = "deletePullRequestReview"
    )]
    payload: Option<P>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewPayload {
    pull_request_review: Option<Node>,
}

#[derive(Deserialize)]
struct ThreadPayload {
    thread: Option<IgnoredAny>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
}

#[derive(Deserialize)]
struct GraphqlError {
    #[serde(default)]
    message: String,
}

/// Why a step of the review failed.
enum Failure {
    Refused(Submitted),
    Api(ApiError),
}

impl From<ApiError> for Failure {
    fn from(err: ApiError) -> Self {
        Self::Api(err)
    }
}

/// A side as GitHub names it.
pub(super) fn side_name(side: DiffSide) -> &'static str {
    match side {
        DiffSide::Left => "LEFT",
        DiffSide::Right => "RIGHT",
    }
}

/// Whether GitHub's error `message` says you already have a pending review.
pub(super) fn names_pending_review(message: &str) -> bool {
    message.to_ascii_lowercase().contains("pending review")
}

fn event_name(event: ReviewEvent) -> &'static str {
    match event {
        ReviewEvent::Comment => "COMMENT",
        ReviewEvent::Approve => "APPROVE",
        ReviewEvent::RequestChanges => "REQUEST_CHANGES",
    }
}

/// The comment as a thread on its lines, or `None` for one on the file.
fn line_thread(comment: &NewReviewComment) -> Option<LineThread<'_>> {
    let CommentPlace::Lines { side, start, end } = comment.place else {
        return None;
    };
    let side = side_name(side);
    let range = start != end;
    Some(LineThread {
        path: &comment.path,
        body: &comment.body,
        side,
        line: end,
        start_side: range.then_some(side),
        start_line: range.then_some(start),
    })
}

/// One host's GraphQL endpoint, for sending mutations.
struct Api<'a> {
    host: &'a Host,
    api_base: &'a str,
    token: &'a Token,
}

impl Api<'_> {
    /// Runs the `query` mutation on `input`. One GitHub answers with errors
    /// or nothing was refused; its message is only matched, never passed on.
    async fn mutate<P: DeserializeOwned>(
        &self,
        query: &'static str,
        input: &impl Serialize,
    ) -> Result<P, Failure> {
        let request = Request {
            query,
            variables: Variables { input },
        };
        let base = graphql_base(self.api_base);
        let response: Response<P> = post(self.host, base, self.token, "/graphql", &request).await?;
        if response.errors.is_empty()
            && let Some(payload) = response.data.and_then(|data| data.payload)
        {
            return Ok(payload);
        }
        // One started on the web since the check.
        let pending = response
            .errors
            .iter()
            .any(|err| names_pending_review(&err.message));
        Err(Failure::Refused(if pending {
            Submitted::PendingReview
        } else {
            Submitted::Rejected
        }))
    }

    /// Adds a review, and returns its ID.
    async fn add_review(&self, review: &AddReview<'_>) -> Result<String, Failure> {
        let added: ReviewPayload = self.mutate(ADD_REVIEW, review).await?;
        added
            .pull_request_review
            .map(|review| review.id)
            .ok_or(Failure::Refused(Submitted::Rejected))
    }

    /// Adds `review`'s file comments to your pending review `id`, then
    /// submits it.
    async fn finish(&self, id: &str, review: &NewReview) -> Result<(), Failure> {
        let on_files = review
            .comments
            .iter()
            .filter(|comment| comment.place == CommentPlace::File);
        for comment in on_files {
            let thread = AddFileThread {
                pull_request_review_id: id,
                path: &comment.path,
                body: &comment.body,
                subject_type: "FILE",
            };
            let added: ThreadPayload = self.mutate(ADD_THREAD, &thread).await?;
            if added.thread.is_none() {
                return Err(Failure::Refused(Submitted::Rejected));
            }
        }
        let submit = SubmitReview {
            pull_request_review_id: id,
            event: event_name(review.event),
            body: review.body.as_deref(),
        };
        let _: ReviewPayload = self.mutate(SUBMIT_REVIEW, &submit).await?;
        Ok(())
    }

    async fn submit(&self, pull: &str, review: &NewReview) -> Result<(), Failure> {
        let threads: Vec<_> = review.comments.iter().filter_map(line_thread).collect();
        let at_once = threads.len() == review.comments.len();
        let id = self
            .add_review(&AddReview {
                pull_request_id: pull,
                commit_oid: &review.commit_sha,
                event: at_once.then_some(event_name(review.event)),
                body: review.body.as_deref().filter(|_| at_once),
                threads,
            })
            .await?;
        if at_once {
            return Ok(());
        }
        let finished = self.finish(&id, review).await;
        if finished.is_err() {
            // Left there, it would block the next try. GitHub only deletes a
            // pending review, so one that did go out is safe, and if this
            // fails too, the next try says there is a pending review.
            let delete = DeleteReview {
                pull_request_review_id: &id,
            };
            let _ = self.mutate::<IgnoredAny>(DELETE_REVIEW, &delete).await;
        }
        finished
    }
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
    let api = Api {
        host,
        api_base,
        token,
    };
    match api.submit(&pull.id, review).await {
        Ok(()) => Ok(Submitted::Accepted),
        Err(Failure::Refused(refused)) => Ok(refused),
        Err(Failure::Api(err)) => Err(err),
    }
}
