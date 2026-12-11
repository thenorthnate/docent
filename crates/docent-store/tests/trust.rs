//! Which repos the user trusts (PLAN §5.6), through the store's public API.

use docent_store::{NewRepo, RepoId, Store, StoreError};

/// The forge's own ID for a repo, which a rename doesn't change.
const FORGE_ID: &str = "R_hello";

async fn watched(store: &Store, host: &str, name: &str) -> RepoId {
    let account = store.upsert_account(host, "octocat").await.unwrap();
    let repo = NewRepo {
        owner: "octocat".to_string(),
        name: name.to_string(),
        default_branch: "main".to_string(),
    };
    store.watch_repo(account, &repo).await.unwrap().id
}

#[tokio::test]
async fn a_repo_is_untrusted_until_it_is_trusted() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "a").await;
    assert!(!store.repo_trusted(repo, FORGE_ID).await.unwrap());

    store.trust_repo(repo, FORGE_ID).await.unwrap();
    store
        .trust_repo(repo, FORGE_ID)
        .await
        .expect("trusting again is fine");

    assert!(store.repo_trusted(repo, FORGE_ID).await.unwrap());
}

#[tokio::test]
async fn trust_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("docent.db");
    let store = Store::open(&path).await.unwrap();
    let repo = watched(&store, "github.com", "a").await;
    store.trust_repo(repo, FORGE_ID).await.unwrap();
    store.close().await;

    let reopened = Store::open(&path).await.unwrap();

    assert!(reopened.repo_trusted(repo, FORGE_ID).await.unwrap());
}

/// Denial: including the same owner and name on another host.
#[tokio::test]
async fn trusting_one_repo_does_not_trust_another() {
    let store = Store::open_in_memory().await.unwrap();
    let trusted = watched(&store, "github.com", "a").await;
    let other_name = watched(&store, "github.com", "b").await;
    let other_host = watched(&store, "ghe.corp.test", "a").await;

    store.trust_repo(trusted, FORGE_ID).await.unwrap();

    assert!(!store.repo_trusted(other_name, FORGE_ID).await.unwrap());
    assert!(!store.repo_trusted(other_host, FORGE_ID).await.unwrap());
}

/// Denial: the repo may have been unwatched since the dialog opened.
#[tokio::test]
async fn a_repo_that_is_not_watched_cannot_be_trusted() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "a").await;
    store.unwatch_repo(repo).await.unwrap();

    for id in [repo, 999] {
        let refused = store.trust_repo(id, FORGE_ID).await;

        assert_eq!(refused, Err(StoreError::RepoNotFound(id)));
        assert!(!store.repo_trusted(id, FORGE_ID).await.unwrap());
    }
}

/// Denial: someone else's repo can take the name of one that was renamed or
/// deleted. Trusting the new one moves the trust to it.
#[tokio::test]
async fn trust_does_not_pass_to_another_repo_that_takes_the_name() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "a").await;
    store.trust_repo(repo, FORGE_ID).await.unwrap();

    assert!(!store.repo_trusted(repo, "R_impostor").await.unwrap());

    store.trust_repo(repo, "R_impostor").await.unwrap();

    assert!(store.repo_trusted(repo, "R_impostor").await.unwrap());
    assert!(!store.repo_trusted(repo, FORGE_ID).await.unwrap());
}
