/**
 * Where blocks moved away from, in the unified view (PLAN §5.14). CodeMirror
 * draws all of a hunk's deleted lines as one widget, so a header can't go
 * between them. For a hunk a block left, Docent draws the deleted lines
 * itself, in order around the header, and CodeMirror's chunk is given none
 * (`gitDiffView`'s `drawn`).
 */
import { highlightingFor, language } from "@codemirror/language";
import type { Extension, Range, Text } from "@codemirror/state";
import { Decoration, EditorView, GutterMarker, gutterWidgetClass, WidgetType } from "@codemirror/view";
import { highlightTree } from "@lezer/highlight";
import { type DrawnOld, keptDiff, span, type Stretch } from "@/lib/gitChunks";
import { type HeadedEnd, headedEnds, landOnLine, landOnWidget, moveHeader, type MoveActions } from "@/lib/moveHeaders";
import type { Hunk, MovedBlock, MoveSide } from "@/lib/review";
import { deletedHunk, unchangedNewLine } from "@/lib/threadWidgets";

/** Longer deleted text is shown plain, as CodeMirror does. */
const MAX_HIGHLIGHTED = 3000;

/** Deleted lines, styled as CodeMirror styles its own, with `changed` ranges of `text` marked. */
class DeletedLines extends WidgetType {
  constructor(
    readonly text: string,
    /** Which old line it starts at, for the `?` beside it. */
    readonly first: number,
    readonly changed: readonly Stretch[],
    readonly moved: boolean,
  ) {
    super();
  }

  eq(other: DeletedLines): boolean {
    return other.text === this.text && other.first === this.first && other.moved === this.moved && other.changed.join() === this.changed.join();
  }

  toDOM(view: EditorView): HTMLElement {
    const classes = new Array<string>(this.text.length).fill("");
    const lang = view.state.facet(language);
    if (lang && this.text.length <= MAX_HIGHLIGHTED) {
      const style = (tags: Parameters<typeof highlightingFor>[1]) => highlightingFor(view.state, tags);
      highlightTree(lang.parser.parse(this.text), { style }, (from, to, cls) => classes.fill(cls, from, to));
    }
    for (const [from, to] of this.changed) for (let i = from; i < to; i++) classes[i] += " cm-deletedText";
    const dom = document.createElement("div");
    dom.className = "cm-deletedChunk";
    dom.dataset.firstLine = String(this.first);
    let at = 0;
    for (const text of this.text.split("\n")) {
      const line = dom.appendChild(document.createElement("div"));
      line.className = this.moved ? "cm-deletedLine cm-moved-line" : "cm-deletedLine";
      const del = line.appendChild(document.createElement("del"));
      for (let i = 0; i < text.length; ) {
        let end = i + 1;
        while (end < text.length && classes[at + end] === classes[at + i]) end++;
        const run = del.appendChild(document.createElement("span"));
        run.className = classes[at + i].trim();
        run.textContent = text.slice(i, end);
        i = end;
      }
      if (!text) del.appendChild(document.createElement("br"));
      at += text.length + 1;
    }
    return dom;
  }
}

/** Marks the deleted lines Docent draws in the change gutter, as CodeMirror marks its own. Moved lines are tinted instead. */
const drawnGutter = new (class extends GutterMarker {
  elementClass = "cm-drawnDeletedGutter";
})();

const drawnTheme = EditorView.theme({
  ".cm-changeGutter .cm-drawnDeletedGutter": { background: "#e43" },
});

/** A stretch of old lines a block left from, and that block's end. */
type Piece = { end: HeadedEnd; first: number; last: number };

/** The stretches blocks in `moves` left from, in order, by the hunk they're in. */
function piecesByHunk(moves: readonly MovedBlock[], old: Text, hunks: readonly Hunk[]): Map<Hunk, Piece[]> {
  const found = new Map<Hunk, Piece[]>();
  for (const end of headedEnds(moves, "old", old, hunks)) {
    for (const [first, last] of end.stretches) {
      const hunk = deletedHunk(first, hunks);
      if (hunk) found.set(hunk, [...(found.get(hunk) ?? []), { end, first, last }]);
    }
  }
  for (const pieces of found.values()) pieces.sort((a, b) => a.first - b.first);
  return found;
}

/** The old lines the unified view leaves for `movedAway` to draw. */
export function drawnOld(moves: readonly MovedBlock[], old: Text, hunks: readonly Hunk[]): DrawnOld {
  return new Map([...piecesByHunk(moves, old, hunks)].map(([hunk, pieces]) => [hunk, pieces.map(({ first, last }): Stretch => [first, last])]));
}

/**
 * For each hunk in the unified view of `doc` against `old` that a block in
 * `moves` left from, its deleted lines in order: other lines, the block's
 * header, and its lines while it's expanded. They go where CodeMirror's own
 * would, before threads on deleted lines.
 */
export function movedAway(moves: readonly MovedBlock[], old: Text, doc: Text, hunks: readonly Hunk[], actions: MoveActions): Extension {
  const ranges = [...piecesByHunk(moves, old, hunks)].flatMap(([hunk, pieces]) => {
    const at = span(doc, hunk.new_start, hunk.new_lines)[0];
    const { changes } = keptDiff(old, doc, hunk, pieces.map(({ first, last }) => [first, last]));
    const found: Range<Decoration>[] = [];
    const place = (widget: WidgetType) => found.push(Decoration.widget({ widget, block: true, side: -2 + found.length / 1000 }).range(at));
    let line = hunk.old_start;
    let keptAt = 0;
    /** Draws the lines that stayed, from `line` up to `end`. */
    const keepUpTo = (end: number) => {
      if (end <= line) return;
      const text = old.sliceString(old.line(line).from, old.line(end - 1).to);
      const changed = changes.flatMap(({ fromA, toA }): Stretch[] => {
        const [from, to] = [Math.max(fromA, keptAt) - keptAt, Math.min(toA, keptAt + text.length) - keptAt];
        return from < to ? [[from, to]] : [];
      });
      place(new DeletedLines(text, line, changed, false));
      keptAt += text.length + 1;
      line = end;
    };
    for (const { end, first, last } of pieces) {
      keepUpTo(first);
      if (first === end.move.old.start) place(moveHeader(end, "old", "", actions));
      if (!actions.isCollapsed(end.move, "old")) place(new DeletedLines(old.sliceString(old.line(first).from, old.line(last).to), first, [], true));
      line = last + 1;
    }
    keepUpTo(hunk.old_start + hunk.old_lines);
    return found;
  });
  return [
    drawnTheme,
    gutterWidgetClass.of((_, widget) => (widget instanceof DeletedLines && !widget.moved ? drawnGutter : null)),
    EditorView.decorations.of(Decoration.set(ranges, true)),
  ];
}

/**
 * Goes to line `line` on `side` in the unified `view` of `doc` against `old`.
 * An old end a block left from lands on its header; an old line that stayed,
 * on where it is now.
 */
export function landUnified(view: EditorView, side: MoveSide, line: number, moves: readonly MovedBlock[], old: Text, hunks: readonly Hunk[]) {
  if (side === "new") return landOnLine(view, line, [view]);
  const headed = headedEnds(moves, "old", old, hunks).find(({ move }) => move.old.start === line);
  if (!headed) return landOnLine(view, unchangedNewLine(line, hunks), [view]);
  const hunk = deletedHunk(line, hunks);
  const at = hunk ? span(view.state.doc, hunk.new_start, hunk.new_lines)[0] : 0;
  landOnWidget(view, headed.move.old, at, [view]);
}
