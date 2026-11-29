//! The review lifecycle (PLAN §5.2): where a PR you reviewed goes, Review
//! requested or Waiting on author, from your latest review and what the
//! author did since.

use std::collections::{HashMap, HashSet};

use serde::de::IgnoredAny;
use tokio::time::Instant;

use super::{Found, REQUESTED, REVIEWED, client, graphql_base, search_pages};
use crate::{ConnectError, Host, Token};

/// Which of the lifecycle's groups a search is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// Review requested: live requests, and reviewed PRs the author updated.
    Requested,
    /// Waiting on author.
    Waiting,
}

/// The PRs in `group` on `host`, from the review-requested and reviewed-by
/// searches and each reviewed PR's activity, until `deadline`.
///
/// Review requested fails only with its own search: without the reviewed-by
/// search or a PR's activity it shows what it has and is flagged
/// incomplete. Waiting on author needs both searches, since a PR requested
/// again must not show as waiting.
pub(crate) async fn search(
    host: &Host,
    api_base: &str,
    token: &Token,
    group: Group,
    deadline: Instant,
) -> Result<Found, ConnectError> {
    let requested = search_pages(host, api_base, token, REQUESTED, deadline).await?;
    let reviewed = match search_pages(host, api_base, token, REVIEWED, deadline).await {
        Ok(reviewed) => reviewed,
        Err(err) if group == Group::Waiting => return Err(err),
        Err(_) => {
            return Ok(Found {
                incomplete: true,
                ..requested
            });
        }
    };
    let is_requested: HashSet<(String, String, u64)> =
        requested.rows.iter().map(|(_, pull)| key(pull)).collect();
    let mut reviewed_rows = reviewed.rows;
    reviewed_rows.retain(|(_, pull)| !is_requested.contains(&key(pull)));
    let ids: Vec<&str> = reviewed_rows
        .iter()
        .filter_map(|(id, _)| id.as_deref())
        .collect();
    let activity = fetch(host, api_base, token, &ids, deadline).await;

    let mut incomplete = requested.incomplete || reviewed.incomplete;
    let mut rows = match group {
        Group::Requested => requested.rows,
        Group::Waiting => Vec::new(),
    };
    for (id, mut pull) in reviewed_rows {
        // A PR whose activity is unknown can't be placed, so it is left out
        // of both groups and the host flagged.
        let Some(activity) = id.as_deref().and_then(|id| activity.get(id)) else {
            incomplete = true;
            continue;
        };
        match (place(false, activity), group) {
            (Placement::UpdatedSinceReview, Group::Requested) => {
                pull.updated_since_review = true;
                rows.push((id, pull));
            }
            (Placement::WaitingOnAuthor, Group::Waiting) => rows.push((id, pull)),
            _ => {}
        }
    }
    Ok(Found { rows, incomplete })
}

/// A PR's identity across the two searches.
fn key(pull: &crate::PullSummary) -> (String, String, u64) {
    (
        pull.owner.to_ascii_lowercase(),
        pull.repo.to_ascii_lowercase(),
        pull.number,
    )
}

/// GraphQL's `nodes` takes at most 100 IDs.
const MAX_NODE_IDS: usize = 100;

/// Submitted reviews only: a pending draft has no `submittedAt`. The author's
/// replies in review threads arrive as their own reviews.
const QUERY: &str = "query($ids: [ID!]!) { viewer { login } nodes(ids: $ids) { ... on PullRequest { \
    id headRefOid author { login } \
    reviews(last: 100, states: [APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED]) { nodes { author { login } submittedAt commit { oid } } } \
    comments(last: 100) { nodes { author { login } createdAt } } } } }";

#[derive(serde::Serialize)]
struct Request<'a> {
    query: &'static str,
    variables: Variables<'a>,
}

#[derive(serde::Serialize)]
struct Variables<'a> {
    ids: &'a [&'a str],
}

#[derive(serde::Deserialize)]
struct Response {
    data: Option<Data>,
}

