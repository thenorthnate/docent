/**
 * Review threads as block widgets under their lines in the diff (PLAN §5.8).
 *
 * In the split view each side shows its own threads under its own lines. In
 * the unified view CodeMirror owns the deleted lines' DOM, so a thread on a
 * deleted line sits under its whole deleted chunk, and one on an unchanged
 * old line sits under the same line on the new side. With whitespace ignored,
 * an old line that differs only in whitespace isn't drawn there at all, so a
 * thread on it has no place.
 */
import { Compartment, type Extension, Text } from "@codemirror/state";
import { Decoration, EditorView } from "@codemirror/view";
import ReviewThreadCard from "@/components/ReviewThreadCard.vue";
import { fitToScreen } from "@/lib/fitToScreen";
import { span } from "@/lib/gitChunks";
import type { DiffSide, Hunk, ReplyToThread, ReviewThread } from "@/lib/review";
import { VueWidget } from "@/lib/vueWidget";

/** Something that goes under a line of the diff, such as a thread. */
export type OnLine = { side: DiffSide; line: number | null };

/** Where the widget of `item` goes: a document position, and which side of it. */
export type Placed<T> = { item: T; at: number; side: number };

/**
 * Under a line, after anything else there. A deleted chunk's widget is at
 * the next line's start with side -1, so -0.5 sits just under it.
 */
const UNDER_LINE = 1;
const UNDER_DELETED_CHUNK = -0.5;

/** A side's document as a merge view reads it: lines split on `\n` only, as in git. */
export function sideText(doc: string): Text {
  return Text.of(doc.split("\n"));
}

/** Whether a document of `lines` lines has line `line`, counted from 1. */
export function hasLine(lines: number, line: number): boolean {
  return Number.isInteger(line) && line >= 1 && line <= lines;
}

/** Under line `line` of `doc`, or `null` when `doc` has no such line. */
function underLine<T>(item: T, doc: Text, line: number): Placed<T> | null {
  if (!hasLine(doc.lines, line)) return null;
  return { item, at: doc.line(line).to, side: UNDER_LINE };
}

/** Each of `items` under its line in one side's `doc`, for the split view. */
export function placeOnSide<T extends OnLine>(items: readonly T[], doc: Text): Placed<T>[] {
  return items.flatMap((item) => underLine(item, doc, item.line ?? 0) ?? []);
}

/**
 * Each of `items` that has a place in the unified view of `old` against
 * `doc`, the new side. It shows git's `hunks`; `exact` are the ones that
 * count whitespace, which differ when it's ignored.
 */
export function placeUnified<T extends OnLine>(items: readonly T[], old: Text, doc: Text, hunks: readonly Hunk[], exact = hunks): Placed<T>[] {
  return items.flatMap((item) => {
    const line = item.line ?? 0;
    if (item.side === "right") return underLine(item, doc, line) ?? [];
    if (!hasLine(old.lines, line)) return [];
    const deleted = deletedHunk(line, hunks);
    if (deleted) return { item, at: span(doc, deleted.new_start, deleted.new_lines)[0], side: UNDER_DELETED_CHUNK };
    return deletedHunk(line, exact) ? [] : (underLine(item, doc, unchangedNewLine(line, exact)) ?? []);
  });
}

/** The hunk that deletes old line `line`, if one does. */
export function deletedHunk(line: number, hunks: readonly Hunk[]): Hunk | undefined {
  return hunks.find((hunk) => hunk.old_start <= line && line < hunk.old_start + hunk.old_lines);
}

/** Where unchanged old line `line` is on the new side: it moves by the lines each earlier hunk added or removed. */
export function unchangedNewLine(line: number, hunks: readonly Hunk[]): number {
  let shift = 0;
  for (const hunk of hunks) {
    const lastOld = hunk.old_lines > 0 ? hunk.old_start + hunk.old_lines - 1 : hunk.old_start;
    if (lastOld < line) shift += hunk.new_lines - hunk.old_lines;
  }
  return line + shift;
}

/** Holds an editor's thread widgets, so threads can arrive without remaking it. */
export const threadBlocks = new Compartment();

/** Shows `placed` threads as block widgets, replied to with `reply`, and marked when they `mayBeMisplaced`. The document never changes, so the set is fixed. */
export function threadWidgets(placed: readonly Placed<ReviewThread>[], reply: ReplyToThread, mayBeMisplaced: boolean): Extension {
  const ranges = placed.map(({ item: thread, at, side }) => {
    const widget = new VueWidget(ReviewThreadCard, { thread, reply, mayBeMisplaced }, "cm-review-thread cm-on-screen", thread);
    return Decoration.widget({ widget, block: true, side }).range(at);
  });
  return [fitToScreen, EditorView.decorations.of(Decoration.set(ranges, true))];
}
