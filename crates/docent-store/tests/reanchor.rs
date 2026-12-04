//! Moving pending comments to a new PR head.

use docent_store::{Anchor, LineChange, Side, reanchor};

fn lines(start: u64, end: u64) -> Anchor {
    Anchor::Lines {
        side: Side::Right,
        start,
        end,
    }
}

/// `-old_start,old_lines +new_start,new_lines`.
fn hunk(old_start: u64, old_lines: u64, new_start: u64, new_lines: u64) -> LineChange {
    LineChange {
        old_start,
        old_lines,
        new_start,
        new_lines,
    }
}

#[test]
fn a_file_the_new_head_left_alone_keeps_its_lines() {
    assert_eq!(reanchor(&lines(4, 6), Some(&[])), Some(lines(4, 6)));
}

#[test]
fn lines_move_down_past_lines_added_above_them() {
    // Two lines added after line 1.
    let changes = [hunk(1, 0, 2, 2)];

    assert_eq!(reanchor(&lines(4, 6), Some(&changes)), Some(lines(6, 8)));
}

#[test]
fn lines_move_up_past_lines_removed_above_them() {
    // Lines 1 to 3 removed, and line 5 rewritten as two lines.
    let changes = [hunk(1, 3, 0, 0), hunk(5, 1, 2, 2)];

    assert_eq!(reanchor(&lines(7, 8), Some(&changes)), Some(lines(5, 6)));
}

#[test]
fn changes_below_the_lines_leave_them_where_they_are() {
    let changes = [hunk(9, 1, 9, 4), hunk(20, 0, 24, 3)];

    assert_eq!(reanchor(&lines(4, 8), Some(&changes)), Some(lines(4, 8)));
}

#[test]
fn an_edited_line_is_stale() {
    let edited = [hunk(5, 1, 5, 1)];

    assert_eq!(reanchor(&lines(5, 5), Some(&edited)), None);
}

#[test]
fn a_deleted_line_is_stale() {
    let deleted = [hunk(4, 2, 3, 0)];

    assert_eq!(reanchor(&lines(5, 5), Some(&deleted)), None);
}

#[test]
fn a_range_with_any_line_edited_is_stale() {
    let last_line_edited = [hunk(8, 1, 8, 2)];

    assert_eq!(reanchor(&lines(4, 8), Some(&last_line_edited)), None);
}

#[test]
fn a_range_with_lines_inserted_inside_it_is_stale() {
    // A line added after line 5, between the range's lines 5 and 6.
    let inserted = [hunk(5, 0, 6, 1)];

    assert_eq!(reanchor(&lines(4, 8), Some(&inserted)), None);
}

#[test]
fn lines_added_right_after_a_range_leave_it_alone() {
    let added_after = [hunk(8, 0, 9, 3)];

    assert_eq!(
        reanchor(&lines(4, 8), Some(&added_after)),
        Some(lines(4, 8))
    );
}

#[test]
fn a_file_comment_stays_while_the_file_does_whatever_changed() {
    let rewritten = [hunk(1, 40, 1, 12)];

    assert_eq!(
        reanchor(&Anchor::File, Some(&rewritten)),
        Some(Anchor::File)
    );
}

#[test]
fn lines_added_at_the_top_or_right_before_a_range_move_it() {
    let at_top = [hunk(0, 0, 1, 2)];
    let right_before = [hunk(3, 0, 4, 1)];

    assert_eq!(reanchor(&lines(4, 6), Some(&at_top)), Some(lines(6, 8)));
    assert_eq!(
        reanchor(&lines(4, 6), Some(&right_before)),
        Some(lines(5, 7))
    );
}

#[test]
fn a_range_partly_deleted_is_stale() {
    let first_lines_deleted = [hunk(2, 3, 1, 0)];

    assert_eq!(reanchor(&lines(4, 6), Some(&first_lines_deleted)), None);
}

#[test]
fn a_comment_on_the_base_side_moves_the_same_way() {
    let base = |start, end| Anchor::Lines {
        side: Side::Left,
        start,
        end,
    };
    let changes = [hunk(1, 0, 2, 1)];

    assert_eq!(reanchor(&base(3, 3), Some(&changes)), Some(base(4, 4)));
}

#[test]
fn every_comment_on_a_file_that_is_gone_is_stale() {
    assert_eq!(reanchor(&Anchor::File, None), None);
    assert_eq!(reanchor(&lines(4, 6), None), None);
}
