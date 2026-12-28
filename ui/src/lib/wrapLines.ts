/**
 * Wraps the diff's long lines onto the next row instead of scrolling them
 * sideways (PLAN §5.4), and keeps the split view's rows level when it does.
 *
 * `@codemirror/merge` lines its sides up only where each unchanged stretch
 * starts. That is enough while every line is one row high, but once lines
 * wrap, one that is taller on one side pushes the rest of its hunk out of
 * line with the other. So the shorter line of each pair gets a spacer.
 */
import { mergeViewSiblings } from "@codemirror/merge";
import { Compartment, type Extension, type Range, StateEffect, StateField, type Text } from "@codemirror/state";
import { BlockType, Decoration, type DecorationSet, EditorView, GutterMarker, gutterWidgetClass, WidgetType } from "@codemirror/view";
import type { Stretch } from "@/lib/gitChunks";
import type { Hunk } from "@/lib/review";

/** Holds the wrapping while it's on, so turning it on and off doesn't remake the editor. */
export const lineWrapping = new Compartment();

/** An old line and the new line level with it, counted from 1, and whether they read the same. */
export type LinePair = { old: number; new: number; same: boolean };

/** A line, and the height to add under it. */
type Gap = readonly [number, number];

/** The lines that are level when nothing wraps: unchanged ones, and each hunk's old and new lines in order. */
export function levelLines(old: Text, now: Text, hunks: readonly Hunk[]): LinePair[] {
  const pairs: LinePair[] = [];
  let next = { old: 1, new: 1 };
  /** Pairs the next `count` lines. */
  const pair = (count: number, unchanged: boolean) => {
    for (let i = 0; i < count; i++) {
      const at = { old: next.old + i, new: next.new + i };
      // Unchanged lines differ where the whitespace between them is ignored.
      pairs.push({ ...at, same: unchanged && old.line(at.old).text === now.line(at.new).text });
    }
  };
  for (const hunk of hunks) {
    // A side with no lines is the point after line `start`.
    const unchanged = (hunk.old_lines > 0 ? hunk.old_start : hunk.old_start + 1) - next.old;
    pair(unchanged, true);
    next = { old: next.old + unchanged, new: next.new + unchanged };
    pair(Math.min(hunk.old_lines, hunk.new_lines), false);
    next = { old: next.old + hunk.old_lines, new: next.new + hunk.new_lines };
  }
  pair(Math.min(old.lines - next.old, now.lines - next.new) + 1, true);
  return pairs;
}

/**
 * What to add under the shorter line of each pair to make their rows equally
 * high, from each side's line heights; `null` is a hidden line, which has no
 * row to match.
 */
export function rowSpacers(pairs: readonly LinePair[], oldHeight: (line: number) => number | null, newHeight: (line: number) => number | null) {
  const spacers: { old: Gap[]; new: Gap[] } = { old: [], new: [] };
  for (const pair of pairs) {
    const [a, b] = [oldHeight(pair.old), newHeight(pair.new)];
    if (a === null || b === null) continue;
    if (b - a > 1) spacers.old.push([pair.old, b - a]);
    if (a - b > 1) spacers.new.push([pair.new, a - b]);
  }
  return spacers;
}

/** The height of line `line`'s own text, without the threads, headers and spacers around it; `null` if it's hidden. */
function textHeight(view: EditorView, line: number): number | null {
  const block = view.lineBlockAt(view.state.doc.line(line).from);
  const parts = Array.isArray(block.type) ? block.type : [block];
  return parts.find((part) => part.type === BlockType.Text)?.height ?? null;
}

class RowSpacer extends WidgetType {
  constructor(readonly height: number) {
    super();
  }

  eq(other: RowSpacer): boolean {
    return other.height === this.height;
  }

  toDOM(): HTMLElement {
    const dom = document.createElement("div");
    dom.className = "cm-rowSpacer";
    dom.style.height = `${this.height}px`;
    return dom;
  }

  get estimatedHeight(): number {
    return this.height;
  }
}

const setSpacers = StateEffect.define<DecorationSet>();

const spacerField = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update: (shown, { effects }) => effects.find((effect) => effect.is(setSpacers))?.value ?? shown,
  provide: (field) => EditorView.decorations.from(field),
});

/** Whether two sets of spacers look the same. */
function sameSpacers(a: DecorationSet, b: DecorationSet): boolean {
  if (a.size !== b.size) return false;
  for (const [x, y] = [a.iter(), b.iter()]; x.value; x.next(), y.next()) {
    if (x.from !== y.from || Math.abs(x.value.spec.widget.height - y.value?.spec.widget.height) > 1) return false;
  }
  return true;
}

