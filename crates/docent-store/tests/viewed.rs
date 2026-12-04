//! The local Viewed checkbox per PR file (PLAN §5.4), through the store's
//! public API.

use docent_store::{NewRepo, RepoId, Store, ViewedFile};

const BLOB: &str = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad";
const OTHER_BLOB: &str = "8ab686eafeb1f44702738c8b0f24f2567c36da6d";

async fn watched(store: &Store, name: &str) -> RepoId {
    let account = store.upsert_account("github.com", "octocat").await.unwrap();
    let repo = NewRepo {
        owner: "octocat".to_string(),
        name: name.to_string(),
        default_branch: "main".to_string(),
    };
    store.watch_repo(account, &repo).await.unwrap().id
}

fn viewed(path: &str, blob: Option<&str>) -> ViewedFile {
    ViewedFile {
        path: path.to_string(),
        blob_id: blob.map(str::to_string),
    }
}

#[tokio::test]
async fn a_viewed_file_is_remembered_with_its_blob() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "a").await;

    store
        .set_viewed(repo, 7, "src/main.rs", Some(BLOB))
        .await
        .expect("marks viewed");
    store
        .set_viewed(repo, 7, "gone.txt", None)
        .await
        .expect("marks a deleted file viewed");

    assert_eq!(
        store.viewed_files(repo, 7).await.expect("lists"),
        [viewed("gone.txt", None), viewed("src/main.rs", Some(BLOB))]
    );
}

/// The file changed and was viewed again: only its new blob counts.
#[tokio::test]
async fn viewing_again_keeps_the_new_blob() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "a").await;

    store.set_viewed(repo, 7, "a.rs", Some(BLOB)).await.unwrap();
    store
        .set_viewed(repo, 7, "a.rs", Some(OTHER_BLOB))
        .await
        .unwrap();

    assert_eq!(
        store.viewed_files(repo, 7).await.unwrap(),
        [viewed("a.rs", Some(OTHER_BLOB))]
    );
}

#[tokio::test]
async fn each_pr_has_its_own_viewed_files() {
    let store = Store::open_in_memory().await.unwrap();
    let (a, b) = (watched(&store, "a").await, watched(&store, "b").await);

    store.set_viewed(a, 7, "a.rs", Some(BLOB)).await.unwrap();

    for (repo, number) in [(a, 8), (b, 7)] {
        let files = store.viewed_files(repo, number).await.unwrap();
        assert_eq!(files, [], "{repo}#{number}");
    }
}

#[tokio::test]
async fn unticking_forgets_the_file() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "a").await;
    store.set_viewed(repo, 7, "a.rs", Some(BLOB)).await.unwrap();
    store.set_viewed(repo, 7, "b.rs", Some(BLOB)).await.unwrap();

    store.unset_viewed(repo, 7, "a.rs").await.expect("unticks");
    store
        .unset_viewed(repo, 7, "never-viewed.rs")
        .await
        .expect("unticking an unticked file does nothing");

    assert_eq!(
        store.viewed_files(repo, 7).await.unwrap(),
        [viewed("b.rs", Some(BLOB))]
    );
}

/// The PR has closed and its worktree is gone, so nothing will show its
/// files again.
#[tokio::test]
async fn forgetting_a_prs_worktree_forgets_its_viewed_files() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "a").await;
    store
        .record_worktree(repo, 7, "/code/x", "origin")
        .await
        .unwrap();
    store.set_viewed(repo, 7, "a.rs", Some(BLOB)).await.unwrap();
    store.set_viewed(repo, 8, "a.rs", Some(BLOB)).await.unwrap();

    store.forget_worktree(repo, 7).await.unwrap();

    assert_eq!(store.viewed_files(repo, 7).await.unwrap(), []);
    assert_eq!(store.viewed_files(repo, 8).await.unwrap().len(), 1);
}
