//! What the user has trusted (PLAN §5.6). This only remembers the answers:
//! whether a PR is covered by one is the app's policy to decide.

use crate::{RepoId, Store, StoreError};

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
}
