//! The review lifecycle (PLAN §5.4): where a PR you reviewed or moved by
//! hand goes, from your latest review or the move and what the author did
//! since. [`stages`] answers for PRs by number, for Open reviews; [`search`]
//! finds the inbox's Review requested and Waiting on author sections.

use std::collections::{HashMap, HashSet};

use tokio::time::Instant;

use super::by_number::{self, Ask};
use super::nodes::{self, Nodes};
use super::{Found, REQUESTED, REVIEWED, search_pages};
use crate::{
    ConnectError, Host, ManualMove, PullLifecycle, PullRef, PullSummary, ReviewStage, Token,
};

/// What placing a reviewed PR needs to know. Times are the forge's RFC 3339
/// timestamps in UTC, which order as text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Activity {
    /// Your latest submitted review: its commit and when you sent it, or
    /// `None` when the forge's answer didn't include it.
    pub(crate) your_review: Option<YourReview>,
    /// The PR's head commit now.
    pub(crate) head: String,
    /// When the author last commented, replied or reviewed, if ever.
    pub(crate) author_last_spoke: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct YourReview {
    /// `None` when the commit is gone, say after a force-push.
    pub(crate) commit: Option<String>,
    pub(crate) submitted_at: String,
}

/// Where a PR goes in the inbox's review lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placement {
    /// Review requested, because your review is requested now: no marker.
    Requested,
    /// Review requested, marked "updated since your review".
    UpdatedSinceReview,
    WaitingOnAuthor,
}

/// Places a reviewed PR: it waits on the author until they push a commit
/// your review wasn't on, or speak after your review.
pub(crate) fn place(activity: &Activity) -> Placement {
    // Without your review there's nothing to compare against, so the PR is
    // shown rather than risk hiding one that needs you.
    let Some(review) = &activity.your_review else {
        return Placement::UpdatedSinceReview;
    };
    let new_commits = review.commit.as_deref() != Some(activity.head.as_str());
    let author_spoke = activity
        .author_last_spoke
        .as_deref()
        .is_some_and(|spoke| spoke > review.submitted_at.as_str());
    if new_commits || author_spoke {
        Placement::UpdatedSinceReview
    } else {
        Placement::WaitingOnAuthor
    }
}

/// What placing a PR moved by hand needs to know, in the forge's RFC 3339
/// timestamps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MovedActivity {
    /// The PR's head commit now.
    pub(crate) head: String,
    /// When the author last commented, replied or reviewed, if ever.
    pub(crate) author_last_spoke: Option<String>,
    /// When your review, or a team of yours, was last requested, if ever.
    pub(crate) last_requested: Option<String>,
}

/// Whether the author has acted since the PR was moved by hand: a head
/// other than the one it was moved at, or the author speaking or a review
/// request to you after the move. A request made before the move doesn't
/// count: it is what the move set aside.
pub(crate) fn acted_since_move(moved: &ManualMove, activity: &MovedActivity) -> bool {
    let after = |at: &Option<String>| at.as_deref().is_some_and(|at| at > moved.moved_at.as_str());
    activity.head != moved.head_sha
        || after(&activity.author_last_spoke)
        || after(&activity.last_requested)
}

/// Review requested and Waiting on author on one host, from one fetch.
pub(crate) struct Lifecycle {
    pub(crate) requested: Result<Found, ConnectError>,
    pub(crate) waiting: Result<Found, ConnectError>,
}

