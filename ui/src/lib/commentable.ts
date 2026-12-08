/**
 * Which lines can take a line comment (PLAN §5.8). GitHub accepts them only
 * inside one of its diff hunks: the changed lines and 3 lines of context
 * either side, with changes 6 or fewer unchanged lines apart merged into one
 * hunk, as `git diff -U3` makes them. Docent's hunks are git's `-U0` ones,
 * so GitHub's are rebuilt from them.
 *
 * With whitespace ignored the shown hunks are git's `-w` ones, which nearly
 * always fall inside GitHub's, but `-w` can line the sides up differently,
 * so a line this accepts may rarely be one GitHub rejects on submit.
 */
import type { CommentSide, Hunk } from "@/lib/review";

/** Why lines can't take a line comment: outside every hunk, or across two. */
export type LineCommentRefusal = "outside_hunk" | "across_hunks";

/** GitHub's context lines either side of a change. */
const CONTEXT = 3;

/** Lines `from..=to` of one side. */
type Lines = { from: number; to: number };

/** One side of a `-U0` hunk with its context: a side with no lines is the point after line `start`. */
function withContext(start: number, lines: number): Lines {
  const first = lines > 0 ? start : start + 1;
  const last = lines > 0 ? start + lines - 1 : start;
  return { from: first - CONTEXT, to: last + CONTEXT };
}

/** GitHub's hunks on `side` of a file with `count` lines there. */
function githubHunks(hunks: readonly Hunk[], side: CommentSide, count: number): Lines[] {
  const merged: { old: Lines; new: Lines }[] = [];
  for (const hunk of hunks) {
    const next = { old: withContext(hunk.old_start, hunk.old_lines), new: withContext(hunk.new_start, hunk.new_lines) };
    const last = merged[merged.length - 1];
    // The unchanged gap is the same on both sides, so either side decides.
    if (last && next.old.from <= last.old.to + 1) {
      last.old.to = next.old.to;
      last.new.to = next.new.to;
    } else {
      merged.push(next);
    }
  }
  return merged.map((hunk) => {
    const lines = side === "LEFT" ? hunk.old : hunk.new;
    return { from: Math.max(lines.from, 1), to: Math.min(lines.to, count) };
  });
}

/**
 * Why lines `start..=end` on `side` can't take a line comment, or `null` when
 * they can. `lines` counts each side's lines, and `hunks` are git's `-U0` ones.
 */
export function lineCommentRefusal(
  hunks: readonly Hunk[],
  lines: { old: number; new: number },
  side: CommentSide,
  start: number,
  end: number,
): LineCommentRefusal | null {
  const regions = githubHunks(hunks, side, side === "LEFT" ? lines.old : lines.new);
  const holding = (line: number) => regions.findIndex((region) => region.from <= line && line <= region.to);
  const first = holding(start);
  const last = holding(end);
  if (first === -1 || last === -1) return "outside_hunk";
  return first === last ? null : "across_hunks";
}
