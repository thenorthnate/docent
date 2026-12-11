//! Pending review comments, kept locally until the review is submitted.

use docent_store::{Anchor, Draft, NewDraft, RepoId, Side, Store, StoreError};

const HEAD: &str = "1111111111111111111111111111111111111111";
const BASE: &str = "3333333333333333333333333333333333333333";
const NEW_BASE: &str = "4444444444444444444444444444444444444444";
const NEW_HEAD: &str = "2222222222222222222222222222222222222222";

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
        merge_base_sha: Some(BASE.to_string()),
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

    store
        .create_draft(repo, 7, &on_lines(4, 4, "Typo"))
        .await
        .expect("creates");
    store
        .create_draft(repo, 8, &on_lines(1, 1, "Other PR"))
        .await
        .expect("creates");
    store
        .create_draft(repo, 7, &file_comment)
        .await
        .expect("creates");

    let drafts = store.drafts(repo, 7).await.expect("lists");
    let listed: Vec<_> = drafts.iter().map(|d| (d.anchor, d.body.as_str())).collect();
    assert_eq!(
        listed,
        [
            (on_lines(4, 4, "").anchor, "Typo"),
            (Anchor::File, "Split this file?")
        ]
    );
    assert!(drafts.iter().all(|d| d.head_sha == HEAD
        && d.merge_base_sha.as_deref() == Some(BASE)
        && !d.stale
        && d.kind.is_none()));
}

#[tokio::test]
async fn editing_a_draft_changes_its_body_only() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let draft = store
        .create_draft(repo, 7, &on_lines(4, 6, "Tpyo"))
        .await
        .unwrap();

    let edited = store.edit_draft(draft.id, "Typo").await.expect("edits");

    assert_eq!(edited.body, "Typo");
    assert_eq!(
        store.drafts(repo, 7).await.unwrap(),
        std::slice::from_ref(&edited)
    );
    assert_eq!(
        Draft {
            body: "Tpyo".to_string(),
            ..edited
        },
        draft
    );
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
        let draft = store
            .create_draft(repo, 7, &on_lines(3, 5, "Why?"))
            .await
            .unwrap();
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
        let result = store
            .create_draft(repo, 7, &on_lines(start, end, "Hm"))
            .await;
        assert!(
            matches!(result, Err(StoreError::InvalidAnchor(_))),
            "lines {start} to {end}: {result:?}"
        );
    }
    assert_eq!(store.drafts(repo, 7).await.unwrap(), []);
}

#[tokio::test]
async fn reanchoring_moves_a_draft_to_the_new_head() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let draft = store
        .create_draft(repo, 7, &on_lines(4, 6, "Why?"))
        .await
        .unwrap();
    let moved = on_lines(6, 8, "").anchor;

    let result = store
        .reanchor_draft(&draft, NEW_BASE, NEW_HEAD, Some(&moved))
        .await;

    let expected = Draft {
        anchor: moved,
        head_sha: NEW_HEAD.to_string(),
        merge_base_sha: Some(NEW_BASE.to_string()),
        ..draft
    };
    assert_eq!(result, Ok(Some(expected.clone())));
    assert_eq!(store.drafts(repo, 7).await.unwrap(), [expected]);
}

/// It keeps its lines and commits, so the UI can show where it was written.
#[tokio::test]
async fn a_draft_with_no_new_place_is_marked_stale() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let draft = store
        .create_draft(repo, 7, &on_lines(4, 6, "Why?"))
        .await
        .unwrap();

    let result = store.reanchor_draft(&draft, NEW_BASE, NEW_HEAD, None).await;

    let expected = Draft {
        stale: true,
        ..draft
    };
    assert_eq!(result, Ok(Some(expected.clone())));
    assert_eq!(store.drafts(repo, 7).await.unwrap(), [expected]);
}

#[tokio::test]
async fn placing_a_stale_draft_again_makes_it_current() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let draft = store
        .create_draft(repo, 7, &on_lines(4, 6, "Why?"))
        .await
        .unwrap();
    store
        .reanchor_draft(&draft, NEW_BASE, NEW_HEAD, None)
        .await
        .unwrap();

    let placed = Anchor::File;
    let result = store
        .reanchor_draft(&draft, NEW_BASE, NEW_HEAD, Some(&placed))
        .await;

    let expected = Draft {
        anchor: placed,
        head_sha: NEW_HEAD.to_string(),
        merge_base_sha: Some(NEW_BASE.to_string()),
        ..draft
    };
    assert_eq!(result, Ok(Some(expected)));
}

