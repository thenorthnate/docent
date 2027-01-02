//! Whether a PR may be given to agents and linters (PLAN §5.6). The core
//! decides, from what the store and the forge say; the webview names a PR and
//! claims nothing about it.

use docent_forge::{Forge, HeadRepo, PullOrigin};
use docent_store::{HeadScope, Store};

use crate::command_error::CommandError;
use crate::review::watched_repo;
use crate::viewed::PullRef;
use crate::worktrees::Worktrees;

/// Where a PR stands, for the review panel's trust card and dialog.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PullTrust {
    trusted: bool,
    /// Why trusting the repo would or wouldn't cover the PR.
    head_repo: HeadRepo,
    /// The PR's branch, in whichever repo it is.
    branch: String,
    /// The commit in the PR's worktree, which trust in its branch or in the PR
    /// would cover. `None` if the worktree isn't open, or wasn't read because
    /// the repo is trusted.
    head_sha: Option<String>,
    /// The branch or PR was trusted, but at another commit than `head_sha`.
    reset: bool,
}

impl PullTrust {
    pub fn is_trusted(&self) -> bool {
        self.trusted
    }
}

/// What trust in one commit of PR `number` covers: its branch in any PR, if
/// that is in the repo itself, and otherwise only the PR. Anyone can give a
/// branch in a fork the name of a trusted one.
fn head_scope(origin: &PullOrigin, number: u64) -> HeadScope<'_> {
    match origin.head_repo {
        HeadRepo::Same => HeadScope::Branch(&origin.branch),
        HeadRepo::Fork | HeadRepo::Unknown => HeadScope::Pull(number),
    }
}

/// Whether `pr`, in a watched repo, is trusted: through its repo, if its
/// branch is there, or else at the very commit checked out in its worktree.
/// Asks the forge each time, and an error means untrusted.
///
/// The worktree can move to another commit afterwards, so whatever acts on the
/// answer must hold it first ([`Worktrees::hold`]).
pub async fn pull_trust(
    forge: &impl Forge,
    worktrees: &Worktrees,
    pr: &PullRef,
) -> Result<PullTrust, CommandError> {
    let store = &worktrees.store;
    let (name, repo) = watched_repo(store, &pr.host, &pr.owner, &pr.repo).await?;
    let origin = forge.pull_origin(&pr.host, &name, pr.number).await?;
    let by_repo =
        origin.head_repo == HeadRepo::Same && store.repo_trusted(repo.id, &origin.repo_id).await?;
    let (head_sha, trusted_sha) = if by_repo {
        (None, None)
    } else {
        let scope = head_scope(&origin, pr.number);
        let trusted_sha = store.trusted_head(repo.id, &origin.repo_id, scope).await?;
        (worktrees.head(pr).await?, trusted_sha)
    };
    let (at_head, reset) = match (&head_sha, &trusted_sha) {
        (Some(head), Some(trusted)) => (head == trusted, head != trusted),
        _ => (false, false),
    };
    Ok(PullTrust {
        trusted: by_repo || at_head,
        head_repo: origin.head_repo,
        branch: origin.branch,
        head_sha,
        reset,
    })
}

/// **Trust this branch only**, or **Trust this PR** if its branch isn't in the
/// repo itself: the core decides which. `head_sha` is the commit the user was
/// asked about. Refused unless the PR's worktree is at it.
pub async fn trust_head(
    forge: &impl Forge,
    worktrees: &Worktrees,
    pr: &PullRef,
    head_sha: &str,
) -> Result<(), CommandError> {
    let store = &worktrees.store;
    let (name, repo) = watched_repo(store, &pr.host, &pr.owner, &pr.repo).await?;
    let origin = forge.pull_origin(&pr.host, &name, pr.number).await?;
    if worktrees.head(pr).await?.as_deref() != Some(head_sha) {
        return Err(CommandError {
            kind: "head_moved",
            message: "The PR's worktree isn't at the commit you were asked about any more. \
                      Open the PR again and check its changes before you trust it."
                .to_string(),
        });
    }
    let scope = head_scope(&origin, pr.number);
    Ok(store
        .trust_head(repo.id, &origin.repo_id, scope, head_sha)
        .await?)
}

