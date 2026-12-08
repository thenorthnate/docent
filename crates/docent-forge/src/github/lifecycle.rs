//! The review lifecycle (PLAN §5.2): where a PR you reviewed goes, Review
//! requested or Waiting on author, from your latest review and what the
//! author did since.

use std::collections::{HashMap, HashSet};

use tokio::time::Instant;

use super::nodes::{self, Nodes};
use super::{Found, REQUESTED, REVIEWED, search_pages};
use crate::{ConnectError, Host, PullSummary, Section, Token};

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

/// Where a reviewed PR goes in the inbox's review lifecycle. A live review
/// request overrides both: those PRs are in Review requested with no marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Placement {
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

/// Review requested and Waiting on author on one host, from one fetch.
pub(crate) struct Lifecycle {
    pub(crate) requested: Result<Found, ConnectError>,
    pub(crate) waiting: Result<Found, ConnectError>,
}

impl Lifecycle {
    /// The group for `section`, which is Review requested or Waiting on
    /// author.
    pub(crate) fn group(&self, section: Section) -> Result<Found, ConnectError> {
        if section == Section::WaitingOnAuthor {
            self.waiting.clone()
        } else {
            self.requested.clone()
        }
    }
}

/// Review requested and Waiting on author on `host`, from the
/// review-requested and reviewed-by searches and each reviewed PR's
/// activity, for the user `login`, until `deadline`. Each search and the
/// activity query go out once, however many groups are shown.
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
    let reviewed = match search_pages(host, api_base, token, REVIEWED, deadline).await {
        Ok(reviewed) => reviewed,
        Err(err) => {
            return Lifecycle {
                requested: Ok(Found {
                    incomplete: true,
                    ..requested
                }),
                waiting: Err(err),
            };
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
    let activity = fetch(host, api_base, token, login, &ids, deadline).await;

    let mut incomplete = requested.incomplete || reviewed.incomplete;
    let mut requested_rows = requested.rows;
    let mut waiting_rows = Vec::new();
    for (id, mut pull) in reviewed_rows {
        // A PR whose activity is unknown can't be placed, so it is left out
        // of both groups and the host flagged.
        let Some(activity) = id.as_deref().and_then(|id| activity.get(id)) else {
            incomplete = true;
            continue;
        };
        match place(activity) {
            Placement::UpdatedSinceReview => {
                pull.updated_since_review = true;
                requested_rows.push((id, pull));
            }
            Placement::WaitingOnAuthor => waiting_rows.push((id, pull)),
        }
    }
    Lifecycle {
        requested: Ok(Found {
            rows: requested_rows,
            incomplete,
        }),
        waiting: Ok(Found {
            rows: waiting_rows,
            incomplete,
        }),
    }
}

/// A PR's identity across the two searches.
fn key(pull: &PullSummary) -> (String, String, u64) {
    (
        pull.owner.to_ascii_lowercase(),
        pull.repo.to_ascii_lowercase(),
        pull.number,
    )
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

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    id: String,
    head_ref_oid: String,
    /// `null` for a deleted account.
    author: Option<Login>,
    /// Your latest review.
    mine: Nodes<ReviewNode>,
    reviews: Nodes<ReviewNode>,
    comments: Nodes<CommentNode>,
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
    fn activity(&self) -> Activity {
        let your_review = self.mine.nodes.last().and_then(|review| {
            Some(YourReview {
                commit: review.commit.as_ref().map(|commit| commit.oid.clone()),
                submitted_at: review.submitted_at.clone()?,
            })
        });
        // Without an author there is nobody whose activity could count.
        let author_last_spoke = self.author.as_ref().and_then(|author| {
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
        });
        Activity {
            your_review,
            head: self.head_ref_oid.clone(),
            author_last_spoke,
        }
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
}
