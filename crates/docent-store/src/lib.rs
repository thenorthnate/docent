//! Docent's local state in SQLite: connected accounts, watched repos, PR
//! worktrees, the files ticked Viewed, PRs moved to Waiting on author, what
//! the user trusts, agent profiles and what uses them, Explain's answers
//! and PR summaries.
//!
//! Queries are plain SQL checked at runtime, so building needs no database.
//! The schema lives in `migrations/`, which run every time a store opens.

mod answers;
mod assignments;
mod drafts;
mod profiles;
mod reanchor;
mod retention;
mod summaries;
mod trust;

use std::path::Path;

pub use answers::{AnswerScope, ExplainAnswer};
pub use assignments::{AccountProfile, ProfileUses};
pub use drafts::{Draft, DraftId, NewDraft};
pub use profiles::{AgentProfile, EnvVar, NewAgentProfile, ProfileId};
pub use reanchor::{Anchor, LineChange, Side, reanchor};
pub use summaries::SummaryScope;

use sqlx::SqlitePool;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

/// The row id of an account.
pub type AccountId = i64;
/// The row id of a repo.
pub type RepoId = i64;

/// A repo to watch, as the forge reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRepo {
    pub owner: String,
    pub name: String,
    pub default_branch: String,
}

/// A watched repo, as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct WatchedRepo {
    pub id: RepoId,
    pub host: String,
    pub owner: String,
    pub name: String,
    pub default_branch: String,
    /// The bound local clone, if any.
    pub local_path: Option<String>,
    /// Its own agent profile, if it doesn't use its account's.
    pub profile_id: Option<ProfileId>,
}

/// A connected host as remembered across launches: its name and login only.
/// There is no token here, nor anywhere in the store; tokens are read from
/// `gh` again at startup.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SavedAccount {
    pub host: String,
    pub login: String,
}

/// A PR worktree Docent created.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RecordedWorktree {
    pub repo_id: RepoId,
    #[sqlx(try_from = "i64")]
    pub number: u64,
    /// The clone it came from, whatever the repo is bound to now.
    pub clone_path: String,
    /// The remote of that clone its PR was fetched from.
    pub remote: String,
}

/// A PR Docent keeps a worktree or pins for, with its repo's name on the
/// forge.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct RecordedPull {
    pub host: String,
    pub owner: String,
    pub name: String,
    #[sqlx(flatten)]
    pub worktree: RecordedWorktree,
}

/// A PR worktree on disk, as the Review drawer's Open reviews lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct OpenReview {
    pub host: String,
    pub owner: String,
    pub repo: String,
    #[sqlx(try_from = "i64")]
    pub number: u64,
    /// As the forge last gave it; `None` until it has been asked.
    pub title: Option<String>,
}

/// A PR file ticked Viewed, with its head-side blob when it was ticked: `None`
/// for a file the PR deletes. It counts as viewed only while that blob is
/// still the file's head-side blob.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct ViewedFile {
    pub path: String,
    pub blob_id: Option<String>,
}

/// A PR moved to Waiting on author by hand, with its repo's name on the
/// forge. Local only: never written to the forge.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct WaitingMove {
    pub repo_id: RepoId,
    pub host: String,
    pub owner: String,
    pub name: String,
    #[sqlx(try_from = "i64")]
    pub number: u64,
    /// When it was moved: RFC 3339 in UTC to the second, as the forge's
    /// timestamps are, so the two compare as text.
    pub moved_at: String,
    /// The PR's head commit when it was moved.
    pub head_sha: String,
}

/// How many bytes PR worktrees may use until the user chooses.
pub const DEFAULT_WORKTREE_CAP: u64 = 10_000_000_000;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StoreError {
    #[error("{0} is already watched.")]
    AlreadyWatched(String),
    #[error("No watched repo has id {0}.")]
    RepoNotFound(RepoId),
    #[error("{0} isn't watched. Watch it in Settings → Repositories to review its PRs.")]
    NotWatched(String),
    #[error("That pending comment is gone.")]
    DraftNotFound(crate::DraftId),
    #[error("Docent has no account on {0}. Connect it in Settings → Accounts.")]
    AccountNotFound(String),
    #[error("No agent profile has id {0}.")]
    ProfileNotFound(ProfileId),
    #[error("Another agent profile is called {0}. Choose a different name.")]
    ProfileNameTaken(String),
    #[error("A comment can't go on {0}.")]
    InvalidAnchor(String),
    #[error(
        "Transcripts can be kept for {} to {} days.",
        retention::TRANSCRIPT_DAYS.start(),
        retention::TRANSCRIPT_DAYS.end()
    )]
    InvalidTranscriptDays,
    #[error("Docent's database failed: {0}")]
    Database(String),
}

