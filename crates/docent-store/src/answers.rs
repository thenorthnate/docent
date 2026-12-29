//! Explain's finished answers (PLAN §5.5), kept so none is asked for twice.

use sqlx::types::Json;

use crate::{LineChange, NewAgentProfile, ProfileId, RepoId, Side, Store, StoreError, pr_number};

/// What an answer was asked with. It counts as current only while all of it
/// is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerScope<'a> {
    pub repo: RepoId,
    pub number: u64,
    pub base_sha: &'a str,
    pub head_sha: &'a str,
    pub profile: ProfileId,
    /// The lens's instructions.
    pub prompt: &'a str,
}

/// A finished answer, and what it's about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExplainAnswer {
    pub path: String,
    pub hunk: LineChange,
    /// The line asked about; `None` for the whole hunk.
    pub line: Option<(Side, u64)>,
    /// Empty when the hunk was just to be explained.
    pub question: String,
    /// Markdown from the agent, so untrusted.
    pub answer: String,
}

#[derive(sqlx::FromRow)]
struct AnswerRow {
    path: String,
    #[sqlx(try_from = "i64")]
    old_start: u64,
    #[sqlx(try_from = "i64")]
    old_lines: u64,
    #[sqlx(try_from = "i64")]
    new_start: u64,
    #[sqlx(try_from = "i64")]
    new_lines: u64,
    side: Option<String>,
    line: Option<i64>,
    question: String,
    answer_md: String,
}

impl TryFrom<AnswerRow> for ExplainAnswer {
    type Error = StoreError;

    fn try_from(row: AnswerRow) -> Result<Self, StoreError> {
        let corrupt = || StoreError::Database("a kept answer is malformed".to_string());
        let line = match (row.side.as_deref(), row.line) {
            (None, None) => None,
            (Some(side), Some(line)) => {
                let side = Side::parse(side).ok_or_else(corrupt)?;
                Some((side, u64::try_from(line).map_err(|_| corrupt())?))
            }
            _ => return Err(corrupt()),
        };
        Ok(Self {
            path: row.path,
            hunk: LineChange {
                old_start: row.old_start,
                old_lines: row.old_lines,
                new_start: row.new_start,
                new_lines: row.new_lines,
            },
            line,
            question: row.question,
            answer: row.answer_md,
        })
    }
}

/// SQLite integers are signed. No file has lines past `i64`.
fn column(line: u64) -> Result<i64, StoreError> {
    i64::try_from(line).map_err(|_| StoreError::InvalidAnchor(format!("line {line}")))
}

impl Store {
    /// Keeps `answer`, in place of the last one to the same question about
    /// the same line or hunk. A PR with no worktree on record closed while the
    /// agent ran, so its answer is dropped: nothing would remove it later. So
    /// is one from `ran` if the profile starts another agent by now.
    pub async fn keep_answer(
        &self,
        scope: &AnswerScope<'_>,
        ran: &NewAgentProfile,
        answer: &ExplainAnswer,
    ) -> Result<(), StoreError> {
        let hunk = &answer.hunk;
        let line = answer.line.map(|(_, line)| column(line)).transpose()?;
        // A line's hunk can differ, as when whitespace is ignored, so only
        // an answer about a whole hunk is told apart by it.
        let replace = "UPDATE explain_answers SET \
                 old_start = ?8, old_lines = ?9, new_start = ?10, new_lines = ?11, \
                 answer_md = ?15 \
             WHERE repo_id = ?1 AND number = ?2 AND base_sha = ?3 AND head_sha = ?4 \
                 AND profile_id = ?5 AND prompt = ?6 AND path = ?7 \
                 AND side IS ?12 AND line IS ?13 AND question = ?14 \
                 AND (line IS NOT NULL OR (old_start = ?8 AND old_lines = ?9 \
                     AND new_start = ?10 AND new_lines = ?11)) \
                 AND EXISTS (SELECT 1 FROM agent_profiles WHERE id = ?5 \
                     AND command = ?16 AND args_json = ?17 AND env_json = ?18)";
        let add = "INSERT INTO explain_answers (repo_id, number, base_sha, head_sha, \
                 profile_id, prompt, path, old_start, old_lines, new_start, new_lines, \
                 side, line, question, answer_md) \
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15 \
             WHERE EXISTS (SELECT 1 FROM worktrees WHERE repo_id = ?1 AND number = ?2) \
                 AND EXISTS (SELECT 1 FROM agent_profiles WHERE id = ?5 \
                     AND command = ?16 AND args_json = ?17 AND env_json = ?18)";
        for query in [replace, add] {
            let done = sqlx::query(query)
                .bind(scope.repo)
                .bind(pr_number(scope.number)?)
                .bind(scope.base_sha)
                .bind(scope.head_sha)
                .bind(scope.profile)
                .bind(scope.prompt)
                .bind(&answer.path)
                .bind(column(hunk.old_start)?)
                .bind(column(hunk.old_lines)?)
                .bind(column(hunk.new_start)?)
                .bind(column(hunk.new_lines)?)
                .bind(answer.line.map(|(side, _)| side.as_str()))
                .bind(line)
                .bind(&answer.question)
                .bind(&answer.answer)
                .bind(&ran.command)
                .bind(Json(&ran.args))
                .bind(Json(&ran.env))
                .execute(&self.pool)
                .await?;
            if done.rows_affected() > 0 {
                break;
            }
        }
        Ok(())
    }

    /// The answers kept for exactly `scope`, in the order first asked.
    pub async fn answers(&self, scope: &AnswerScope<'_>) -> Result<Vec<ExplainAnswer>, StoreError> {
        let rows: Vec<AnswerRow> = sqlx::query_as(
            "SELECT path, old_start, old_lines, new_start, new_lines, side, line, question, \
                 answer_md \
             FROM explain_answers \
             WHERE repo_id = ?1 AND number = ?2 AND base_sha = ?3 AND head_sha = ?4 \
                 AND profile_id = ?5 AND prompt = ?6 \
             ORDER BY id",
        )
        .bind(scope.repo)
        .bind(pr_number(scope.number)?)
        .bind(scope.base_sha)
        .bind(scope.head_sha)
        .bind(scope.profile)
        .bind(scope.prompt)
        .fetch_all(&self.pool)
        .await?;
        rows.into_iter().map(ExplainAnswer::try_from).collect()
    }
}
