//! What the user has trusted (PLAN §5.6). This only remembers the answers:
//! whether a PR is covered by one is the app's policy to decide.

use crate::{RepoId, Store, StoreError, pr_number};

/// What trust tied to one commit covers, in one repo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadScope<'a> {
    /// A branch in the repo itself, by its name without `refs/heads/`.
    Branch(&'a str),
    /// A PR, by its number.
    Pull(u64),
}

impl<'a> HeadScope<'a> {
    /// The row's `scope`, `branch` and `number`.
    fn columns(self) -> Result<(&'static str, Option<&'a str>, Option<i64>), StoreError> {
        Ok(match self {
            Self::Branch(name) => ("branch", Some(name), None),
            Self::Pull(number) => ("pr", None, Some(pr_number(number)?)),
        })
    }
}

impl Store {
    /// Trusts a watched repo and all its future branches. `forge_repo_id` is
    /// the forge's own ID for it. Trusting it again replaces the last answer.
    pub async fn trust_repo(&self, id: RepoId, forge_repo_id: &str) -> Result<(), StoreError> {
        self.watched_repo(id).await?;
        sqlx::query(
            "INSERT INTO trust (repo_id, scope, forge_repo_id, granted_at) \
             VALUES (?1, 'repo', ?2, CAST(unixepoch('subsec') * 1000 AS INTEGER)) \
             ON CONFLICT (repo_id) WHERE scope = 'repo' DO UPDATE SET \
                 forge_repo_id = excluded.forge_repo_id, granted_at = excluded.granted_at",
        )
        .bind(id)
        .bind(forge_repo_id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Whether the user trusted the repo as a whole, and the forge still knows
    /// it as `forge_repo_id`. It stays trusted if it is unwatched and watched
    /// again, as its binding stays.
    pub async fn repo_trusted(&self, id: RepoId, forge_repo_id: &str) -> Result<bool, StoreError> {
        let trusted = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM trust WHERE repo_id = ?1 AND scope = 'repo' AND forge_repo_id = ?2)",
        )
        .bind(id)
        .bind(forge_repo_id)
        .fetch_one(&self.pool)
        .await?;
        Ok(trusted)
    }

    /// Trusts a branch or PR of a watched repo at the commit `head_sha`, in
    /// place of any commit it was trusted at before.
    pub async fn trust_head(
        &self,
        id: RepoId,
        forge_repo_id: &str,
        scope: HeadScope<'_>,
        head_sha: &str,
    ) -> Result<(), StoreError> {
        let (scope, branch, number) = scope.columns()?;
        self.watched_repo(id).await?;
        sqlx::query(
            "INSERT OR REPLACE INTO trust \
                 (repo_id, scope, forge_repo_id, branch, number, head_sha, granted_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, CAST(unixepoch('subsec') * 1000 AS INTEGER))",
        )
        .bind(id)
        .bind(scope)
        .bind(forge_repo_id)
        .bind(branch)
        .bind(number)
        .bind(head_sha)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The commit the user last trusted a branch or PR at, if the forge still
    /// knows its repo as `forge_repo_id`. It covers that commit only.
    pub async fn trusted_head(
        &self,
        id: RepoId,
        forge_repo_id: &str,
        scope: HeadScope<'_>,
    ) -> Result<Option<String>, StoreError> {
        let (scope, branch, number) = scope.columns()?;
        let head = sqlx::query_scalar(
            "SELECT head_sha FROM trust WHERE repo_id = ?1 AND scope = ?2 AND forge_repo_id = ?3 \
                 AND branch IS ?4 AND number IS ?5",
        )
        .bind(id)
        .bind(scope)
        .bind(forge_repo_id)
        .bind(branch)
        .bind(number)
        .fetch_optional(&self.pool)
        .await?;
        Ok(head)
    }
}
