//! Pending review comments (PLAN §5.8): local drafts until the review is
//! submitted, so they survive restarts and stay private.

use crate::{Anchor, RepoId, Side, Store, StoreError, pr_number};

/// The row id of a pending comment.
pub type DraftId = i64;

/// A comment to add to a PR's pending review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDraft {
    pub path: String,
    pub anchor: Anchor,
    pub body: String,
    /// The PR head the anchor's lines were read at.
    pub head_sha: String,
}

/// A pending comment, as the UI sees it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Draft {
    pub id: DraftId,
    pub path: String,
    pub anchor: Anchor,
    pub body: String,
    pub head_sha: String,
    /// Its lines changed at a later head, so it can't be submitted until it
    /// is placed again or dropped.
    pub stale: bool,
    /// General (`None`) or a review lens, from M4.
    pub kind: Option<String>,
}

/// Selects the columns of a [`DraftRow`]. A macro for the reason
/// `select_repo!` is.
macro_rules! select_draft {
    ($rest:literal) => {
        concat!(
            "SELECT id, path, side, line, line_start, body_md, head_sha, stale, kind ",
            "FROM pending_comments ",
            $rest
        )
    };
}

#[derive(sqlx::FromRow)]
struct DraftRow {
    id: DraftId,
    path: String,
    side: Option<String>,
    line: Option<i64>,
    line_start: Option<i64>,
    body_md: String,
    head_sha: String,
    stale: bool,
    kind: Option<String>,
}

impl TryFrom<DraftRow> for Draft {
    type Error = StoreError;

    fn try_from(row: DraftRow) -> Result<Self, StoreError> {
        let corrupt = || StoreError::Database(format!("pending comment {} is malformed", row.id));
        let anchor = match (row.side.as_deref(), row.line) {
            (None, None) => Anchor::File,
            (Some(side), Some(end)) => {
                let side = match side {
                    "LEFT" => Side::Left,
                    "RIGHT" => Side::Right,
                    _ => return Err(corrupt()),
                };
                let end = u64::try_from(end).map_err(|_| corrupt())?;
                let start = match row.line_start {
                    Some(start) => u64::try_from(start).map_err(|_| corrupt())?,
                    None => end,
                };
                Anchor::Lines { side, start, end }
            }
            _ => return Err(corrupt()),
        };
        Ok(Self {
            id: row.id,
            path: row.path,
            anchor,
            body: row.body_md,
            head_sha: row.head_sha,
            stale: row.stale,
            kind: row.kind,
        })
    }
}

/// An anchor as its `side`, `line` and `line_start` columns.
type AnchorColumns = (Option<&'static str>, Option<i64>, Option<i64>);

fn anchor_columns(anchor: &Anchor) -> Result<AnchorColumns, StoreError> {
    let Anchor::Lines { side, start, end } = *anchor else {
        return Ok((None, None, None));
    };
    if start == 0 || start > end {
        return Err(StoreError::InvalidAnchor(format!("lines {start} to {end}")));
    }
    let line = |n: u64| {
        i64::try_from(n).map_err(|_| StoreError::InvalidAnchor(format!("line {n}")))
    };
    let side = match side {
        Side::Left => "LEFT",
        Side::Right => "RIGHT",
    };
    let line_start = if start == end { None } else { Some(line(start)?) };
    Ok((Some(side), Some(line(end)?), line_start))
}

impl Store {
    /// Adds a pending comment to PR `number`.
    pub async fn create_draft(
        &self,
        repo: RepoId,
        number: u64,
        draft: &NewDraft,
    ) -> Result<Draft, StoreError> {
        let (side, line, line_start) = anchor_columns(&draft.anchor)?;
        let row: DraftRow = sqlx::query_as(concat!(
            "INSERT INTO pending_comments ",
            "(repo_id, number, path, side, line, line_start, body_md, head_sha) ",
            "VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ",
            "RETURNING id, path, side, line, line_start, body_md, head_sha, stale, kind"
        ))
        .bind(repo)
        .bind(pr_number(number)?)
        .bind(&draft.path)
        .bind(side)
        .bind(line)
        .bind(line_start)
        .bind(&draft.body)
        .bind(&draft.head_sha)
        .fetch_one(&self.pool)
        .await?;
        row.try_into()
    }

    /// Replaces a pending comment's body.
    pub async fn edit_draft(&self, id: DraftId, body: &str) -> Result<Draft, StoreError> {
        let row: Option<DraftRow> = sqlx::query_as(concat!(
            "UPDATE pending_comments SET body_md = ?2 WHERE id = ?1 ",
            "RETURNING id, path, side, line, line_start, body_md, head_sha, stale, kind"
        ))
        .bind(id)
        .bind(body)
        .fetch_optional(&self.pool)
        .await?;
        row.ok_or(StoreError::DraftNotFound(id))?.try_into()
    }

    /// Drops a pending comment.
    pub async fn delete_draft(&self, id: DraftId) -> Result<(), StoreError> {
        let result = sqlx::query("DELETE FROM pending_comments WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if result.rows_affected() == 0 {
            return Err(StoreError::DraftNotFound(id));
        }
        Ok(())
    }

    /// PR `number`'s pending comments, oldest first.
    pub async fn drafts(&self, repo: RepoId, number: u64) -> Result<Vec<Draft>, StoreError> {
        let rows: Vec<DraftRow> =
            sqlx::query_as(select_draft!("WHERE repo_id = ?1 AND number = ?2 ORDER BY id"))
                .bind(repo)
                .bind(pr_number(number)?)
                .fetch_all(&self.pool)
                .await?;
        rows.into_iter().map(Draft::try_from).collect()
    }
}