/// Review requested and Waiting on author on `host`, from the
/// review-requested and reviewed-by searches, each reviewed PR's activity
/// and the PRs `moved` by hand, for the user `login`, until `deadline`.
/// Each search and query goes out once for both groups.
///
/// Review requested fails only with its own search: without the reviewed-by
/// search or a PR's activity it shows what it has and is flagged
/// incomplete. Waiting on author needs both searches, since a PR requested
/// again must not show as waiting.
pub(crate) async fn search(
    host: &Host,
    api_base: &str,
    token: &Token,
    login: &str,
    moved: &[&ManualMove],
    deadline: Instant,
) -> Lifecycle {
    let requested = match search_pages(host, api_base, token, REQUESTED, deadline).await {
        Ok(requested) => requested,
        Err(err) => {
            return Lifecycle {
                requested: Err(err.clone()),
                waiting: Err(err),
            };
        }
    };
    let mut incomplete = requested.incomplete;
    // Each PR with the place its request or your review alone gives it.
    let mut placed: Vec<(Option<String>, PullSummary, Placement)> = requested
        .rows
        .into_iter()
        .map(|(id, pull)| (id, pull, Placement::Requested))
        .collect();
    // Waiting on author fails with the reviewed-by search.
    let mut reviewed_failed = None;
    match search_pages(host, api_base, token, REVIEWED, deadline).await {
        Ok(reviewed) => {
            incomplete |= reviewed.incomplete;
            let is_requested: HashSet<(String, String, u64)> =
                placed.iter().map(|(_, pull, _)| pull_key(pull)).collect();
            let mut rows = reviewed.rows;
            rows.retain(|(_, pull)| !is_requested.contains(&pull_key(pull)));
            let ids: Vec<&str> = rows.iter().filter_map(|(id, _)| id.as_deref()).collect();
            let activity = fetch(host, api_base, token, login, &ids, deadline).await;
            for (id, pull) in rows {
                // A PR whose activity is unknown can't be placed, so it is
                // left out of both groups and the host flagged.
                match id.as_deref().and_then(|id| activity.get(id)) {
                    Some(activity) => placed.push((id, pull, place(activity))),
                    None => incomplete = true,
                }
            }
        }
        Err(err) => {
            incomplete = true;
            reviewed_failed = Some(err);
        }
    }

    // A move by hand sets aside only a PR that would be in Review requested:
    // one waiting because of your review has nothing to undo.
    let moves: HashMap<(String, String, u64), &ManualMove> = moved
        .iter()
        .map(|&m| (key(&m.pull.owner, &m.pull.repo, m.pull.number), m))
        .collect();
    let move_of = |pull: &PullSummary, placement: Placement| {
        (placement != Placement::WaitingOnAuthor)
            .then(|| moves.get(&pull_key(pull)).copied())
            .flatten()
    };
    let moved_ids: Vec<&str> = placed
        .iter()
        .filter(|(_, pull, placement)| move_of(pull, *placement).is_some())
        .filter_map(|(id, _, _)| id.as_deref())
        .collect();
    let since_move = fetch_moved(host, api_base, token, login, &moved_ids, deadline).await;

    let (mut requested_rows, mut waiting_rows) = (Vec::new(), Vec::new());
    for (id, mut pull, mut placement) in placed {
        if let Some(moved) = move_of(&pull, placement) {
            // Unknown, it stays in Review requested: shown rather than risk
            // hiding a PR that needs you.
            match id.as_deref().and_then(|id| since_move.get(id)) {
                None => incomplete = true,
                Some(activity) if acted_since_move(moved, activity) => {
                    placement = Placement::UpdatedSinceReview;
                }
                Some(_) => {
                    placement = Placement::WaitingOnAuthor;
                    pull.moved_by_hand = true;
                }
            }
        }
        pull.updated_since_review = placement == Placement::UpdatedSinceReview;
        if placement == Placement::WaitingOnAuthor {
            waiting_rows.push((id, pull));
        } else {
            requested_rows.push((id, pull));
        }
    }
    Lifecycle {
        requested: Ok(Found {
            rows: requested_rows,
            incomplete,
        }),
        waiting: match reviewed_failed {
            Some(err) => Err(err),
            None => Ok(Found {
                rows: waiting_rows,
                incomplete,
            }),
        },
    }
}

/// The fields [`stages`] asks of every PR, as in [`QUERY`], with the reviews
/// requested now, and `$extra` after them.
macro_rules! stage_fields {
    ($extra:literal) => {
        concat!(
            "id headRefOid author { login } \
             mine: reviews(author: $login, last: 1, states: [APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED]) { nodes { submittedAt commit { oid } } } \
             reviews(last: 100, states: [APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED]) { nodes { author { login } submittedAt } } \
             comments(last: 100) { nodes { author { login } createdAt } } \
             reviewRequests(first: 50) { nodes { requestedReviewer { __typename ... on User { login } ... on Team { members(query: $login, first: 100) { nodes { login } } } } } }",
            $extra
        )
    };
}

const STAGE_FIELDS: &str = stage_fields!("");
/// A PR moved by hand also needs when its reviews were requested.
const MOVED_STAGE_FIELDS: &str = stage_fields!(
    " timelineItems(last: 50, itemTypes: [REVIEW_REQUESTED_EVENT]) { nodes { ... on ReviewRequestedEvent { createdAt \
        requestedReviewer { __typename ... on User { login } ... on Team { members(query: $login, first: 100) { nodes { login } } } } } } }"
);

