//! Submitting a PR's pending comments as one review (PLAN §5.8), or posting
//! one comment on its own. The drafts stay in the store until the forge
//! accepts the review.

use docent_forge::{
    CommentPlace, DiffSide, Forge, NewReview, NewReviewComment, ReviewEvent, ReviewThread,
};
use docent_store::{Anchor, Draft, Side, Store, StoreError};

use crate::command_error::CommandError;
use crate::drafts::{DraftInput, non_empty};
use crate::review::watched_repo;
use crate::viewed::PullRef;

/// The review as **Submit review** sends it.
#[derive(Debug, serde::Deserialize)]
pub struct ReviewInput {
    /// The PR head the page shows, which every draft must be anchored at.
    pub(crate) head_sha: String,
    pub(crate) event: ReviewEvent,
    /// The summary; blank for none.
    pub(crate) body: String,
}

fn refused(kind: &'static str, message: &str) -> CommandError {
    CommandError {
        kind,
        message: message.to_string(),
    }
}

fn place(anchor: Anchor) -> CommentPlace {
    match anchor {
        Anchor::File => CommentPlace::File,
        Anchor::Lines { side, start, end } => CommentPlace::Lines {
            side: match side {
                Side::Left => DiffSide::Left,
                Side::Right => DiffSide::Right,
            },
            start,
            end,
        },
    }
}

/// Sends all of `pr`'s pending comments as one review, then drops them. Any
/// that are stale or were written on another head than `review.head_sha`
/// block it, as does an empty review GitHub would refuse. If the forge
/// refuses it, the comments are kept.
pub async fn submit_review(
    forge: &impl Forge,
    store: &Store,
    pr: &PullRef,
    review: ReviewInput,
) -> Result<(), CommandError> {
    let (name, repo) = watched_repo(store, &pr.host, &pr.owner, &pr.repo).await?;
    let drafts = store.drafts(repo.id, pr.number).await?;
    // A blank summary is none; any other is sent as written.
    let body = (!review.body.trim().is_empty()).then(|| review.body.clone());
    if drafts.is_empty() && body.is_none() && review.event != ReviewEvent::Approve {
        return Err(refused(
            "empty_review",
            "Add a comment or a summary before submitting.",
        ));
    }
    if drafts.iter().any(|draft| draft.stale) {
        return Err(refused(
            "stale_drafts",
            "Some comments are stale. Place them again or drop them, then submit.",
        ));
    }
    if drafts.iter().any(|draft| draft.head_sha != review.head_sha) {
        return Err(refused(
            "drafts_out_of_date",
            "Some comments are still on another commit of this pull request. Open the pull request again to move them to this one, then submit.",
        ));
    }
    let comments = drafts
        .iter()
        .map(|draft| NewReviewComment {
            path: draft.path.clone(),
            body: draft.body.clone(),
            place: place(draft.anchor),
        })
        .collect();
    let new = NewReview {
        commit_sha: review.head_sha,
        event: review.event,
        body,
        comments,
    };
    forge
        .submit_review(&pr.host, &name, pr.number, &new)
        .await?;
    // The review replaces a move to Waiting on author by hand, whose age would
    // otherwise mark the PR as updated since. It went out, so failing to drop
    // the move isn't a failed submit.
    if let Err(err) = store.remove_waiting(repo.id, pr.number).await {
        eprintln!("Could not drop the move of {name}#{}: {err}", pr.number);
    }
    clear(store, &drafts).await
}

/// Posts `comment` on `pr` right away, leaving the pending comments alone, and
/// returns the thread it starts. Its lines were read at `head_sha`.
pub async fn post_comment(
    forge: &impl Forge,
    store: &Store,
    pr: &PullRef,
    head_sha: &str,
    comment: DraftInput,
) -> Result<ReviewThread, CommandError> {
    let (name, _) = watched_repo(store, &pr.host, &pr.owner, &pr.repo).await?;
    non_empty(&comment.body)?;
    let comment = NewReviewComment {
        path: comment.path,
        body: comment.body,
        place: place(comment.anchor),
    };
    Ok(forge
        .post_comment(&pr.host, &name, pr.number, head_sha, &comment)
        .await?)
}

