//! Which repos the user trusts (PLAN §5.6), through the store's public API.

use docent_store::{HeadScope, NewRepo, RepoId, Store, StoreError};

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

const OLD: &str = "6dcb09b5b57875f334f61aebed695e2e4193db5e";
const NEW: &str = "762941318ee16e59dabbacb1b4049eec22f0d303";

/// Every kind of trust that is tied to a commit, each of its own branch or PR.
const SCOPES: [HeadScope; 4] = [
    HeadScope::Branch("fix"),
    HeadScope::Branch("Fix"),
    HeadScope::Pull(7),
    HeadScope::Pull(8),
];

#[tokio::test]
async fn a_branch_or_pr_is_trusted_at_one_commit_and_no_other_is() {
    for granted in SCOPES {
        let store = Store::open_in_memory().await.unwrap();
        let repo = watched(&store, "github.com", "a").await;
        let other = watched(&store, "ghe.corp.test", "a").await;

        store
            .trust_head(repo, FORGE_ID, granted, OLD)
            .await
            .unwrap();

        for scope in SCOPES {
            let expected = (scope == granted).then(|| OLD.to_string());
            let found = store.trusted_head(repo, FORGE_ID, scope).await.unwrap();
            assert_eq!(found, expected, "{scope:?} after {granted:?}");
            // Denial: the same name on another host, and a repo that took
            // this one's name.
            for (repo, id) in [(other, FORGE_ID), (repo, "R_impostor")] {
                let found = store.trusted_head(repo, id, scope).await.unwrap();
                assert_eq!(found, None, "{scope:?} after {granted:?}");
            }
        }
        // Denial: it is never trust in the whole repo.
        assert!(!store.repo_trusted(repo, FORGE_ID).await.unwrap());
    }
}

/// Denial: the older commit isn't trusted any more.
#[tokio::test]
async fn trusting_a_branch_or_pr_again_replaces_its_commit() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "a").await;
    for scope in SCOPES {
        for head in [OLD, NEW] {
            store.trust_head(repo, FORGE_ID, scope, head).await.unwrap();
        }

        let found = store.trusted_head(repo, FORGE_ID, scope).await.unwrap();

        assert_eq!(found.as_deref(), Some(NEW), "{scope:?}");
    }
}

/// Denial: trust in the repo as a whole doesn't read as trust in a branch or
/// PR, which would cover a fork's.
#[tokio::test]
async fn trusting_a_repo_trusts_no_branch_or_pr_by_itself() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "a").await;
    store.trust_repo(repo, FORGE_ID).await.unwrap();

    for scope in SCOPES {
        let found = store.trusted_head(repo, FORGE_ID, scope).await.unwrap();

        assert_eq!(found, None, "{scope:?}");
    }
}

/// Denial: as for trust in the repo.
#[tokio::test]
async fn a_branch_or_pr_of_a_repo_that_is_not_watched_cannot_be_trusted() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "a").await;
    store.unwatch_repo(repo).await.unwrap();

    for scope in SCOPES {
        let refused = store.trust_head(repo, FORGE_ID, scope, OLD).await;

        assert_eq!(refused, Err(StoreError::RepoNotFound(repo)));
        let found = store.trusted_head(repo, FORGE_ID, scope).await.unwrap();
        assert_eq!(found, None);
    }
}

/// A store from before branch and PR trust keeps the repos it trusts.
#[tokio::test]
async fn trust_in_a_repo_survives_the_branch_and_pr_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("docent.db");
    let pool = sqlx::SqlitePool::connect_with(
        sqlx::sqlite::SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    let mut before = sqlx::migrate!("./migrations");
    before.migrations.to_mut().retain(|m| m.version < 14);
    before.run(&pool).await.expect("migrates to version 13");
    sqlx::raw_sql(
        "INSERT INTO accounts (id, forge, host, login, auth_source) \
             VALUES (1, 'github', 'github.com', 'octocat', 'gh'); \
         INSERT INTO repos (id, account_id, owner, name, default_branch, watched) \
             VALUES (1, 1, 'octocat', 'a', 'main', 1); \
         INSERT INTO trust (repo_id, scope, forge_repo_id, granted_at) \
             VALUES (1, 'repo', 'R_hello', 1);",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    let store = Store::open(&path).await.expect("migrates");

    assert!(store.repo_trusted(1, FORGE_ID).await.unwrap());
}
