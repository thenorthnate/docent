//! Which agent profile a PR's repo uses (PLAN §4), for the Explain box to
//! offer a choice when there is none.

use docent_store::{ProfileId, RepoId, Store};

use crate::command_error::CommandError;
use crate::viewed::PullRef;

/// The profile agents run with on a PR.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct PullProfile {
    /// The PR's repo, to choose a profile for.
    pub(crate) repo_id: RepoId,
    /// The repo's own profile, or its account's. `None` until one is chosen.
    pub(crate) profile_id: Option<ProfileId>,
}

impl PullProfile {
    /// The profile to run an agent with on `pr`, whose this is.
    pub fn chosen(&self, pr: &PullRef) -> Result<ProfileId, CommandError> {
        self.profile_id.ok_or_else(|| CommandError {
            kind: "no_profile",
            message: format!(
                "{}/{} has no agent profile. Choose one in Settings → Repositories.",
                pr.owner, pr.repo
            ),
        })
    }
}

/// The profile for `pr`, in a watched repo.
pub async fn pull_profile(store: &Store, pr: &PullRef) -> Result<PullProfile, CommandError> {
    let repo = store
        .watched_repo_named(&pr.host, &pr.owner, &pr.repo)
        .await?;
    Ok(PullProfile {
        repo_id: repo.id,
        profile_id: store.repo_profile(repo.id).await?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use docent_store::{NewAgentProfile, NewRepo};

    fn pr(repo: &str) -> PullRef {
        PullRef {
            host: "github.com".into(),
            owner: "octocat".into(),
            repo: repo.into(),
            number: 7,
        }
    }

    /// Saves a profile called `name`.
    async fn profile(store: &Store, name: &str) -> ProfileId {
        let new = NewAgentProfile {
            name: name.into(),
            command: "claude-agent-acp".into(),
            args: Vec::new(),
            env: Vec::new(),
        };
        store.create_agent_profile(&new).await.unwrap();
        let saved = store.agent_profiles().await.unwrap();
        saved.iter().find(|p| p.profile.name == name).unwrap().id
    }

    #[tokio::test]
    async fn a_pr_uses_its_repos_profile_then_its_accounts() {
        let store = Store::open_in_memory().await.unwrap();
        let account = store.upsert_account("github.com", "octocat").await.unwrap();
        let repo = NewRepo {
            owner: "octocat".into(),
            name: "Hello-World".into(),
            default_branch: "main".into(),
        };
        let repo_id = store.watch_repo(account, &repo).await.unwrap().id;
        let personal = profile(&store, "Personal").await;
        let work = profile(&store, "Work").await;
        // The page's URL may spell the repo in another case.
        let hello = pr("hello-world");
        let used = async |expected| {
            let found = pull_profile(&store, &hello).await.unwrap();
            assert_eq!((found.repo_id, found.profile_id), (repo_id, expected));
        };

        used(None).await;
        store
            .set_account_profile("github.com", Some(personal))
            .await
            .unwrap();
        used(Some(personal)).await;
        store.set_repo_profile(repo_id, Some(work)).await.unwrap();
        used(Some(work)).await;
    }

    #[tokio::test]
    async fn a_pr_in_an_unwatched_repo_has_none() {
        let store = Store::open_in_memory().await.unwrap();

        assert!(pull_profile(&store, &pr("Hello-World")).await.is_err());
    }
}
