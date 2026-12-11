//! What the user has trusted (PLAN §5.6). This only remembers the answers:
//! whether a PR is covered by one is the app's policy to decide.

use crate::{RepoId, Store, StoreError};

impl Store {
    /// Trusts a watched repo and all its future branches. Trusting it again
    /// keeps the first answer.
    pub async fn trust_repo(&self, id: RepoId) -> Result<(), StoreError> {
        self.watched_repo(id).await?;
        sqlx::query(
            "INSERT INTO trust (repo_id, scope, granted_at) \
             VALUES (?1, 'repo', CAST(unixepoch('subsec') * 1000 AS INTEGER)) \
             ON CONFLICT (repo_id) WHERE scope = 'repo' DO NOTHING",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Whether the user trusted the repo as a whole. It stays trusted if it is
    /// unwatched and watched again, as its binding stays.
    pub async fn repo_trusted(&self, id: RepoId) -> Result<bool, StoreError> {
        let trusted = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM trust WHERE repo_id = ?1 AND scope = 'repo')",
        )
        .bind(id)
        .fetch_one(&self.pool)
        .await?;
        Ok(trusted)
    }
}
