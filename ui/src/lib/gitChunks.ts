/**
 * Shows git's hunks in CodeMirror's unified and split merge views exactly
 * (PLAN §5.4).
 *
 * `diffConfig.override` alone can't: CodeMirror's `makePresentable` pass can
 * slide a pure insertion or deletion by a line, and its chunking merges
 * changes one short or blank line apart, whatever the override returns. So
 * for Docent's documents `Chunk.build` is replaced, and the chunks are built
 * from git's hunks directly. Upstreaming an option to skip those passes is
 * the long-term fix.
 */
import { Chunk, MergeView, presentableDiff, uncollapseUnchanged, unifiedMergeView, type DiffConfig } from "@codemirror/merge";
import { EditorState, Text, type Extension } from "@codemirror/state";
import { EditorView, highlightSpecialChars } from "@codemirror/view";
import type { Hunk } from "@/lib/review";

/** The first and last of a run of lines. */
export type Stretch = readonly [number, number];

/**
 * Old lines the unified view leaves to Docent to draw, by the hunk they're
 * in: the stretches blocks moved away from (PLAN §5.14).
 */
export type DrawnOld = ReadonlyMap<Hunk, readonly Stretch[]>;

/** Each Docent document's hunks, and the old lines Docent draws, keyed by the diff config its view was given. */
const gitHunks = new WeakMap<DiffConfig, { hunks: readonly Hunk[]; drawn: DrawnOld }>();

const libraryBuild = Chunk.build.bind(Chunk);
Chunk.build = (a, b, conf) => {
  const git = conf && gitHunks.get(conf);
  return git ? chunksOf(a, b, git.hunks, git.drawn) : libraryBuild(a, b, conf);
};

/**
 * A side of a hunk as document positions: from the start of its first line
 * to one past the end of its last, which may be past the end of the
 * document, as `Chunk` has it. A side with no lines is the point after line
 * `start`.
 */
export function span(doc: Text, start: number, lines: number): [number, number] {
  if (lines === 0) {
    const at = start < doc.lines ? doc.line(start + 1).from : doc.length;
    return [at, at];
  }
  return [doc.line(start).from, doc.line(start + lines - 1).to + 1];
}

/**
 * The old lines of `hunk` outside the `left` stretches, each ending in a line
 * break, and how they differ from its new lines.
 */
export function keptDiff(a: Text, b: Text, hunk: Hunk, left: readonly Stretch[]) {
  const kept: string[] = [];
  for (let line = hunk.old_start; line < hunk.old_start + hunk.old_lines; line++) {
    if (left.some(([first, last]) => first <= line && line <= last)) continue;
    const { from, to } = a.line(line);
    kept.push(a.sliceString(from, Math.min(to + 1, a.length)));
  }
  const [fromB, toB] = span(b, hunk.new_start, hunk.new_lines);
  const text = kept.join("");
  return { kept: text, changes: presentableDiff(text, b.sliceString(fromB, toB), { scanLimit: 500 }) };
}

function chunksOf(a: Text, b: Text, hunks: readonly Hunk[], drawn: DrawnOld): Chunk[] {
  return hunks.map((hunk) => {
    const [fromA, toA] = span(a, hunk.old_start, hunk.old_lines);
    const [fromB, toB] = span(b, hunk.new_start, hunk.new_lines);
    const left = drawn.get(hunk);
    // Docent draws this hunk's old lines, so CodeMirror's chunk has none; the new lines are compared with those that stayed.
    if (left) return new Chunk(keptDiff(a, b, hunk, left).changes, fromA, fromA, fromB, toB);
    // Only the highlights inside the hunk are CodeMirror's own.
    const inner = presentableDiff(a.sliceString(fromA, toA), b.sliceString(fromB, toB), { scanLimit: 500 });
    return new Chunk(inner, fromA, toA, fromB, toB);
  });
}

/**
 * Added text gets a plain fill, as removed text does, in place of
 * CodeMirror's underline, which is distracting to read through.
 */
const addedText = EditorView.theme({
  "&.cm-merge-b .cm-changedText": { background: "#22bb2240" },
});

/**
 * The gutter and fold bars take the app's theme colours, as the UI mockups
 * draw them. CodeMirror's own are light unless it's told the page is dark,
 * and CSS variables follow the theme without remaking the editor. `&.cm-editor`
 * matches the specificity of CodeMirror's `&light` rules, which come first.
 */
