/** Which line of which hunk a line drawn in the diff is, for the `?` beside it (PLAN §5.4). */
import type { EditorView } from "@codemirror/view";
import { span } from "@/lib/gitChunks";
import type { Hunk, LineAt, MoveSide } from "@/lib/review";

/** An editor showing the diff: one side of the split view, or the unified view, which has no `side`. */
export type DiffEditor = { view: EditorView; side?: MoveSide };

/** The split view marks its deleted lines `cm-deletedLine` too, but inside a `cm-line`. */
export const LINES = ".cm-line, .cm-deletedChunk > .cm-deletedLine";

/** A changed line as it's drawn, which line it is, and its hunk. */
export type ChangedLine = { line: HTMLElement; at: LineAt; hunk: Hunk };

/** The changed line that `element` is in or is; `null` for anything else. */
export function changedLineAt(element: Element, { view, side }: DiffEditor, hunks: readonly Hunk[]): ChangedLine | null {
  // The space that levels a wrapped row is part of the line above it.
  const spacer = element.closest(".cm-rowSpacer");
  const line = (spacer?.previousElementSibling ?? element).closest<HTMLElement>(LINES);
  if (!line || !view.contentDOM.contains(line)) return null;
  const { doc } = view.state;
  const deleted = line.closest<HTMLElement>(".cm-deletedChunk");
  if (deleted) {
    // The unified view draws a hunk's deleted lines at the start of its new ones.
    const at = view.posAtDOM(deleted);
    const hunk = hunks.find((h) => h.old_lines > 0 && span(doc, h.new_start, h.new_lines)[0] === at);
    if (!hunk) return null;
    // CodeMirror draws all of them together. Docent draws them in parts where a block moved away, and says where each starts.
    const first = Number(deleted.dataset.firstLine ?? hunk.old_start);
    const index = [...deleted.querySelectorAll(".cm-deletedLine")].indexOf(line);
    return { line, at: { side: "old", line: first + index }, hunk };
  }
  const number = doc.lineAt(view.posAtDOM(line)).number;
  const hunk = hunks.find((h) => {
    const [start, lines] = side === "old" ? [h.old_start, h.old_lines] : [h.new_start, h.new_lines];
    return start <= number && number < start + lines;
  });
  return hunk ? { line, at: { side: side ?? "new", line: number }, hunk } : null;
}

export function sameLine(a: LineAt | null, b: LineAt | null): boolean {
  return a?.side === b?.side && a?.line === b?.line;
}

export function sameHunk(a: Hunk, b: Hunk): boolean {
  return a.old_start === b.old_start && a.old_lines === b.old_lines && a.new_start === b.new_start && a.new_lines === b.new_lines;
}

/** The first line of `hunk` that `editor` has drawn, or the line `at` if it's given. */
export function drawnLineOf(hunk: Hunk, editor: DiffEditor, hunks: readonly Hunk[], at: LineAt | null = null): HTMLElement | null {
  for (const element of editor.view.contentDOM.querySelectorAll(LINES)) {
    const found = changedLineAt(element, editor, hunks);
    if (found?.hunk === hunk && (!at || sameLine(found.at, at))) return found.line;
  }
  return null;
}

/**
 * "line 4" or "old line 4" for the line `at`. Without one, the hunk's new
 * lines, as "lines 5–6", or its old ones when it only deletes.
 */
export function placeIn(hunk: Hunk, at: LineAt | null): string {
  if (at) return `${at.side === "old" ? "old " : ""}line ${at.line}`;
  const [side, start, lines] = hunk.new_lines > 0 ? ["", hunk.new_start, hunk.new_lines] : ["old ", hunk.old_start, hunk.old_lines];
  return lines === 1 ? `${side}line ${start}` : `${side}lines ${start}–${start + lines - 1}`;
}
