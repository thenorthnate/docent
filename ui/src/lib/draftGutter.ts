/**
 * Pending comments' gutter markers in the diff (PLAN §5.4): the line number
 * of each draft's last line is marked. The markers sit in a compartment, so
 * saving a draft updates them without remaking the editor and losing its
 * scroll.
 */
import { Compartment, type Extension, RangeSet, type Text } from "@codemirror/state";
import { EditorView, GutterMarker, gutterLineClass } from "@codemirror/view";
import type { CommentSide } from "@/lib/commentable";
import type { Draft, Hunk } from "@/lib/review";
import { hasLine, unchangedNewLine } from "@/lib/threadWidgets";

/** Holds each side's markers. */
export const draftMarkers = new Compartment();

class DraftLine extends GutterMarker {
  elementClass = "cm-draft-line";
}
const DRAFT_LINE = new DraftLine();

const draftTheme = EditorView.theme({
  ".cm-gutterElement.cm-draft-line": { color: "var(--primary)", fontWeight: "600", boxShadow: "inset 2px 0 0 var(--primary)" },
});

/** Marks lines `lines` of `doc`, skipping any it doesn't have. */
function markLines(lines: readonly number[], doc: Text): Extension {
  const ranges = lines.filter((line) => hasLine(doc.lines, line)).map((line) => DRAFT_LINE.range(doc.line(line).from));
  return [draftTheme, gutterLineClass.of(RangeSet.of(ranges, true))];
}

/** The last line of each line draft on `side`. */
function lastLines(drafts: readonly Draft[], side: CommentSide): number[] {
  return drafts.flatMap((draft) => (draft.anchor.kind === "lines" && draft.anchor.side === side ? [draft.anchor.end] : []));
}

/** One side of the split view's markers for `drafts`, the file's own. */
export function sideMarkers(drafts: readonly Draft[], side: CommentSide, doc: Text): Extension {
  return markLines(lastLines(drafts, side), doc);
}

/**
 * The unified view's markers on `doc`, the new side. A draft on an unchanged
 * old line marks the same line on the new side; one on a deleted line has
 * none, as CodeMirror owns those lines' DOM.
 */
export function unifiedMarkers(drafts: readonly Draft[], doc: Text, hunks: readonly Hunk[]): Extension {
  const deleted = (line: number) => hunks.some((hunk) => hunk.old_start <= line && line < hunk.old_start + hunk.old_lines);
  const left = lastLines(drafts, "LEFT").filter((line) => !deleted(line)).map((line) => unchangedNewLine(line, hunks));
  return markLines([...lastLines(drafts, "RIGHT"), ...left], doc);
}