#[derive(serde::Deserialize)]
struct Data {
    viewer: Login,
    nodes: Vec<Option<Node>>,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Node {
    Pull(Box<PullNode>),
    Other(IgnoredAny),
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    id: String,
    head_ref_oid: String,
    /// `null` for a deleted account.
    author: Option<Login>,
    reviews: Nodes<ReviewNode>,
    comments: Nodes<CommentNode>,
}

#[derive(serde::Deserialize)]
struct Login {
    login: String,
}

#[derive(serde::Deserialize)]
struct Nodes<T> {
    nodes: Vec<T>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReviewNode {
    author: Option<Login>,
    submitted_at: Option<String>,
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

fn by(author: Option<&Login>, login: &str) -> bool {
    author.is_some_and(|author| author.login == login)
}

impl PullNode {
    fn activity(&self, viewer: &str) -> Activity {
        let your_review = self
            .reviews
            .nodes
            .iter()
            .filter(|review| by(review.author.as_ref(), viewer))
            .filter_map(|review| {
                Some(YourReview {
                    commit: review.commit.as_ref()?.oid.clone(),
                    submitted_at: review.submitted_at.clone()?,
                })
            })
            .max_by(|a, b| a.submitted_at.cmp(&b.submitted_at));
        // Without an author there is nobody whose activity could count.
        let author_last_spoke = self.author.as_ref().and_then(|author| {
            let reviews = self
                .reviews
                .nodes
                .iter()
                .filter(|review| by(review.author.as_ref(), &author.login))
                .filter_map(|review| review.submitted_at.clone());
            let comments = self
                .comments
                .nodes
                .iter()
                .filter(|comment| by(comment.author.as_ref(), &author.login))
                .map(|comment| comment.created_at.clone());
            reviews.chain(comments).max()
        });
        Activity {
            your_review,
            head: self.head_ref_oid.clone(),
            author_last_spoke,
        }
    }
}

/// The activity of the PRs with node IDs `ids`, keyed by ID, until
/// `deadline`. The first batch that fails ends the fetch; PRs left without
/// activity are for the caller to flag.
async fn fetch(
    host: &Host,
    api_base: &str,
    token: &Token,
    ids: &[&str],
    deadline: Instant,
) -> HashMap<String, Activity> {
    let mut found = HashMap::new();
    if ids.is_empty() {
        return found;
    }
    let Ok(client) = client(host, graphql_base(api_base), token) else {
        return found;
    };
    for batch in ids.chunks(MAX_NODE_IDS) {
        let request = Request {
            query: QUERY,
            variables: Variables { ids: batch },
        };
        let answer = tokio::time::timeout_at(
            deadline,
            client.post::<_, Response>("/graphql", Some(&request)),
        )
        .await;
        let Ok(Ok(Response { data: Some(data) })) = answer else {
            break;
        };
        for node in data.nodes.into_iter().flatten() {
            if let Node::Pull(pull) = node {
                found.insert(pull.id.clone(), pull.activity(&data.viewer.login));
            }
        }
    }
    found
}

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
    pub(crate) commit: String,
    pub(crate) submitted_at: String,
}

/// Where a PR goes in the inbox's review lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placement {
    /// You or your team is requested now.
    Requested,
    /// You reviewed it, and the author has acted since.
    UpdatedSinceReview,
    /// You reviewed it, and the author hasn't acted since.
    WaitingOnAuthor,
}

/// Places a PR: a live request wins; otherwise it waits on the author until
/// they push a commit your review wasn't on, or speak after your review.
pub(crate) fn place(requested: bool, activity: &Activity) -> Placement {
    if requested {
        return Placement::Requested;
    }
    // Without your review there's nothing to compare against, so the PR is
    // shown rather than risk hiding one that needs you.
    let Some(review) = &activity.your_review else {
        return Placement::UpdatedSinceReview;
    };
    let new_commits = activity.head != review.commit;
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

#[cfg(test)]
mod tests {
    use super::*;

    const REVIEWED_AT: &str = "2026-11-10T09:00:00Z";

    fn reviewed_on(commit: &str, head: &str, author_last_spoke: Option<&str>) -> Activity {
        Activity {
            your_review: Some(YourReview {
                commit: commit.to_string(),
                submitted_at: REVIEWED_AT.to_string(),
            }),
            head: head.to_string(),
            author_last_spoke: author_last_spoke.map(str::to_string),
        }
    }

    #[test]
    fn a_reviewed_pr_the_author_has_not_touched_waits_on_them() {
        let activity = reviewed_on("abc", "abc", Some("2026-11-09T12:00:00Z"));

        assert_eq!(place(false, &activity), Placement::WaitingOnAuthor);
    }

    #[test]
    fn a_commit_your_review_was_not_on_brings_it_back() {
        let activity = reviewed_on("abc", "def", None);

        assert_eq!(place(false, &activity), Placement::UpdatedSinceReview);
    }

    #[test]
    fn the_author_speaking_after_your_review_brings_it_back() {
        let activity = reviewed_on("abc", "abc", Some("2026-11-10T09:00:01Z"));

        assert_eq!(place(false, &activity), Placement::UpdatedSinceReview);
    }

    #[test]
    fn a_live_request_wins_with_no_marker() {
        let waiting = reviewed_on("abc", "abc", None);
        let updated = reviewed_on("abc", "def", None);

        assert_eq!(place(true, &waiting), Placement::Requested);
        assert_eq!(place(true, &updated), Placement::Requested);
    }

    #[test]
    fn a_review_the_forge_did_not_report_is_never_hidden() {
        let activity = Activity {
            your_review: None,
            head: "abc".to_string(),
            author_last_spoke: None,
        };

        assert_eq!(place(false, &activity), Placement::UpdatedSinceReview);
    }
}
