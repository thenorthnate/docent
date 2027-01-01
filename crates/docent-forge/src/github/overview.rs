//! A PR's description, checks and timeline for the Overview tab: one
//! GraphQL query. States are matched as strings, so a value GitHub adds
//! later can't fail the whole response.

use serde::Deserialize;
use serde::de::{DeserializeOwned, IgnoredAny};

use super::{ApiError, RepoName, ci_status, graphql_base, post};
use crate::{
    Check, CheckState, ConnectError, Host, PullOverview, ReviewVerdict, SubmittedReview,
    TimelineItem, Token,
};

/// The query. It fetches up to 100 checks and the latest 100 timeline items,
/// GitHub's limit per connection: on a long PR, the newest reviews and
/// comments matter most. `mine` is the user's own latest reviews, however busy
/// the PR; 20, since each reply they make in a thread is one too.
const QUERY: &str = "query($owner: String!, $name: String!, $number: Int!, $login: String!) { \
    repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
    title body baseRefOid state isDraft author { login } \
    mine: reviews(author: $login, last: 20, states: [APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED]) { \
        nodes { state body submittedAt comments(first: 1) { nodes { replyTo { id } } } } } \
    commits(last: 1) { nodes { commit { statusCheckRollup { state contexts(first: 100) { nodes { \
        __typename ... on CheckRun { name status conclusion } ... on StatusContext { context state } } } } } } } \
    timelineItems(last: 100, itemTypes: [PULL_REQUEST_COMMIT, PULL_REQUEST_REVIEW, ISSUE_COMMENT]) { \
        pageInfo { hasPreviousPage } nodes { __typename \
        ... on PullRequestCommit { commit { oid messageHeadline committedDate author { name user { login } } } } \
        ... on PullRequestReview { author { login } state body submittedAt } \
        ... on IssueComment { author { login } body createdAt } } } } } }";

/// Shown for an author whose account was deleted, as GitHub does.
const GHOST: &str = "ghost";

#[derive(serde::Serialize)]
struct Request<'a> {
    query: &'static str,
    variables: Variables<'a>,
}

#[derive(serde::Serialize)]
struct Variables<'a> {
    owner: &'a str,
    name: &'a str,
    number: u64,
    /// Only for a query that takes `$login`.
    #[serde(skip_serializing_if = "Option::is_none")]
    login: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(bound = "P: DeserializeOwned")]
struct Response<P> {
    /// `null` when the whole query failed.
    data: Option<Data<P>>,
}

