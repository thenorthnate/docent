/** Which hunk a line drawn in the diff is in, for the `?` beside it (PLAN §5.4). */
import type { EditorView } from "@codemirror/view";
import { span } from "@/lib/gitChunks";
import type { Hunk, MoveSide } from "@/lib/review";

/** An editor showing the diff: one side of the split view, or the unified view, which has no `side`. */
export type DiffEditor = { view: EditorView; side?: MoveSide };

/** The split view marks its deleted lines `cm-deletedLine` too, but inside a `cm-line`. */
export const LINES = ".cm-line, .cm-deletedChunk > .cm-deletedLine";

/** The changed line that `element` is in or is, with its hunk; `null` for anything else. */
export function changedLineAt(element: Element, { view, side }: DiffEditor, hunks: readonly Hunk[]): { line: HTMLElement; hunk: Hunk } | null {
  // The space that levels a wrapped row is part of the line above it.
  const spacer = element.closest(".cm-rowSpacer");
  const line = (spacer?.previousElementSibling ?? element).closest<HTMLElement>(LINES);
  if (!line || !view.contentDOM.contains(line)) return null;
  const { doc } = view.state;
  const deleted = line.closest(".cm-deletedChunk");
  let hunk: Hunk | undefined;
  if (deleted) {
    // The unified view draws a hunk's deleted lines at the start of its new ones.
    const at = view.posAtDOM(deleted);
    hunk = hunks.find((h) => h.old_lines > 0 && span(doc, h.new_start, h.new_lines)[0] === at);
  } else {
    const number = doc.lineAt(view.posAtDOM(line)).number;
    hunk = hunks.find((h) => {
      const [start, lines] = side === "old" ? [h.old_start, h.old_lines] : [h.new_start, h.new_lines];
      return start <= number && number < start + lines;
    });
  }
  return hunk ? { line, hunk } : null;
}

/** The first line of `hunk` that `editor` has drawn. */
export function drawnLineOf(hunk: Hunk, editor: DiffEditor, hunks: readonly Hunk[]): HTMLElement | null {
  for (const element of editor.view.contentDOM.querySelectorAll(LINES)) {
    const found = changedLineAt(element, editor, hunks);
    if (found?.hunk === hunk) return found.line;
  }
  return null;
}

/** "line 4" or "lines 5–6" for a hunk's new lines, or "old line 4" when it only deletes. */
export function hunkPlace(hunk: Hunk): string {
  const [side, start, lines] = hunk.new_lines > 0 ? ["", hunk.new_start, hunk.new_lines] : ["old ", hunk.old_start, hunk.old_lines];
  return lines === 1 ? `${side}line ${start}` : `${side}lines ${start}–${start + lines - 1}`;
}
