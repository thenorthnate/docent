//! Moved-block detection within one file (PLAN §5.14), from fixture texts
//! and the hunks `git diff -U0 --diff-algorithm=myers --indent-heuristic`
//! gives for them.

use docent_git::{Hunk, LineRange, MoveKind, MovedBlock, moved_blocks};

fn hunk(old_start: u64, old_lines: u64, new_start: u64, new_lines: u64) -> Hunk {
    Hunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
    }
}

fn block(old: (u64, u64), new: (u64, u64), kind: MoveKind) -> MovedBlock {
    MovedBlock {
        old: LineRange {
            start: old.0,
            lines: old.1,
        },
        new: LineRange {
            start: new.0,
            lines: new.1,
        },
        kind,
    }
}

/// Eight unchanged lines for blocks to move past. Git keeps the longer
/// stretch as context, so these stay put and the block is what moves.
const FILLER: &str =
    "fn a() {}\nfn b() {}\nfn c() {}\nfn d() {}\nfn e() {}\nfn f() {}\nfn g() {}\nfn h() {}\n";

const GREET: &str = "fn greet(name: &str) {\n    println!(\"hello, {name}\");\n}\n";

#[test]
fn an_exact_move_is_found_with_both_ranges() {
    let old = format!("{GREET}{FILLER}");
    let new = format!("{FILLER}{GREET}");
    let hunks = [hunk(1, 3, 0, 0), hunk(11, 0, 9, 3)];

    assert_eq!(
        moved_blocks(&old, &new, &hunks),
        [block((1, 3), (9, 3), MoveKind::Exact)]
    );
}

#[test]
fn a_block_under_twenty_alphanumerics_is_not_reported() {
    // `let total = 1;` has 9 alphanumerics.
    let old = format!("let total = 1;\n{FILLER}");
    let new = format!("{FILLER}let total = 1;\n");
    let hunks = [hunk(1, 1, 0, 0), hunk(9, 0, 9, 1)];

    assert_eq!(moved_blocks(&old, &new, &hunks), []);
}

#[test]
fn a_block_of_exactly_twenty_alphanumerics_is_reported() {
    // 10 + 10 alphanumerics.
    let moved = "abcdefghij();\nklmnopqrst();\n";
    let old = format!("{moved}{FILLER}");
    let new = format!("{FILLER}{moved}");
    let hunks = [hunk(1, 2, 0, 0), hunk(10, 0, 9, 2)];

    assert_eq!(
        moved_blocks(&old, &new, &hunks),
        [block((1, 2), (9, 2), MoveKind::Exact)]
    );
}

#[test]
fn a_reindented_move_is_moved_with_changes() {
    let old = format!("{GREET}{FILLER}mod people {{\n}}\n");
    let new = format!(
        "{FILLER}mod people {{\n    fn greet(name: &str) {{\n        println!(\"hello, {{name}}\");\n    }}\n}}\n"
    );
    let hunks = [hunk(1, 3, 0, 0), hunk(12, 0, 10, 3)];

    assert_eq!(
        moved_blocks(&old, &new, &hunks),
        [block((1, 3), (10, 3), MoveKind::WithChanges)]
    );
}

#[test]
fn a_move_with_an_edited_line_is_moved_with_changes() {
    let old = format!(
        "fn total(items: &[u32]) -> u32 {{\n    let sum = items.iter().sum();\n    sum\n}}\n{FILLER}"
    );
    let new = format!(
        "{FILLER}fn total(items: &[u32]) -> u32 {{\n    let sum: u32 = items.iter().sum();\n    sum\n}}\n"
    );
    let hunks = [hunk(1, 4, 0, 0), hunk(12, 0, 9, 4)];

    assert_eq!(
        moved_blocks(&old, &new, &hunks),
        [block((1, 4), (9, 4), MoveKind::WithChanges)]
    );
}

#[test]
fn a_move_with_a_line_dropped_and_one_added_is_moved_with_changes() {
    let old = format!(
        "fn total(items: &[u32]) -> u32 {{\n    // Add them up.\n    let sum = items.iter().sum();\n    sum\n}}\n{FILLER}"
    );
    let new = format!(
        "{FILLER}fn total(items: &[u32]) -> u32 {{\n    let sum = items.iter().sum();\n    assert!(sum > 0);\n    sum\n}}\n"
    );
    let hunks = [hunk(1, 5, 0, 0), hunk(13, 0, 9, 5)];

    assert_eq!(
        moved_blocks(&old, &new, &hunks),
        [block((1, 5), (9, 5), MoveKind::WithChanges)]
    );
}

#[test]
fn a_block_added_twice_moves_only_once() {
    let old = format!("{GREET}{FILLER}");
    let new = format!("{FILLER}{GREET}{GREET}");
    let hunks = [hunk(1, 3, 0, 0), hunk(11, 0, 9, 6)];

    assert_eq!(
        moved_blocks(&old, &new, &hunks),
        [block((1, 3), (9, 3), MoveKind::Exact)]
    );
}

#[test]
fn a_move_that_changes_line_endings_is_moved_with_changes() {
    let old = format!("{GREET}{FILLER}");
    let new = format!("{FILLER}{}", GREET.replace('\n', "\r\n"));
    let hunks = [hunk(1, 3, 0, 0), hunk(11, 0, 9, 3)];

    assert_eq!(
        moved_blocks(&old, &new, &hunks),
        [block((1, 3), (9, 3), MoveKind::WithChanges)]
    );
}

#[test]
fn a_block_reindented_where_it_stands_is_not_a_move() {
    let old = format!("fn main() {{}}\n{GREET}");
    let new = "fn main() {}\nif enabled {\n    fn greet(name: &str) {\n        println!(\"hello, {name}\");\n    }\n}\n";
    let hunks = [hunk(2, 2, 2, 4)];

    assert_eq!(moved_blocks(&old, new, &hunks), []);
}

#[test]
fn a_newline_added_at_the_end_is_not_a_move() {
    let old = "fn main() {}\nlet something_long = compute_value();";
    let new = "fn main() {}\nlet something_long = compute_value();\n";
    let hunks = [hunk(2, 1, 2, 1)];

    assert_eq!(moved_blocks(old, new, &hunks), []);
}
