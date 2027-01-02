//! The review lifecycle of the PRs in Open reviews, and moving one to
//! Waiting on author by hand, and back (PLAN §5.4). A move's record is local:
//! it never reaches the forge.

use docent_forge::{Forge, ManualMove, PullLifecycle};
use docent_store::{Store, WaitingMove};

use crate::command_error::CommandError;
use crate::inbox::is_watched;
use crate::viewed::PullRef;

/// The PRs in watched repos moved to Waiting on author by hand, for the
/// forge to place.
pub async fn manual_moves(store: &Store) -> Result<Vec<ManualMove>, CommandError> {
    let moves = store.waiting_moves().await?;
    Ok(moves
        .iter()
        .map(|waiting| ManualMove {
            pull: pull_ref(waiting),
            moved_at: waiting.moved_at.clone(),
            head_sha: waiting.head_sha.clone(),
        })
        .collect())
}

/// The moved PR, named by where it lives.
fn pull_ref(waiting: &WaitingMove) -> docent_forge::PullRef {
    docent_forge::PullRef {
        host: waiting.host.clone(),
        owner: waiting.owner.clone(),
        repo: waiting.name.clone(),
        number: waiting.number,
    }
}

/// A commit ID: SHA-1 or SHA-256, in hex. The head comes from the webview,
/// so it is checked before it is kept.
fn is_commit_id(head: &str) -> bool {
    matches!(head.len(), 40 | 64) && head.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where each PR in Open reviews stands. One in a repo that isn't watched is
/// left out, as is one on a host that couldn't be asked, which is logged. With
/// no PRs the forge isn't asked.
pub async fn review_lifecycle(
    forge: &impl Forge,
    store: &Store,
) -> Result<Vec<PullLifecycle>, CommandError> {
    let watched = store.watched_repos().await?;
    let pulls: Vec<docent_forge::PullRef> = store
        .open_reviews()
        .await?
        .into_iter()
        .filter(|open| is_watched(&watched, &open.host, &open.owner, &open.repo))
        .map(|open| docent_forge::PullRef {
            host: open.host,
            owner: open.owner,
            repo: open.repo,
            number: open.number,
        })
        .collect();
    if pulls.is_empty() {
        return Ok(Vec::new());
    }
    let found = forge
        .review_lifecycles(&pulls, &manual_moves(store).await?)
        .await;
    for failure in &found.failures {
        eprintln!(
            "Could not ask {} where its reviews stand: {}",
            failure.host, failure.error
        );
    }
    Ok(found.pulls)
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
    let refs: Vec<docent_forge::PullRef> = waiting.iter().map(pull_ref).collect();
    let done = crate::closed::done_refs(forge, &refs).await;
    for (waiting, pull) in waiting.iter().zip(&refs) {
        if done.contains(pull) {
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
    use docent_forge::{
        ConnectError, FakeForge, HostFailure, PullState, PullStates, ReviewLifecycles, ReviewStage,
    };
    use docent_store::{NewRepo, RepoId};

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

    async fn open(store: &Store, repo: RepoId, number: u64) {
        store
            .record_worktree(repo, number, "/code/x", "origin")
            .await
            .unwrap();
        store.touch_worktree(repo, number).await.unwrap();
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

    fn lifecycle(number: u64, stage: ReviewStage) -> PullLifecycle {
        PullLifecycle {
            pull: forge_ref(number),
            stage,
            yours: false,
            head_sha: HEAD.into(),
        }
    }

    #[tokio::test]
    async fn the_forge_is_asked_about_open_reviews_in_watched_repos_with_their_moves() {
        let store = watching_hello_world().await;
        let hello = store.watched_repos().await.unwrap()[0].id;
        open(&store, hello, 7).await;
        let account = store.upsert_account("github.com", "octocat").await.unwrap();
        let spoon = NewRepo {
            owner: "octocat".into(),
            name: "Spoon-Knife".into(),
            default_branch: "main".into(),
        };
        let unwatched = store.watch_repo(account, &spoon).await.unwrap().id;
        open(&store, unwatched, 1).await;
        store.unwatch_repo(unwatched).await.unwrap();
        wait_on_author(&store, &pr("Hello-World", 7), HEAD)
            .await
            .unwrap();
        let answer = vec![lifecycle(7, ReviewStage::Moved)];
        let forge = FakeForge::with_lifecycles(ReviewLifecycles {
            pulls: answer.clone(),
            failures: vec![HostFailure {
                host: "ghe.corp.test".into(),
                error: ConnectError::HttpStatus {
                    host: "ghe.corp.test".into(),
                    status: 503,
                },
            }],
        });

        let found = review_lifecycle(&forge, &store).await.expect("asks");

        assert_eq!(found, answer);
        let asked = forge.lifecycles_asked();
        let [(pulls, moves)] = asked.as_slice() else {
            panic!("asked once, got {asked:?}");
        };
        assert_eq!(pulls, &[forge_ref(7)]);
        assert_eq!(moves, &manual_moves(&store).await.unwrap());
    }

    #[tokio::test]
    async fn with_no_open_reviews_the_forge_is_not_asked() {
        let store = watching_hello_world().await;
        let forge = FakeForge::default();

        let found = review_lifecycle(&forge, &store).await.expect("asks");

        assert_eq!(found, vec![]);
        assert!(forge.lifecycles_asked().is_empty());
    }

    /// As the UI reads it.
    #[test]
    fn a_lifecycle_names_its_pr_beside_its_stage() {
        assert_eq!(
            serde_json::to_value(lifecycle(7, ReviewStage::Moved)).unwrap(),
            serde_json::json!({
                "host": "github.com", "owner": "octocat", "repo": "Hello-World", "number": 7,
                "stage": "moved", "yours": false, "head_sha": HEAD,
            })
        );
    }
}
