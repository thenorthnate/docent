//! A fake [`Forge`] with canned answers, for tests in other crates. Built only
//! with the `fake` feature, which nothing turns on outside dev-dependencies.

use std::sync::{Mutex, PoisonError};

use crate::github::RepoName;
use crate::{
    CommentPlace, DiffSide, Forge, ManualMove, NewReview, NewReviewComment, PullOrigin,
    PullOverview, PullRef, PullStates, PullThreads, RepoError, ReviewLifecycles, ReviewThread,
    Section, SectionPulls, ThreadComment, ThreadSubject,
};

/// Answers [`Forge::search_sections`] with the same fixed value for every
/// section whatever the manual moves, [`Forge::pull_overview`] with a fixed
/// overview for any PR, and [`Forge::pull_states`] with the fixed states of
/// the PRs asked about, [`Forge::review_threads`] with fixed threads for any
/// PR, [`Forge::pull_origin`] with a fixed origin for any PR,
/// [`Forge::submit_review`] with success or a fixed error,
/// [`Forge::post_comment`] with the thread `octocat` started or that error,
/// [`Forge::reply_to_thread`] with the reply as `octocat` posted it,
/// [`Forge::review_lifecycles`] with fixed lifecycles for any PRs, and
/// records what was asked.
#[derive(Debug, Default)]
pub struct FakeForge {
    pulls: SectionPulls,
    overview: Option<PullOverview>,
    asked: Mutex<Vec<Vec<Section>>>,
    moves_asked: Mutex<Vec<Vec<ManualMove>>>,
    overviews_asked: Mutex<Vec<String>>,
    origin: Option<PullOrigin>,
    origins_asked: Mutex<Vec<String>>,
    states: PullStates,
    states_asked: Mutex<Vec<Vec<PullRef>>>,
    lifecycles: ReviewLifecycles,
    lifecycles_asked: Mutex<Vec<(Vec<PullRef>, Vec<ManualMove>)>>,
    threads: Option<PullThreads>,
    threads_asked: Mutex<Vec<String>>,
    submit_error: Option<RepoError>,
    submitted: Mutex<Vec<(String, NewReview)>>,
    posted: Mutex<Vec<(String, String, NewReviewComment)>>,
    replies_asked: Mutex<Vec<String>>,
}

impl FakeForge {
    pub fn with_pulls(pulls: SectionPulls) -> Self {
        Self {
            pulls,
            ..Self::default()
        }
    }

    /// A forge that answers every overview with `overview`. Without one,
    /// every PR is not found.
    pub fn with_overview(overview: PullOverview) -> Self {
        Self {
            overview: Some(overview),
            ..Self::default()
        }
    }

    /// A forge that answers every PR's origin with `origin`. Without one, every
    /// PR is not found.
    pub fn with_origin(origin: PullOrigin) -> Self {
        Self {
            origin: Some(origin),
            ..Self::default()
        }
    }

    /// Answers every PR's origin with `origin` too.
    pub fn and_origin(self, origin: PullOrigin) -> Self {
        Self {
            origin: Some(origin),
            ..self
        }
    }

    /// A forge that answers with `states`, kept to the PRs asked about. Unlike
    /// a real forge, it reports states even for hosts in `failures`.
    pub fn with_states(states: PullStates) -> Self {
        Self {
            states,
            ..Self::default()
        }
    }

    /// A forge that answers every question about the review lifecycle with
    /// `lifecycles`, whatever the PRs and moves.
    pub fn with_lifecycles(lifecycles: ReviewLifecycles) -> Self {
        Self {
            lifecycles,
            ..Self::default()
        }
    }

    /// A forge that answers every PR's threads with `threads`. Without them,
    /// every PR is not found.
    pub fn with_threads(threads: PullThreads) -> Self {
        Self {
            threads: Some(threads),
            ..Self::default()
        }
    }

    /// A forge that refuses every review and every comment posted on its own
    /// with `error`. Without one, all are accepted.
    pub fn failing_submits(error: RepoError) -> Self {
        Self {
            submit_error: Some(error),
            ..Self::default()
        }
    }