/// Drops the comments that went out. One already dropped is fine; any other
/// failure is reported, since the review itself went out.
async fn clear(store: &Store, sent: &[Draft]) -> Result<(), CommandError> {
    for draft in sent {
        match store.delete_draft(draft.id).await {
            Ok(()) | Err(StoreError::DraftNotFound(_)) => {}
            Err(err) => {
                return Err(refused(
                    "submitted_not_cleared",
                    &format!(
                        "The review was submitted, but its comments could not be cleared here: {err}. Drop them before submitting again."
                    ),
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_forge::{FakeForge, RepoError};
    use docent_store::{NewDraft, NewRepo, RepoId};

    const HEAD: &str = "6dcb09b5b57875f334f61aebed695e2e4193db5e";
    const BASE: &str = "3333333333333333333333333333333333333333";
    const NEWER: &str = "7fd1a60b01f91b314f59955a4e4d4e80d8edf11d";

    fn pr(repo: &str) -> PullRef {
        PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: repo.into(),
            number: 7,
        }
    }

    fn input(event: ReviewEvent, body: &str) -> ReviewInput {
        ReviewInput {
            head_sha: HEAD.into(),
            event,
            body: body.into(),
        }
    }

    async fn watching_hello_world() -> (Store, RepoId) {
        let store = Store::open_in_memory().await.unwrap();
        let account = store.upsert_account("github.com", "octocat").await.unwrap();
        let repo = NewRepo {
            owner: "octocat".into(),
            name: "Hello-World".into(),
            default_branch: "main".into(),
        };
        let id = store.watch_repo(account, &repo).await.unwrap().id;
        (store, id)
    }

    async fn draft(store: &Store, repo: RepoId, anchor: Anchor, body: &str) -> Draft {
        let draft = NewDraft {
            path: "src/greet.rs".into(),
            anchor,
            body: body.into(),
            head_sha: HEAD.into(),
            merge_base_sha: Some(BASE.into()),
        };
        store.create_draft(repo, 7, &draft).await.unwrap()
    }

    fn lines(side: Side, start: u64, end: u64) -> Anchor {
        Anchor::Lines { side, start, end }
    }

    #[tokio::test]
    async fn every_draft_goes_out_in_one_review_and_is_then_cleared() {
        let (store, repo) = watching_hello_world().await;
        draft(&store, repo, lines(Side::Right, 2, 3), "Rename this.").await;
        draft(&store, repo, Anchor::File, "Split this file.").await;
        let forge = FakeForge::default();

        submit_review(
            &forge,
            &store,
            &pr("hello-world"),
            input(ReviewEvent::RequestChanges, "A few things."),
        )
        .await
        .expect("submits");

        let comment = |body: &str, place| NewReviewComment {
            path: "src/greet.rs".into(),
            body: body.into(),
            place,
        };
        assert_eq!(
            forge.submitted(),
            vec![(
                "github.com/octocat/hello-world#7".to_string(),
                NewReview {
                    commit_sha: HEAD.into(),
                    event: ReviewEvent::RequestChanges,
                    body: Some("A few things.".into()),
                    comments: vec![
                        comment(
                            "Rename this.",
                            CommentPlace::Lines {
                                side: DiffSide::Right,
                                start: 2,
                                end: 3
                            }
                        ),
                        comment("Split this file.", CommentPlace::File),
                    ],
                }
            )]
        );
        assert_eq!(store.drafts(repo, 7).await.unwrap(), vec![]);
    }

    /// Left behind, the move would mark the PR as updated by its author.
    #[tokio::test]
    async fn a_submitted_review_replaces_a_move_by_hand_and_a_refused_one_does_not() {
        let (store, repo) = watching_hello_world().await;
        store.move_to_waiting(repo, 7, HEAD).await.unwrap();
        store.move_to_waiting(repo, 8, HEAD).await.unwrap();
        let refusing = FakeForge::failing_submits(RepoError::ReviewRejected("github.com".into()));
        let approve = || input(ReviewEvent::Approve, "");
        let moved = || async {
            let moves = store.waiting_moves().await.unwrap();
            moves.iter().map(|m| m.number).collect::<Vec<_>>()
        };

        submit_review(&refusing, &store, &pr("Hello-World"), approve())
            .await
            .unwrap_err();
        assert_eq!(moved().await, vec![7, 8]);

        submit_review(&FakeForge::default(), &store, &pr("Hello-World"), approve())
            .await
            .expect("submits");
        assert_eq!(moved().await, vec![8]);
    }

    #[tokio::test]
    async fn a_refused_review_keeps_the_drafts() {
        let (store, repo) = watching_hello_world().await;
        let kept = draft(&store, repo, lines(Side::Left, 4, 4), "Why?").await;
        let forge = FakeForge::failing_submits(RepoError::PendingReview {
            host: "github.com".into(),
            repo: "octocat/Hello-World".into(),
            number: 7,
        });

        let err = submit_review(
            &forge,
            &store,
            &pr("Hello-World"),
            input(ReviewEvent::Comment, ""),
        )
        .await
        .unwrap_err();

        assert_eq!(err.kind, "pending_review");
        assert_eq!(store.drafts(repo, 7).await.unwrap(), vec![kept]);
    }

    #[tokio::test]
    async fn a_stale_draft_blocks_the_review_without_asking_the_forge() {
        let (store, repo) = watching_hello_world().await;
        let stale = draft(&store, repo, lines(Side::Right, 2, 2), "Hm.").await;
        store
            .reanchor_draft(&stale, BASE, NEWER, None)
            .await
            .unwrap();
        let forge = FakeForge::default();

        let err = submit_review(
            &forge,
            &store,
            &pr("Hello-World"),
            input(ReviewEvent::Approve, ""),
        )
        .await
        .unwrap_err();

        assert_eq!(err.kind, "stale_drafts");
        assert_eq!(forge.submitted(), vec![]);
        assert_eq!(store.drafts(repo, 7).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_draft_on_another_head_blocks_the_review() {
        let (store, repo) = watching_hello_world().await;
        draft(&store, repo, lines(Side::Right, 2, 2), "Hm.").await;
        let forge = FakeForge::default();
        let review = ReviewInput {
            head_sha: NEWER.into(),
            ..input(ReviewEvent::Comment, "")
        };

        let err = submit_review(&forge, &store, &pr("Hello-World"), review)
            .await
            .unwrap_err();

        assert_eq!(err.kind, "drafts_out_of_date");
        assert_eq!(forge.submitted(), vec![]);
    }

    #[tokio::test]
    async fn an_empty_review_is_refused_unless_it_approves() {
        let (store, _) = watching_hello_world().await;
        let forge = FakeForge::default();

        for event in [ReviewEvent::Comment, ReviewEvent::RequestChanges] {
            let err = submit_review(&forge, &store, &pr("Hello-World"), input(event, " \n"))
                .await
                .unwrap_err();
            assert_eq!(err.kind, "empty_review", "{event:?}");
        }
        submit_review(
            &forge,
            &store,
            &pr("Hello-World"),
            input(ReviewEvent::Approve, " "),
        )
        .await
        .expect("approves");

        let sent = forge.submitted();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1.body, None, "a blank summary is none");
    }

    #[tokio::test]
    async fn an_unwatched_repo_is_refused_without_asking_the_forge() {
        let (store, _) = watching_hello_world().await;
        let forge = FakeForge::default();

        let err = submit_review(
            &forge,
            &store,
            &pr("Spoon-Knife"),
            input(ReviewEvent::Approve, ""),
        )
        .await
        .unwrap_err();

        assert_eq!(err.kind, "not_watched");
        assert_eq!(forge.submitted(), vec![]);
    }

    fn comment(body: &str) -> DraftInput {
        DraftInput {
            path: "src/greet.rs".into(),
            anchor: lines(Side::Right, 2, 3),
            body: body.into(),
        }
    }

    #[tokio::test]
    async fn a_comment_posted_on_its_own_leaves_the_drafts_alone() {
        let (store, repo) = watching_hello_world().await;
        let kept = draft(&store, repo, Anchor::File, "Split this file.").await;
        let forge = FakeForge::default();

        let thread = post_comment(
            &forge,
            &store,
            &pr("hello-world"),
            HEAD,
            comment("Rename this."),
        )
        .await
        .expect("posts");

        assert_eq!(thread.comments[0].body, "Rename this.");
        assert_eq!(
            forge.posted(),
            vec![(
                "github.com/octocat/hello-world#7".to_string(),
                HEAD.to_string(),
                NewReviewComment {
                    path: "src/greet.rs".into(),
                    body: "Rename this.".into(),
                    place: CommentPlace::Lines {
                        side: DiffSide::Right,
                        start: 2,
                        end: 3
                    },
                }
            )]
        );
        assert_eq!(forge.submitted(), vec![]);
        assert_eq!(store.drafts(repo, 7).await.unwrap(), vec![kept]);
    }

    #[tokio::test]
    async fn a_blank_comment_is_refused_without_asking_the_forge() {
        let (store, _) = watching_hello_world().await;
        let forge = FakeForge::default();

        let err = post_comment(&forge, &store, &pr("Hello-World"), HEAD, comment(" \n\t"))
            .await
            .unwrap_err();

        assert_eq!(err.kind, "empty_comment");
        assert_eq!(forge.posted(), vec![]);
    }

    #[tokio::test]
    async fn a_comment_on_an_unwatched_repo_is_refused_without_asking_the_forge() {
        let (store, _) = watching_hello_world().await;
        let forge = FakeForge::default();

        for (repo, kind) in [("Spoon-Knife", "not_watched"), ("..", "invalid_name")] {
            let err = post_comment(&forge, &store, &pr(repo), HEAD, comment("Hi."))
                .await
                .unwrap_err();
            assert_eq!(err.kind, kind);
        }

        assert_eq!(forge.posted(), vec![]);
    }
}
