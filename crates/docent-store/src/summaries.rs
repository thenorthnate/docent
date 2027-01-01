//! PRs' finished summaries (PLAN §5.5), kept so opening a PR again doesn't
//! run its agent again, and whether they start by themselves.

use sqlx::types::Json;

use crate::{NewAgentProfile, ProfileId, RepoId, Store, StoreError, pr_number};

/// What a summary was written from. It counts as current only while all of
/// it is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SummaryScope<'a> {
    pub repo: RepoId,
    pub number: u64,
    pub merge_base_sha: &'a str,
    pub head_sha: &'a str,
    pub profile: ProfileId,
    /// The lens's instructions.
    pub prompt: &'a str,
}

impl Store {
    /// Keeps `summary`, Markdown from the agent and so untrusted, in place of
    /// the PR's last one. Dropped if the PR has no worktree on record, or if
    /// the profile starts another agent than `ran` by now, as
    /// [`Store::keep_answer`] does.
    pub async fn keep_summary(
        &self,
        scope: &SummaryScope<'_>,
        ran: &NewAgentProfile,
        summary: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT OR REPLACE INTO pull_summaries (repo_id, number, merge_base_sha, head_sha, \
                 profile_id, prompt, summary_md) \
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 \
             WHERE EXISTS (SELECT 1 FROM worktrees WHERE repo_id = ?1 AND number = ?2) \
                 AND EXISTS (SELECT 1 FROM agent_profiles WHERE id = ?5 \
                     AND command = ?8 AND args_json = ?9 AND env_json = ?10)",
        )
        .bind(scope.repo)
        .bind(pr_number(scope.number)?)
        .bind(scope.merge_base_sha)
        .bind(scope.head_sha)
        .bind(scope.profile)
        .bind(scope.prompt)
        .bind(summary)
        .bind(&ran.command)
        .bind(Json(&ran.args))
        .bind(Json(&ran.env))
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// The summary kept for exactly `scope`.
    pub async fn summary(&self, scope: &SummaryScope<'_>) -> Result<Option<String>, StoreError> {
        let summary = sqlx::query_scalar(
            "SELECT summary_md FROM pull_summaries \
             WHERE repo_id = ?1 AND number = ?2 AND merge_base_sha = ?3 AND head_sha = ?4 \
                 AND profile_id = ?5 AND prompt = ?6",
        )
        .bind(scope.repo)
        .bind(pr_number(scope.number)?)
        .bind(scope.merge_base_sha)
        .bind(scope.head_sha)
        .bind(scope.profile)
        .bind(scope.prompt)
        .fetch_optional(&self.pool)
        .await?;
        Ok(summary)
    }

    /// Whether opening a PR may start its summary. On until switched off.
    pub async fn auto_summary(&self) -> Result<bool, StoreError> {
        let value: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'auto_summary'")
                .fetch_optional(&self.pool)
                .await?;
        Ok(value.is_none_or(|value| value == "on"))
    }

    pub async fn set_auto_summary(&self, on: bool) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('auto_summary', ?1) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(if on { "on" } else { "off" })
        .execute(&self.pool)
        .await?;
        Ok(())
    }
}
