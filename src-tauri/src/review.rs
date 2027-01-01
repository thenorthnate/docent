//! The review page: a PR's overview and review threads, and replies to
//! them, for watched repos only.

use docent_forge::github::RepoName;
use docent_forge::{Forge, PullOverview, PullThreads, ThreadComment};
use docent_store::{Store, WatchedRepo};

use crate::command_error::CommandError;
use crate::inbox::find_watched;

/// A watched repo's name, parsed from `owner/repo` like typed input, since
/// the names come from the page's URL. A repo that isn't watched is refused,
/// as in the inbox, so the forge is never asked about it.
pub(crate) async fn watched_repo(
    store: &Store,
    host: &str,
    owner: &str,
    repo: &str,
) -> Result<(RepoName, WatchedRepo), CommandError> {
    let name = RepoName::parse(&format!("{owner}/{repo}"))?;
    let watched = store.watched_repos().await?;
    let Some(repo) = find_watched(&watched, host, name.owner(), name.name()) else {
        return Err(CommandError {
            kind: "not_watched",
            message: format!(
                "{name} on {host} isn't watched. Watch it in Settings → Repositories to review its pull requests."
            ),
        });
    };
    let repo = repo.clone();
    Ok((name, repo))
}

/// The overview of PR `number` in `owner/repo` on `host`, a watched repo.
pub async fn pull_overview(
    forge: &impl Forge,
    store: &Store,
    host: &str,
    owner: &str,
    repo: &str,
    number: u64,
) -> Result<PullOverview, CommandError> {
    let (name, repo) = watched_repo(store, host, owner, repo).await?;
    let overview = forge.pull_overview(host, &name, number).await?;
    // Only Open reviews needs it, so the overview shows even if it can't be kept.
    if let Err(err) = store
        .set_worktree_title(repo.id, number, &overview.title)
        .await
    {
        eprintln!("Could not keep the title of {name}#{number}: {err}");
    }
    Ok(overview)
}

/// The review threads on PR `number` in `owner/repo` on `host`, a watched repo.
pub async fn review_threads(
    forge: &impl Forge,
    store: &Store,
    host: &str,
    owner: &str,
    repo: &str,
    number: u64,
) -> Result<PullThreads, CommandError> {
    let (name, _) = watched_repo(store, host, owner, repo).await?;
    Ok(forge.review_threads(host, &name, number).await?)
}

