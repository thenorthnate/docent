//! The local Viewed checkbox on a PR's files (PLAN §5.4), for watched repos
//! only.

use docent_store::{Store, ViewedFile};

use crate::command_error::CommandError;

/// The PR whose files are ticked, as the review page's URL names it.
#[derive(Debug, serde::Deserialize)]
pub struct PullRef {
    pub(crate) host: String,
    pub(crate) owner: String,
    pub(crate) repo: String,
    pub(crate) number: u64,
}

/// The files ticked Viewed on `pr`, each with the head-side blob it was
/// ticked at.
pub async fn viewed_files(store: &Store, pr: &PullRef) -> Result<Vec<ViewedFile>, CommandError> {
    let repo = store
        .watched_repo_named(&pr.host, &pr.owner, &pr.repo)
        .await?;
    Ok(store.viewed_files(repo.id, pr.number).await?)
}

/// Ticks `path` Viewed on `pr` at its head-side `blob`, or unticks it.
pub async fn set_file_viewed(
    store: &Store,
    pr: &PullRef,
    path: &str,
    blob: Option<&str>,
    viewed: bool,
) -> Result<(), CommandError> {
    let repo = store
        .watched_repo_named(&pr.host, &pr.owner, &pr.repo)
        .await?;
    if viewed {
        store.set_viewed(repo.id, pr.number, path, blob).await?;
    } else {
        store.unset_viewed(repo.id, pr.number, path).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_store::NewRepo;

    const BLOB: &str = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad";

    fn pr(repo: &str) -> PullRef {
        PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: repo.into(),
            number: 7,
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
    async fn a_watched_prs_files_are_ticked_and_unticked() {
        let store = watching_hello_world().await;
        let hello = pr("Hello-World");

        set_file_viewed(&store, &hello, "a.rs", Some(BLOB), true)
            .await
            .expect("ticks");
        set_file_viewed(&store, &hello, "b.rs", None, true)
            .await
            .expect("ticks a deleted file");
        set_file_viewed(&store, &hello, "b.rs", None, false)
            .await
            .expect("unticks");

        let files = viewed_files(&store, &pr("hello-world")).await.unwrap();
        assert_eq!(
            serde_json::to_value(files).unwrap(),
            serde_json::json!([{ "path": "a.rs", "blob_id": BLOB }])
        );
    }

    #[tokio::test]
    async fn an_unwatched_repo_is_refused() {
        let store = watching_hello_world().await;
        let spoon = pr("Spoon-Knife");

        let listed = viewed_files(&store, &spoon).await;
        let ticked = set_file_viewed(&store, &spoon, "a.rs", Some(BLOB), true).await;

        assert_eq!(listed.unwrap_err().kind, "not_watched");
        assert_eq!(ticked.unwrap_err().kind, "not_watched");
    }
}
