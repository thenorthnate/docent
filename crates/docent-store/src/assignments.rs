//! Which agent profile each account and repo uses (PLAN §4).

use crate::{AccountId, ProfileId, RepoId, Store, StoreError};

/// The profile an account uses for its repos.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct AccountProfile {
    pub host: String,
    pub profile_id: ProfileId,
}

/// What uses a profile directly.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct ProfileUses {
    /// Their hosts, since there is one account per host.
    pub accounts: Vec<String>,
    /// As `host:owner/name`.
    pub repos: Vec<String>,
}

impl Store {
    /// The profile a watched repo uses: its own, then its account's. `None`
    /// means no agent runs until the user chooses one. There is no global
    /// fallback.
    pub async fn repo_profile(&self, id: RepoId) -> Result<Option<ProfileId>, StoreError> {
        let profile: Option<Option<ProfileId>> = sqlx::query_scalar(
            "SELECT COALESCE(repos.profile_id, account_profiles.profile_id) \
             FROM repos \
             LEFT JOIN account_profiles ON account_profiles.account_id = repos.account_id \
             WHERE repos.id = ?1 AND repos.watched = 1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?;
        profile.ok_or(StoreError::RepoNotFound(id))
    }

    /// The accounts that have a profile, sorted by host.
    pub async fn account_profiles(&self) -> Result<Vec<AccountProfile>, StoreError> {
        let assigned = sqlx::query_as(
            "SELECT accounts.host, account_profiles.profile_id \
             FROM account_profiles JOIN accounts ON accounts.id = account_profiles.account_id \
             ORDER BY accounts.host",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(assigned)
    }

    /// The accounts and repos that deleting a profile would leave without it.
    /// That includes unwatched repos, which keep theirs.
    pub async fn profile_uses(&self, id: ProfileId) -> Result<ProfileUses, StoreError> {
        let accounts = sqlx::query_scalar(
            "SELECT accounts.host \
             FROM account_profiles JOIN accounts ON accounts.id = account_profiles.account_id \
             WHERE account_profiles.profile_id = ?1 ORDER BY accounts.host",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        let repos = sqlx::query_scalar(
            "SELECT accounts.host || ':' || repos.owner || '/' || repos.name \
             FROM repos JOIN accounts ON accounts.id = repos.account_id \
             WHERE repos.profile_id = ?1 ORDER BY accounts.host, repos.owner, repos.name",
        )
        .bind(id)
        .fetch_all(&self.pool)
        .await?;
        Ok(ProfileUses { accounts, repos })
    }

    /// Chooses the profile for the account on `host`, or `None` for no
    /// profile. Its repos use it unless they have their own.
    pub async fn set_account_profile(
        &self,
        host: &str,
        profile: Option<ProfileId>,
    ) -> Result<(), StoreError> {
        let account: Option<AccountId> =
            sqlx::query_scalar("SELECT id FROM accounts WHERE host = ?1")
                .bind(host)
                .fetch_optional(&self.pool)
                .await?;
        let account = account.ok_or_else(|| StoreError::AccountNotFound(host.to_string()))?;
        let Some(profile) = profile else {
            sqlx::query("DELETE FROM account_profiles WHERE account_id = ?1")
                .bind(account)
                .execute(&self.pool)
                .await?;
            return Ok(());
        };
        sqlx::query(
            "INSERT INTO account_profiles (account_id, profile_id) VALUES (?1, ?2) \
             ON CONFLICT (account_id) DO UPDATE SET profile_id = excluded.profile_id",
        )
        .bind(account)
        .bind(profile)
        .execute(&self.pool)
        .await
        .map_err(|err| no_such_profile(err, Some(profile)))?;
        Ok(())
    }

    /// Chooses a watched repo's own profile, or `None` to use its account's.
    /// It is kept if the repo is unwatched and watched again, as its binding
    /// is.
    pub async fn set_repo_profile(
        &self,
        id: RepoId,
        profile: Option<ProfileId>,
    ) -> Result<(), StoreError> {
        let result = sqlx::query("UPDATE repos SET profile_id = ?2 WHERE id = ?1 AND watched = 1")
            .bind(id)
            .bind(profile)
            .execute(&self.pool)
            .await
            .map_err(|err| no_such_profile(err, profile))?;
        if result.rows_affected() == 0 {
            return Err(StoreError::RepoNotFound(id));
        }
        Ok(())
    }
}

/// The database refuses an assignment to a profile that doesn't exist, such
/// as one deleted a moment ago.
fn no_such_profile(err: sqlx::Error, profile: Option<ProfileId>) -> StoreError {
    match (err.as_database_error(), profile) {
        (Some(db), Some(id)) if db.is_foreign_key_violation() => StoreError::ProfileNotFound(id),
        _ => err.into(),
    }
}
