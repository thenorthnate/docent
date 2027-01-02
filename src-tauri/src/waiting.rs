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

/// Moves `pr` to Waiting on author by hand, at its head commit `head`. Only a
/// PR in Open reviews can be moved, as only there can the move be undone.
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
    let is_open = store.open_reviews().await?.iter().any(|open| {
        open.number == pr.number
            && open.host.eq_ignore_ascii_case(&repo.host)
            && open.owner.eq_ignore_ascii_case(&repo.owner)
            && open.repo.eq_ignore_ascii_case(&repo.name)
    });
    if !is_open {
        return Err(CommandError {
            kind: "not_open",
            message: "Open the pull request before moving it to Waiting on author.".to_string(),
        });
    }
    store.move_to_waiting(repo.id, pr.number, head).await?;
    Ok(())
}

/// Drops the manual move of `pr`.
pub async fn undo_wait_on_author(store: &Store, pr: &PullRef) -> Result<(), CommandError> {
    let repo = store
        .watched_repo_named(&pr.host, &pr.owner, &pr.repo)
        .await?;
    store.remove_waiting(repo.id, pr.number).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_forge::{ConnectError, FakeForge, HostFailure, ReviewLifecycles, ReviewStage};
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

    /// A store watching octocat/Hello-World, with its PR #7 in Open reviews.
    async fn watching_hello_world() -> Store {
        let store = Store::open_in_memory().await.unwrap();
        let account = store.upsert_account("github.com", "octocat").await.unwrap();
        let repo = NewRepo {
            owner: "octocat".into(),
            name: "Hello-World".into(),
            default_branch: "main".into(),
        };
        let repo = store.watch_repo(account, &repo).await.unwrap().id;
        open(&store, repo, 7).await;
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
    async fn a_move_reaches_the_forge_by_the_repos_own_name_and_undo_drops_it() {
        let store = watching_hello_world().await;

        wait_on_author(&store, &pr("hello-world", 7), HEAD)
            .await
            .expect("moves");

        let moves = manual_moves(&store).await.unwrap();
        assert_eq!(moves.len(), 1);
        assert_eq!(moves[0].pull, forge_ref(7));
        assert_eq!(moves[0].head_sha, HEAD);
        undo_wait_on_author(&store, &pr("Hello-World", 7))
            .await
            .expect("undoes");
        assert_eq!(moved_numbers(&store).await, Vec::<u64>::new());
    }

    #[tokio::test]
    async fn a_pr_in_an_unwatched_repo_is_refused() {
        let store = watching_hello_world().await;
        let spoon = pr("Spoon-Knife", 7);

        let moved = wait_on_author(&store, &spoon, HEAD).await;
        let undone = undo_wait_on_author(&store, &spoon).await;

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
        let repo = store.watched_repos().await.unwrap()[0].id;
        store.forget_worktree(repo, 7).await.unwrap();
        let forge = FakeForge::default();

        let found = review_lifecycle(&forge, &store).await.expect("asks");

        assert_eq!(found, vec![]);
        assert!(forge.lifecycles_asked().is_empty());
    }

    /// Nothing could undo its move.
    #[tokio::test]
    async fn a_pr_that_is_not_in_open_reviews_is_refused() {
        let store = watching_hello_world().await;

        let moved = wait_on_author(&store, &pr("Hello-World", 8), HEAD).await;

        assert_eq!(moved.unwrap_err().kind, "not_open");
        assert_eq!(moved_numbers(&store).await, Vec::<u64>::new());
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