const appColors = EditorView.theme({
  // CodeMirror keeps a 1px border beside the gutter; the mockups draw none.
  "&.cm-editor .cm-gutters": { backgroundColor: "var(--background)", color: "var(--muted-foreground)", borderColor: "transparent" },
  "&.cm-editor .cm-collapsedLines": { background: "var(--muted)", color: "var(--muted-foreground)" },
});

/** A diff config that makes either merge view show `hunks`. */
function gitConfig(hunks: readonly Hunk[], drawn: DrawnOld = new Map()): DiffConfig {
  const diffConfig: DiffConfig = {};
  gitHunks.set(diffConfig, { hunks, drawn });
  return diffConfig;
}

/**
 * How much of an unchanged stretch stays in view: 3 lines of context beside
 * each change, and no stretch shorter than 4 lines is folded (PLAN §5.4).
 */
const COLLAPSE = { margin: 3, minSize: 4 };

/** The fold bars read "⋯ N unchanged lines". */
const collapsedPhrase = EditorState.phrases.of({ "$ unchanged lines": "⋯ $ unchanged lines" });

/**
 * How each side reads. Lines split on `\n` only, as in git, so a side must be
 * given its document as is.
 */
const sideBasics: Extension = [
  EditorState.lineSeparator.of("\n"),
  EditorState.readOnly.of(true),
  // Control bytes are text to git, so they're shown, not left invisible.
  highlightSpecialChars(),
  addedText,
  appColors,
  collapsedPhrase,
];

/** Whether a view folds unchanged lines into bars that expand on click, or shows the full file. */
export interface CollapseOption {
  collapse?: boolean;
}

/**
 * A read-only unified view of the editor's document against `old`, showing
 * git's `hunks` between them. The old lines in `drawn` are left for the
 * caller to draw.
 */
export function gitDiffView(old: string, hunks: readonly Hunk[], { collapse = false, drawn }: CollapseOption & { drawn?: DrawnOld } = {}): Extension {
  return [
    sideBasics,
    unifiedMergeView({
      original: Text.of(old.split("\n")),
      diffConfig: gitConfig(hunks, drawn),
      mergeControls: false,
      collapseUnchanged: collapse ? COLLAPSE : undefined,
    }),
  ];
}

/**
 * A read-only side-by-side view of `old` and `new`, lined up on git's
 * `hunks` between them. `extensions` are added to both sides,
 * `oldExtensions` to the old side only and `newExtensions` to the new.
 */
export function gitSplitView(
  diff: {
    old: string;
    new: string;
    hunks: readonly Hunk[];
    extensions?: Extension;
    oldExtensions?: Extension;
    newExtensions?: Extension;
    parent?: Element;
  } & CollapseOption,
): MergeView {
  const side = (doc: string, own: Extension = []) => ({ doc, extensions: [sideBasics, diff.extensions ?? [], own] });
  return new MergeView({
    a: side(diff.old, diff.oldExtensions),
    b: side(diff.new, diff.newExtensions),
    parent: diff.parent,
    diffConfig: gitConfig(diff.hunks),
    collapseUnchanged: diff.collapse ? COLLAPSE : undefined,
  });
}

/** Where each fold bar in `view` starts and ends, in order. A collapsed move also replaces lines, but has no widget. */
function folds(view: EditorView): { from: number; to: number }[] {
  return view.state.facet(EditorView.decorations).flatMap((set) => {
    const found: { from: number; to: number }[] = [];
    if (typeof set === "function") return found;
    for (const at = set.iter(); at.value; at.next()) {
      if (at.value.spec.block && at.value.spec.widget && at.to > at.from) found.push({ from: at.from, to: at.to });
    }
    return found;
  });
}

/**
 * Expands the bar that hides position `at` of `view`, if one does, in all of
 * the split view's `sides`, as clicking it would. Both sides fold the same
 * unchanged lines, so the bar has the same index on each.
 */
export function unfoldAt(view: EditorView, at: number, sides: readonly EditorView[]) {
  const index = folds(view).findIndex((fold) => fold.from <= at && at <= fold.to);
  if (index === -1) return;
  for (const side of sides) {
    const fold = folds(side)[index];
    if (fold) side.dispatch({ effects: uncollapseUnchanged.of(fold.from) });
  }
}
