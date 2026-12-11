/**
 * Review threads as block widgets under their lines in the diff (PLAN §5.8).
 *
 * In the split view each side shows its own threads under its own lines. In
 * the unified view CodeMirror owns the deleted lines' DOM, so a thread on a
 * deleted line sits under its whole deleted chunk, and one on an unchanged
 * old line sits under the same line on the new side.
 */
import { type App, createApp } from "vue";
import { type Extension, Text } from "@codemirror/state";
import { Decoration, EditorView, WidgetType } from "@codemirror/view";
import ReviewThreadCard from "@/components/ReviewThreadCard.vue";
import { span } from "@/lib/gitChunks";
import type { Hunk, ReplyToThread, ReviewThread } from "@/lib/review";

/** Where a thread's widget goes: a document position, and which side of it. */
type Placed = { thread: ReviewThread; at: number; side: number };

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
function underLine(thread: ReviewThread, doc: Text, line: number): Placed | null {
  if (!hasLine(doc.lines, line)) return null;
  return { thread, at: doc.line(line).to, side: UNDER_LINE };
}

/** Each thread under its line in one side's `doc`, for the split view. */
export function placeOnSide(threads: readonly ReviewThread[], doc: Text): Placed[] {
  return threads.flatMap((thread) => underLine(thread, doc, thread.line ?? 0) ?? []);
}

/** Each thread in the unified view of `old` against `doc`, the new side, which git's `hunks` compare. */
export function placeUnified(threads: readonly ReviewThread[], old: Text, doc: Text, hunks: readonly Hunk[]): Placed[] {
  return threads.flatMap((thread) => {
    const line = thread.line ?? 0;
    if (thread.side === "right") return underLine(thread, doc, line) ?? [];
    if (!hasLine(old.lines, line)) return [];
    const deleted = deletedHunk(line, hunks);
    if (deleted) return { thread, at: span(doc, deleted.new_start, deleted.new_lines)[0], side: UNDER_DELETED_CHUNK };
    return underLine(thread, doc, unchangedNewLine(line, hunks)) ?? [];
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

/** The Vue app inside each widget's element, so it's unmounted with it. */
const mounted = new WeakMap<HTMLElement, App>();

class ThreadWidget extends WidgetType {
  constructor(
    readonly thread: ReviewThread,
    readonly reply: ReplyToThread | undefined,
  ) {
    super();
  }

  eq(other: ThreadWidget): boolean {
    return other.thread === this.thread;
  }

  toDOM(): HTMLElement {
    const dom = document.createElement("div");
    dom.className = "cm-review-thread";
    const app = createApp(ReviewThreadCard, { thread: this.thread, reply: this.reply });
    app.mount(dom);
    mounted.set(dom, app);
    return dom;
  }

  destroy(dom: HTMLElement): void {
    mounted.get(dom)?.unmount();
    mounted.delete(dom);
  }

  /** The card handles its own clicks and typing, so opening a thread or replying doesn't move the cursor. */
  ignoreEvent(): boolean {
    return true;
  }
}

/** The card reads as prose, not code, between the lines. */
const threadTheme = EditorView.theme({
  ".cm-review-thread": { whiteSpace: "normal", padding: "4px 8px", maxWidth: "48rem" },
});

/** Shows `placed` threads as block widgets, replied to with `reply`. The document never changes, so the set is fixed. */
export function threadWidgets(placed: readonly Placed[], reply?: ReplyToThread): Extension {
  const ranges = placed.map(({ thread, at, side }) => Decoration.widget({ widget: new ThreadWidget(thread, reply), block: true, side }).range(at));
  return [threadTheme, EditorView.decorations.of(Decoration.set(ranges, true))];
}
