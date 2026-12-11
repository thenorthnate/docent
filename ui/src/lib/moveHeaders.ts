/**
 * Moved blocks in the split view (PLAN §5.14): a header above each end, and
 * a tint on the block's lines. They sit in a compartment, as moves are found
 * in the background and may arrive after the diff; adding them then doesn't
 * remake the editor and lose its scroll.
 */
import { Compartment, type Extension, type Range, StateEffect, StateField, type Text } from "@codemirror/state";
import { Decoration, type DecorationSet, EditorView } from "@codemirror/view";
import MovedHeader from "@/components/MovedHeader.vue";
import { unfoldAt } from "@/lib/gitChunks";
import type { Hunk, MovedBlock, MoveSide } from "@/lib/review";
import { hasLine } from "@/lib/threadWidgets";
import { VueWidget } from "@/lib/vueWidget";

/** Holds each side's headers. */
export const movedBlocks = new Compartment();

const MOVED_LINE = Decoration.line({ class: "cm-moved-line" });

/** What the headers do through the review: go to the end of a move on `side`, and read the old side of the file at `path`. */
export type MoveActions = {
  jump: (move: MovedBlock, side: MoveSide) => void;
  readOld: (path: string) => Promise<string>;
};

/** A moved line takes the moved tint in place of the diff's added or removed colours. */
const moveTheme = EditorView.theme({
  // Contained, so a long path or inner diff line scrolls or cuts off in the header instead of widening the whole side.
  ".cm-move-header": { contain: "inline-size", whiteSpace: "normal", padding: "2px 8px", background: "var(--moved-header)", color: "var(--muted-foreground)" },
  "&.cm-editor .cm-line.cm-moved-line": { background: "var(--moved)" },
  "&.cm-editor .cm-moved-line .cm-changedText": { background: "none" },
});

/** Whether `hunks` change line `line` of `side`. */
function changes(hunks: readonly Hunk[], side: MoveSide, line: number): boolean {
  return hunks.some((hunk) => {
    const [start, lines] = side === "old" ? [hunk.old_start, hunk.old_lines] : [hunk.new_start, hunk.new_lines];
    return start <= line && line < start + lines;
  });
}

/**
 * The headers and tint for the ends in `moves` that are on `side`, whose text
 * is `doc`. Skipped are an end `doc` doesn't hold, and one the shown `hunks`
 * leave unchanged: moves are found with whitespace counted, so ignoring it can
 * do that, and a header between unchanged lines would put the sides out of line.
 */
export function moveHeaders(moves: readonly MovedBlock[], side: MoveSide, doc: Text, hunks: readonly Hunk[], { jump, readOld }: MoveActions): Extension {
  // Only an inner diff reads the text, and only where a block arrived.
  const newText = side === "new" && moves.some((move) => move.kind === "with_changes") ? doc.toString() : "";
  const ranges = moves.flatMap((move): Range<Decoration>[] => {
    const { start, lines } = move[side];
    if (!hasLine(doc.lines, start) || !hasLine(doc.lines, start + lines - 1)) return [];
    if (!changes(hunks, side, start)) return [];
    const widget = new VueWidget(MovedHeader, { move, side, newText, readOld, onJump: jump }, "cm-move-header", move);
    const tinted = Array.from({ length: lines }, (_, i) => start + i)
      .filter((line) => changes(hunks, side, line))
      .map((line) => MOVED_LINE.range(doc.line(line).from));
    return [Decoration.widget({ widget, block: true, side: -1 }).range(doc.line(start).from), ...tinted];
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
  EditorView.theme({ ".cm-jump-line": { boxShadow: "inset 3px 0 0 var(--primary)" } }),
];

/** The most frames a landing is followed for. */
const MAX_FRAMES = 30;

/**
 * Marks line `line` of `view`, one of the split view's `sides`, unfolds it
 * and scrolls it into the middle, clearing any mark on the other side.
 */
export function landOnLine(view: EditorView, line: number, sides: readonly EditorView[]) {
  for (const side of sides) if (side !== view) side.dispatch({ effects: landOn.of(null) });
  if (!hasLine(view.state.doc.lines, line)) return;
  const at = view.state.doc.line(line).from;
  unfoldAt(view, at, sides);
  view.dispatch({ effects: landOn.of(at) });
  scrollUntilSettled(view, at, MAX_FRAMES);
}

/**
 * Scrolls to `at`, again each frame until it stays put. A new split view
 * lines its sides up over its first few frames, which can push the line far
 * down, and the page scrolls rather than the editor, so CodeMirror doesn't
 * correct for it.
 */
function scrollUntilSettled(view: EditorView, at: number, frames: number, last?: number) {
  if (frames === 0 || !view.dom.isConnected) return;
  const top = view.documentTop + view.lineBlockAt(at).top;
  if (last !== undefined && Math.abs(top - last) < 1) return;
  view.dispatch({ effects: EditorView.scrollIntoView(at, { y: "center" }) });
  // Two frames: one for the scroll, and one for the sides to line up after it.
  requestAnimationFrame(() => requestAnimationFrame(() => scrollUntilSettled(view, at, frames - 1, top)));
}
