//! The `Forge` trait: what Docent asks of a forge, across every connected
//! host. GitHub (through [`crate::Accounts`]) is the only implementation for
//! now; the test fake keeps it from being shaped around GitHub alone.

use std::future::Future;

use crate::github::RepoName;
use crate::{
    ConnectError, NewReview, NewReviewComment, PullOverview, PullThreads, RepoError, ReviewThread,
    ThreadComment,
};

/// An open pull request, as an inbox row shows it. Everything here came from
/// the forge, so the UI shows it as text only.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PullSummary {
    pub host: String,
    pub owner: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    /// The author's login.
    pub author: String,
    /// When the PR was opened, as the forge's RFC 3339 timestamp.
    pub created_at: String,
    /// The PR's description as the author wrote it (Markdown), or `None`
    /// when it has none. Untrusted: shown as text, never as HTML.
    pub body: Option<String>,
    /// CI status, review state and size, or `None` when the forge couldn't
    /// say. They're extras: a row without them still shows.
    pub details: Option<PullDetails>,
    /// In Review requested because you reviewed it and the author has acted
    /// since, not because your review is requested now.
    pub updated_since_review: bool,
    /// In Waiting on author only because you moved it there by hand, so
    /// **Back to inbox** can undo it.
    pub moved_by_hand: bool,
}

/// What an inbox row shows beyond the search result.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PullDetails {
    pub ci: CiStatus,
    pub review: ReviewState,
    /// Lines added and deleted, and files changed, across the whole PR.
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    /// The head commit, which a manual move to Waiting on author records.
    pub head_sha: String,
}

/// The combined state of the checks on a PR's head commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CiStatus {
    Passing,
    Failing,
    /// Still running, or waiting on a check that hasn't reported.
    Pending,
    /// The head commit has no checks or statuses.
    NoChecks,
}

/// Where a PR stands with its reviewers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    /// The repo requires an approving review and there isn't one yet.
    ReviewRequired,
    /// Reviewed, in a repo that doesn't require reviews, so there's no
    /// decision.
    Reviewed,
    /// No reviews, in a repo that doesn't require them.
    NoReviews,
}

/// A host that could not be asked, and why.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct HostFailure {
    pub host: String,
    pub error: ConnectError,
}

/// An inbox section the forge searches for. The UI names one in snake case,
/// like `review_requested`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Section {
    /// Open PRs that request the user's review, directly or through a team,
    /// and PRs they reviewed whose author has acted since.
    ReviewRequested,
    /// Open PRs the user reviewed whose author hasn't acted since.
    WaitingOnAuthor,
    /// Open PRs assigned to the user.
    Assigned,
    /// Open PRs the user opened.
    Authored,
    /// Open PRs that mention the user.
    Mentioned,
}

/// The PRs found on the hosts that answered, and the hosts that didn't.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct SectionPulls {
    pub pulls: Vec<PullSummary>,
    pub failures: Vec<HostFailure>,
    /// Hosts that answered, but whose results were cut short: the forge said
    /// so, or there were more than Docent fetches.
    pub incomplete: Vec<String>,
}

/// A PR, named by where it lives.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize)]
pub struct PullRef {
    pub host: String,
    pub owner: String,
    pub repo: String,
    pub number: u64,
}

/// A PR the user moved to Waiting on author by hand. Docent keeps these
/// locally; the forge never hears of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualMove {
    pub pull: PullRef,
    /// When it was moved, as an RFC 3339 timestamp in UTC.
    pub moved_at: String,
    /// The PR's head commit when it was moved.
    pub head_sha: String,
}

/// Where the review of a PR opened in Docent stands (PLAN §5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStage {
    /// You haven't reviewed it, your review is requested, or it's yours.
    Open,
    /// You reviewed it or moved it by hand, and it has had new commits, its
    /// author's words or, if moved, a request for your review since.
    Updated,
    /// You reviewed it, and its author hasn't acted since.
    Waiting,
    /// It waits only because you moved it by hand, which can be undone.
    Moved,
}

/// One PR's place in the review lifecycle.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PullLifecycle {
    #[serde(flatten)]
    pub pull: PullRef,
    pub stage: ReviewStage,
    /// You opened it, so there is no other author to wait on.
    pub yours: bool,
    /// The head commit, which a manual move to Waiting on author records.
    pub head_sha: String,
}

/// The review lifecycle of the PRs asked about, and the hosts that couldn't
/// be asked. A PR the forge couldn't find is in neither.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewLifecycles {
    pub pulls: Vec<PullLifecycle>,
    pub failures: Vec<HostFailure>,
}

/// Which repo a PR's branch is in. Trust in a repo covers its own branches only
/// (PLAN §5.6), so a forge answers [`HeadRepo::Same`] only when it is sure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadRepo {
    /// The repo the PR is in.
    Same,
    Fork,
    /// It was deleted, or the forge didn't say.
    Unknown,
}

/// The repo a PR is in, and where its branch is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullOrigin {
    /// The forge's own ID for the repo. Unlike its name, it stays with the repo
    /// through a rename, and no other repo can take it.
    pub repo_id: String,
    pub head_repo: HeadRepo,
}

/// Whether a PR is still open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullState {
    Open,
    Closed,
    Merged,
}

impl PullState {
    /// Closed or merged: done with, either way.
    pub fn is_done(self) -> bool {
        matches!(self, Self::Closed | Self::Merged)
    }
}

