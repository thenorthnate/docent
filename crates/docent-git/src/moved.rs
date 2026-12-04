//! Moved blocks within one file's diff (PLAN §5.14), like git's
//! `--color-moved`.

use std::collections::HashMap;

use crate::Hunk;

/// The fewest alphanumeric characters a moved block holds, as in git's
/// `--color-moved`: shorter blocks (a lone `}` or `return;`) move by chance.
pub const MIN_MOVED_ALNUM: usize = 20;

/// The most lines on either side a move may skip over and stay one block, so
/// a few lines edited, added or dropped on the way still read as a move.
const MAX_GAP: usize = 2;

/// The most places a line is tried as the start of a block, so a file of
/// many identical lines can't make matching quadratic.
const MAX_CANDIDATES: usize = 64;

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
/// between them, in new-side order. Each removed line moves at most once.
///
/// Lines match when they are equal but for leading and trailing whitespace,
/// so a re-indented block is found, as with git's
/// `--color-moved-ws=allow-indentation-change`. A block runs on across up to
/// [`MAX_GAP`] unmatched changed lines on each side. Any such gap, or any
/// line whose whitespace changed, makes the move [`MoveKind::WithChanges`].
/// Blocks whose matched lines hold fewer than [`MIN_MOVED_ALNUM`]
/// alphanumerics aren't moves.
pub fn moved_blocks(old: &str, new: &str, hunks: &[Hunk]) -> Vec<MovedBlock> {
    let old = Side::new(old, hunks.iter().map(|h| (h.old_start, h.old_lines)));
    let mut removed = old.changed.clone();
    let new = Side::new(new, hunks.iter().map(|h| (h.new_start, h.new_lines)));

    let mut starts: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, line) in old.lines.iter().enumerate() {
        if old.changed[i] && alnum(line) > 0 {
            starts.entry(line.trim()).or_default().push(i);
        }
    }

    let mut blocks = Vec::new();
    let mut j = 0;
    while j < new.lines.len() {
        let candidates = match starts.get(new.lines[j].trim()) {
            Some(candidates) if new.changed[j] => candidates,
            _ => {
                j += 1;
                continue;
            }
        };
        let best = candidates
            .iter()
            .filter(|i| removed[**i])
            .take(MAX_CANDIDATES)
            .map(|i| Block::grow(&old, &new, &removed, *i, j))
            .max_by_key(|block| (block.matched_alnum, block.new_lines));
        match best {
            Some(block) if block.matched_alnum >= MIN_MOVED_ALNUM => {
                removed[block.old_start..block.old_start + block.old_lines].fill(false);
                j += block.new_lines;
                blocks.push(MovedBlock {
                    old: range(block.old_start, block.old_lines),
                    new: range(block.new_start, block.new_lines),
                    kind: if block.exact {
                        MoveKind::Exact
                    } else {
                        MoveKind::WithChanges
                    },
                });
            }
            _ => j += 1,
        }
    }
    blocks
}

/// One side of the file: its lines, and which of them the hunks change.
struct Side<'a> {
    lines: Vec<&'a str>,
    changed: Vec<bool>,
}

impl<'a> Side<'a> {
    fn new(text: &'a str, sides: impl Iterator<Item = (u64, u64)>) -> Self {
        // Split on `\n` alone, so a line that gains or loses a `\r` isn't an
        // exact move.
        let mut lines: Vec<&str> = text.split('\n').collect();
        if text.is_empty() || text.ends_with('\n') {
            lines.pop();
        }
        let mut changed = vec![false; lines.len()];
        for (start, count) in sides.filter(|(_, count)| *count > 0) {
            let start = usize::try_from(start.saturating_sub(1))
                .unwrap_or(usize::MAX)
                .min(lines.len());
            let end = start
                .saturating_add(usize::try_from(count).unwrap_or(usize::MAX))
                .min(lines.len());
            changed[start..end].fill(true);
        }
        Self { lines, changed }
    }
}

/// A candidate move, 0-based.
struct Block {
    old_start: usize,
    old_lines: usize,
    new_start: usize,
    new_lines: usize,
    /// Alphanumerics in the new side's matched lines, not counting gaps.
    matched_alnum: usize,
    exact: bool,
}

impl Block {
    /// The block that starts with removed line `i` reappearing as added line
    /// `j`, grown as far as it goes, gaps included.
    fn grow(old: &Side, new: &Side, removed: &[bool], i: usize, j: usize) -> Self {
        let mut block = Block {
            old_start: i,
            old_lines: 0,
            new_start: j,
            new_lines: 0,
            matched_alnum: 0,
            exact: true,
        };
        loop {
            let (i, j) = (i + block.old_lines, j + block.new_lines);
            // The next matched line, skipping the fewest lines to reach it.
            let step = (0..=MAX_GAP * 2)
                .flat_map(|total| {
                    (0..=total.min(MAX_GAP))
                        .map(move |skip_old| (skip_old, total - skip_old))
                        .filter(|(_, skip_new)| *skip_new <= MAX_GAP)
                })
                .find(|(skip_old, skip_new)| {
                    (0..=*skip_old).all(|k| removed.get(i + k) == Some(&true))
                        && (0..=*skip_new).all(|k| new.changed.get(j + k) == Some(&true))
                        && old.lines[i + skip_old].trim() == new.lines[j + skip_new].trim()
                });
            let Some((skip_old, skip_new)) = step else {
                return block;
            };
            let (old_line, new_line) = (old.lines[i + skip_old], new.lines[j + skip_new]);
            block.exact &= skip_old == 0 && skip_new == 0 && old_line == new_line;
            block.matched_alnum += alnum(new_line);
            block.old_lines += skip_old + 1;
            block.new_lines += skip_new + 1;
        }
    }
}

fn alnum(line: &str) -> usize {
    line.bytes().filter(u8::is_ascii_alphanumeric).count()
}

fn range(start: usize, lines: usize) -> LineRange {
    LineRange {
        start: start as u64 + 1,
        lines: lines as u64,
    }
}