impl StoreError {
    /// A stable name for the UI to branch on.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::AlreadyWatched(_) => "already_watched",
            Self::RepoNotFound(_) => "repo_not_found",
            Self::NotWatched(_) => "not_watched",
            Self::DraftNotFound(_) => "draft_not_found",
            Self::AccountNotFound(_) => "account_not_found",
            Self::ProfileNotFound(_) => "profile_not_found",
            Self::ProfileNameTaken(_) => "profile_name_taken",
            Self::InvalidAnchor(_) => "invalid_anchor",
            Self::InvalidTranscriptDays => "invalid_transcript_days",
            Self::Database(_) => "database",
        }
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(err: sqlx::Error) -> Self {
        Self::Database(err.to_string())
    }
}

impl From<sqlx::migrate::MigrateError> for StoreError {
    fn from(err: sqlx::migrate::MigrateError) -> Self {
        Self::Database(err.to_string())
    }
}

/// Selects the columns of a [`WatchedRepo`], joined with its account's host.
/// A macro, so `concat!` can build each query as a `&'static str`: sqlx only
/// runs SQL fixed at compile time, which rules out injection.
macro_rules! select_repo {
    ($($rest:literal),+) => {
        concat!(
            "SELECT repos.id, accounts.host, repos.owner, repos.name, ",
            "repos.default_branch, repos.local_path, repos.profile_id ",
            "FROM repos JOIN accounts ON accounts.id = repos.account_id ",
            $($rest),+
        )
    };
}

#[derive(Debug, Clone)]
pub struct Store {
    pool: SqlitePool,
}