#[derive(Deserialize)]
#[serde(bound = "P: DeserializeOwned")]
struct Data<P> {
    /// `null` when the repo isn't there or the token can't see it.
    repository: Option<Repository<P>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", bound = "P: DeserializeOwned")]
struct Repository<P> {
    pull_request: Option<P>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    title: String,
    body: String,
    base_ref_oid: String,
    state: String,
    is_draft: bool,
    author: Option<Actor>,
    /// The user's own latest reviews, oldest first.
    mine: Option<Nodes<OwnReview>>,
    commits: Nodes<CommitNode>,
    timeline_items: Timeline,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnReview {
    state: String,
    body: String,
    submitted_at: Option<String>,
    comments: Nodes<OwnComment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OwnComment {
    /// The comment this one replies to, if any.
    reply_to: Option<IgnoredAny>,
}

impl OwnReview {
    /// Whether this is only a reply in a thread, which GitHub files as a
    /// review of its own.
    fn is_reply(&self) -> bool {
        self.state == "COMMENTED"
            && self.body.trim().is_empty()
            && self.comments.nodes.iter().any(|c| c.reply_to.is_some())
    }

    fn into_submitted(self) -> Option<SubmittedReview> {
        Some(SubmittedReview {
            verdict: verdict(&self.state)?,
            at: self.submitted_at?,
        })
    }
}

/// What a review's `state` says, or `None` for one not yet submitted.
fn verdict(state: &str) -> Option<ReviewVerdict> {
    match state {
        "APPROVED" => Some(ReviewVerdict::Approved),
        "CHANGES_REQUESTED" => Some(ReviewVerdict::ChangesRequested),
        "COMMENTED" => Some(ReviewVerdict::Commented),
        "DISMISSED" => Some(ReviewVerdict::Dismissed),
        // `PENDING`: the viewer's own draft.
        _ => None,
    }
}

#[derive(Deserialize)]
pub(super) struct Actor {
    login: String,
}

/// A login, or `ghost` when the account is gone.
pub(super) fn login(actor: Option<Actor>) -> String {
    actor.map_or_else(|| GHOST.to_string(), |actor| actor.login)
}

/// `None` for an empty or blank body, which GitHub sends as `""`.
fn non_blank(body: String) -> Option<String> {
    (!body.trim().is_empty()).then_some(body)
}

#[derive(Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

/// A node Docent can read, or anything else (a type it doesn't show, or one
/// missing a field), which is skipped rather than failing the response.
#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum Lenient<T> {
    Known(T),
    Other(IgnoredAny),
}

impl<T> Lenient<T> {
    pub(super) fn known(self) -> Option<T> {
        match self {
            Self::Known(node) => Some(node),
            Self::Other(_) => None,
        }
    }
}

#[derive(Deserialize)]
struct CommitNode {
    commit: HeadCommit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct HeadCommit {
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Rollup {
    state: String,
    contexts: Nodes<Lenient<Context>>,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum Context {
    CheckRun {
        name: String,
        status: String,
        conclusion: Option<String>,
    },
    StatusContext {
        context: String,
        state: String,
    },
}

impl Context {
    fn into_check(self) -> Check {
        let (name, state) = match self {
            Self::CheckRun {
                name,
                status,
                conclusion,
            } => {
                let state = match (status.as_str(), conclusion.as_deref()) {
                    ("COMPLETED", Some("SUCCESS")) => CheckState::Passing,
                    (
                        "COMPLETED",
                        Some(
                            "FAILURE" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED"
                            | "STARTUP_FAILURE",
                        ),
                    ) => CheckState::Failing,
                    ("COMPLETED", Some("SKIPPED" | "NEUTRAL" | "STALE")) => CheckState::Skipped,
                    _ => CheckState::Pending,
                };
                (name, state)
            }
            Self::StatusContext { context, state } => {
                let state = match state.as_str() {
                    "SUCCESS" => CheckState::Passing,
                    "FAILURE" | "ERROR" => CheckState::Failing,
                    _ => CheckState::Pending,
                };
                (context, state)
            }
        };
        Check { name, state }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Timeline {
    page_info: PageInfo,
    nodes: Vec<Lenient<Event>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_previous_page: bool,
}

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum Event {
    PullRequestCommit {
        commit: EventCommit,
    },
    #[serde(rename_all = "camelCase")]
    PullRequestReview {
        author: Option<Actor>,
        state: String,
        body: String,
        /// `null` for a pending review.
        submitted_at: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    IssueComment {
        author: Option<Actor>,
        body: String,
        created_at: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EventCommit {
    oid: String,
    message_headline: String,
    committed_date: String,
    author: Option<GitActor>,
}

#[derive(Deserialize)]
struct GitActor {
    name: Option<String>,
    user: Option<Actor>,
}

impl Event {
    /// The timeline item, or `None` for a pending review.
    fn into_item(self) -> Option<TimelineItem> {
        match self {
            Self::PullRequestCommit { commit } => {
                let author = commit
                    .author
                    .and_then(|author| author.user.map(|user| user.login).or(author.name));
                Some(TimelineItem::Commit {
                    sha: commit.oid,
                    headline: commit.message_headline,
                    author: author.unwrap_or_else(|| GHOST.to_string()),
                    at: commit.committed_date,
                })
            }
            Self::PullRequestReview {
                author,
                state,
                body,
                submitted_at,
            } => Some(TimelineItem::Review {
                author: login(author),
                verdict: verdict(&state)?,
                body: non_blank(body),
                at: submitted_at?,
            }),
            Self::IssueComment {
                author,
                body,
                created_at,
            } => Some(TimelineItem::Comment {
                author: login(author),
                body,
                at: created_at,
            }),
        }
    }
}

impl PullNode {
    fn into_overview(self) -> PullOverview {
        let rollup = self
            .commits
            .nodes
            .into_iter()
            .last()
            .and_then(|node| node.commit.status_check_rollup);
        let ci = ci_status(rollup.as_ref().map(|rollup| rollup.state.as_str()));
        let checks = rollup
            .map(|rollup| rollup.contexts.nodes)
            .unwrap_or_default()
            .into_iter()
            .filter_map(Lenient::known)
            .map(Context::into_check)
            .collect();
        let own_reviews = self.mine.map(|mine| mine.nodes).unwrap_or_default();
        let your_review = own_reviews
            .into_iter()
            .rfind(|review| !review.is_reply())
            .and_then(OwnReview::into_submitted);
        PullOverview {
            title: self.title,
            author: login(self.author),
            body: non_blank(self.body),
            base_sha: self.base_ref_oid,
            is_open: self.state == "OPEN",
            is_draft: self.is_draft,
            ci,
            checks,
            timeline: self
                .timeline_items
                .nodes
                .into_iter()
                .filter_map(Lenient::known)
                .filter_map(Event::into_item)
                .collect(),
            timeline_truncated: self.timeline_items.page_info.has_previous_page,
            your_review,
        }
    }
}

/// The overview of PR `number` in `repo`, for the user `login`.
pub(crate) async fn pull_overview(
    host: &Host,
    api_base: &str,
    token: &Token,
    login: &str,
    repo: &RepoName,
    number: u64,
) -> Result<PullOverview, ApiError> {
    query_pull_as::<PullNode>(host, api_base, token, QUERY, repo, number, Some(login))
        .await
        .map(PullNode::into_overview)
}

/// Runs `query`, which takes `$owner`, `$name` and `$number`, and reads
/// `repository.pullRequest` as `P`. A repo or PR GitHub doesn't show this
/// token is [`ApiError::NotFound`]; a query that failed as a whole is
/// unreachable, without GitHub's message, which the server controls.
pub(super) async fn query_pull<P: DeserializeOwned>(
    host: &Host,
    api_base: &str,
    token: &Token,
    query: &'static str,
    repo: &RepoName,
    number: u64,
) -> Result<P, ApiError> {
    query_pull_as(host, api_base, token, query, repo, number, None).await
}

/// [`query_pull`] for a `query` that may also take the user's `$login`.
async fn query_pull_as<P: DeserializeOwned>(
    host: &Host,
    api_base: &str,
    token: &Token,
    query: &'static str,
    repo: &RepoName,
    number: u64,
    login: Option<&str>,
) -> Result<P, ApiError> {
    let request = Request {
        query,
        variables: Variables {
            owner: repo.owner(),
            name: repo.name(),
            number,
            login,
        },
    };
    let response: Response<P> =
        post(host, graphql_base(api_base), token, "/graphql", &request).await?;
    let Some(data) = response.data else {
        return Err(ApiError::Connect(ConnectError::Unreachable {
            host: host.as_str().to_string(),
            reason: "GitHub could not answer the query".to_string(),
        }));
    };
    data.repository
        .and_then(|repo| repo.pull_request)
        .ok_or(ApiError::NotFound)
}
