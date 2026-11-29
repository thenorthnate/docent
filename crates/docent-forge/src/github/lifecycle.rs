//! The review lifecycle (PLAN §5.2): where a PR you reviewed goes, Review
//! requested or Waiting on author, from your latest review and what the
//! author did since.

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
