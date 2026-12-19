//! Which agent profile an account or repo uses (PLAN §4), through the store's
//! public API.

use docent_store::{
    AccountProfile, NewAgentProfile, NewRepo, ProfileId, ProfileUses, RepoId, Store, StoreError,
};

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

#[tokio::test]
async fn assignments_are_listed_for_settings() {
    let store = Store::open_in_memory().await.unwrap();
    let hello = repo(&store, "github.com", "hello").await;
    repo(&store, "ghe.corp.test", "tool").await;
    let claude = profile(&store, "Claude Code").await;
    let kiro = profile(&store, "Kiro").await;

    store
        .set_account_profile("github.com", Some(claude))
        .await
        .unwrap();
    store.set_repo_profile(hello, Some(kiro)).await.unwrap();

    let expected = AccountProfile {
        host: "github.com".into(),
        profile_id: claude,
    };
    assert_eq!(store.account_profiles().await.unwrap(), [expected]);
    let own: Vec<_> = store
        .watched_repos()
        .await
        .unwrap()
        .into_iter()
        .map(|repo| (repo.name, repo.profile_id))
        .collect();
    assert_eq!(own, [("tool".into(), None), ("hello".into(), Some(kiro))]);
}

#[tokio::test]
async fn an_assignment_to_something_missing_is_refused() {
    let store = Store::open_in_memory().await.unwrap();
    let hello = repo(&store, "github.com", "hello").await;
    let claude = profile(&store, "Claude Code").await;

    assert_eq!(
        store.set_account_profile("github.com", Some(99)).await,
        Err(StoreError::ProfileNotFound(99))
    );
    assert_eq!(
        store.set_repo_profile(hello, Some(99)).await,
        Err(StoreError::ProfileNotFound(99))
    );
    assert_eq!(
        store.set_account_profile("gitlab.com", Some(claude)).await,
        Err(StoreError::AccountNotFound("gitlab.com".into()))
    );
    assert_eq!(
        store.set_repo_profile(99, Some(claude)).await,
        Err(StoreError::RepoNotFound(99))
    );
    assert_eq!(
        store.repo_profile(99).await,
        Err(StoreError::RepoNotFound(99))
    );
    assert_eq!(store.repo_profile(hello).await, Ok(None));
}

#[tokio::test]
async fn a_repo_keeps_its_profile_when_unwatched_but_uses_none_until_watched_again() {
    let store = Store::open_in_memory().await.unwrap();
    let hello = repo(&store, "github.com", "hello").await;
    let kiro = profile(&store, "Kiro").await;
    store.set_repo_profile(hello, Some(kiro)).await.unwrap();

    store.unwatch_repo(hello).await.unwrap();
    assert_eq!(
        store.repo_profile(hello).await,
        Err(StoreError::RepoNotFound(hello))
    );

    assert_eq!(repo(&store, "github.com", "hello").await, hello);
    assert_eq!(store.repo_profile(hello).await, Ok(Some(kiro)));
}

#[tokio::test]
async fn reconnecting_an_account_keeps_its_profile() {
    let store = Store::open_in_memory().await.unwrap();
    let hello = repo(&store, "github.com", "hello").await;
    let claude = profile(&store, "Claude Code").await;
    store
        .set_account_profile("github.com", Some(claude))
        .await
        .unwrap();

    store.upsert_account("github.com", "hubot").await.unwrap();

    assert_eq!(store.repo_profile(hello).await, Ok(Some(claude)));
}

#[tokio::test]
async fn a_profiles_uses_name_its_accounts_and_repos_even_unwatched_ones() {
    let store = Store::open_in_memory().await.unwrap();
    let hello = repo(&store, "github.com", "hello").await;
    let tool = repo(&store, "ghe.corp.test", "tool").await;
    let claude = profile(&store, "Claude Code").await;
    let kiro = profile(&store, "Kiro").await;
    store
        .set_account_profile("github.com", Some(kiro))
        .await
        .unwrap();
    store
        .set_account_profile("ghe.corp.test", Some(claude))
        .await
        .unwrap();
    store.set_repo_profile(hello, Some(kiro)).await.unwrap();
    store.set_repo_profile(tool, Some(kiro)).await.unwrap();
    // Deleting the profile clears this one too.
    store.unwatch_repo(hello).await.unwrap();

    assert_eq!(
        store.profile_uses(kiro).await.unwrap(),
        ProfileUses {
            accounts: vec!["github.com".into()],
            repos: vec![
                "ghe.corp.test:octocat/tool".into(),
                "github.com:octocat/hello".into()
            ],
        }
    );
    assert_eq!(
        store.profile_uses(99).await.unwrap(),
        ProfileUses::default()
    );
}

#[tokio::test]
async fn deleting_a_profile_clears_its_assignments_and_no_others() {
    let store = Store::open_in_memory().await.unwrap();
    let hello = repo(&store, "github.com", "hello").await;
    let other = repo(&store, "github.com", "other").await;
    let tool = repo(&store, "ghe.corp.test", "tool").await;
    let claude = profile(&store, "Claude Code").await;
    let kiro = profile(&store, "Kiro").await;
    store
        .set_account_profile("github.com", Some(kiro))
        .await
        .unwrap();
    store
        .set_account_profile("ghe.corp.test", Some(claude))
        .await
        .unwrap();
    store.set_repo_profile(hello, Some(kiro)).await.unwrap();
    store.set_repo_profile(other, Some(claude)).await.unwrap();

    store.delete_agent_profile(kiro).await.expect("deletes");

    // The next profile can be given the same id. It inherits nothing.
    assert_eq!(profile(&store, "Gemini").await, kiro);
    assert_eq!(store.repo_profile(hello).await, Ok(None));
    assert_eq!(store.repo_profile(other).await, Ok(Some(claude)));
    assert_eq!(store.repo_profile(tool).await, Ok(Some(claude)));
}

#[tokio::test]
async fn assignments_survive_reopening_the_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("docent.sqlite");
    let store = Store::open(&path).await.expect("create");
    let hello = repo(&store, "github.com", "hello").await;
    let other = repo(&store, "github.com", "other").await;
    let claude = profile(&store, "Claude Code").await;
    let kiro = profile(&store, "Kiro").await;
    store
        .set_account_profile("github.com", Some(claude))
        .await
        .unwrap();
    store.set_repo_profile(hello, Some(kiro)).await.unwrap();
    store.close().await;

    let reopened = Store::open(&path).await.expect("reopen");

    assert_eq!(reopened.repo_profile(hello).await, Ok(Some(kiro)));
    assert_eq!(reopened.repo_profile(other).await, Ok(Some(claude)));
}