/** Shows a spacer for each of `gaps`, in place of the last ones. Returns whether that changed anything. */
function showSpacers(view: EditorView, gaps: readonly Gap[]): boolean {
  // Straight under the line, before any thread there.
  const ranges = gaps.map(([line, height]): Range<Decoration> => Decoration.widget({ widget: new RowSpacer(height), block: true, side: 0.5 }).range(view.state.doc.line(line).to));
  const spacers = Decoration.set(ranges);
  if (sameSpacers(spacers, view.state.field(spacerField))) return false;
  view.dispatch({ effects: setSpacers.of(spacers) });
  return true;
}

/** Measures `view` now if it's due. A change leaves the lines around it with estimated heights until then. */
function measureNow(view: EditorView) {
  view.elementAtHeight(0);
}

/** The first and last line `view` has drawn, or is about to. */
function drawnLines({ viewport, state }: EditorView): Stretch {
  return [state.doc.lineAt(viewport.from).number, state.doc.lineAt(viewport.to).number];
}

/** Levels `pairs` from the heights now known. Returns whether anything moved. */
function levelOnce(pairs: readonly LinePair[], a: EditorView, b: EditorView): boolean {
  // Lines that read the same wrap the same, but not while only one of them is drawn and the other's height is a guess.
  const [oldDrawn, newDrawn] = [drawnLines(a), drawnLines(b)];
  const within = (line: number, [first, last]: Stretch) => first <= line && line <= last;
  const uneven = pairs.filter((pair) => !pair.same || within(pair.old, oldDrawn) || within(pair.new, newDrawn));
  const spacers = rowSpacers(uneven, (line) => textHeight(a, line), (line) => textHeight(b, line));
  const moved = [showSpacers(a, spacers.old), showSpacers(b, spacers.new)];
  return moved.includes(true);
}

/** The most times rows are levelled at once. Moving some can draw others, whose heights were guesses. */
const MAX_PASSES = 5;

/** Keeps `pairs` level on both sides of a split view, as lines are measured and the window changes size. */
function levelRows(pairs: readonly LinePair[]): Extension {
  let levelling = false;
  const level = EditorView.updateListener.of(({ view, heightChanged, viewportChanged }) => {
    if (!heightChanged && !viewportChanged) return;
    const sides = mergeViewSiblings(view);
    // The sides start wrapping one after the other.
    if (!sides?.a?.state.field(spacerField, false) || !sides.b?.state.field(spacerField, false)) return;
    const { a, b } = sides;
    // This runs before CodeMirror's own listener, so both work from real heights. From one side's
    // estimates, each would undo the other's spacers on every frame.
    const measureBoth = () => [a, b].forEach(measureNow);
    measureBoth();
    if (levelling) return;
    levelling = true;
    try {
      for (let pass = 0; pass < MAX_PASSES && levelOnce(pairs, a, b); pass++) measureBoth();
    } finally {
      levelling = false;
    }
  });
  return [spacerField, level];
}

/** Carries the change gutter's colour on beside a spacer, as beside the line it belongs to. */
const spacerGutter = new (class extends GutterMarker {
  elementClass = "cm-rowSpacerGutter";
})();

const wrapTheme = EditorView.theme({
  // Room for the `?`, which would cover the end of a wrapped row.
  ".cm-lineWrapping .cm-line, .cm-lineWrapping .cm-deletedChunk > .cm-deletedLine": { paddingRight: "28px" },
});

const splitTheme = EditorView.theme({
  // Both sides' line numbers are as wide as the longer side's, so equal lines have equal room and wrap alike.
  ".cm-lineNumbers .cm-gutterElement": { minWidth: "calc(var(--line-digits) * 1ch + 8px)" },
  // A spacer is part of the row above it.
  "&.cm-merge-a .cm-changedLine + .cm-rowSpacer": { background: "rgba(160, 128, 100, .08)" },
  "&.cm-merge-b .cm-changedLine + .cm-rowSpacer": { background: "rgba(100, 160, 128, .08)" },
  "&.cm-editor .cm-moved-line + .cm-rowSpacer": { background: "var(--moved)" },
  "&.cm-merge-a .cm-changeGutter .cm-rowSpacerGutter": { background: "#e43" },
  "&.cm-merge-b .cm-changeGutter .cm-rowSpacerGutter": { background: "#2b2" },
});

/** Wraps the unified view's long lines, deleted ones too. */
export const wrapUnified: Extension = [EditorView.lineWrapping, wrapTheme];

/** Wraps both sides of the split view of `old` against `now`, keeping the lines `hunks` match up level. */
export function wrapSplit(old: Text, now: Text, hunks: readonly Hunk[]): Extension {
  const digits = String(Math.max(old.lines, now.lines)).length;
  return [
    wrapUnified,
    splitTheme,
    EditorView.editorAttributes.of({ style: `--line-digits: ${digits}` }),
    gutterWidgetClass.of((_, widget) => (widget instanceof RowSpacer ? spacerGutter : null)),
    levelRows(levelLines(old, now, hunks)),
  ];
}