    /// The reviews submitted so far, each with its PR as
    /// `host/owner/name#number`, whether accepted or not.
    pub fn submitted(&self) -> Vec<(String, NewReview)> {
        self.submitted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The comments posted on their own so far, each with its PR as
    /// `host/owner/name#number` and its commit, whether accepted or not.
    pub fn posted(&self) -> Vec<(String, String, NewReviewComment)> {
        self.posted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The origins asked for so far, as `host/owner/name#number`.
    pub fn origins_asked(&self) -> Vec<String> {
        self.origins_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The threads asked for so far, as `host/owner/name#number`.
    pub fn threads_asked(&self) -> Vec<String> {
        self.threads_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The replies posted so far, as `host/owner/name#number comment_id: body`.
    pub fn replies_asked(&self) -> Vec<String> {
        self.replies_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The PRs each call to [`Forge::pull_states`] asked about, in order.
    pub fn states_asked(&self) -> Vec<Vec<PullRef>> {
        self.states_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The PRs and moves each call to [`Forge::review_lifecycles`] was given,
    /// in order.
    pub fn lifecycles_asked(&self) -> Vec<(Vec<PullRef>, Vec<ManualMove>)> {
        self.lifecycles_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The sections each search asked for together, in order.
    pub fn asked(&self) -> Vec<Vec<Section>> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The manual moves each search was given, in order.
    pub fn moves_asked(&self) -> Vec<Vec<ManualMove>> {
        self.moves_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The overviews asked for so far, as `host/owner/name#number`.
    pub fn overviews_asked(&self) -> Vec<String> {
        self.overviews_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Forge for FakeForge {
    async fn search_sections(
        &self,
        sections: &[Section],
        moved: &[ManualMove],
    ) -> Vec<SectionPulls> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(sections.to_vec());
        self.moves_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(moved.to_vec());
        vec![self.pulls.clone(); sections.len()]
    }

    async fn pull_overview(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> Result<PullOverview, RepoError> {
        let name = repo.to_string();
        self.overviews_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{host}/{name}#{number}"));
        self.overview.clone().ok_or(RepoError::PullNotFound {
            host: host.to_string(),
            repo: name,
            number,
        })
    }

    async fn pull_origin(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> Result<PullOrigin, RepoError> {
        let name = repo.to_string();
        self.origins_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{host}/{name}#{number}"));
        self.origin.clone().ok_or(RepoError::PullNotFound {
            host: host.to_string(),
            repo: name,
            number,
        })
    }

    async fn review_threads(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
    ) -> Result<PullThreads, RepoError> {
        let name = repo.to_string();
        self.threads_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{host}/{name}#{number}"));
        self.threads.clone().ok_or(RepoError::PullNotFound {
            host: host.to_string(),
            repo: name,
            number,
        })
    }

    async fn submit_review(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        review: &NewReview,
    ) -> Result<(), RepoError> {
        self.submitted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((format!("{host}/{repo}#{number}"), review.clone()));
        self.submit_error.clone().map_or(Ok(()), Err)
    }

    async fn post_comment(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        commit_sha: &str,
        comment: &NewReviewComment,
    ) -> Result<ReviewThread, RepoError> {
        self.posted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((
                format!("{host}/{repo}#{number}"),
                commit_sha.to_string(),
                comment.clone(),
            ));
        if let Some(err) = &self.submit_error {
            return Err(err.clone());
        }
        let (side, start_line, line, subject) = match comment.place {
            CommentPlace::File => (DiffSide::Right, None, None, ThreadSubject::File),
            CommentPlace::Lines { side, start, end } => (
                side,
                u32::try_from(start).ok().filter(|_| start != end),
                u32::try_from(end).ok(),
                ThreadSubject::Line,
            ),
        };
        Ok(ReviewThread {
            reply_to: Some(1),
            path: comment.path.clone(),
            side,
            line,
            start_line,
            original_line: line,
            subject,
            resolved: false,
            diff_hunk: String::new(),
            comments: vec![ThreadComment {
                author: "octocat".to_string(),
                body: comment.body.clone(),
                at: "2026-12-08T09:00:00Z".to_string(),
            }],
        })
    }

    async fn reply_to_thread(
        &self,
        host: &str,
        repo: &RepoName,
        number: u64,
        comment_id: u64,
        body: &str,
    ) -> Result<ThreadComment, RepoError> {
        self.replies_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(format!("{host}/{repo}#{number} {comment_id}: {body}"));
        Ok(ThreadComment {
            author: "octocat".to_string(),
            body: body.to_string(),
            at: "2026-12-08T09:00:00Z".to_string(),
        })
    }

    async fn pull_states(&self, pulls: &[PullRef]) -> PullStates {
        self.states_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(pulls.to_vec());
        // Failed hosts' states are passed on too, so callers must prove they
        // ignore them.
        PullStates {
            states: self
                .states
                .states
                .iter()
                .filter(|(pull, _)| pulls.contains(pull))
                .cloned()
                .collect(),
            failures: self.states.failures.clone(),
        }
    }

    async fn review_lifecycles(&self, pulls: &[PullRef], moved: &[ManualMove]) -> ReviewLifecycles {
        self.lifecycles_asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((pulls.to_vec(), moved.to_vec()));
        self.lifecycles.clone()
    }
}
