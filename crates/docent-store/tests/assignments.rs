//! Which agent profile an account or repo uses (PLAN §4), through the store's
//! public API.

use docent_store::{NewAgentProfile, NewRepo, ProfileId, RepoId, Store, StoreError};

async fn profile(store: &Store, name: &str) -> ProfileId {
    let profile = NewAgentProfile {
        name: name.to_string(),
        command: "agent".to_string(),
        args: vec![],
        env: vec![],
    };
    store.create_agent_profile(&profile).await.expect("creates")
}

async fn repo(store: &Store, host: &str, name: &str) -> RepoId {
    let account = store.upsert_account(host, "mona").await.expect("account");
    let repo = NewRepo {
        owner: "octocat".to_string(),
        name: name.to_string(),
        default_branch: "main".to_string(),
    };
    store.watch_repo(account, &repo).await.expect("watches").id
}

#[tokio::test]
async fn a_repo_uses_its_own_profile_then_its_accounts_then_none() {
    let store = Store::open_in_memory().await.unwrap();
    let hello = repo(&store, "github.com", "hello").await;
    let other = repo(&store, "github.com", "other").await;
    let corp = repo(&store, "ghe.corp.test", "tool").await;
    let claude = profile(&store, "Claude Code").await;
    let kiro = profile(&store, "Kiro").await;
    assert_eq!(store.repo_profile(hello).await, Ok(None));

    store
        .set_account_profile("github.com", Some(claude))
        .await
        .expect("assigns to the account");
    store
        .set_repo_profile(hello, Some(kiro))
        .await
        .expect("assigns to the repo");

    assert_eq!(store.repo_profile(hello).await, Ok(Some(kiro)));
    assert_eq!(store.repo_profile(other).await, Ok(Some(claude)));
    // No global fallback: another account's profile is never borrowed.
    assert_eq!(store.repo_profile(corp).await, Ok(None));

    store.set_repo_profile(hello, None).await.expect("clears");
    assert_eq!(store.repo_profile(hello).await, Ok(Some(claude)));
    store
        .set_account_profile("github.com", None)
        .await
        .expect("clears");
    assert_eq!(store.repo_profile(hello).await, Ok(None));
}
