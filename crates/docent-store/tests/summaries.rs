//! Keeping PR summaries and the switch for starting them (PLAN §5.5),
//! through the store's public API.

use docent_store::{NewAgentProfile, NewRepo, ProfileId, RepoId, Store, SummaryScope};

fn profile(name: &str) -> NewAgentProfile {
    NewAgentProfile {
        name: name.into(),
        command: "claude-agent-acp".into(),
        args: vec![],
        env: vec![],
    }
}

/// PR 7 of a watched repo, with a worktree on record, and a profile.
async fn open_pr(store: &Store) -> (RepoId, ProfileId) {
    let account = store.upsert_account("github.com", "octocat").await.unwrap();
    let repo = NewRepo {
        owner: "octocat".into(),
        name: "Hello-World".into(),
        default_branch: "main".into(),
    };
    let repo = store.watch_repo(account, &repo).await.unwrap().id;
    let recorded = store.record_worktree(repo, 7, "/code/x", "origin").await;
    recorded.unwrap();
    let profile = store.create_agent_profile(&profile("Claude")).await;
    (repo, profile.unwrap())
}

fn scope(repo: RepoId, profile: ProfileId) -> SummaryScope<'static> {
    SummaryScope {
        repo,
        number: 7,
        merge_base_sha: "b1",
        head_sha: "h1",
        profile,
        prompt: "Sum it up.",
    }
}

async fn keep(store: &Store, scope: &SummaryScope<'_>, summary: &str) {
    let ran = profile("Claude");
    let kept = store.keep_summary(scope, &ran, summary).await;
    kept.expect("keeps");
}

async fn kept(store: &Store, scope: &SummaryScope<'_>) -> Option<String> {
    store.summary(scope).await.expect("reads")
}

#[tokio::test]
async fn a_summary_and_the_switch_survive_reopening_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("docent.sqlite");
    let store = Store::open(&path).await.unwrap();
    let (repo, profile) = open_pr(&store).await;
    let scope = scope(repo, profile);
    assert!(store.auto_summary().await.unwrap(), "on until switched off");
    keep(&store, &scope, "First.").await;
    keep(&store, &scope, "Second.").await;
    store.set_auto_summary(false).await.unwrap();
    store.close().await;

    let store = Store::open(&path).await.unwrap();

    assert_eq!(kept(&store, &scope).await.as_deref(), Some("Second."));
    assert!(!store.auto_summary().await.unwrap());
    store.set_auto_summary(true).await.unwrap();
    assert!(store.auto_summary().await.unwrap());
}

#[tokio::test]
async fn another_head_base_prompt_profile_or_pr_has_no_summary() {
    let store = Store::open_in_memory().await.unwrap();
    let (repo, claude) = open_pr(&store).await;
    let kiro = store.create_agent_profile(&profile("Kiro")).await.unwrap();
    let asked = scope(repo, claude);
    keep(&store, &asked, "It rounds up.").await;

    for other in [
        SummaryScope {
            head_sha: "h2",
            ..asked
        },
        SummaryScope {
            merge_base_sha: "b2",
            ..asked
        },
        SummaryScope {
            prompt: "Be brief.",
            ..asked
        },
        SummaryScope {
            profile: kiro,
            ..asked
        },
        SummaryScope { number: 8, ..asked },
    ] {
        assert_eq!(kept(&store, &other).await, None, "{other:?}");
    }
    assert!(kept(&store, &asked).await.is_some());
}

#[tokio::test]
async fn a_prs_summary_goes_with_its_worktree_record() {
    let store = Store::open_in_memory().await.unwrap();
    let (repo, profile) = open_pr(&store).await;
    let scope = scope(repo, profile);
    keep(&store, &scope, "It rounds up.").await;

    store.forget_worktree(repo, 7).await.unwrap();
    assert_eq!(kept(&store, &scope).await, None);
    // An agent that finishes just after: nothing would remove this later.
    keep(&store, &scope, "Late.").await;
    assert_eq!(kept(&store, &scope).await, None);
}

#[tokio::test]
async fn a_profile_that_starts_another_agent_or_is_deleted_loses_its_summary() {
    let store = Store::open_in_memory().await.unwrap();
    let (repo, id) = open_pr(&store).await;
    let scope = scope(repo, id);
    keep(&store, &scope, "It rounds up.").await;

    // Only its name: the same agent.
    let mut edited = profile("Claude at work");
    store.update_agent_profile(id, &edited).await.unwrap();
    assert!(kept(&store, &scope).await.is_some());

    edited.args = vec!["--model=other".into()];
    store.update_agent_profile(id, &edited).await.unwrap();
    assert_eq!(kept(&store, &scope).await, None);
    // The old agent finishes just after.
    keep(&store, &scope, "Late.").await;
    assert_eq!(kept(&store, &scope).await, None);

    let kept_now = store.keep_summary(&scope, &edited, "Mine.").await;
    kept_now.unwrap();
    store.delete_agent_profile(id).await.unwrap();
    // A new profile can get a deleted one's id.
    let next = store.create_agent_profile(&edited).await.unwrap();
    assert_eq!(next, id);
    assert_eq!(kept(&store, &scope).await, None);
}
