//! Moved blocks within and between a PR's files (PLAN §5.14), like git's
//! `--color-moved`.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::Hunk;

/// The fewest alphanumeric characters a moved block holds, as in git's
/// `--color-moved`: shorter blocks (a lone `}` or `return;`) move by chance.
const MIN_MOVED_ALNUM: usize = 20;

/// The most lines on either side a move may skip over and stay one block, so
/// a few lines edited, added or dropped on the way still read as a move. The
/// viewer lines a block's ends up the same way (`ui/src/lib/innerDiff.ts`),
/// so change both together.
const MAX_GAP: usize = 2;

/// The most places a line is tried as the start of a block, so a file of
/// many identical lines can't make matching quadratic.
const MAX_CANDIDATES: usize = 64;

/// A run of lines on one side of a file. Never empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct LineRange {
    /// The first line, counting from 1.
    pub start: u64,
    pub lines: u64,
}

/// Whether a moved block needs reviewing: PLAN §5.14 collapses exact moves.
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
    /// Where the block was removed from.
    pub old: LineRange,
    /// Where it was added.
    pub new: LineRange,
    pub kind: MoveKind,
}

/// One changed file's two sides and git's `-U0` hunks between them; a side
/// the file doesn't exist on is empty.
#[derive(Debug, Clone, Copy)]
pub struct FileSides<'a> {
    pub old: &'a str,
    pub new: &'a str,
    pub hunks: &'a [Hunk],
}

/// A block moved within a PR: removed from file `old_file` at `old`, added
/// to file `new_file` at `new`, as indexes into the files given to
/// [`pr_moved_blocks`]. The two files may be the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PrMove {
    pub old_file: usize,
    pub old: LineRange,
    pub new_file: usize,
    pub new: LineRange,
    pub kind: MoveKind,
}

/// The blocks moved within one file, given both sides and git's `-U0` hunks
/// between them, in new-side order: [`pr_moved_blocks`] for a PR of one
/// file.
pub fn moved_blocks(old: &str, new: &str, hunks: &[Hunk]) -> Vec<MovedBlock> {
    pr_moved_blocks(&[FileSides { old, new, hunks }])
        .into_iter()
        .map(|moved| MovedBlock {
            old: moved.old,
            new: moved.new,
            kind: moved.kind,
        })
        .collect()
}

