//! Moving a PR to Waiting on author by hand, and back (PLAN §5.2). The
//! record is local: it never reaches the forge.

use docent_forge::{Forge, ManualMove};
use docent_store::{Store, WaitingMove};

use crate::command_error::CommandError;
use crate::viewed::PullRef;

/// The PRs in watched repos moved to Waiting on author by hand, for the
/// forge to place.
pub async fn manual_moves(store: &Store) -> Result<Vec<ManualMove>, CommandError> {
    let moves = store.waiting_moves().await?;
    Ok(moves.into_iter().map(manual_move).collect())
}

fn manual_move(waiting: WaitingMove) -> ManualMove {
    ManualMove {
        pull: docent_forge::PullRef {
            host: waiting.host,
            owner: waiting.owner,
            repo: waiting.name,
            number: waiting.number,
        },
        moved_at: waiting.moved_at,
        head_sha: waiting.head_sha,
    }
}

/// A commit ID: SHA-1 or SHA-256, in hex. The head comes from the webview,
/// so it is checked before it is kept.
fn is_commit_id(head: &str) -> bool {
    matches!(head.len(), 40 | 64) && head.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Moves `pr` to Waiting on author by hand, at its head commit `head`.
pub async fn wait_on_author(store: &Store, pr: &PullRef, head: &str) -> Result<(), CommandError> {
    let repo = store
        .watched_repo_named(&pr.host, &pr.owner, &pr.repo)
        .await?;
    if !is_commit_id(head) {
        return Err(CommandError {
            kind: "invalid_head",
            message: format!("{head:?} isn't a commit ID, so the PR can't be moved."),
        });
    }
    store.move_to_waiting(repo.id, pr.number, head).await?;
    Ok(())
}

/// **Back to inbox**: drops the manual move of `pr`.
pub async fn back_to_inbox(store: &Store, pr: &PullRef) -> Result<(), CommandError> {
    let repo = store
        .watched_repo_named(&pr.host, &pr.owner, &pr.repo)
        .await?;
    store.remove_waiting(repo.id, pr.number).await?;
    Ok(())
}

/// Drops the manual moves of PRs the forge says are closed or merged. A PR
/// on a host that failed, or that the forge didn't answer for, is kept.
pub async fn prune(forge: &impl Forge, store: &Store) -> Result<(), CommandError> {
    let waiting = store.waiting_moves().await?;
    if waiting.is_empty() {
        return Ok(());
    }
    let refs: Vec<docent_forge::PullRef> = waiting
        .iter()
        .cloned()
        .map(|w| manual_move(w).pull)
        .collect();
    let answer = forge.pull_states(&refs).await;
    // A host that failed says nothing about its PRs, whatever came back.
    let failed = |host: &str| answer.failures.iter().any(|f| f.host == host);
    for (waiting, pull) in waiting.iter().zip(&refs) {
        let done = answer
            .states
            .iter()
            .any(|(answered, state)| answered == pull && state.is_done() && !failed(&pull.host));
        if done {
            store
                .remove_waiting(waiting.repo_id, waiting.number)
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_forge::{ConnectError, FakeForge, HostFailure, PullState, PullStates};
    use docent_store::NewRepo;

    const HEAD: &str = "3b18e512dba79e4c8300dd08aeb37f8e728b8dad";

    fn pr(repo: &str, number: u64) -> PullRef {
        PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: repo.into(),
            number,
        }
    }

    fn forge_ref(number: u64) -> docent_forge::PullRef {
        docent_forge::PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number,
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

    async fn moved_numbers(store: &Store) -> Vec<u64> {
        let moves = manual_moves(store).await.unwrap();
        moves.iter().map(|m| m.pull.number).collect()
    }

    #[tokio::test]
    async fn a_move_reaches_the_forge_by_the_repos_own_name_and_back_to_inbox_undoes_it() {
        let store = watching_hello_world().await;

        wait_on_author(&store, &pr("hello-world", 7), HEAD)
            .await
            .expect("moves");

        let moves = manual_moves(&store).await.unwrap();
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].pull, forge_ref(7));
        assert_eq!(moves[0].head_sha, HEAD);
        back_to_inbox(&store, &pr("Hello-World", 7))
            .await
            .expect("undoes");
        assert_eq!(moved_numbers(&store).await, Vec::<u64>::new());
    }

    #[tokio::test]
    async fn a_pr_in_an_unwatched_repo_is_refused() {
        let store = watching_hello_world().await;
        let spoon = pr("Spoon-Knife", 7);

        let moved = wait_on_author(&store, &spoon, HEAD).await;
        let undone = back_to_inbox(&store, &spoon).await;

        assert_eq!(moved.unwrap_err().kind, "not_watched");
        assert_eq!(undone.unwrap_err().kind, "not_watched");
    }

    #[tokio::test]
    async fn a_head_that_is_not_a_commit_id_is_refused() {
        let store = watching_hello_world().await;

        for head in [
            "",
            "main",
            "3b18e512dba79e4c8300dd08aeb37f8e728b8da/",
            &"a".repeat(65),
        ] {
            let moved = wait_on_author(&store, &pr("Hello-World", 7), head).await;

            assert_eq!(moved.unwrap_err().kind, "invalid_head", "{head:?}");
        }
        assert_eq!(moved_numbers(&store).await, Vec::<u64>::new());
    }

    #[tokio::test]
    async fn closed_and_merged_prs_lose_their_moves() {
        let store = watching_hello_world().await;
        for number in [1, 2, 3, 4] {
            wait_on_author(&store, &pr("Hello-World", number), HEAD)
                .await
                .unwrap();
        }
        // #4 is one the forge didn't answer for.
        let forge = FakeForge::with_states(PullStates {
            states: vec![
                (forge_ref(1), PullState::Closed),
                (forge_ref(2), PullState::Merged),
                (forge_ref(3), PullState::Open),
            ],
            failures: vec![],
        });

        prune(&forge, &store).await.expect("prunes");

        assert_eq!(moved_numbers(&store).await, vec![3, 4]);
    }

    #[tokio::test]
    async fn a_host_that_failed_loses_no_moves() {
        let store = watching_hello_world().await;
        wait_on_author(&store, &pr("Hello-World", 1), HEAD)
            .await
            .unwrap();
        let forge = FakeForge::with_states(PullStates {
            states: vec![(forge_ref(1), PullState::Closed)],
            failures: vec![HostFailure {
                host: "github.com".into(),
                error: ConnectError::HttpStatus {
                    host: "github.com".into(),
                    status: 503,
                },
            }],
        });

        prune(&forge, &store).await.expect("prunes");

        assert_eq!(moved_numbers(&store).await, vec![1]);
    }

    #[tokio::test]
    async fn with_no_moves_the_forge_is_not_asked() {
        let store = watching_hello_world().await;
        let forge = FakeForge::default();

        prune(&forge, &store).await.expect("prunes");

        assert_eq!(
            forge.states_asked(),
            Vec::<Vec<docent_forge::PullRef>>::new()
        );
    }
}
