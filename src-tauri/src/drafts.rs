//! A PR's pending review comments (PLAN §5.8): local drafts in the store
//! until the review is submitted, for watched repos only.

use std::path::Path;

use docent_git::Git;
use docent_store::{Anchor, Draft, DraftId, NewDraft, Store};

use crate::changed_files::{PullRange, pr_worktree};
use crate::command_error::CommandError;
use crate::viewed::PullRef;

/// A comment as the comment box sends it, to add to a PR's pending review or
/// post on its own.
#[derive(Debug, serde::Deserialize)]
pub struct DraftInput {
    pub(crate) path: String,
    pub(crate) anchor: Anchor,
    pub(crate) body: String,
}

/// Refuses a comment with nothing to say, which GitHub would reject.
pub(crate) fn non_empty(body: &str) -> Result<(), CommandError> {
    if body.trim().is_empty() {
        return Err(CommandError {
            kind: "empty_comment",
            message: "Write something in the comment first.".to_string(),
        });
    }
    Ok(())
}

/// `pr`'s pending comments, oldest first.
pub async fn list_drafts(store: &Store, pr: &PullRef) -> Result<Vec<Draft>, CommandError> {
    let repo = store
        .watched_repo_named(&pr.host, &pr.owner, &pr.repo)
        .await?;
    Ok(store.drafts(repo.id, pr.number).await?)
}

/// Adds a pending comment to `range`'s PR, whose lines were read in its open
/// worktree's diff. The comment records both ends of that diff, since either
/// can move.
pub async fn create_draft(
    store: &Store,
    git: &Git,
    worktrees: &Path,
    range: &PullRange,
    draft: DraftInput,
) -> Result<Draft, CommandError> {
    non_empty(&draft.body)?;
    let repo = store
        .watched_repo_named(&range.host, &range.owner, &range.repo)
        .await?;
    let (clone, dest) = pr_worktree(store, git, worktrees, &range.pr()).await?;
    let (base, head) = (&range.base_sha, &range.head_sha);
    let merge_base = git
        .merge_base(&clone.path, &clone.remote, &dest, base, head)
        .await?;
    let draft = NewDraft {
        path: draft.path,
        anchor: draft.anchor,
        body: draft.body,
        head_sha: head.clone(),
        merge_base_sha: Some(merge_base),
    };
    Ok(store.create_draft(repo.id, range.number, &draft).await?)
}

/// Replaces pending comment `id`'s body.
pub async fn edit_draft(store: &Store, id: DraftId, body: &str) -> Result<Draft, CommandError> {
    non_empty(body)?;
    Ok(store.edit_draft(id, body).await?)
}

/// Drops pending comment `id`.
pub async fn delete_draft(store: &Store, id: DraftId) -> Result<(), CommandError> {
    Ok(store.delete_draft(id).await?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::pr_fixture::Fixture;
    use docent_store::Side;

    fn pr(repo: &str) -> PullRef {
        PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: repo.into(),
            number: 7,
        }
    }

    fn input(body: &str) -> DraftInput {
        DraftInput {
            path: "a.txt".into(),
            anchor: Anchor::Lines {
                side: Side::Right,
                start: 2,
                end: 3,
            },
            body: body.into(),
        }
    }

    /// An open PR and its head.
    async fn open_pr() -> (Fixture, String) {
        let f = Fixture::new(&[("a.txt", "1\n2\n3\n")]).await;
        let head = f.push(&[("a.txt", "1\ntwo\n3\n")]).await;
        (f, head)
    }

    async fn create(f: &Fixture, head: &str, body: &str) -> Result<Draft, CommandError> {
        let range = f.range("main", head);
        create_draft(&f.store, &f.git, f.data.path(), &range, input(body)).await
    }

    #[tokio::test]
    async fn a_watched_prs_drafts_are_created_edited_and_listed() {
        let (f, head) = open_pr().await;

        let created = create(&f, &head, "Rename this.").await.expect("creates");
        let edited = edit_draft(&f.store, created.id, "Rename this, please.")
            .await
            .expect("edits");

        let listed = list_drafts(&f.store, &pr("hello-world")).await.unwrap();
        assert_eq!(listed, vec![edited.clone()]);
        assert_eq!(edited.body, "Rename this, please.");
        assert_eq!(edited.path, "a.txt");
        assert_eq!(edited.head_sha, head);
        assert_eq!(
            serde_json::to_value(edited.anchor).unwrap(),
            serde_json::json!({ "kind": "lines", "side": "RIGHT", "start": 2, "end": 3 })
        );
    }

    /// The base's tip may be gone by the time the draft is placed again, but
    /// the merge base is there as long as the draft's head is.
    #[tokio::test]
    async fn a_draft_records_the_merge_base_rather_than_the_bases_tip() {
        let (f, head) = open_pr().await;
        let merge_base = f.sh_git(&["rev-parse", "main"]);
        f.sh_git(&["checkout", "--quiet", "main"]);
        f.commit(&[("b.txt", "later\n")]);

        let created = create(&f, &head, "Hm.").await.expect("creates");

        assert_eq!(created.merge_base_sha, Some(merge_base));
    }

    #[tokio::test]
    async fn a_deleted_draft_is_gone() {
        let (f, head) = open_pr().await;
        let kept = create(&f, &head, "Keep.").await.unwrap();
        let dropped = create(&f, &head, "Drop.").await.unwrap();

        delete_draft(&f.store, dropped.id).await.expect("deletes");
        let again = delete_draft(&f.store, dropped.id).await;

        assert_eq!(again.unwrap_err().kind, "draft_not_found");
        let listed = list_drafts(&f.store, &pr("Hello-World")).await.unwrap();
        assert_eq!(listed, vec![kept]);
    }

    #[tokio::test]
    async fn an_empty_comment_is_refused() {
        let (f, head) = open_pr().await;
        let created = create(&f, &head, "Fine.").await.unwrap();

        let new = create(&f, &head, " \n\t").await;
        let edit = edit_draft(&f.store, created.id, "").await;

        assert_eq!(new.unwrap_err().kind, "empty_comment");
        assert_eq!(edit.unwrap_err().kind, "empty_comment");
        let listed = list_drafts(&f.store, &pr("Hello-World")).await.unwrap();
        assert_eq!(listed, vec![created]);
    }

    #[tokio::test]
    async fn an_unwatched_repo_is_refused() {
        let (f, head) = open_pr().await;
        f.store.unwatch_repo(f.repo).await.unwrap();

        let listed = list_drafts(&f.store, &pr("Hello-World")).await;
        let created = create(&f, &head, "Hello.").await;

        assert_eq!(listed.unwrap_err().kind, "not_watched");
        assert_eq!(created.unwrap_err().kind, "not_watched");
    }
}
