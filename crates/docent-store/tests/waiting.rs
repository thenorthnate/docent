//! Manual "Waiting on author" moves (PLAN §5.4), through the store's public
//! API.

use docent_store::{NewRepo, RepoId, Store, WaitingMove};

const HEAD: &str = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad";
const NEW_HEAD: &str = "8ab686eafeb1f44702738c8b0f24f2567c36da6d";

async fn watched(store: &Store, host: &str, name: &str) -> RepoId {
    let account = store.upsert_account(host, "octocat").await.unwrap();
    let repo = NewRepo {
        owner: "octocat".to_string(),
        name: name.to_string(),
        default_branch: "main".to_string(),
    };
    store.watch_repo(account, &repo).await.unwrap().id
}

/// The moves, less the time each was made.
async fn moved(store: &Store) -> Vec<(String, String, u64, String)> {
    store
        .waiting_moves()
        .await
        .expect("lists")
        .into_iter()
        .map(|m| (m.host, m.name, m.number, m.head_sha))
        .collect()
}

fn entry(host: &str, name: &str, number: u64, head: &str) -> (String, String, u64, String) {
    (host.to_string(), name.to_string(), number, head.to_string())
}

#[tokio::test]
async fn a_move_is_listed_with_its_pr_head_and_time() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "Hello-World").await;

    store.move_to_waiting(repo, 7, HEAD).await.expect("moves");

    let moves = store.waiting_moves().await.unwrap();
    let [
        WaitingMove {
            host,
            owner,
            name,
            number,
            moved_at,
            head_sha,
            ..
        },
    ] = moves.as_slice()
    else {
        panic!("one move, got {moves:?}");
    };
    assert_eq!(
        (host.as_str(), owner.as_str(), name.as_str(), *number),
        ("github.com", "octocat", "Hello-World", 7)
    );
    assert_eq!(head_sha, HEAD);
    // GitHub's own format, so the two compare as text: 2026-11-10T09:00:00Z.
    let bytes = moved_at.as_bytes();
    assert_eq!(moved_at.len(), 20, "{moved_at}");
    assert_eq!(
        (bytes[4], bytes[10], bytes[19]),
        (b'-', b'T', b'Z'),
        "{moved_at}"
    );
}

#[tokio::test]
async fn moving_again_keeps_the_new_head() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "Hello-World").await;

    store.move_to_waiting(repo, 7, HEAD).await.unwrap();
    store.move_to_waiting(repo, 7, NEW_HEAD).await.unwrap();

    assert_eq!(
        moved(&store).await,
        [entry("github.com", "Hello-World", 7, NEW_HEAD)]
    );
}

#[tokio::test]
async fn undoing_a_move_removes_only_that_one() {
    let store = Store::open_in_memory().await.unwrap();
    let hello = watched(&store, "github.com", "Hello-World").await;
    let tools = watched(&store, "ghe.corp.test", "tools").await;
    store.move_to_waiting(hello, 7, HEAD).await.unwrap();
    store.move_to_waiting(hello, 8, HEAD).await.unwrap();
    store.move_to_waiting(tools, 7, HEAD).await.unwrap();

    store.remove_waiting(hello, 7).await.expect("removes");
    store
        .remove_waiting(hello, 99)
        .await
        .expect("a PR that wasn't moved is left alone");

    assert_eq!(
        moved(&store).await,
        [
            entry("ghe.corp.test", "tools", 7, HEAD),
            entry("github.com", "Hello-World", 8, HEAD),
        ]
    );
}

#[tokio::test]
async fn moves_in_unwatched_repos_are_not_listed() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "Hello-World").await;
    store.move_to_waiting(repo, 7, HEAD).await.unwrap();

    store.unwatch_repo(repo).await.unwrap();

    assert_eq!(moved(&store).await, []);
}

#[tokio::test]
async fn moves_survive_a_restart() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("docent.db");
    {
        let store = Store::open(&path).await.expect("create");
        let repo = watched(&store, "github.com", "Hello-World").await;
        store.move_to_waiting(repo, 7, HEAD).await.unwrap();
        store.close().await;
    }

    let reopened = Store::open(&path).await.expect("reopen");

    assert_eq!(
        moved(&reopened).await,
        [entry("github.com", "Hello-World", 7, HEAD)]
    );
}

/// A PR opened in Docent, as `number` in `repo`.
async fn opened(store: &Store, repo: RepoId, number: u64) {
    store
        .record_worktree(repo, number, "/code/x", "origin")
        .await
        .unwrap();
    store.touch_worktree(repo, number).await.unwrap();
}

/// The PR has closed, so nothing waits on its author any more.
#[tokio::test]
async fn forgetting_a_prs_worktree_forgets_its_move() {
    let store = Store::open_in_memory().await.unwrap();
    let repo = watched(&store, "github.com", "Hello-World").await;
    for number in [7, 8] {
        opened(&store, repo, number).await;
        store.move_to_waiting(repo, number, HEAD).await.unwrap();
    }

    store.forget_worktree(repo, 7).await.unwrap();

    assert_eq!(
        moved(&store).await,
        [entry("github.com", "Hello-World", 8, HEAD)]
    );
}

/// Moves once came from the inbox, whose PRs may never have been opened.
/// Only Open reviews can undo one now, and those PRs aren't in it.
#[tokio::test]
async fn upgrading_drops_moves_of_prs_never_opened_and_keeps_the_rest() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("docent.db");
    let store = Store::open(&path).await.expect("create");
    let repo = watched(&store, "github.com", "Hello-World").await;
    let other = watched(&store, "github.com", "Spoon-Knife").await;
    opened(&store, repo, 1).await;
    opened(&store, repo, 2).await;
    store.mark_evicted(repo, 2).await.unwrap();
    // Recorded, but its worktree never became ready.
    store
        .record_worktree(repo, 3, "/code/x", "origin")
        .await
        .unwrap();
    for (repo, number) in [(repo, 1), (repo, 2), (repo, 3), (repo, 4), (other, 1)] {
        store.move_to_waiting(repo, number, HEAD).await.unwrap();
    }
    store.close().await;
    // As a database from before the migration.
    let url = format!("sqlite://{}", path.display());
    let pool = sqlx::SqlitePool::connect(&url).await.unwrap();
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = 15")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;

    let upgraded = Store::open(&path).await.expect("upgrade");

    assert_eq!(
        moved(&upgraded).await,
        [
            entry("github.com", "Hello-World", 1, HEAD),
            entry("github.com", "Hello-World", 2, HEAD),
        ]
    );
}
