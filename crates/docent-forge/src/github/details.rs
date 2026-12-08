//! CI status, review state, size and head commit for inbox rows: one GraphQL query per
//! 100 PRs, by the node IDs the search returned.

use std::collections::HashMap;

use tokio::time::Instant;

use super::ci_status;
use super::nodes::{self, Nodes};
use crate::{Host, PullDetails, ReviewState, Token};

const QUERY: &str = "query($ids: [ID!]!) { nodes(ids: $ids) { ... on PullRequest { \
    id headRefOid additions deletions changedFiles reviewDecision reviews(first: 0, states: [APPROVED, CHANGES_REQUESTED, COMMENTED, DISMISSED]) { totalCount } \
    commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } } } }";

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct PullNode {
    id: String,
    head_ref_oid: String,
    additions: u64,
    deletions: u64,
    changed_files: u64,
    review_decision: Option<String>,
    /// Submitted reviews only: the viewer's pending draft doesn't count.
    reviews: Count,
    commits: Nodes<CommitNode>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Count {
    total_count: u64,
}

#[derive(serde::Deserialize)]
struct CommitNode {
    commit: Commit,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Commit {
    status_check_rollup: Option<Rollup>,
}

#[derive(serde::Deserialize)]
struct Rollup {
    state: String,
}

impl PullNode {
    fn details(&self) -> PullDetails {
        let rollup = self
            .commits
            .nodes
            .last()
            .and_then(|node| node.commit.status_check_rollup.as_ref());
        let ci = ci_status(rollup.map(|rollup| rollup.state.as_str()));
        let review = match self.review_decision.as_deref() {
            Some("APPROVED") => ReviewState::Approved,
            Some("CHANGES_REQUESTED") => ReviewState::ChangesRequested,
            Some("REVIEW_REQUIRED") => ReviewState::ReviewRequired,
            // No decision: the repo doesn't require reviews.
            _ if self.reviews.total_count > 0 => ReviewState::Reviewed,
            _ => ReviewState::NoReviews,
        };
        PullDetails {
            ci,
            review,
            additions: self.additions,
            deletions: self.deletions,
            changed_files: self.changed_files,
            head_sha: self.head_ref_oid.clone(),
        }
    }
}

/// The details of the PRs with node IDs `ids`, keyed by ID, until
/// `deadline`. They're extras, so failures aren't reported: the rows left
/// show without details.
pub(crate) async fn fetch(
    host: &Host,
    api_base: &str,
    token: &Token,
    ids: &[&str],
    deadline: Instant,
) -> HashMap<String, PullDetails> {
    // Rows look their details up by their own ID, so a node Docent didn't
    // ask for is never shown.
    nodes::pulls::<PullNode>(host, api_base, token, QUERY, ids, None, deadline)
        .await
        .into_iter()
        .map(|pull| (pull.id.clone(), pull.details()))
        .collect()
}
