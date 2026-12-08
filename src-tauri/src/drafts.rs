//! A PR's pending review comments (PLAN §5.8): local drafts in the store
//! until the review is submitted, for watched repos only.

use docent_store::{Anchor, Draft, DraftId, NewDraft, Store};

use crate::command_error::CommandError;
use crate::viewed::PullRef;

/// A comment to add to a PR's pending review, as the comment box sends it.
#[derive(Debug, serde::Deserialize)]
pub struct DraftInput {
    pub(crate) path: String,
    pub(crate) anchor: Anchor,
    pub(crate) body: String,
    /// The PR head the anchor's lines were read at.
    pub(crate) head_sha: String,
}

/// Refuses a comment with nothing to say, which GitHub would reject on submit.
fn non_empty(body: &str) -> Result<(), CommandError> {
    if body.trim().is_empty() {
        return Err(CommandError {
            kind: "empty_comment",
            message: "Write something before saving the comment.".to_string(),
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

/// Adds a pending comment to `pr`.
pub async fn create_draft(
    store: &Store,
    pr: &PullRef,
    draft: DraftInput,
) -> Result<Draft, CommandError> {
    non_empty(&draft.body)?;
    let repo = store
        .watched_repo_named(&pr.host, &pr.owner, &pr.repo)
        .await?;
    let draft = NewDraft {
        path: draft.path,
        anchor: draft.anchor,
        body: draft.body,
        head_sha: draft.head_sha,
    };
    Ok(store.create_draft(repo.id, pr.number, &draft).await?)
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

#[cfg(test)]
mod tests {
    use super::*;
    use docent_store::{NewRepo, Side};

    const HEAD: &str = "6dcb09b5b57875f334f61aebed695e2e4193db5e";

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
            path: "src/greet.rs".into(),
            anchor: Anchor::Lines {
                side: Side::Right,
                start: 2,
                end: 3,
            },
            body: body.into(),
            head_sha: HEAD.into(),
        }
    }

    async fn watching_hello_world() -> Store {
        let store = Store::open_in_memory().await.unwrap();
        let account = store.upsert_account("github.com", "octocat").await.unwrap();
        let repo = NewRepo {
            owner: "octocat".into(),
            name: "Hello-World".into(),
            default_branch: "main".into(),
        };
        store.watch_repo(account, &repo).await.unwrap();
        store
    }

    #[tokio::test]
    async fn a_watched_prs_drafts_are_created_edited_and_listed() {
        let store = watching_hello_world().await;

        let created = create_draft(&store, &pr("Hello-World"), input("Rename this."))
            .await
            .expect("creates");
        let edited = edit_draft(&store, created.id, "Rename this, please.")
            .await
            .expect("edits");

        let listed = list_drafts(&store, &pr("hello-world")).await.unwrap();
        assert_eq!(listed, vec![edited.clone()]);
        assert_eq!(edited.body, "Rename this, please.");
        assert_eq!(edited.path, "src/greet.rs");
        assert_eq!(edited.head_sha, HEAD);
        assert_eq!(
            serde_json::to_value(edited.anchor).unwrap(),
            serde_json::json!({ "kind": "lines", "side": "RIGHT", "start": 2, "end": 3 })
        );
    }

    #[tokio::test]
    async fn a_deleted_draft_is_gone() {
        let store = watching_hello_world().await;
        let kept = create_draft(&store, &pr("Hello-World"), input("Keep."))
            .await
            .unwrap();
        let dropped = create_draft(&store, &pr("Hello-World"), input("Drop."))
            .await
            .unwrap();

        delete_draft(&store, dropped.id).await.expect("deletes");
        let again = delete_draft(&store, dropped.id).await;

        assert_eq!(again.unwrap_err().kind, "draft_not_found");
        let listed = list_drafts(&store, &pr("Hello-World")).await.unwrap();
        assert_eq!(listed, vec![kept]);
    }

    #[tokio::test]
    async fn an_empty_comment_is_refused() {
        let store = watching_hello_world().await;
        let created = create_draft(&store, &pr("Hello-World"), input("Fine."))
            .await
            .unwrap();

        let new = create_draft(&store, &pr("Hello-World"), input(" \n\t")).await;
        let edit = edit_draft(&store, created.id, "").await;

        assert_eq!(new.unwrap_err().kind, "empty_comment");
        assert_eq!(edit.unwrap_err().kind, "empty_comment");
        let listed = list_drafts(&store, &pr("Hello-World")).await.unwrap();
        assert_eq!(listed, vec![created]);
    }

    #[tokio::test]
    async fn an_unwatched_repo_is_refused() {
        let store = watching_hello_world().await;
        let spoon = pr("Spoon-Knife");

        let listed = list_drafts(&store, &spoon).await;
        let created = create_draft(&store, &spoon, input("Hello.")).await;

        assert_eq!(listed.unwrap_err().kind, "not_watched");
        assert_eq!(created.unwrap_err().kind, "not_watched");
    }
}
