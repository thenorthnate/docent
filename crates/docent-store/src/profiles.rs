//! Agent profiles (PLAN §4): how to launch each ACP agent.

use sqlx::types::Json;

use crate::{Store, StoreError};

/// The row id of an agent profile.
pub type ProfileId = i64;

/// An environment variable to start an agent with. Stored unencrypted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EnvVar {
    pub name: String,
    pub value: String,
}

/// How to launch an agent, as the user wrote it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, sqlx::FromRow)]
pub struct NewAgentProfile {
    pub name: String,
    pub command: String,
    #[sqlx(json, rename = "args_json")]
    pub args: Vec<String>,
    #[sqlx(json, rename = "env_json")]
    pub env: Vec<EnvVar>,
}

/// A saved profile.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct AgentProfile {
    pub id: ProfileId,
    #[serde(flatten)]
    #[sqlx(flatten)]
    pub profile: NewAgentProfile,
}

impl Store {
    /// Every profile, sorted by name.
    pub async fn agent_profiles(&self) -> Result<Vec<AgentProfile>, StoreError> {
        let profiles = sqlx::query_as(
            "SELECT id, name, command, args_json, env_json FROM agent_profiles ORDER BY name",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(profiles)
    }

    /// Saves a new profile. Refused if its name is taken, in any case.
    pub async fn create_agent_profile(
        &self,
        profile: &NewAgentProfile,
    ) -> Result<ProfileId, StoreError> {
        sqlx::query_scalar(
            "INSERT INTO agent_profiles (name, command, args_json, env_json) \
             VALUES (?1, ?2, ?3, ?4) RETURNING id",
        )
        .bind(&profile.name)
        .bind(&profile.command)
        .bind(Json(&profile.args))
        .bind(Json(&profile.env))
        .fetch_one(&self.pool)
        .await
        .map_err(|err| name_taken(err, &profile.name))
    }

    /// Replaces profile `id`. Refused if its new name is another profile's.
    /// Unless only its name changed, it may be another agent now, so the
    /// answers and summaries it gave are dropped.
    pub async fn update_agent_profile(
        &self,
        id: ProfileId,
        profile: &NewAgentProfile,
    ) -> Result<(), StoreError> {
        let mut tx = self.pool.begin().await?;
        for forget in [
            "DELETE FROM explain_answers WHERE profile_id = ?1 AND NOT EXISTS ( \
                 SELECT 1 FROM agent_profiles \
                 WHERE id = ?1 AND command = ?2 AND args_json = ?3 AND env_json = ?4)",
            "DELETE FROM pull_summaries WHERE profile_id = ?1 AND NOT EXISTS ( \
                 SELECT 1 FROM agent_profiles \
                 WHERE id = ?1 AND command = ?2 AND args_json = ?3 AND env_json = ?4)",
        ] {
            sqlx::query(forget)
                .bind(id)
                .bind(&profile.command)
                .bind(Json(&profile.args))
                .bind(Json(&profile.env))
                .execute(&mut *tx)
                .await?;
        }
        let result = sqlx::query(
            "UPDATE agent_profiles \
             SET name = ?2, command = ?3, args_json = ?4, env_json = ?5 WHERE id = ?1",
        )
        .bind(id)
        .bind(&profile.name)
        .bind(&profile.command)
        .bind(Json(&profile.args))
        .bind(Json(&profile.env))
        .execute(&mut *tx)
        .await
        .map_err(|err| name_taken(err, &profile.name))?;
        if result.rows_affected() == 0 {
            return Err(StoreError::ProfileNotFound(id));
        }
        tx.commit().await?;
        Ok(())
    }

    /// Deletes a profile, and clears it from the accounts and repos that use
    /// it ([`Store::profile_uses`] says which). One that is already gone is left alone.
    pub async fn delete_agent_profile(&self, id: ProfileId) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM agent_profiles WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}

/// The name is the table's only unique column besides its id.
fn name_taken(err: sqlx::Error, name: &str) -> StoreError {
    match err.as_database_error() {
        Some(db) if db.is_unique_violation() => StoreError::ProfileNameTaken(name.to_string()),
        _ => err.into(),
    }
}