impl Store {
    /// Opens the database at `path`, creating it and its folder if needed,
    /// and brings its schema up to date.
    pub async fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|err| StoreError::Database(format!("{}: {err}", dir.display())))?;
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true);
        Self::migrated(SqlitePoolOptions::new().connect_with(options).await?).await
    }

    /// A fresh database that lives as long as the store. For tests.
    pub async fn open_in_memory() -> Result<Self, StoreError> {
        let options = SqliteConnectOptions::new()
            .in_memory(true)
            .foreign_keys(true);
        // Each connection to `:memory:` is its own database, so keep exactly
        // one, open for good.
        let pool = SqlitePoolOptions::new()
            .min_connections(1)
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await?;
        Self::migrated(pool).await
    }

    async fn migrated(pool: SqlitePool) -> Result<Self, StoreError> {
        sqlx::migrate!("./migrations").run(&pool).await?;
        Ok(Self { pool })
    }

    /// Closes every connection, waiting for queries in flight.
    pub async fn close(self) {
        self.pool.close().await;
    }

    /// Records the GitHub login connected on `host` through `gh`, replacing
    /// the login if the host is already recorded. Returns the account's id.
    pub async fn upsert_account(&self, host: &str, login: &str) -> Result<AccountId, StoreError> {
        let id = sqlx::query_scalar(
            "INSERT INTO accounts (forge, host, login, auth_source) \
             VALUES ('github', ?1, ?2, 'gh') \
             ON CONFLICT (forge, host) DO UPDATE SET login = excluded.login \
             RETURNING id",
        )
        .bind(host)
        .bind(login)
        .fetch_one(&self.pool)
        .await?;
        Ok(id)
    }

    /// The remembered hosts, sorted by host name.
    pub async fn saved_accounts(&self) -> Result<Vec<SavedAccount>, StoreError> {
        let accounts = sqlx::query_as("SELECT host, login FROM accounts ORDER BY host")
            .fetch_all(&self.pool)
            .await?;
        Ok(accounts)
    }

    /// Watches `repo` on `account`. A repo that was unwatched is watched
    /// again, keeping its row; one already watched is rejected.
    pub async fn watch_repo(
        &self,
        account: AccountId,
        repo: &NewRepo,
    ) -> Result<WatchedRepo, StoreError> {
        // The update only applies to an unwatched row, so a watched one
        // returns nothing and is reported as a duplicate.
        let id: Option<RepoId> = sqlx::query_scalar(
            "INSERT INTO repos (account_id, owner, name, default_branch) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (account_id, owner, name) DO UPDATE SET \
                 watched = 1, owner = excluded.owner, name = excluded.name, \
                 default_branch = excluded.default_branch \
             WHERE repos.watched = 0 \
             RETURNING id",
        )
        .bind(account)
        .bind(&repo.owner)
        .bind(&repo.name)
        .bind(&repo.default_branch)
        .fetch_optional(&self.pool)
        .await?;

        match id {
            Some(id) => self.repo(id).await,
            None => {
                let existing: WatchedRepo = sqlx::query_as(select_repo!(
                    "WHERE repos.account_id = ?1 AND repos.owner = ?2 AND repos.name = ?3"
                ))
                .bind(account)
                .bind(&repo.owner)
                .bind(&repo.name)
                .fetch_one(&self.pool)
                .await?;
                Err(StoreError::AlreadyWatched(format!(
                    "{}:{}/{}",
                    existing.host, existing.owner, existing.name
                )))
            }
        }
    }

    /// The watched repos, sorted by host, owner and name.
    pub async fn watched_repos(&self) -> Result<Vec<WatchedRepo>, StoreError> {
        let repos = sqlx::query_as(select_repo!(
            "WHERE repos.watched = 1 ",
            "ORDER BY accounts.host, repos.owner, repos.name"
        ))
        .fetch_all(&self.pool)
        .await?;
        Ok(repos)
    }

    /// Stops watching a repo. Its row, and any binding, stay. Unwatching a
    /// repo that is already unwatched does nothing.
    pub async fn unwatch_repo(&self, id: RepoId) -> Result<(), StoreError> {
        let result = sqlx::query("UPDATE repos SET watched = 0 WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(StoreError::RepoNotFound(id));
        }
        Ok(())
    }

    /// The watched repo with this id.
    pub async fn watched_repo(&self, id: RepoId) -> Result<WatchedRepo, StoreError> {
        sqlx::query_as(select_repo!("WHERE repos.id = ?1 AND repos.watched = 1"))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or(StoreError::RepoNotFound(id))
    }

    /// The watched repo `owner/name` on `host`. Names match in any case, as
    /// on the forge.
    pub async fn watched_repo_named(
        &self,
        host: &str,
        owner: &str,
        name: &str,
    ) -> Result<WatchedRepo, StoreError> {
        sqlx::query_as(select_repo!(
            "WHERE accounts.host = ?1 AND repos.owner = ?2 AND repos.name = ?3 ",
            "AND repos.watched = 1"
        ))
        .bind(host)
        .bind(owner)
        .bind(name)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| StoreError::NotWatched(format!("{host}:{owner}/{name}")))
    }

    /// Binds a watched repo to the local clone at `local_path`, replacing
    /// any earlier binding. The caller checks the clone first.
    pub async fn bind_repo(&self, id: RepoId, local_path: &str) -> Result<WatchedRepo, StoreError> {
        let result = sqlx::query("UPDATE repos SET local_path = ?2 WHERE id = ?1 AND watched = 1")
            .bind(id)
            .bind(local_path)
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(StoreError::RepoNotFound(id));
        }
        self.watched_repo(id).await
    }

    /// Records PR `number`'s worktree, about to be opened from `remote` of the
    /// clone at `clone_path`. Until [`Store::touch_worktree`] it counts as
    /// never opened, or as last opened when it was before.
    pub async fn record_worktree(
        &self,
        repo: RepoId,
        number: u64,
        clone_path: &str,
        remote: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO worktrees (repo_id, number, clone_path, remote) \
             VALUES (?1, ?2, ?3, ?4) \
             ON CONFLICT (repo_id, number) DO UPDATE SET \
                 clone_path = excluded.clone_path, remote = excluded.remote, evicted = 0",
        )
        .bind(repo)
        .bind(pr_number(number)?)
        .bind(clone_path)
        .bind(remote)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Marks a recorded worktree as opened now. Returns when it was last opened
    /// before, in milliseconds since the Unix epoch, or `None` if it never was.
    pub async fn touch_worktree(
        &self,
        repo: RepoId,
        number: u64,
    ) -> Result<Option<i64>, StoreError> {
        let number = pr_number(number)?;
        let before: Option<i64> = sqlx::query_scalar(
            "SELECT last_opened FROM worktrees \
             WHERE repo_id = ?1 AND number = ?2 AND last_opened > 0",
        )
        .bind(repo)
        .bind(number)
        .fetch_optional(&self.pool)
        .await?;
        // Always later than every other row, even within a millisecond or
        // after the clock goes back, so the order is the order of use.
        sqlx::query(
            "UPDATE worktrees SET last_opened = MAX( \
                 CAST(unixepoch('subsec') * 1000 AS INTEGER), \
                 (SELECT MAX(last_opened) + 1 FROM worktrees)) \
             WHERE repo_id = ?1 AND number = ?2",
        )
        .bind(repo)
        .bind(number)
        .execute(&self.pool)
        .await?;
        Ok(before)
    }

    /// The recorded worktrees that haven't been evicted, least recently
    /// opened first.
    pub async fn worktrees(&self) -> Result<Vec<RecordedWorktree>, StoreError> {
        let worktrees = sqlx::query_as(
            "SELECT repo_id, number, clone_path, remote FROM worktrees \
             WHERE evicted = 0 ORDER BY last_opened",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(worktrees)
    }

    /// Keeps a recorded worktree's PR title, as the forge gave it, for
    /// [`Store::open_reviews`]. A PR with no worktree on record is left alone.
    pub async fn set_worktree_title(
        &self,
        repo: RepoId,
        number: u64,
        title: &str,
    ) -> Result<(), StoreError> {
        sqlx::query("UPDATE worktrees SET title = ?3 WHERE repo_id = ?1 AND number = ?2")
            .bind(repo)
            .bind(pr_number(number)?)
            .bind(title)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The worktrees on disk that have been opened, most recently opened
    /// first, whether or not their repo is still watched.
    pub async fn open_reviews(&self) -> Result<Vec<OpenReview>, StoreError> {
        let reviews = sqlx::query_as(
            "SELECT accounts.host, repos.owner, repos.name AS repo, worktrees.number, \
                 worktrees.title \
             FROM worktrees \
             JOIN repos ON repos.id = worktrees.repo_id \
             JOIN accounts ON accounts.id = repos.account_id \
             WHERE worktrees.evicted = 0 AND worktrees.last_opened > 0 \
             ORDER BY worktrees.last_opened DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(reviews)
    }

    /// Marks a worktree as evicted: its folder is gone, but its PR's pins
    /// stay, so it is no longer listed by [`Store::worktrees`] but still is by
    /// [`Store::recorded_pulls`].
    pub async fn mark_evicted(&self, repo: RepoId, number: u64) -> Result<(), StoreError> {
        sqlx::query("UPDATE worktrees SET evicted = 1 WHERE repo_id = ?1 AND number = ?2")
            .bind(repo)
            .bind(pr_number(number)?)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Every PR with a worktree or pins on record, evicted or not, whether
    /// or not its repo is still watched, sorted by host, owner, name and
    /// number.
    pub async fn recorded_pulls(&self) -> Result<Vec<RecordedPull>, StoreError> {
        let pulls = sqlx::query_as(
            "SELECT accounts.host, repos.owner, repos.name, worktrees.repo_id, \
                 worktrees.number, worktrees.clone_path, worktrees.remote \
             FROM worktrees \
             JOIN repos ON repos.id = worktrees.repo_id \
             JOIN accounts ON accounts.id = repos.account_id \
             ORDER BY accounts.host, repos.owner, repos.name, worktrees.number",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(pulls)
    }

    /// Drops a PR's record, its Viewed ticks, its Explain answers and its
    /// summary, once its worktree and pins are removed.
    pub async fn forget_worktree(&self, repo: RepoId, number: u64) -> Result<(), StoreError> {
        let number = pr_number(number)?;
        let mut tx = self.pool.begin().await?;
        for query in [
            "DELETE FROM worktrees WHERE repo_id = ?1 AND number = ?2",
            "DELETE FROM viewed_files WHERE repo_id = ?1 AND number = ?2",
            "DELETE FROM explain_answers WHERE repo_id = ?1 AND number = ?2",
            "DELETE FROM pull_summaries WHERE repo_id = ?1 AND number = ?2",
        ] {
            sqlx::query(query)
                .bind(repo)
                .bind(number)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Ticks `path` Viewed on PR `number`, at its head-side `blob`, replacing
    /// any earlier tick.
    pub async fn set_viewed(
        &self,
        repo: RepoId,
        number: u64,
        path: &str,
        blob: Option<&str>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO viewed_files (repo_id, number, path, blob_id, viewed_at) \
             VALUES (?1, ?2, ?3, ?4, CAST(unixepoch('subsec') * 1000 AS INTEGER)) \
             ON CONFLICT (repo_id, number, path) DO UPDATE SET \
                 blob_id = excluded.blob_id, viewed_at = excluded.viewed_at",
        )
        .bind(repo)
        .bind(pr_number(number)?)
        .bind(path)
        .bind(blob)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Unticks `path` on PR `number`. A file that isn't ticked is left alone.
    pub async fn unset_viewed(
        &self,
        repo: RepoId,
        number: u64,
        path: &str,
    ) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM viewed_files WHERE repo_id = ?1 AND number = ?2 AND path = ?3")
            .bind(repo)
            .bind(pr_number(number)?)
            .bind(path)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The files ticked Viewed on PR `number`, sorted by path.
    pub async fn viewed_files(
        &self,
        repo: RepoId,
        number: u64,
    ) -> Result<Vec<ViewedFile>, StoreError> {
        let files = sqlx::query_as(
            "SELECT path, blob_id FROM viewed_files \
             WHERE repo_id = ?1 AND number = ?2 ORDER BY path",
        )
        .bind(repo)
        .bind(pr_number(number)?)
        .fetch_all(&self.pool)
        .await?;
        Ok(files)
    }

    /// Moves PR `number` to Waiting on author by hand, now, at head commit
    /// `head_sha`, replacing any earlier move.
    pub async fn move_to_waiting(
        &self,
        repo: RepoId,
        number: u64,
        head_sha: &str,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO waiting_on_author (repo_id, number, moved_at, head_sha) \
             VALUES (?1, ?2, strftime('%Y-%m-%dT%H:%M:%SZ', 'now'), ?3) \
             ON CONFLICT (repo_id, number) DO UPDATE SET \
                 moved_at = excluded.moved_at, head_sha = excluded.head_sha",
        )
        .bind(repo)
        .bind(pr_number(number)?)
        .bind(head_sha)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Drops the manual move of PR `number`, for **Back to inbox** or once
    /// the PR is closed. A PR that wasn't moved is left alone.
    pub async fn remove_waiting(&self, repo: RepoId, number: u64) -> Result<(), StoreError> {
        sqlx::query("DELETE FROM waiting_on_author WHERE repo_id = ?1 AND number = ?2")
            .bind(repo)
            .bind(pr_number(number)?)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// The PRs in watched repos moved to Waiting on author by hand, sorted
    /// by host, owner, name and number.
    pub async fn waiting_moves(&self) -> Result<Vec<WaitingMove>, StoreError> {
        let moves = sqlx::query_as(
            "SELECT waiting_on_author.repo_id, accounts.host, repos.owner, repos.name, \
                 waiting_on_author.number, waiting_on_author.moved_at, waiting_on_author.head_sha \
             FROM waiting_on_author \
             JOIN repos ON repos.id = waiting_on_author.repo_id \
             JOIN accounts ON accounts.id = repos.account_id \
             WHERE repos.watched = 1 \
             ORDER BY accounts.host, repos.owner, repos.name, waiting_on_author.number",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(moves)
    }

    /// How many bytes PR worktrees may use.
    pub async fn worktree_cap(&self) -> Result<u64, StoreError> {
        let value: Option<String> =
            sqlx::query_scalar("SELECT value FROM settings WHERE key = 'worktree_cap_bytes'")
                .fetch_optional(&self.pool)
                .await?;
        match value {
            None => Ok(DEFAULT_WORKTREE_CAP),
            Some(value) => value.parse().map_err(|_| {
                StoreError::Database(format!("the worktree disk cap isn't a number: {value}"))
            }),
        }
    }

    pub async fn set_worktree_cap(&self, bytes: u64) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES ('worktree_cap_bytes', ?1) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
        )
        .bind(bytes.to_string())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    async fn repo(&self, id: RepoId) -> Result<WatchedRepo, StoreError> {
        let repo = sqlx::query_as(select_repo!("WHERE repos.id = ?1"))
            .bind(id)
            .fetch_one(&self.pool)
            .await?;
        Ok(repo)
    }
}

/// SQLite integers are signed. No forge numbers PRs past `i64`.
fn pr_number(number: u64) -> Result<i64, StoreError> {
    i64::try_from(number)
        .map_err(|_| StoreError::Database(format!("PR number {number} is too large")))
}