/// Posts `body` as a reply to review comment `comment_id` on PR `number` in
/// `owner/repo` on `host`, a watched repo, and returns it as posted. A blank
/// reply is refused, as GitHub would.
#[allow(clippy::too_many_arguments)]
pub async fn reply_to_thread(
    forge: &impl Forge,
    store: &Store,
    host: &str,
    owner: &str,
    repo: &str,
    number: u64,
    comment_id: u64,
    body: &str,
) -> Result<ThreadComment, CommandError> {
    let (name, _) = watched_repo(store, host, owner, repo).await?;
    if body.trim().is_empty() {
        return Err(CommandError {
            kind: "empty_reply",
            message: "Write a reply first.".to_string(),
        });
    }
    Ok(forge
        .reply_to_thread(host, &name, number, comment_id, body)
        .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_forge::{CiStatus, FakeForge, PullThreads};
    use docent_store::NewRepo;

    async fn watching(host: &str, owner: &str, name: &str) -> Store {
        let store = Store::open_in_memory().await.expect("store");
        let account = store.upsert_account(host, "octocat").await.unwrap();
        let repo = NewRepo {
            owner: owner.to_string(),
            name: name.to_string(),
            default_branch: "main".to_string(),
        };
        store.watch_repo(account, &repo).await.unwrap();
        store
    }

    fn overview() -> PullOverview {
        PullOverview {
            title: "Fix the greeting".to_string(),
            author: "mona".to_string(),
            body: None,
            base_sha: "6dcb09b5b57875f334f61aebed695e2e4193db5e".to_string(),
            is_open: true,
            is_draft: false,
            ci: CiStatus::Passing,
            checks: vec![],
            timeline: vec![],
            timeline_truncated: false,
            your_review: None,
        }
    }

    #[tokio::test]
    async fn a_watched_repos_pr_is_fetched_from_the_forge() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::with_overview(overview());

        let found = pull_overview(&forge, &store, "github.com", "OctoCat", "hello-world", 1347)
            .await
            .unwrap();

        assert_eq!(found, overview());
        assert_eq!(
            forge.overviews_asked(),
            vec!["github.com/OctoCat/hello-world#1347"]
        );
    }

    /// So the Review drawer's Open reviews can show it, under whatever case
    /// the page's URL used.
    #[tokio::test]
    async fn the_title_is_kept_on_the_prs_worktree() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let repo = store
            .watched_repo_named("github.com", "octocat", "Hello-World")
            .await
            .unwrap();
        store
            .record_worktree(repo.id, 1347, "/code/x", "origin")
            .await
            .unwrap();
        store.touch_worktree(repo.id, 1347).await.unwrap();
        let forge = FakeForge::with_overview(overview());

        pull_overview(&forge, &store, "GitHub.com", "OctoCat", "hello-world", 1347)
            .await
            .unwrap();

        let reviews = store.open_reviews().await.unwrap();
        assert_eq!(reviews[0].title.as_deref(), Some("Fix the greeting"));
    }

    #[tokio::test]
    async fn an_unwatched_repo_is_refused_without_asking_the_forge() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::with_overview(overview());

        for (host, owner, repo) in [
            ("github.com", "octocat", "Spoon-Knife"),
            ("ghe.corp.test", "octocat", "Hello-World"),
        ] {
            let err = pull_overview(&forge, &store, host, owner, repo, 1347)
                .await
                .unwrap_err();

            assert_eq!(err.kind, "not_watched", "{host}/{owner}/{repo}");
            assert!(
                err.message.contains("Settings → Repositories"),
                "says where to watch it: {}",
                err.message
            );
        }
        assert_eq!(forge.overviews_asked(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_name_that_is_not_a_plain_repo_is_refused() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::with_overview(overview());

        let err = pull_overview(&forge, &store, "github.com", "..", "Hello-World", 1)
            .await
            .unwrap_err();

        assert_eq!(err.kind, "invalid_name");
        assert_eq!(forge.overviews_asked(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_watched_repos_threads_are_fetched_from_the_forge() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::with_threads(PullThreads::default());

        let found = review_threads(&forge, &store, "github.com", "OctoCat", "hello-world", 1347)
            .await
            .unwrap();

        assert_eq!(found, PullThreads::default());
        assert_eq!(
            forge.threads_asked(),
            vec!["github.com/OctoCat/hello-world#1347"]
        );
    }

    #[tokio::test]
    async fn an_unwatched_repos_threads_are_refused_without_asking_the_forge() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::with_threads(PullThreads::default());

        for (host, owner, repo) in [
            ("github.com", "octocat", "Spoon-Knife"),
            ("ghe.corp.test", "octocat", "Hello-World"),
            ("github.com", "..", "Hello-World"),
        ] {
            let err = review_threads(&forge, &store, host, owner, repo, 1347)
                .await
                .unwrap_err();

            assert!(
                ["not_watched", "invalid_name"].contains(&err.kind),
                "{host}/{owner}/{repo}: {}",
                err.kind
            );
        }
        assert_eq!(forge.threads_asked(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_reply_to_a_watched_repos_thread_is_posted() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::with_threads(PullThreads::default());

        let posted = reply_to_thread(
            &forge,
            &store,
            "github.com",
            "OctoCat",
            "hello-world",
            1347,
            7,
            "Done.",
        )
        .await
        .unwrap();

        assert_eq!(posted.body, "Done.");
        assert_eq!(
            forge.replies_asked(),
            vec!["github.com/OctoCat/hello-world#1347 7: Done."]
        );
    }

    #[tokio::test]
    async fn a_reply_to_an_unwatched_repo_is_refused_without_asking_the_forge() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::with_threads(PullThreads::default());

        for (host, owner, repo) in [
            ("github.com", "octocat", "Spoon-Knife"),
            ("ghe.corp.test", "octocat", "Hello-World"),
            ("github.com", "..", "Hello-World"),
        ] {
            let err = reply_to_thread(&forge, &store, host, owner, repo, 1347, 7, "Done.")
                .await
                .unwrap_err();

            assert!(
                ["not_watched", "invalid_name"].contains(&err.kind),
                "{host}/{owner}/{repo}: {}",
                err.kind
            );
        }
        assert_eq!(forge.replies_asked(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_blank_reply_is_refused_without_asking_the_forge() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::with_threads(PullThreads::default());

        let err = reply_to_thread(
            &forge,
            &store,
            "github.com",
            "octocat",
            "Hello-World",
            1347,
            7,
            " \n\t",
        )
        .await
        .unwrap_err();

        assert_eq!(err.kind, "empty_reply");
        assert_eq!(forge.replies_asked(), Vec::<String>::new());
    }

    #[tokio::test]
    async fn a_pr_the_forge_cannot_find_says_so() {
        let store = watching("github.com", "octocat", "Hello-World").await;
        let forge = FakeForge::default();

        let err = pull_overview(&forge, &store, "github.com", "octocat", "Hello-World", 9)
            .await
            .unwrap_err();

        assert_eq!(err.kind, "pull_not_found");
    }
}