/// PRs per query. Each counts up to 10,301 nodes, counting every team member
/// that could come back, and GitHub refuses a query over 500,000.
const STAGE_BATCH: usize = 40;

/// Where the review of each of `pulls`, all on `host`, stands for the user
/// `login`, with the PRs `moved` by hand. Any query that fails fails the lot.
pub(crate) async fn stages(
    host: &Host,
    api_base: &str,
    token: &Token,
    login: &str,
    pulls: &[&PullRef],
    moved: &[ManualMove],
) -> Result<Vec<PullLifecycle>, ConnectError> {
    let moves: HashMap<(String, String, u64), &ManualMove> = moved
        .iter()
        .filter(|m| m.pull.host.eq_ignore_ascii_case(host.as_str()))
        .map(|m| (key(&m.pull.owner, &m.pull.repo, m.pull.number), m))
        .collect();
    let move_of = |pull: &PullRef| {
        moves
            .get(&key(&pull.owner, &pull.repo, pull.number))
            .copied()
    };
    let ask = Ask {
        batch: STAGE_BATCH,
        login: Some(login),
        what: "the PRs' reviews",
    };
    let fields = |pull: &PullRef| match move_of(pull) {
        Some(_) => MOVED_STAGE_FIELDS,
        None => STAGE_FIELDS,
    };
    let found: Vec<(&PullRef, PullNode)> =
        by_number::pulls(host, api_base, token, pulls, ask, fields).await?;
    Ok(found
        .into_iter()
        .map(|(pull, node)| PullLifecycle {
            pull: pull.clone(),
            stage: node.stage(login, move_of(pull)),
            yours: node.is_by(login),
            head_sha: node.head_ref_oid,
        })
        .collect())
}

/// A PR's identity across the searches and the moves. GitHub owner and
/// repo names ignore case.
fn key(owner: &str, repo: &str, number: u64) -> (String, String, u64) {
    (
        owner.to_ascii_lowercase(),
        repo.to_ascii_lowercase(),
        number,
    )
}

fn pull_key(pull: &PullSummary) -> (String, String, u64) {
    key(&pull.owner, &pull.repo, pull.number)
}

/// Submitted reviews only: a pending draft has no `submittedAt`. `mine` is
/// your latest review however busy the PR; `reviews` is the latest 100 from
/// anyone, which holds the author's replies in review threads, since each
/// arrives as a review of its own.
const QUERY: &str = "query($ids: [ID!]!, $login: String!) { nodes(ids: $ids) { ... on PullRequest { \
    id headRefOid author { login } \
    mine: reviews(author: $login, last: 1, states: [APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED]) { nodes { submittedAt commit { oid } } } \
    reviews(last: 100, states: [APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED]) { nodes { author { login } submittedAt } } \
    comments(last: 100) { nodes { author { login } createdAt } } } } }";

/// What a PR moved by hand needs: its head, the author's latest words as in
/// [`QUERY`], and the review requests to you or a team of yours. A team
/// counts when a member's login is yours; `query` narrows its members to
/// those whose login or name could match, at most 100 of them.
const MOVED_QUERY: &str = "query($ids: [ID!]!, $login: String!) { nodes(ids: $ids) { ... on PullRequest { \
    id headRefOid author { login } \
    reviews(last: 100, states: [APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED]) { nodes { author { login } submittedAt } } \
    comments(last: 100) { nodes { author { login } createdAt } } \
    timelineItems(last: 100, itemTypes: [REVIEW_REQUESTED_EVENT]) { nodes { ... on ReviewRequestedEvent { createdAt \
        requestedReviewer { __typename ... on User { login } ... on Team { members(query: $login, first: 100) { nodes { login } } } } } } } } } }";

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    id: String,
    head_ref_oid: String,
    /// `null` for a deleted account.
    author: Option<Login>,
    /// Your latest review. Not asked for about PRs moved by hand.
    #[serde(default)]
    mine: Option<Nodes<ReviewNode>>,
    reviews: Nodes<ReviewNode>,
    comments: Nodes<CommentNode>,
    /// Review requests, asked for only about PRs moved by hand.
    #[serde(default)]
    timeline_items: Option<Nodes<RequestNode>>,
    /// The reviews requested now. Asked for only by [`stages`].
    #[serde(default)]
    review_requests: Option<Nodes<RequestNode>>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct RequestNode {
    /// Not asked for about a review requested now.
    #[serde(default)]
    created_at: Option<String>,
    /// `null` when the reviewer is gone.
    requested_reviewer: Option<Reviewer>,
}

