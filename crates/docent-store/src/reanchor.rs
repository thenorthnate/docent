//! Moving a pending comment to a new PR head (PLAN §5.8). Pure logic: the
//! caller asks git for the changes and the store records the outcome.

/// Which side of the diff a line comment is on, as GitHub names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Side {
    /// The base: a deleted or unchanged line.
    Left,
    /// The head: an added or unchanged line.
    Right,
}

/// Where a pending comment sits in its file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Anchor {
    /// On the file as a whole.
    File,
    /// On lines `start..=end` of one side, counting from 1. One line has
    /// `start == end`.
    Lines { side: Side, start: u64, end: u64 },
}

/// One of git's `-U0` hunks, as `docent_git::Hunk` gives it: lines count
/// from 1, and a side with no lines starts at the line before the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineChange {
    pub old_start: u64,
    pub old_lines: u64,
    pub new_start: u64,
    pub new_lines: u64,
}

/// Where `anchor` belongs at the new head, or `None` if it is stale.
///
/// `changes` are the hunks between the anchored side of the file at the
/// comment's head and the same side at the new head, in order; `None` when
/// the file is no longer on that side. Lines no hunk touches keep their
/// content, so they move by what the hunks above them add or remove. An
/// anchor on any line a hunk touches, or with lines inserted inside it, is
/// stale.
pub fn reanchor(anchor: &Anchor, changes: Option<&[LineChange]>) -> Option<Anchor> {
    let changes = changes?;
    let Anchor::Lines { side, start, end } = *anchor else {
        return Some(*anchor);
    };
    let touched = |change: &LineChange| match change.old_lines {
        // Added after `old_start`: inside the range unless after its end.
        0 => start <= change.old_start && change.old_start < end,
        old_lines => change.old_start <= end && start < change.old_start.saturating_add(old_lines),
    };
    if changes.iter().any(touched) {
        return None;
    }
    Some(Anchor::Lines {
        side,
        start: moved(start, changes),
        end: moved(end, changes),
    })
}

/// Where unchanged old line `line` is in the new file. Saturating, so
/// malformed hunks give a wrong line rather than a panic.
fn moved(line: u64, changes: &[LineChange]) -> u64 {
    changes
        .iter()
        .filter(|change| change.old_start < line)
        .fold(line, |line, change| {
            line.saturating_add(change.new_lines)
                .saturating_sub(change.old_lines)
        })
}
