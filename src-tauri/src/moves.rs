//! A PR's moved blocks, found once per base and head (PLAN §5.14).

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};

use docent_git::PrMovedBlock;
use tokio::sync::OnceCell;

use crate::changed_files::PullRange;
use crate::command_error::CommandError;

/// A PR: host, owner, repo and number.
type PrKey = (String, String, String, u64);

/// Each PR's moves at the base and head they were last asked for. A new
/// base or head replaces the PR's entry, so it holds one per PR opened.
#[derive(Default)]
pub struct MovesCache {
    entries: Mutex<HashMap<PrKey, Entry>>,
}

struct Entry {
    base_sha: String,
    head_sha: String,
    moves: Arc<OnceCell<Vec<PrMovedBlock>>>,
}

impl MovesCache {
    /// `range`'s moves, found by `find` if no earlier call found them.
    /// Callers at once share one run; a failure isn't kept, so the next
    /// call tries again.
    pub async fn get_or_find<F, Fut>(
        &self,
        range: &PullRange,
        find: F,
    ) -> Result<Vec<PrMovedBlock>, CommandError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<Vec<PrMovedBlock>, CommandError>>,
    {
        let moves = {
            let mut entries = self
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let key = (
                range.host.clone(),
                range.owner.clone(),
                range.repo.clone(),
                range.number,
            );
            let entry = entries.entry(key).or_insert_with(|| Entry {
                base_sha: range.base_sha.clone(),
                head_sha: range.head_sha.clone(),
                moves: Arc::default(),
            });
            if entry.base_sha != range.base_sha || entry.head_sha != range.head_sha {
                *entry = Entry {
                    base_sha: range.base_sha.clone(),
                    head_sha: range.head_sha.clone(),
                    moves: Arc::default(),
                };
            }
            Arc::clone(&entry.moves)
        };
        moves.get_or_try_init(find).await.cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use docent_git::{LineRange, MoveEnd, MoveKind, PrMovedBlock};

    use crate::changed_files::PullRange;
    use crate::command_error::CommandError;

    fn range(number: u64, head: &str) -> PullRange {
        PullRange {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: "Hello-World".into(),
            number,
            base_sha: "b".repeat(40),
            head_sha: head.repeat(40),
        }
    }

    fn found(path: &str) -> Vec<PrMovedBlock> {
        let end = MoveEnd {
            path: path.into(),
            range: LineRange { start: 1, lines: 3 },
        };
        vec![PrMovedBlock {
            old: end.clone(),
            new: end,
            kind: MoveKind::Exact,
        }]
    }

    /// Finds `path`'s moves, counting the runs.
    async fn find(
        cache: &MovesCache,
        at: &PullRange,
        runs: &AtomicUsize,
        path: &str,
    ) -> Result<Vec<PrMovedBlock>, CommandError> {
        cache
            .get_or_find(at, || async {
                runs.fetch_add(1, Ordering::SeqCst);
                Ok(found(path))
            })
            .await
    }

    #[tokio::test]
    async fn the_same_base_and_head_are_found_once() {
        let (cache, runs) = (MovesCache::default(), AtomicUsize::new(0));

        let first = find(&cache, &range(7, "1"), &runs, "a.rs").await.unwrap();
        let again = find(&cache, &range(7, "1"), &runs, "b.rs").await.unwrap();

        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!((first, again), (found("a.rs"), found("a.rs")));
    }

    #[tokio::test]
    async fn callers_at_once_share_one_run() {
        let (cache, runs) = (MovesCache::default(), AtomicUsize::new(0));
        let at = range(7, "1");

        let (one, two) = tokio::join!(
            find(&cache, &at, &runs, "a.rs"),
            find(&cache, &at, &runs, "a.rs")
        );

        assert_eq!(runs.load(Ordering::SeqCst), 1);
        assert_eq!(one.unwrap(), two.unwrap());
    }

    #[tokio::test]
    async fn a_new_head_or_another_pr_is_found_again() {
        let (cache, runs) = (MovesCache::default(), AtomicUsize::new(0));

        find(&cache, &range(7, "1"), &runs, "a.rs").await.unwrap();
        let pushed = find(&cache, &range(7, "2"), &runs, "b.rs").await.unwrap();
        let other = find(&cache, &range(8, "1"), &runs, "c.rs").await.unwrap();

        assert_eq!(runs.load(Ordering::SeqCst), 3);
        assert_eq!((pushed, other), (found("b.rs"), found("c.rs")));
    }

    #[tokio::test]
    async fn a_failure_is_not_kept() {
        let (cache, runs) = (MovesCache::default(), AtomicUsize::new(0));
        let at = range(7, "1");

        let failed = cache
            .get_or_find(&at, || async {
                Err(CommandError {
                    kind: "worktree_missing",
                    message: "gone".into(),
                })
            })
            .await;
        let retried = find(&cache, &at, &runs, "a.rs").await;

        assert_eq!(failed.unwrap_err().kind, "worktree_missing");
        assert_eq!(retried.unwrap(), found("a.rs"));
    }
}