#[derive(serde::Deserialize)]
#[serde(tag = "__typename")]
enum Reviewer {
    User(Login),
    /// `members` is `null` when the token can't read the org's teams.
    Team {
        members: Option<Nodes<Login>>,
    },
    /// A bot or mannequin, or anything GitHub adds later: never you.
    #[serde(other)]
    Other,
}

impl RequestNode {
    fn is_to(&self, login: &str) -> bool {
        self.requested_reviewer
            .as_ref()
            .is_some_and(|reviewer| reviewer.is(login))
    }
}

impl Reviewer {
    fn is(&self, login: &str) -> bool {
        match self {
            Self::User(user) => user.login.eq_ignore_ascii_case(login),
            Self::Team { members } => members
                .iter()
                .flat_map(|members| &members.nodes)
                .any(|member| member.login.eq_ignore_ascii_case(login)),
            Self::Other => false,
        }
    }
}

#[derive(serde::Deserialize)]
struct Login {
    login: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewNode {
    /// Not asked for in `mine`, whose reviews are all yours.
    #[serde(default)]
    author: Option<Login>,
    submitted_at: Option<String>,
    /// Asked for only in `mine`. `null` when the commit is gone.
    #[serde(default)]
    commit: Option<Oid>,
}

#[derive(serde::Deserialize)]
struct Oid {
    oid: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct CommentNode {
    author: Option<Login>,
    created_at: String,
}

fn authored_by(author: Option<&Login>, login: &str) -> bool {
    author.is_some_and(|author| author.login == login)
}

impl PullNode {
    fn is_by(&self, login: &str) -> bool {
        self.author
            .as_ref()
            .is_some_and(|author| author.login.eq_ignore_ascii_case(login))
    }

    /// Where its review stands for the user `login`, who may have `moved` it
    /// by hand.
    fn stage(&self, login: &str, moved: Option<&ManualMove>) -> ReviewStage {
        let activity = self.activity();
        let requests = self.review_requests.iter().flat_map(|found| &found.nodes);
        let is_requested = requests.into_iter().any(|request| request.is_to(login));
        let by_review = if activity.your_review.is_none() || is_requested || self.is_by(login) {
            ReviewStage::Open
        } else {
            match place(&activity) {
                Placement::WaitingOnAuthor => ReviewStage::Waiting,
                _ => ReviewStage::Updated,
            }
        };
        match moved {
            // Waiting because of your review, it has nothing to undo.
            Some(moved) if by_review != ReviewStage::Waiting => {
                if acted_since_move(moved, &self.since_move(login)) {
                    ReviewStage::Updated
                } else {
                    ReviewStage::Moved
                }
            }
            _ => by_review,
        }
    }

    fn activity(&self) -> Activity {
        let mine = self.mine.as_ref().and_then(|mine| mine.nodes.last());
        let your_review = mine.and_then(|review| {
            Some(YourReview {
                commit: review.commit.as_ref().map(|commit| commit.oid.clone()),
                submitted_at: review.submitted_at.clone()?,
            })
        });
        Activity {
            your_review,
            head: self.head_ref_oid.clone(),
            author_last_spoke: self.author_last_spoke(),
        }
    }

    /// What a PR moved by hand needs, for the user `login`.
    fn since_move(&self, login: &str) -> MovedActivity {
        let requests = self.timeline_items.iter().flat_map(|items| &items.nodes);
        let last_requested = requests
            .filter(|request| request.is_to(login))
            .filter_map(|request| request.created_at.clone())
            .max();
        MovedActivity {
            head: self.head_ref_oid.clone(),
            author_last_spoke: self.author_last_spoke(),
            last_requested,
        }
    }

