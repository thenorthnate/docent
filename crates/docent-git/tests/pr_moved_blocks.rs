//! Moved-block detection across a PR's files (PLAN §5.14).

use std::time::{Duration, Instant};

use docent_git::{FileSides, Hunk, LineRange, MoveKind, PrMove, pr_moved_blocks};

fn hunk(old_start: u64, old_lines: u64, new_start: u64, new_lines: u64) -> Hunk {
    Hunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
    }
}

fn mv(old: (usize, u64, u64), new: (usize, u64, u64), kind: MoveKind) -> PrMove {
    PrMove {
        old_file: old.0,
        old: LineRange {
            start: old.1,
            lines: old.2,
        },
        new_file: new.0,
        new: LineRange {
            start: new.1,
            lines: new.2,
        },
        kind,
    }
}

const GREET: &str = "fn greet(name: &str) {\n    println!(\"hello, {name}\");\n}\n";
const MAIN: &str = "fn main() {}\n";

#[test]
fn a_block_moved_to_another_file_is_found_with_both_files_ranges() {
    // `a.rs` loses `greet` after `main`, and `b.rs` gains it after `main`.
    let (a_old, a_new) = (format!("{MAIN}{GREET}"), MAIN.to_string());
    let (b_old, b_new) = (MAIN.to_string(), format!("{MAIN}{GREET}"));
    let a_hunks = [hunk(2, 3, 1, 0)];
    let b_hunks = [hunk(1, 0, 2, 3)];
    let files = [
        FileSides {
            old: &a_old,
            new: &a_new,
            hunks: &a_hunks,
        },
        FileSides {
            old: &b_old,
            new: &b_new,
            hunks: &b_hunks,
        },
    ];

    assert_eq!(
        pr_moved_blocks(&files),
        [mv((0, 2, 3), (1, 2, 3), MoveKind::Exact)]
    );
}

#[test]
fn a_new_file_whole_from_a_deleted_one_is_a_move() {
    // A file split off whole: deleted on one side, added on the other.
    let old = format!("{GREET}{GREET}");
    let deleted = [hunk(1, 6, 0, 0)];
    let added = [hunk(0, 0, 1, 3)];
    let files = [
        FileSides {
            old: &old,
            new: "",
            hunks: &deleted,
        },
        FileSides {
            old: "",
            new: GREET,
            hunks: &added,
        },
    ];

    assert_eq!(
        pr_moved_blocks(&files),
        [mv((0, 1, 3), (1, 1, 3), MoveKind::Exact)]
    );
}

#[test]
fn a_block_removed_once_moves_once_across_files() {
    // `greet` leaves `a.rs` and is added to both `b.rs` and `c.rs`: only
    // the first file it reaches gets the move.
    let removed = [hunk(1, 3, 0, 0)];
    let added = [hunk(0, 0, 1, 3)];
    let gains = FileSides {
        old: "",
        new: GREET,
        hunks: &added,
    };
    let files = [
        FileSides {
            old: GREET,
            new: "",
            hunks: &removed,
        },
        gains,
        gains,
    ];

    assert_eq!(
        pr_moved_blocks(&files),
        [mv((0, 1, 3), (1, 1, 3), MoveKind::Exact)]
    );
}

/// A large PR: 300 files of 400 lines, each moving a 40-line block into the
/// next file. Detection runs once per PR in the background, but it must not
/// take long even so.
#[test]
fn a_large_pr_is_matched_quickly() {
    const FILES: usize = 300;
    let line = |file: usize, n: usize| format!("    let value_{file}_{n} = compute({n});\n");
    let olds: Vec<String> = (0..FILES)
        .map(|f| (0..400).map(|n| line(f, n)).collect())
        .collect();
    // File f keeps lines 40.. and gains the previous file's lines ..40.
    let news: Vec<String> = (0..FILES)
        .map(|f| {
            let prev = (f + FILES - 1) % FILES;
            let kept: String = (40..400).map(|n| line(f, n)).collect();
            let gained: String = (0..40).map(|n| line(prev, n)).collect();
            kept + &gained
        })
        .collect();
    let hunks = [hunk(1, 40, 0, 0), hunk(400, 0, 361, 40)];
    let files: Vec<FileSides> = (0..FILES)
        .map(|f| FileSides {
            old: &olds[f],
            new: &news[f],
            hunks: &hunks,
        })
        .collect();

    let started = Instant::now();
    let moves = pr_moved_blocks(&files);
    let took = started.elapsed();

    assert_eq!(moves.len(), FILES);
    assert_eq!(
        moves[0],
        mv((FILES - 1, 1, 40), (0, 361, 40), MoveKind::Exact)
    );
    assert!(took < Duration::from_secs(2), "took {took:?}");
}

#[test]
fn a_block_moved_within_its_file_and_added_to_another_moves_within() {
    // `greet` leaves the top of the first file for its end, and is also
    // added to the second: the first file comes first, so it moves within.
    let old = format!("{GREET}{MAIN}");
    let new = format!("{MAIN}{GREET}");
    let within = [hunk(1, 3, 0, 0), hunk(4, 0, 2, 3)];
    let added = [hunk(0, 0, 1, 3)];
    let files = [
        FileSides {
            old: &old,
            new: &new,
            hunks: &within,
        },
        FileSides {
            old: "",
            new: GREET,
            hunks: &added,
        },
    ];

    assert_eq!(
        pr_moved_blocks(&files),
        [mv((0, 1, 3), (0, 2, 3), MoveKind::Exact)]
    );
}