#[tokio::test]
async fn a_draft_that_changed_since_it_was_read_is_left_alone() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let draft = store
        .create_draft(repo, 7, &on_lines(4, 6, "Why?"))
        .await
        .unwrap();
    store
        .reanchor_draft(&draft, NEW_BASE, NEW_HEAD, Some(&draft.anchor))
        .await
        .unwrap();
    let current = store.drafts(repo, 7).await.unwrap();

    for anchor in [None, Some(&Anchor::File)] {
        let result = store
            .reanchor_draft(&draft, NEW_BASE, NEW_HEAD, anchor)
            .await;
        assert_eq!(result, Ok(None));
    }
    assert_eq!(store.drafts(repo, 7).await.unwrap(), current);
}

/// The base can move on its own, so the head alone doesn't tell.
#[tokio::test]
async fn a_draft_whose_merge_base_changed_since_it_was_read_is_left_alone() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let draft = store
        .create_draft(repo, 7, &on_lines(4, 6, "Why?"))
        .await
        .unwrap();
    store
        .reanchor_draft(&draft, NEW_BASE, HEAD, Some(&draft.anchor))
        .await
        .unwrap();
    let current = store.drafts(repo, 7).await.unwrap();

    for anchor in [None, Some(&Anchor::File)] {
        let result = store.reanchor_draft(&draft, BASE, HEAD, anchor).await;
        assert_eq!(result, Ok(None));
    }
    assert_eq!(store.drafts(repo, 7).await.unwrap(), current);
}

#[tokio::test]
async fn reanchoring_a_draft_that_is_gone_fails() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let gone = store
        .create_draft(repo, 7, &on_lines(1, 1, "Hm"))
        .await
        .unwrap();
    store.delete_draft(gone.id).await.unwrap();

    let result = store.reanchor_draft(&gone, NEW_BASE, NEW_HEAD, None).await;

    assert_eq!(result, Err(StoreError::DraftNotFound(gone.id)));
}

/// A comment saved before merge bases were recorded has none until it is
/// placed again.
#[tokio::test]
async fn a_draft_from_before_the_merge_base_migration_loads_and_is_placed() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("docent.db");
    let options = sqlx::sqlite::SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(true);
    let pool = sqlx::SqlitePool::connect_with(options).await.unwrap();
    let mut before = sqlx::migrate!("./migrations");
    before.migrations.to_mut().retain(|m| m.version < 10);
    before.run(&pool).await.expect("migrates to version 9");
    sqlx::raw_sql(
        "INSERT INTO accounts (id, forge, host, login, auth_source) \
         VALUES (1, 'github', 'github.com', 'octocat', 'gh'); \
         INSERT INTO repos (id, account_id, owner, name, default_branch) \
         VALUES (1, 1, 'octocat', 'hello', 'main'); \
         INSERT INTO pending_comments (repo_id, number, path, side, line, body_md, head_sha) \
         VALUES (1, 7, 'src/lib.rs', 'LEFT', 4, 'Why?', '1111111111111111111111111111111111111111')",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    let store = Store::open(&path).await.expect("migrates");

    let drafts = store.drafts(1, 7).await.expect("lists");
    let [draft] = &drafts[..] else {
        panic!("one draft: {drafts:?}")
    };
    assert_eq!((draft.body.as_str(), draft.stale), ("Why?", false));
    assert_eq!(draft.merge_base_sha, None);
    let placed = store
        .reanchor_draft(draft, NEW_BASE, NEW_HEAD, Some(&draft.anchor))
        .await;
    let expected = Draft {
        head_sha: NEW_HEAD.to_string(),
        merge_base_sha: Some(NEW_BASE.to_string()),
        ..draft.clone()
    };
    assert_eq!(placed, Ok(Some(expected)));
}

#[tokio::test]
async fn a_deleted_draft_is_no_longer_listed() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store).await;
    let dropped = store
        .create_draft(repo, 7, &on_lines(1, 1, "Drop"))
        .await
        .unwrap();
    let kept = store
        .create_draft(repo, 7, &on_lines(2, 2, "Keep"))
        .await
        .unwrap();

    store.delete_draft(dropped.id).await.expect("deletes");

    assert_eq!(store.drafts(repo, 7).await.unwrap(), [kept]);
    assert_eq!(
        store.delete_draft(dropped.id).await,
        Err(StoreError::DraftNotFound(dropped.id))
    );
}
