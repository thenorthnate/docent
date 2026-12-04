//! Pending review comments, kept locally until the review is submitted.

use docent_store::{Anchor, Draft, NewDraft, RepoId, Side, Store, StoreError};

const HEAD: &str = "1111111111111111111111111111111111111111";

async fn watched(store: &Store) -> RepoId {
    let account = store.upsert_account("github.com", "octocat").await.unwrap();
    let repo = docent_store::NewRepo {
        owner: "octocat".to_string(),
        name: "hello".to_string(),
        default_branch: "main".to_string(),
    };
    store.watch_repo(account, &repo).await.unwrap().id
}

fn on_lines(start: u64, end: u64, body: &str) -> NewDraft {
    NewDraft {
        path: "src/lib.rs".to_string(),
        anchor: Anchor::Lines {
            side: Side::Right,
            start,
            end,
        },
        body: body.to_string(),
        head_sha: HEAD.to_string(),
    }
}

#[tokio::test]
async fn drafts_are_listed_per_pr_oldest_first() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let file_comment = NewDraft {
        anchor: Anchor::File,
        ..on_lines(1, 1, "Split this file?")
    };

    store.create_draft(repo, 7, &on_lines(4, 4, "Typo")).await.expect("creates");
    store.create_draft(repo, 8, &on_lines(1, 1, "Other PR")).await.expect("creates");
    store.create_draft(repo, 7, &file_comment).await.expect("creates");

    let drafts = store.drafts(repo, 7).await.expect("lists");
    let listed: Vec<_> = drafts.iter().map(|d| (d.anchor, d.body.as_str())).collect();
    assert_eq!(
        listed,
        [(on_lines(4, 4, "").anchor, "Typo"), (Anchor::File, "Split this file?")]
    );
    assert!(drafts.iter().all(|d| d.head_sha == HEAD && !d.stale && d.kind.is_none()));
}

#[tokio::test]
async fn editing_a_draft_changes_its_body_only() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let draft = store.create_draft(repo, 7, &on_lines(4, 6, "Tpyo")).await.unwrap();

    let edited = store.edit_draft(draft.id, "Typo").await.expect("edits");

    assert_eq!(edited.body, "Typo");
    assert_eq!(store.drafts(repo, 7).await.unwrap(), [edited.clone()]);
    assert_eq!(Draft { body: "Tpyo".to_string(), ..edited }, draft);
}

#[tokio::test]
async fn editing_a_draft_that_is_gone_fails() {
    let store = Store::open_in_memory().await.unwrap();

    let result = store.edit_draft(42, "Typo").await;

    assert_eq!(result, Err(StoreError::DraftNotFound(42)));
}

#[tokio::test]
async fn drafts_survive_a_restart() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("docent.db");
    let (repo, draft) = {
        let store = Store::open(&path).await.expect("create");
        let repo = watched(&store).await;
        let draft = store.create_draft(repo, 7, &on_lines(3, 5, "Why?")).await.unwrap();
        store.close().await;
        (repo, draft)
    };

    let reopened = Store::open(&path).await.expect("reopen");

    assert_eq!(reopened.drafts(repo, 7).await.unwrap(), [draft]);
}

#[tokio::test]
async fn a_draft_needs_lines_that_exist_in_order() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;

    for (start, end) in [(0, 0), (0, 3), (5, 4)] {
        let result = store.create_draft(repo, 7, &on_lines(start, end, "Hm")).await;
        assert!(
            matches!(result, Err(StoreError::InvalidAnchor(_))),
            "lines {start} to {end}: {result:?}"
        );
    }
    assert_eq!(store.drafts(repo, 7).await.unwrap(), []);
}

#[tokio::test]
async fn a_deleted_draft_is_no_longer_listed() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let dropped = store.create_draft(repo, 7, &on_lines(1, 1, "Drop")).await.unwrap();
    let kept = store.create_draft(repo, 7, &on_lines(2, 2, "Keep")).await.unwrap();

    store.delete_draft(dropped.id).await.expect("deletes");

    assert_eq!(store.drafts(repo, 7).await.unwrap(), [kept]);
    assert_eq!(
        store.delete_draft(dropped.id).await,
        Err(StoreError::DraftNotFound(dropped.id))
    );
}
