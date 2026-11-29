import { afterEach, describe, expect, it } from "vitest";
import { getChunks, type Chunk } from "@codemirror/merge";
import { EditorState, type Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { gitDiffView, gitSplitView } from "@/lib/gitChunks";
import type { Hunk } from "@/lib/review";

/** `chunks` between `a` and `b` in git's own terms. */
function asHunks(a: Text, b: Text, chunks: readonly Chunk[]): Hunk[] {
  const side = (doc: Text, from: number, to: number) => {
    const start = doc.lineAt(from).number;
    return to === from ? [start - 1, 0] : [start, doc.lineAt(to - 1).number - start + 1];
  };
  return chunks.map((chunk) => {
    const [old_start, old_lines] = side(a, chunk.fromA, chunk.toA);
    const [new_start, new_lines] = side(b, chunk.fromB, chunk.toB);
    return { old_start, old_lines, new_start, new_lines };
  });
}

/** The hunks the unified view shows for `old` → `now`, given git's `hunks`. */
function unifiedHunks(old: string, now: string, hunks: Hunk[]): Hunk[] {
  const state = EditorState.create({ doc: now, extensions: gitDiffView(old, hunks) });
  const a = EditorState.create({ doc: old, extensions: EditorState.lineSeparator.of("\n") }).doc;
  return asHunks(a, state.doc, getChunks(state)!.chunks);
}

/** The hunks the split view lines its two sides up on, given git's `hunks`. */
function splitHunks(old: string, now: string, hunks: Hunk[]): Hunk[] {
  const view = gitSplitView({ old, new: now, hunks });
  try {
    expect([view.a.state.doc.toString(), view.b.state.doc.toString()]).toEqual([old, now]);
    return asHunks(view.a.state.doc, view.b.state.doc, view.chunks);
  } finally {
    view.destroy();
  }
}

const hunk = (old_start: number, old_lines: number, new_start: number, new_lines: number): Hunk => ({
  old_start,
  old_lines,
  new_start,
  new_lines,
});

describe.each([
  { name: "gitDiffView", shownHunks: unifiedHunks },
  { name: "gitSplitView", shownHunks: splitHunks },
])("$name", ({ shownHunks }) => {
  // The M0 spike's cases, with git's own `diff -U0` hunks for them.
  it("keeps a pure deletion next to a blank line where git put it", () => {
    const hunks = [hunk(2, 2, 1, 0), hunk(8, 1, 6, 1), hunk(10, 1, 8, 1)];

    const shown = shownHunks("x\nfoo\n\nfoo\nbar\n\n}\nkeep\n}\nlast\n", "x\nfoo\nbar\n\n}\nnew\n}\nLAST\n", hunks);

    expect(shown).toEqual(hunks);
  });

  it("keeps two hunks one unchanged line apart separate", () => {
    const hunks = [hunk(1, 1, 1, 1), hunk(3, 1, 3, 1)];

    expect(shownHunks("a\n\nc\n", "A\n\nC\n", hunks)).toEqual(hunks);
    expect(shownHunks("a\n}\nc\n", "A\n}\nC\n", hunks)).toEqual(hunks);
  });

  it("shows whole added and deleted files, and files without a final newline", () => {
    expect(shownHunks("", "one\ntwo", [hunk(0, 0, 1, 2)])).toEqual([hunk(0, 0, 1, 2)]);
    expect(shownHunks("a\nb\n", "", [hunk(1, 2, 0, 0)])).toEqual([hunk(1, 2, 0, 0)]);
    expect(shownHunks("a\nb", "a\nc", [hunk(2, 1, 2, 1)])).toEqual([hunk(2, 1, 2, 1)]);
  });

  it("counts lines as git does: a lone carriage return doesn't end one", () => {
    const hunks = [hunk(2, 1, 2, 1)];

    expect(shownHunks("a\rb\nc\n", "a\rb\nC\n", hunks)).toEqual(hunks);
  });
});

describe("gitDiffView", () => {
  describe("look", () => {
    let view: EditorView | null = null;
    afterEach(() => view?.destroy());

    it("highlights added text with a plain fill, not an underline", () => {
      const state = EditorState.create({ doc: "new text\n", extensions: gitDiffView("old text\n", [hunk(1, 1, 1, 1)]) });
      view = new EditorView({ state, parent: document.body });

      const style = getComputedStyle(view.dom.querySelector(".cm-changedText")!);
      expect(style.backgroundImage + style.background).not.toContain("gradient");
      expect(style.backgroundColor).not.toBe("");
    });

    it("shows control bytes, which git counts as text, instead of hiding them", () => {
      const state = EditorState.create({ doc: "\x01\x01\n", extensions: gitDiffView("", [hunk(0, 0, 1, 1)]) });
      view = new EditorView({ state, parent: document.body });

      expect(view.dom.querySelectorAll(".cm-specialChar")).toHaveLength(2);
    });
  });
});

describe("gitSplitView", () => {
  it("shows the two sides side by side, read-only, with added text filled", () => {
    const view = gitSplitView({ old: "old text\n", new: "new text\n", hunks: [hunk(1, 1, 1, 1)], parent: document.body });
    try {
      expect(view.dom.querySelectorAll(".cm-editor")).toHaveLength(2);
      expect([view.a.state.readOnly, view.b.state.readOnly]).toEqual([true, true]);
      const added = getComputedStyle(view.b.dom.querySelector(".cm-changedText")!);
      expect(added.backgroundImage + added.background).not.toContain("gradient");
    } finally {
      view.destroy();
    }
  });
});
