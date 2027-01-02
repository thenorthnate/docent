/**
 * Wraps the diff's long lines onto the next row instead of scrolling them
 * sideways (PLAN §5.4), and keeps the split view's rows level and your place
 * in the file.
 *
 * `@codemirror/merge` lines its sides up only where each unchanged stretch
 * starts. That is enough while every line is one row high, but one that wraps
 * on one side, or has a card such as a review thread under it, pushes the
 * lines after it out of line with the other. So the shorter line of each pair
 * gets a spacer.
 */
import { getChunks, mergeViewSiblings } from "@codemirror/merge";
import { Compartment, type Extension, StateEffect, StateField, type Text } from "@codemirror/state";
import { type BlockInfo, BlockType, Decoration, EditorView, GutterMarker, gutterWidgetClass, WidgetType } from "@codemirror/view";
import { LINES } from "@/lib/hunkAt";
import type { Hunk } from "@/lib/review";
import { VueWidget } from "@/lib/vueWidget";

/** Holds the wrapping while it's on, so turning it on and off doesn't remake the editor. */
export const lineWrapping = new Compartment();

/**
 * An old line and the new line level with it, counted from 1. `synced` marks
 * the start of an unchanged stretch, where CodeMirror lines the sides up.
 */
export type LinePair = { old: number; new: number; synced: boolean };

/** The heights added under lines, by line. */
type Spacers = ReadonlyMap<number, number>;