/// The blocks moved within and between a PR's files, in the files' order
/// and then new-side order. Each removed line moves at most once, to the
/// first place it is found.
///
/// Lines match when they are equal but for leading and trailing whitespace,
/// so a re-indented block is found, like git's
/// `--color-moved-ws=allow-indentation-change` (which, unlike this, wants
/// the same indent change on every line). A block runs on across up to
/// 2 unmatched changed lines on each side, but starts and ends on matched
/// lines, so an edited first or last line is left out of it. Any
/// gap, or any line whose whitespace changed, makes the move
/// [`MoveKind::WithChanges`]. These aren't moves:
/// - blocks whose matched lines hold fewer than 20 alphanumerics;
/// - blocks removed and added in the same hunk of a file, such as lines
///   re-indented where they stand or a final newline added: they changed
///   in place.
pub fn pr_moved_blocks(files: &[FileSides]) -> Vec<PrMove> {
    let olds: Vec<Side> = files
        .iter()
        .map(|file| Side::new(file.old, file.hunks, |h| (h.old_start, h.old_lines)))
        .collect();
    let mut removed: Vec<Vec<bool>> = olds
        .iter()
        .map(|old| (0..old.lines.len()).map(|i| old.changed(i)).collect())
        .collect();

    // Each removed line's file and line, in order.
    let mut starts: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
    for (f, old) in olds.iter().enumerate() {
        for (i, line) in old.lines.iter().enumerate() {
            if old.changed(i) && alnum_count(line) > 0 {
                starts.entry(line.trim()).or_default().push((f, i));
            }
        }
    }

    let mut moves = Vec::new();
    for (new_file, file) in files.iter().enumerate() {
        let new = Side::new(file.new, file.hunks, |h| (h.new_start, h.new_lines));
        let mut j = 0;
        while j < new.lines.len() {
            let candidates = match starts.get(new.lines[j].trim()) {
                Some(candidates) if new.changed(j) => candidates,
                _ => {
                    j += 1;
                    continue;
                }
            };
            let in_place = |f: usize, i: usize| f == new_file && olds[f].hunk[i] == new.hunk[j];
            // The longest block, and of equals the first.
            let best = candidates
                .iter()
                .filter(|(f, i)| removed[*f][*i] && !in_place(*f, *i))
                .take(MAX_CANDIDATES)
                .map(|(f, i)| (*f, Block::grow(&olds[*f], &new, &removed[*f], *i, j)))
                .min_by_key(|(_, block)| Reverse((block.matched_alnum, block.new_lines)));
            match best {
                Some((old_file, block)) if block.matched_alnum >= MIN_MOVED_ALNUM => {
                    removed[old_file][block.old_start..block.old_start + block.old_lines]
                        .fill(false);
                    j += block.new_lines;
                    moves.push(PrMove {
                        old_file,
                        old: range(block.old_start, block.old_lines),
                        new_file,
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
    }
    moves
}

/// One side of the file: its lines, and which hunk changes each of them.
struct Side<'a> {
    lines: Vec<&'a str>,
    hunk: Vec<Option<usize>>,
}

impl<'a> Side<'a> {
    /// `text`, with each hunk's lines on this side as `side` gives them:
    /// `(start, count)`.
    fn new(text: &'a str, hunks: &[Hunk], side: impl Fn(&Hunk) -> (u64, u64)) -> Self {
        // Split on `\n` alone, so a line that gains or loses a `\r` isn't an
        // exact move.
        let mut lines: Vec<&str> = text.split('\n').collect();
        if text.is_empty() || text.ends_with('\n') {
            lines.pop();
        }
        let mut hunk = vec![None; lines.len()];
        for (index, (start, count)) in hunks.iter().map(side).enumerate() {
            let start = usize::try_from(start.saturating_sub(1))
                .unwrap_or(usize::MAX)
                .min(lines.len());
            let end = start
                .saturating_add(usize::try_from(count).unwrap_or(usize::MAX))
                .min(lines.len());
            hunk[start..end].fill(Some(index));
        }
        Self { lines, hunk }
    }

    fn changed(&self, line: usize) -> bool {
        self.hunk.get(line).is_some_and(Option::is_some)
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
            let (next_old, next_new) = (i + block.old_lines, j + block.new_lines);
            // The next matched line, skipping the fewest lines to reach it.
            let step = (0..=MAX_GAP * 2)
                .flat_map(|total| {
                    (0..=total.min(MAX_GAP))
                        .map(move |skip_old| (skip_old, total - skip_old))
                        .filter(|(_, skip_new)| *skip_new <= MAX_GAP)
                })
                .find(|(skip_old, skip_new)| {
                    (0..=*skip_old).all(|k| removed.get(next_old + k) == Some(&true))
                        && (0..=*skip_new).all(|k| new.changed(next_new + k))
                        && old.lines[next_old + skip_old].trim()
                            == new.lines[next_new + skip_new].trim()
                });
            let Some((skip_old, skip_new)) = step else {
                return block;
            };
            let (old_line, new_line) = (
                old.lines[next_old + skip_old],
                new.lines[next_new + skip_new],
            );
            block.exact &= skip_old == 0 && skip_new == 0 && old_line == new_line;
            block.matched_alnum += alnum_count(new_line);
            block.old_lines += skip_old + 1;
            block.new_lines += skip_new + 1;
        }
    }
}

fn alnum_count(line: &str) -> usize {
    line.bytes().filter(u8::is_ascii_alphanumeric).count()
}

fn range(start: usize, lines: usize) -> LineRange {
    LineRange {
        start: start as u64 + 1,
        lines: lines as u64,
    }
}