    /// When the author last commented, replied or reviewed, if ever.
    fn author_last_spoke(&self) -> Option<String> {
        // Without an author there is nobody whose activity could count.
        self.author.as_ref().and_then(|author| {
            let reviews = self
                .reviews
                .nodes
                .iter()
                .filter(|review| authored_by(review.author.as_ref(), &author.login))
                .filter_map(|review| review.submitted_at.clone());
            let comments = self
                .comments
                .nodes
                .iter()
                .filter(|comment| authored_by(comment.author.as_ref(), &author.login))
                .map(|comment| comment.created_at.clone());
            reviews.chain(comments).max()
        })
    }
}

/// The activity of the PRs with node IDs `ids`, keyed by ID, until
/// `deadline`. PRs left without activity are for the caller to flag.
async fn fetch(
    host: &Host,
    api_base: &str,
    token: &Token,
    login: &str,
    ids: &[&str],
    deadline: Instant,
) -> HashMap<String, Activity> {
    nodes::pulls::<PullNode>(host, api_base, token, QUERY, ids, Some(login), deadline)
        .await
        .into_iter()
        .map(|pull| (pull.id.clone(), pull.activity()))
        .collect()
}

/// What happened since the move to each PR moved by hand with node IDs
/// `ids`, keyed by ID, until `deadline`. PRs left without it are for the
/// caller to flag.
async fn fetch_moved(
    host: &Host,
    api_base: &str,
    token: &Token,
    login: &str,
    ids: &[&str],
    deadline: Instant,
) -> HashMap<String, MovedActivity> {
    nodes::pulls::<PullNode>(
        host,
        api_base,
        token,
        MOVED_QUERY,
        ids,
        Some(login),
        deadline,
    )
    .await
    .into_iter()
    .map(|pull| (pull.id.clone(), pull.since_move(login)))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REVIEWED_AT: &str = "2026-11-10T09:00:00Z";

    fn reviewed_on(commit: &str, head: &str, author_last_spoke: Option<&str>) -> Activity {
        Activity {
            your_review: Some(YourReview {
                commit: Some(commit.to_string()),
                submitted_at: REVIEWED_AT.to_string(),
            }),
            head: head.to_string(),
            author_last_spoke: author_last_spoke.map(str::to_string),
        }
    }

    #[test]
    fn a_reviewed_pr_the_author_has_not_touched_waits_on_them() {
        let activity = reviewed_on("abc", "abc", Some("2026-11-09T12:00:00Z"));

        assert_eq!(place(&activity), Placement::WaitingOnAuthor);
    }

    #[test]
    fn a_commit_your_review_was_not_on_brings_it_back() {
        let activity = reviewed_on("abc", "def", None);

        assert_eq!(place(&activity), Placement::UpdatedSinceReview);
    }

    #[test]
    fn the_author_speaking_after_your_review_brings_it_back() {
        let activity = reviewed_on("abc", "abc", Some("2026-11-10T09:00:01Z"));

        assert_eq!(place(&activity), Placement::UpdatedSinceReview);
    }

    #[test]
    fn a_review_the_forge_did_not_report_is_never_hidden() {
        let activity = Activity {
            your_review: None,
            head: "abc".to_string(),
            author_last_spoke: None,
        };

        assert_eq!(place(&activity), Placement::UpdatedSinceReview);
    }

    const MOVED_AT: &str = "2026-11-10T09:00:00Z";
    const BEFORE: &str = "2026-11-10T08:59:59Z";
    const AFTER: &str = "2026-11-10T09:00:01Z";

    fn moved_on(head: &str) -> ManualMove {
        ManualMove {
            pull: crate::PullRef {
                host: "github.com".to_string(),
                owner: "octocat".to_string(),
                repo: "Hello-World".to_string(),
                number: 7,
            },
            moved_at: MOVED_AT.to_string(),
            head_sha: head.to_string(),
        }
    }

    fn since_move(head: &str, spoke: Option<&str>, requested: Option<&str>) -> MovedActivity {
        MovedActivity {
            head: head.to_string(),
            author_last_spoke: spoke.map(str::to_string),
            last_requested: requested.map(str::to_string),
        }
    }

    #[test]
    fn a_moved_pr_the_author_has_not_touched_keeps_waiting() {
        let activity = since_move("abc", Some(BEFORE), Some(BEFORE));

        assert!(!acted_since_move(&moved_on("abc"), &activity));
    }

    #[test]
    fn a_commit_after_the_move_brings_it_back() {
        assert!(acted_since_move(
            &moved_on("abc"),
            &since_move("def", None, None)
        ));
    }

    #[test]
    fn the_author_speaking_after_the_move_brings_it_back() {
        assert!(acted_since_move(
            &moved_on("abc"),
            &since_move("abc", Some(AFTER), None)
        ));
    }

    #[test]
    fn a_review_request_after_the_move_brings_it_back() {
        assert!(acted_since_move(
            &moved_on("abc"),
            &since_move("abc", None, Some(AFTER))
        ));
    }
}
