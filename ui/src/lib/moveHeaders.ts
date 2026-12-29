/**
 * Moved blocks (PLAN §5.14): a header above each end, and a tint on the
 * block's lines, which are hidden while it's collapsed. In the unified view,
 * `movedAway` draws the old ends. They
 * sit in a compartment, as moves are found in the background and may arrive
 * after the diff; adding them then doesn't remake the editor and lose its
 * scroll.
 */
import { Compartment, type Extension, type Range, StateEffect, StateField, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import MovedHeader from "@/components/MovedHeader.vue";
import { type Stretch, unfoldAt } from "@/lib/gitChunks";
import type { Hunk, MovedBlock, MoveEnd, MoveSide } from "@/lib/review";
import { hasLine } from "@/lib/threadWidgets";
import { VueWidget, widgetElement } from "@/lib/vueWidget";

/** Holds each side's headers. */
export const movedBlocks = new Compartment();

const MOVED_LINE = Decoration.line({ class: "cm-moved-line" });
/** Hides whole lines. It has no widget, which tells it from a fold bar. */
const HIDDEN_LINES = Decoration.replace({ block: true });

/**
 * What the headers do through the review: go to the end of a move on `side`,
 * say whether it's collapsed and change that, and read the old side of the
 * file at `path`.
 */
export type MoveActions = {
  jump: (move: MovedBlock, side: MoveSide) => void;
  isCollapsed: (move: MovedBlock, side: MoveSide) => boolean;
  toggle: (move: MovedBlock, side: MoveSide) => void;
  readOld: (path: string) => Promise<string>;
};

/** A moved line takes the moved tint in place of the diff's added or removed colours. */
const moveTheme = EditorView.theme({
  // Contained, so a long path or inner diff line scrolls or cuts off in the header instead of widening the whole side.
  ".cm-move-header": { contain: "inline-size", whiteSpace: "normal", padding: "2px 8px", background: "var(--moved-header)", color: "var(--muted-foreground)" },
  "&.cm-editor .cm-line.cm-moved-line, & .cm-deletedLine.cm-moved-line": { background: "var(--moved)" },
  "&.cm-editor .cm-moved-line .cm-changedText": { background: "none" },
});

/** The first and last line of each stretch of the lines of `end` that `hunks` change on `side`. */
function changedStretches(hunks: readonly Hunk[], side: MoveSide, end: MoveEnd): Stretch[] {
  return hunks.flatMap((hunk): Stretch[] => {
    const [start, lines] = side === "old" ? [hunk.old_start, hunk.old_lines] : [hunk.new_start, hunk.new_lines];
    const first = Math.max(start, end.start);
    const last = Math.min(start + lines, end.start + end.lines) - 1;
    return first <= last ? [[first, last]] : [];
  });
}

/** An end of a move that gets a header, and the stretches of its lines the shown hunks change. */
export type HeadedEnd = { move: MovedBlock; stretches: Stretch[] };

/**
 * The ends in `moves` on `side`, whose text is `doc`, that get a header.
 * Skipped are an end `doc` doesn't hold, and one the shown `hunks` leave
 * unchanged: moves are found with whitespace counted, so ignoring it can do
 * that, and a header between unchanged lines would put the split view's sides
 * out of line. For the same reason only changed lines are tinted, or hidden
 * when collapsed.
 */
export function headedEnds(moves: readonly MovedBlock[], side: MoveSide, doc: Text, hunks: readonly Hunk[]): HeadedEnd[] {
  return moves.flatMap((move) => {
    const { start, lines } = move[side];
    if (!hasLine(doc.lines, start) || !hasLine(doc.lines, start + lines - 1)) return [];
    const stretches = changedStretches(hunks, side, move[side]);
    return stretches[0]?.[0] === start ? [{ move, stretches }] : [];
  });
}

/** The header above the end of `move` on `side`. `newText` is the new side of the file, read only where a block arrived with changes. */
export function moveHeader({ move, stretches }: HeadedEnd, side: MoveSide, newText: string, { jump, isCollapsed, toggle, readOld }: MoveActions): VueWidget {
  // The header stays in the page while its block collapses and expands, so it reads which for itself.
  const lines = stretches.reduce((sum, [first, last]) => sum + last - first + 1, 0);
  const props = { move, side, lines, newText, readOld, isCollapsed, onToggle: toggle, onJump: jump };
  return new VueWidget(MovedHeader, props, "cm-move-header", move[side]);
}

/**
 * The headers and tint for the ends in `moves` that are on `side`, whose text
 * is `doc`. A header goes at its first line's start with side `headerSide`.
 */
export function moveHeaders(moves: readonly MovedBlock[], side: MoveSide, doc: Text, hunks: readonly Hunk[], actions: MoveActions, headerSide = -1): Extension {
  // Only an inner diff reads the text, and only where a block arrived.
  const newText = side === "new" && moves.some((move) => move.kind === "with_changes") ? doc.toString() : "";
  const ranges = headedEnds(moves, side, doc, hunks).flatMap((end): Range<Decoration>[] => {
    const widget = moveHeader(end, side, newText, actions);
    const collapsed = actions.isCollapsed(end.move, side);
    const shown = end.stretches.flatMap(([first, last]) => {
      if (collapsed) return HIDDEN_LINES.range(doc.line(first).from, doc.line(last).to);
      return Array.from({ length: last - first + 1 }, (_, i) => MOVED_LINE.range(doc.line(first + i).from));
    });
    return [Decoration.widget({ widget, block: true, side: headerSide }).range(doc.line(end.move[side].start).from), ...shown];
  });
  return [moveTheme, EditorView.decorations.of(Decoration.set(ranges, true))];
}

/** Where the last jump landed: the start of its line, or `null` to clear it. */
const landOn = StateEffect.define<number | null>();

/** Marks the line the last jump landed on, until the next one. */
export const jumpLine: Extension = [
  StateField.define<DecorationSet>({
    create: () => Decoration.none,
    update(shown, transaction) {
      for (const effect of transaction.effects) {
        if (!effect.is(landOn)) continue;
        shown = effect.value === null ? Decoration.none : Decoration.set(Decoration.line({ class: "cm-jump-line" }).range(effect.value));
      }
      return shown;
    },
    provide: (field) => EditorView.decorations.from(field),
  }),
  EditorView.theme({ ".cm-jump-line, .cm-jump-widget": { boxShadow: "inset 3px 0 0 var(--primary)" } }),
];

/** The most frames a landing is followed for. */
const MAX_FRAMES = 30;

/**
 * Marks line `line` of `view`, one of the split view's `sides`, unfolds it
 * and scrolls it into the middle, clearing any mark on the other side.
 */
export function landOnLine(view: EditorView, line: number, sides: readonly EditorView[]) {
  markWidget(null);
  for (const side of sides) if (side !== view) side.dispatch({ effects: landOn.of(null) });
  if (!hasLine(view.state.doc.lines, line)) return;
  const at = view.state.doc.line(line).from;
  unfoldAt(view, at, sides);
  view.dispatch({ effects: landOn.of(at) });
  scrollUntilSettled(view, at, MAX_FRAMES);
}

/** The widget the last jump landed on. */
let markedWidget: HTMLElement | undefined;

/** Marks the widget of `shows`, if one is drawn, in place of the last one marked. */
function markWidget(shows: object | null): HTMLElement | undefined {
  markedWidget?.classList.remove("cm-jump-widget");
  markedWidget = shows ? widgetElement(shows) : undefined;
  markedWidget?.classList.add("cm-jump-widget");
  return markedWidget;
}

/**
 * Marks the widget of `shows`, such as a move's header or a comment, drawn at
 * position `at` of `view`, one of the split view's `sides`. Unfolds it and
 * scrolls it into the middle. CodeMirror draws only what's near the screen,
 * so the widget may only be there once `at` is.
 */
export function landOnWidget(view: EditorView, shows: object, at: number, sides: readonly EditorView[]) {
  for (const side of sides) side.dispatch({ effects: landOn.of(null) });
  markWidget(shows);
  unfoldAt(view, at, sides);
  scrollUntilSettled(view, at, MAX_FRAMES, undefined, () => markWidget(shows)?.scrollIntoView({ block: "center" }));
}

/**
 * Scrolls to `at`, again each frame until it stays put, then calls `settled`.
 * A new split view lines its sides up over its first few frames, which can
 * push the line far down, and the page scrolls rather than the editor, so
 * CodeMirror doesn't correct for it.
 */
function scrollUntilSettled(view: EditorView, at: number, frames: number, last?: number, settled?: () => void) {
  if (!view.dom.isConnected) return;
  const top = view.documentTop + view.lineBlockAt(at).top;
  if (frames === 0 || (last !== undefined && Math.abs(top - last) < 1)) return settled?.();
  view.dispatch({ effects: EditorView.scrollIntoView(at, { y: "center" }) });
  // Two frames: one for the scroll, and one for the sides to line up after it.
  requestAnimationFrame(() => requestAnimationFrame(() => scrollUntilSettled(view, at, frames - 1, top, settled)));
}