/** The lines that are level when each is one row high: unchanged ones, and each hunk's old and new lines in order. */
export function levelLines(old: Text, now: Text, hunks: readonly Hunk[]): LinePair[] {
  const pairs: LinePair[] = [];
  let next = { old: 1, new: 1 };
  /** Pairs the next `count` lines. */
  const pair = (count: number, unchanged: boolean) => {
    for (let i = 0; i < count; i++) pairs.push({ old: next.old + i, new: next.new + i, synced: unchanged && i === 0 });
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
 *
 * Only the drawn pairs, from index `first` to `last`, are levelled one by
 * one. The heights of the others are guesses, which change when a spacer
 * goes beside them, so levelling those too would never settle. They keep the
 * spacers in `kept`, and what they still put the sides out by is made up just
 * above the drawn ones.
 */
export function rowSpacers(
  pairs: readonly LinePair[],
  { first, last }: { first: number; last: number },
  oldHeight: (line: number) => number | null,
  newHeight: (line: number) => number | null,
  kept: { old: Spacers; new: Spacers },
) {
  const spacers = { old: new Map(kept.old), new: new Map(kept.new) };
  let from = first;
  while (from > 0 && !pairs[from].synced) from--;
  // How far the old side is ahead. Under a pixel is left for a later line to make up.
  let ahead = 0;
  for (let i = from; i <= last; i++) {
    const pair = pairs[i];
    if (pair.synced) ahead = 0;
    const [a, b] = [oldHeight(pair.old), newHeight(pair.new)];
    if (a !== null && b !== null) ahead += a - b;
    if (i < first - 1) {
      ahead += (kept.old.get(pair.old) ?? 0) - (kept.new.get(pair.new) ?? 0);
      continue;
    }
    spacers.old.delete(pair.old);
    spacers.new.delete(pair.new);
    if (a === null || b === null || Math.abs(ahead) <= 1) continue;
    if (ahead < 0) spacers.old.set(pair.old, -ahead);
    else spacers.new.set(pair.new, ahead);
    ahead = 0;
  }
  return spacers;
}

/** The height of line `line` with the cards under it, such as threads, but not the spacers there or a header above it; `null` if it's hidden. */
export function rowHeight(view: EditorView, line: number): number | null {
  const block = view.lineBlockAt(view.state.doc.line(line).from);
  const parts: readonly BlockInfo[] = Array.isArray(block.type) ? block.type : [block];
  const text = parts.findIndex((part) => part.type === BlockType.Text);
  if (text === -1) return null;
  const cards = parts.slice(text + 1).filter((part) => part.widget instanceof VueWidget);
  return cards.reduce((height, card) => height + card.height, parts[text].height);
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

const setSpacers = StateEffect.define<Spacers>();

/** Takes every spacer away, for when all the heights change at once. The drawn lines get theirs again. */
export const clearSpacers = setSpacers.of(new Map());

const spacerField = StateField.define<Spacers>({
  create: () => new Map(),
  update: (shown, { effects }) => effects.find((effect) => effect.is(setSpacers))?.value ?? shown,
  provide: (field) =>
    EditorView.decorations.compute([field], (state) => {
      // Straight under the line, before any thread there.
      const widget = (height: number) => Decoration.widget({ widget: new RowSpacer(height), block: true, side: 0.5 });
      return Decoration.set([...state.field(field)].map(([line, height]) => widget(height).range(state.doc.line(line).to)), true);
    }),
});

/** Shows `spacers` in place of the last ones. Returns whether that changed anything. */
function showSpacers(view: EditorView, spacers: Spacers): boolean {
  const shown = view.state.field(spacerField);
  if (shown.size === spacers.size && [...spacers].every(([line, height]) => Math.abs((shown.get(line) ?? 0) - height) < 0.1)) return false;
  view.dispatch({ effects: setSpacers.of(spacers) });
  return true;
}

/** Measures `view` now if it's due. A change leaves the lines around it with estimated heights until then. */
function measureNow(view: EditorView) {
  view.elementAtHeight(0);
}

/** The indexes of the first and last of `pairs` with a line that's drawn, or is about to be. */
function drawnPairs(pairs: readonly LinePair[], a: EditorView, b: EditorView) {
  const lines = ({ viewport, state }: EditorView) => [state.doc.lineAt(viewport.from).number, state.doc.lineAt(viewport.to).number];
  const [[oldFirst, oldLast], [newFirst, newLast]] = [lines(a), lines(b)];
  const first = pairs.findIndex((pair) => pair.old >= oldFirst || pair.new >= newFirst);
  const after = pairs.findIndex((pair) => pair.old > oldLast && pair.new > newLast);
  return { first, last: (after === -1 ? pairs.length : after) - 1 };
}

/** Levels `pairs` from the heights now known. Returns whether anything moved. */
function levelOnce(pairs: readonly LinePair[], a: EditorView, b: EditorView): boolean {
  const drawn = drawnPairs(pairs, a, b);
  if (drawn.first === -1) return false;
  const kept = { old: a.state.field(spacerField), new: b.state.field(spacerField) };
  const spacers = rowSpacers(pairs, drawn, (line) => rowHeight(a, line), (line) => rowHeight(b, line), kept);
  const moved = [showSpacers(a, spacers.old), showSpacers(b, spacers.new)];
  return moved.includes(true);
}

/** The most times rows are levelled at once. Moving some can draw others, whose heights were guesses. */
const MAX_PASSES = 5;

/** Keeps the lines `pair` finds level on both sides of a split view, as they're measured and the window changes size. */
function levelRows(pair: () => readonly LinePair[]): Extension {
  // Found once they're needed.
  let pairs: readonly LinePair[] | undefined;
  let levelling = false;
  const level = EditorView.updateListener.of(({ view, heightChanged, viewportChanged }) => {
    if (!heightChanged && !viewportChanged) return;
    const sides = mergeViewSiblings(view);
    // The sides are made one after the other.
    if (!sides?.a?.state.field(spacerField, false) || !sides.b?.state.field(spacerField, false)) return;
    const { a, b } = sides;
    // This runs before CodeMirror's own listener, so both work from real heights. From one side's
    // estimates, each would undo the other's spacers on every frame.
    const measureBoth = () => [a, b].forEach(measureNow);
    measureBoth();
    if (levelling) return;
    levelling = true;
    pairs ??= pair();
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

/** Whether position `at` of one side of a split view is in a changed line. An unchanged one can have a spacer too, where ignored whitespace makes it wrap differently. */
function isChanged(view: EditorView, at: number): boolean {
  const { chunks, side } = getChunks(view.state) ?? { chunks: [], side: null };
  return chunks.some((chunk) => (side === "a" ? chunk.fromA <= at && at < chunk.toA : chunk.fromB <= at && at < chunk.toB));
}

const wrapTheme = EditorView.theme({
  // Room for the `?`, which would cover the end of a wrapped row.
  ".cm-lineWrapping .cm-line, .cm-lineWrapping .cm-deletedChunk > .cm-deletedLine": { paddingRight: "28px" },
});

/** Both sides' line numbers are as wide as the longer side's, so equal lines have equal room and wrap alike. */
const equalGutters = EditorView.theme({
  ".cm-lineNumbers .cm-gutterElement": { minWidth: "calc(var(--line-digits) * 1ch + 8px)" },
});

const spacerTheme = EditorView.theme({
  // A spacer is part of the row above it.
  "&.cm-merge-a .cm-changedLine + .cm-rowSpacer": { background: "rgba(160, 128, 100, .08)" },
  "&.cm-merge-b .cm-changedLine + .cm-rowSpacer": { background: "rgba(100, 160, 128, .08)" },
  "&.cm-editor .cm-moved-line + .cm-rowSpacer": { background: "var(--moved)" },
  "&.cm-merge-a .cm-changeGutter .cm-rowSpacerGutter": { background: "#e43" },
  "&.cm-merge-b .cm-changeGutter .cm-rowSpacerGutter": { background: "#2b2" },
});

/** Wraps the unified view's long lines, deleted ones too. */
export const wrapUnified: Extension = [EditorView.lineWrapping, wrapTheme];

/** Wraps both sides of the split view of `old` against `now`. */
export function wrapSplit(old: Text, now: Text): Extension {
  const digits = String(Math.max(old.lines, now.lines)).length;
  return [wrapUnified, equalGutters, EditorView.editorAttributes.of({ style: `--line-digits: ${digits}` })];
}

/** Keeps the lines `hunks` match up level on both sides of the split view of `old` against `now`. */
export function levelSplit(old: Text, now: Text, hunks: readonly Hunk[]): Extension {
  return [
    spacerTheme,
    gutterWidgetClass.of((view, widget, { from }) => (widget instanceof RowSpacer && isChanged(view, from) ? spacerGutter : null)),
    levelRows(() => levelLines(old, now, hunks)),
  ];
}

/** What scrolls `element`: here the page, not the editor. */
function scrollerOf(element: HTMLElement): HTMLElement | null {
  for (let at = element.parentElement; at; at = at.parentElement) {
    if (/auto|scroll/.test(getComputedStyle(at).overflowY) && at.scrollHeight > at.clientHeight) return at;
  }
  return null;
}

/** The first line in `views` that starts between `top` and `bottom`, or the last above them when one line fills the page. */
function lineAtTop(views: readonly EditorView[], { top, bottom }: DOMRect) {
  const lines = views
    .flatMap((view) => [...view.contentDOM.querySelectorAll(LINES)].map((element) => ({ view, element, top: element.getBoundingClientRect().top })))
    .sort((a, b) => a.top - b.top);
  const above = lines.filter((line) => line.top < top);
  return lines.find((line) => line.top >= top && line.top < bottom) ?? above[above.length - 1];
}

/** The most frames a place is kept for, and how many it must stay put to be done. */
const MAX_FRAMES = 30;
const STILL_FRAMES = 3;
/** Counts places kept, so only the latest one is followed: an older one would undo a scroll made since. */
let latest = 0;

/** Stops keeping the last place, for a scroll that's meant to leave it. */
export function letPlaceGo() {
  latest++;
}

/**
 * Makes `change`, which changes the height of lines in `views`, with the
 * first line in view staying where it is on the screen. The page scrolls
 * rather than the editor, so CodeMirror doesn't correct for it. Lines are
 * measured over the next few frames as they're drawn, so it's corrected
 * until they settle, and then `settled` is called. At the top of the page
 * nothing above the screen can change, so it stays there.
 */
export function keepPlace(views: readonly EditorView[], change: () => void, settled?: () => void) {
  const scroller = views.length ? scrollerOf(views[0].dom) : null;
  const id = ++latest;
  const page = scroller?.scrollTop ? scroller.getBoundingClientRect() : null;
  const line = page && lineAtTop(views, page);
  if (!scroller || !page || !line) {
    change();
    settled?.();
    return;
  }
  const { view, element } = line;
  const at = view.posAtDOM(element);
  const wanted = Math.max(line.top, page.top);
  /** Puts the line back, and returns whether that scrolled the page, which it can't past its end. */
  const putBack = () => {
    const drawn = element.isConnected && view.posAtDOM(element) === at;
    const moved = (drawn ? element.getBoundingClientRect().top : view.documentTop + view.lineBlockAt(at).top) - wanted;
    if (Math.abs(moved) < 1) return false;
    const before = scroller.scrollTop;
    scroller.scrollTop += moved;
    return scroller.scrollTop !== before;
  };

  change();
  views.forEach(measureNow);
  putBack();
  const follow = (frames: number, still: number) => {
    if (frames === 0 || still === STILL_FRAMES) return settled?.();
    requestAnimationFrame(() => {
      if (id === latest && view.dom.isConnected) follow(frames - 1, putBack() ? 0 : still + 1);
    });
  };
  follow(MAX_FRAMES, 0);
}
