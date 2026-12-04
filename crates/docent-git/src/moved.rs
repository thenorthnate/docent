//! Moved blocks within one file's diff (PLAN §5.14), like git's
//! `--color-moved`.

use crate::Hunk;

/// The fewest alphanumeric characters a moved block holds, as in git's
/// `--color-moved`: shorter blocks (a lone `}` or `return;`) move by chance.
pub const MIN_MOVED_ALNUM: usize = 20;

/// A run of lines, counting from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct LineRange {
    pub start: u64,
    pub lines: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MoveKind {
    /// Every line arrives exactly as it left.
    Exact,
    /// Re-indented, or with a few lines edited, added or dropped.
    WithChanges,
}

/// Removed lines at `old` that reappear as added lines at `new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct MovedBlock {
    pub old: LineRange,
    pub new: LineRange,
    pub kind: MoveKind,
}

/// The blocks moved within one file, given both sides and git's `-U0` hunks
/// between them, in new-side order.
pub fn moved_blocks(_old: &str, _new: &str, _hunks: &[Hunk]) -> Vec<MovedBlock> {
    Vec::new()
}
