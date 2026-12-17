//! Whether a PR may be given to agents and linters (PLAN §5.6). The core
//! decides, from what the store and the forge say; the webview names a PR and
//! claims nothing about it.

use docent_forge::{Forge, HeadRepo};
use docent_store::Store;

use crate::command_error::CommandError;
use crate::review::watched_repo;
use crate::viewed::PullRef;

/// Where a PR stands, for the review panel's trust card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PullTrust {
    trusted: bool,
    /// Why trusting the repo would or wouldn't cover the PR.
    head_repo: HeadRepo,
}

impl PullTrust {
    pub fn is_trusted(self) -> bool {
        self.trusted
    }
}

/// The policy: trust in a repo covers the PRs from its own branches, and no
/// others.
fn decide(head_repo: HeadRepo, repo_trusted: bool) -> bool {
    match head_repo {
        HeadRepo::Same => repo_trusted,
        HeadRepo::Fork | HeadRepo::Unknown => false,
    }
}

/// Whether `pr`, in a watched repo, is trusted. Asks the forge each time, and
/// an error means untrusted.
pub async fn pull_trust(
    forge: &impl Forge,
    store: &Store,
    pr: &PullRef,
) -> Result<PullTrust, CommandError> {
    let (name, repo) = watched_repo(store, &pr.host, &pr.owner, &pr.repo).await?;
    let origin = forge.pull_origin(&pr.host, &name, pr.number).await?;
    let repo_trusted = store.repo_trusted(repo.id, &origin.repo_id).await?;
    Ok(PullTrust {
        trusted: decide(origin.head_repo, repo_trusted),
        head_repo: origin.head_repo,
    })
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

#[cfg(test)]
mod tests {
    use super::*;
    use docent_forge::{FakeForge, PullOrigin};
    use docent_store::NewRepo;

    const GITHUB: &str = "github.com";
    const GHE: &str = "ghe.corp.test";

    /// A forge where every PR's branch is in `head_repo`.
    fn forge(head_repo: HeadRepo) -> FakeForge {
        FakeForge::with_origin(PullOrigin {
            repo_id: "R_hello".into(),
            head_repo,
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

    async fn trusted(store: &Store, head: HeadRepo, pr: &PullRef) -> bool {
        pull_trust(&forge(head), store, pr).await.unwrap().trusted
    }

    #[test]
    fn only_the_repos_own_branches_are_covered_by_trust_in_it() {
        let cases = [
            (HeadRepo::Same, true, true),
            (HeadRepo::Same, false, false),
            (HeadRepo::Fork, true, false),
            (HeadRepo::Fork, false, false),
            (HeadRepo::Unknown, true, false),
            (HeadRepo::Unknown, false, false),
        ];
        for (head, repo_trusted, expected) in cases {
            assert_eq!(decide(head, repo_trusted), expected, "{head:?}");
        }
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
        });

        let found = pull_trust(&impostor, &store, &hello).await.unwrap();

        assert!(!found.trusted);
    }

    /// Denial: an answer Docent couldn't get is not a yes.
    #[tokio::test]
    async fn a_pr_the_forge_cannot_place_is_an_error() {
        let store = watching().await;
        trust_repo(&forge(HeadRepo::Same), &store, &pr(GITHUB, "Hello-World"))
            .await
            .unwrap();

        let err = pull_trust(&FakeForge::default(), &store, &pr(GITHUB, "Hello-World"))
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
            let asked = pull_trust(&forge, &store, &pr(GITHUB, repo)).await;
            let granted = trust_repo(&forge, &store, &pr(GITHUB, repo)).await;

            assert_eq!(asked.unwrap_err().kind, kind);
            assert_eq!(granted.unwrap_err().kind, kind);
        }
        assert_eq!(forge.origins_asked(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn the_ui_receives_the_answer_and_where_the_branch_is() {
        let store = watching().await;
        let forge = forge(HeadRepo::Fork);

        let found = pull_trust(&forge, &store, &pr(GITHUB, "Hello-World"))
            .await
            .unwrap();

        assert_eq!(
            serde_json::to_value(found).unwrap(),
            serde_json::json!({ "trusted": false, "head_repo": "fork" })
        );
        assert_eq!(forge.origins_asked(), ["github.com/octocat/Hello-World#7"]);
    }
}