/// The states the forge reported, and the hosts that couldn't be asked. A
/// PR the forge didn't report on, say because it is gone or the account
/// can't see it, is in neither.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PullStates {
    /// In the order the PRs were asked about.
    pub states: Vec<(PullRef, PullState)>,
    pub failures: Vec<HostFailure>,
}

/// A forge, across every connected host.
pub trait Forge: Sync {
    /// The open PRs in each of `sections`, from every connected host: one
    /// answer per section, in order. Each host is asked on its own, so one
    /// failing host doesn't hide the others. `moved` are the PRs moved to
    /// Waiting on author by hand, which place PRs in Review requested and
    /// Waiting on author.
    ///
    /// Sections that share a search, like the review lifecycle's groups,
    /// share one fetch per host, so ask for them together. A host's sections
    /// are searched one after another, so ask for sections that share
    /// nothing in calls of their own.
    fn search_sections(
        &self,
        sections: &[Section],
        moved: &[ManualMove],
    ) -> impl Future<Output = Vec<SectionPulls>> + Send;

    /// The open PRs in `section`, from every connected host: a call to
    /// [`Forge::search_sections`] with that section alone.
    fn search(
        &self,
        section: Section,
        moved: &[ManualMove],
    ) -> impl Future<Output = SectionPulls> + Send {
        async move {
            self.search_sections(&[section], moved)
                .await
                .pop()
                .unwrap_or_default()
        }
    }

    /// The description, checks and timeline of PR `number` in `repo` on
    /// `host`, for the review page's Overview tab.
    fn pull_overview(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> impl Future<Output = Result<PullOverview, RepoError>> + Send;

    /// The repo PR `number` in `repo` on `host` is in, and whether its branch
    /// is there too or in a fork.
    fn pull_origin(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> impl Future<Output = Result<PullOrigin, RepoError>> + Send;

    /// The review threads on PR `number` in `repo` on `host`, for showing
    /// them in the diff.
    fn review_threads(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> impl Future<Output = Result<PullThreads, RepoError>> + Send;

    /// Submits `review` on PR `number` in `repo` on `host`, as one review
    /// with all its comments. Fails with [`RepoError::PendingReview`],
    /// sending nothing, if you already have a pending review there.
    fn submit_review(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        review: &NewReview,
    ) -> impl Future<Output = Result<(), RepoError>> + Send;

    /// Posts `comment` on PR `number` in `repo` on `host` right away, on its
    /// own rather than in a review with others, and returns the thread it
    /// starts. Its lines were read at the head `commit_sha`. Never retried,
    /// so it can't go out twice. Fails with [`RepoError::PendingReview`] if
    /// the forge won't take it beside a pending review.
    fn post_comment(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        commit_sha: &str,
        comment: &NewReviewComment,
    ) -> impl Future<Output = Result<ReviewThread, RepoError>> + Send;

    /// Posts `body` as a reply to review comment `comment_id` on PR `number`
    /// in `repo` on `host`, right away rather than into a pending review,
    /// and returns the reply as posted. A comment that isn't on that PR is
    /// not found.
    fn reply_to_thread(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        comment_id: u64,
        body: &str,
    ) -> impl Future<Output = Result<ThreadComment, RepoError>> + Send;

    /// Whether each of `pulls` is open, closed or merged, asking each host
    /// once for all of its PRs. A host that fails reports no states at all.
    fn pull_states(&self, pulls: &[PullRef]) -> impl Future<Output = PullStates> + Send;

    /// Where the review of each of `pulls` stands, asking each host about its
    /// PRs by repo and number, without a search. `moved` are the PRs moved to
    /// Waiting on author by hand. A host that fails answers for none of its
    /// PRs.
    fn review_lifecycles(
        &self,
        pulls: &[PullRef],
        moved: &[ManualMove],
    ) -> impl Future<Output = ReviewLifecycles> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ui_receives_pulls_failures_and_incomplete_hosts() {
        let found = SectionPulls {
            pulls: vec![PullSummary {
                host: "github.com".to_string(),
                owner: "octocat".to_string(),
                repo: "Hello-World".to_string(),
                number: 1347,
                title: "Fix the greeting".to_string(),
                author: "mona".to_string(),
                created_at: "2026-11-10T09:00:00Z".to_string(),
                body: Some("Say hello properly.".to_string()),
                details: None,
                updated_since_review: true,
                moved_by_hand: false,
            }],
            failures: vec![HostFailure {
                host: "ghe.corp.test".to_string(),
                error: ConnectError::HttpStatus {
                    host: "ghe.corp.test".to_string(),
                    status: 503,
                },
            }],
            incomplete: vec!["github.com".to_string()],
        };

        assert_eq!(
            serde_json::to_value(&found).unwrap(),
            serde_json::json!({
                "pulls": [{
                    "host": "github.com",
                    "owner": "octocat",
                    "repo": "Hello-World",
                    "number": 1347,
                    "title": "Fix the greeting",
                    "author": "mona",
                    "created_at": "2026-11-10T09:00:00Z",
                    "body": "Say hello properly.",
                    "details": null,
                    "updated_since_review": true,
                    "moved_by_hand": false,
                }],
                "failures": [{
                    "host": "ghe.corp.test",
                    "error": {
                        "kind": "http_status",
                        "message": "ghe.corp.test answered with HTTP 503.",
                    },
                }],
                "incomplete": ["github.com"],
            })
        );
    }
}