/// **Trust repo and all future branches**, for the watched repo `pr` is in.
/// Asks the forge for the repo's ID, so the trust stays with this repo and not
/// its name.
pub async fn trust_repo(
    forge: &impl Forge,
    store: &Store,
    pr: &PullRef,
) -> Result<(), CommandError> {
    let (name, repo) = watched_repo(store, &pr.host, &pr.owner, &pr.repo).await?;
    let origin = forge.pull_origin(&pr.host, &name, pr.number).await?;
    Ok(store.trust_repo(repo.id, &origin.repo_id).await?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::pr_fixture::{Fixture, pull_ref};
    use crate::transcripts::{Known, Transcripts};
    use crate::worktrees::{Busy, InUse};
    use docent_forge::{FakeForge, PullOrigin};
    use docent_git::Git;
    use docent_store::NewRepo;

    const GITHUB: &str = "github.com";
    const GHE: &str = "ghe.corp.test";

    /// A forge where every PR's branch is in `head_repo`.
    fn forge(head_repo: HeadRepo) -> FakeForge {
        on_branch(head_repo, "pr")
    }

    fn on_branch(head_repo: HeadRepo, branch: &str) -> FakeForge {
        FakeForge::with_origin(PullOrigin {
            repo_id: "R_hello".into(),
            head_repo,
            branch: branch.into(),
        })
    }

    /// A store watching octocat/Hello-World on two hosts, and
    /// octocat/Spoon-Knife on github.com.
    async fn watching() -> Store {
        let store = Store::open_in_memory().await.unwrap();
        for (host, name) in [
            (GITHUB, "Hello-World"),
            (GITHUB, "Spoon-Knife"),
            (GHE, "Hello-World"),
        ] {
            let account = store.upsert_account(host, "octocat").await.unwrap();
            let repo = NewRepo {
                owner: "octocat".into(),
                name: name.into(),
                default_branch: "main".into(),
            };
            store.watch_repo(account, &repo).await.unwrap();
        }
        store
    }

    fn pr(host: &str, repo: &str) -> PullRef {
        PullRef {
            host: host.into(),
            owner: "octocat".into(),
            repo: repo.into(),
            number: 7,
        }
    }

    /// Worktrees for `store`, none of them open.
    fn closed(store: &Store) -> Worktrees {
        Worktrees {
            in_use: InUse::default(),
            busy: Busy::default(),
            store: store.clone(),
            git: Git::new(std::env::var_os("PATH").expect("tests run with a PATH")),
            root: "/nowhere".into(),
            transcripts: Transcripts::new("/nowhere/transcripts".into(), Known::default()),
        }
    }

    async fn trusted(store: &Store, head: HeadRepo, pr: &PullRef) -> bool {
        let found = pull_trust(&forge(head), &closed(store), pr).await;
        found.unwrap().trusted
    }

    /// Denial: every PR starts untrusted.
    #[tokio::test]
    async fn a_pr_is_untrusted_until_its_repo_is_trusted() {
        let store = watching().await;
        let hello = pr(GITHUB, "Hello-World");
        assert!(!trusted(&store, HeadRepo::Same, &hello).await);

        // The page's URL may spell the repo in another case.
        trust_repo(&forge(HeadRepo::Same), &store, &pr(GITHUB, "hello-world"))
            .await
            .unwrap();

        assert!(trusted(&store, HeadRepo::Same, &hello).await);
        let another = PullRef {
            number: 8,
            ..pr(GITHUB, "hello-world")
        };
        assert!(trusted(&store, HeadRepo::Same, &another).await);
    }

    /// Denial.
    #[tokio::test]
    async fn a_fork_or_unknown_head_in_a_trusted_repo_is_untrusted() {
        let store = watching().await;
        let hello = pr(GITHUB, "Hello-World");
        trust_repo(&forge(HeadRepo::Same), &store, &pr(GITHUB, "Hello-World"))
            .await
            .unwrap();

        for head in [HeadRepo::Fork, HeadRepo::Unknown] {
            assert!(!trusted(&store, head, &hello).await, "{head:?}");
        }
    }

    /// Denial: including the same owner and name on another host.
    #[tokio::test]
    async fn trusting_one_repo_does_not_trust_another() {
        let store = watching().await;
        trust_repo(&forge(HeadRepo::Same), &store, &pr(GITHUB, "Hello-World"))
            .await
            .unwrap();

        for other in [pr(GITHUB, "Spoon-Knife"), pr(GHE, "Hello-World")] {
            assert!(!trusted(&store, HeadRepo::Same, &other).await, "{other:?}");
        }
    }

    /// Denial: the trusted repo was renamed or deleted, and someone else's took
    /// its name.
    #[tokio::test]
    async fn another_repo_that_takes_a_trusted_name_is_untrusted() {
        let store = watching().await;
        let hello = pr(GITHUB, "Hello-World");
        trust_repo(&forge(HeadRepo::Same), &store, &hello)
            .await
            .unwrap();
        let impostor = FakeForge::with_origin(PullOrigin {
            repo_id: "R_impostor".into(),
            head_repo: HeadRepo::Same,
            branch: "pr".into(),
        });

        let found = pull_trust(&impostor, &closed(&store), &hello)
            .await
            .unwrap();

        assert!(!found.trusted);
    }

    /// Denial: an answer Docent couldn't get is not a yes.
    #[tokio::test]
    async fn a_pr_the_forge_cannot_place_is_an_error() {
        let store = watching().await;
        trust_repo(&forge(HeadRepo::Same), &store, &pr(GITHUB, "Hello-World"))
            .await
            .unwrap();

        let err = pull_trust(
            &FakeForge::default(),
            &closed(&store),
            &pr(GITHUB, "Hello-World"),
        )
        .await
        .unwrap_err();

        assert_eq!(err.kind, "pull_not_found");
    }

    /// Denial: trust outlives unwatching, but covers nothing meanwhile.
    #[tokio::test]
    async fn an_unwatched_repo_is_refused_without_asking_the_forge() {
        let store = watching().await;
        trust_repo(&forge(HeadRepo::Same), &store, &pr(GITHUB, "Hello-World"))
            .await
            .unwrap();
        let hello = store
            .watched_repo_named(GITHUB, "octocat", "Hello-World")
            .await
            .unwrap();
        store.unwatch_repo(hello.id).await.unwrap();
        let forge = forge(HeadRepo::Same);

        for (repo, kind) in [("Hello-World", "not_watched"), ("..", "invalid_name")] {
            let asked = pull_trust(&forge, &closed(&store), &pr(GITHUB, repo)).await;
            let granted = trust_repo(&forge, &store, &pr(GITHUB, repo)).await;

            assert_eq!(asked.unwrap_err().kind, kind);
            assert_eq!(granted.unwrap_err().kind, kind);
        }
        assert_eq!(forge.origins_asked(), Vec::<String>::new());
    }

    /// PR 7, open in a real worktree.
    async fn opened() -> (Fixture, Worktrees, String) {
        let f = Fixture::new(&[("a.txt", "one")]).await;
        let head = f.push(&[("a.txt", "two")]).await;
        let worktrees = f.worktrees();
        (f, worktrees, head)
    }

    async fn ask(forge: &FakeForge, worktrees: &Worktrees) -> PullTrust {
        pull_trust(forge, worktrees, &pull_ref()).await.unwrap()
    }

    const HEADS: [HeadRepo; 3] = [HeadRepo::Same, HeadRepo::Fork, HeadRepo::Unknown];

    /// Denial: the new commits are untrusted until the user trusts them too.
    #[tokio::test]
    async fn a_branch_or_pr_is_trusted_until_the_next_push() {
        for head in HEADS {
            let (f, worktrees, first) = opened().await;
            let forge = forge(head);
            let before = ask(&forge, &worktrees).await;
            assert!(!before.trusted && !before.reset, "{head:?}");

            trust_head(&forge, &worktrees, &pull_ref(), &first)
                .await
                .unwrap();
            let found = ask(&forge, &worktrees).await;
            assert!(found.trusted && !found.reset, "{head:?}");

            let pushed = f.push(&[("a.txt", "three")]).await;
            let found = ask(&forge, &worktrees).await;
            assert!(!found.trusted && found.reset, "{head:?}");
            assert_eq!(found.head_sha.as_ref(), Some(&pushed));

            trust_head(&forge, &worktrees, &pull_ref(), &pushed)
                .await
                .unwrap();
            assert!(ask(&forge, &worktrees).await.trusted, "{head:?}");
        }
    }

    /// Denial: what counts is the commit in the worktree, whatever was pushed
    /// or fetched.
    #[tokio::test]
    async fn trust_follows_the_commit_checked_out_in_the_worktree() {
        for head in HEADS {
            let (f, worktrees, first) = opened().await;
            let forge = forge(head);
            trust_head(&forge, &worktrees, &pull_ref(), &first)
                .await
                .unwrap();

            // Pushed, but the worktree still has what the user trusted.
            let pushed = f.commit(&[("a.txt", "three")]);
            f.sh_git(&["update-ref", "refs/pull/7/head", "pr"]);
            assert!(ask(&forge, &worktrees).await.trusted, "{head:?}");

            let worktree = f.data.path().join(format!("{}/pr-7", f.repo));
            let worktree = worktree.to_str().unwrap();
            f.sh_git(&["-C", worktree, "checkout", "--quiet", &pushed]);

            assert!(!ask(&forge, &worktrees).await.trusted, "{head:?}");
        }
    }

    /// Denial: a fork can name its branch after a trusted one, and point it at
    /// the same commit.
    #[tokio::test]
    async fn a_fork_branch_named_like_a_trusted_branch_is_untrusted() {
        let (_f, worktrees, head) = opened().await;
        trust_head(&forge(HeadRepo::Same), &worktrees, &pull_ref(), &head)
            .await
            .unwrap();

        for fork in [HeadRepo::Fork, HeadRepo::Unknown] {
            assert!(!ask(&forge(fork), &worktrees).await.trusted, "{fork:?}");
        }
    }

    /// Denial: trust in a branch covers that branch in any PR, and trust in a
    /// fork PR only that PR, even at the same commit.
    #[tokio::test]
    async fn trust_covers_no_other_branch_or_fork_pr_at_the_same_commit() {
        for (head, covers_other_pr) in [(HeadRepo::Same, true), (HeadRepo::Fork, false)] {
            let (f, worktrees, sha) = opened().await;
            f.sh_git(&["update-ref", "refs/pull/8/head", "pr"]);
            let (other, _) = worktrees
                .open("github.com", "octocat", "Hello-World", 8)
                .await;
            other.unwrap();
            trust_head(&forge(head), &worktrees, &pull_ref(), &sha)
                .await
                .unwrap();

            let other = PullRef {
                number: 8,
                ..pull_ref()
            };
            let found = pull_trust(&forge(head), &worktrees, &other).await.unwrap();
            assert_eq!(found.trusted, covers_other_pr, "{head:?}");

            let renamed = on_branch(HeadRepo::Same, "Pr");
            assert!(!ask(&renamed, &worktrees).await.trusted, "{head:?}");
        }
    }

    /// Denial: as for trust in a repo.
    #[tokio::test]
    async fn a_trusted_branch_or_pr_is_untrusted_in_a_repo_that_takes_the_name() {
        for head_repo in HEADS {
            let (_f, worktrees, head) = opened().await;
            trust_head(&forge(head_repo), &worktrees, &pull_ref(), &head)
                .await
                .unwrap();
            let impostor = FakeForge::with_origin(PullOrigin {
                repo_id: "R_impostor".into(),
                head_repo,
                branch: "pr".into(),
            });

            let found = ask(&impostor, &worktrees).await;

            assert!(!found.trusted && !found.reset, "{head_repo:?}");
        }
    }

    /// Denial: the user is asked about one commit, so only that one can be
    /// trusted, and only while the worktree has it.
    #[tokio::test]
    async fn a_commit_the_worktree_is_not_at_cannot_be_trusted() {
        for head in HEADS {
            let (f, worktrees, first) = opened().await;
            let forge = forge(head);
            let pushed = f.push(&[("a.txt", "three")]).await;

            let refused = trust_head(&forge, &worktrees, &pull_ref(), &first).await;

            assert_eq!(refused.unwrap_err().kind, "head_moved", "{head:?}");
            let (removed, pr) = (&worktrees, pull_ref());
            removed
                .remove(&pr.host, &pr.owner, &pr.repo, pr.number)
                .await
                .unwrap();
            let refused = trust_head(&forge, &worktrees, &pull_ref(), &pushed).await;
            assert_eq!(refused.unwrap_err().kind, "head_moved", "{head:?}");
            f.open().await;
            assert!(!ask(&forge, &worktrees).await.trusted, "{head:?}");
        }
    }

    /// Denial: a commit that can't be read is not one the user trusted.
    #[tokio::test]
    async fn trust_in_a_branch_or_pr_needs_its_worktree() {
        for head in HEADS {
            let (_f, worktrees, sha) = opened().await;
            let (forge, pr) = (forge(head), pull_ref());
            trust_head(&forge, &worktrees, &pr, &sha).await.unwrap();

            worktrees
                .remove(&pr.host, &pr.owner, &pr.repo, pr.number)
                .await
                .unwrap();

            let found = ask(&forge, &worktrees).await;
            assert!(!found.trusted && !found.reset, "{head:?}");
            assert_eq!(found.head_sha, None);
        }
    }

    #[tokio::test]
    async fn the_ui_receives_the_answer_and_what_it_can_offer_to_trust() {
        let (_f, worktrees, head) = opened().await;
        let forge = forge(HeadRepo::Fork);

        let found = ask(&forge, &worktrees).await;

        assert_eq!(
            serde_json::to_value(found).unwrap(),
            serde_json::json!({
                "trusted": false,
                "head_repo": "fork",
                "branch": "pr",
                "head_sha": head,
                "reset": false,
            })
        );
        assert_eq!(forge.origins_asked(), ["github.com/octocat/Hello-World#7"]);
    }
}
