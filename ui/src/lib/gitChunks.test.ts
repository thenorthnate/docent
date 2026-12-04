import { afterEach, describe, expect, it, onTestFinished } from "vitest";
import { getChunks, type Chunk } from "@codemirror/merge";
import { EditorState, type Text } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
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

    it("draws the gutter and fold bars in the app's theme colours, not CodeMirror's light ones", () => {
      // The app's dark theme, as style.css sets it.
      const root = document.documentElement.style;
      const dark = { "--background": "rgb(1, 1, 1)", "--muted": "rgb(2, 2, 2)", "--muted-foreground": "rgb(3, 3, 3)" };
      for (const [name, value] of Object.entries(dark)) root.setProperty(name, value);
      onTestFinished(() => Object.keys(dark).forEach((name) => root.removeProperty(name)));
      const doc = `${Array.from({ length: 20 }, (_, i) => i).join("\n")}\n`;
      const extensions = [lineNumbers(), gitDiffView(doc.replace("6", "x"), [hunk(7, 1, 7, 1)], { collapse: true })];
      view = new EditorView({ state: EditorState.create({ doc, extensions }), parent: document.body });

      const gutter = getComputedStyle(view.dom.querySelector(".cm-gutters")!);
      expect([gutter.backgroundColor, gutter.color, gutter.borderRightColor]).toEqual(["rgb(1, 1, 1)", "rgb(3, 3, 3)", "transparent"]);
      const bar = getComputedStyle(view.dom.querySelector(".cm-collapsedLines")!);
      expect([bar.backgroundColor, bar.color]).toEqual(["rgb(2, 2, 2)", "rgb(3, 3, 3)"]);
      expect(bar.backgroundImage).not.toContain("gradient");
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

describe("collapsing unchanged lines", () => {
  /** Lines `from`..`to` of a file, one number each. */
  const lines = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => `${from + i}`).join("\n");
  // 20 lines with line 10 changed: 9 unchanged lines before it and 10 after.
  const OLD = `${lines(1, 9)}\nold\n${lines(11, 20)}\n`;
  const NEW = `${lines(1, 9)}\nnew\n${lines(11, 20)}\n`;
  const HUNKS = [hunk(10, 1, 10, 1)];

  const bars = (dom: Element) => [...dom.querySelectorAll(".cm-collapsedLines")].map((bar) => bar.textContent);
  const shownLines = (dom: Element) => [...dom.querySelectorAll(".cm-line")].map((line) => line.textContent);

  describe("gitDiffView", () => {
    let view: EditorView | null = null;
    afterEach(() => view?.destroy());
    const show = (old: string, now: string, hunks: Hunk[], collapse: boolean) => {
      const state = EditorState.create({ doc: now, extensions: gitDiffView(old, hunks, { collapse }) });
      view = new EditorView({ state, parent: document.body });
      return view.dom;
    };

    it("folds unchanged runs into bars, keeping 3 lines around each change", () => {
      const dom = show(OLD, NEW, HUNKS, true);

      expect(bars(dom)).toEqual(["⋯ 6 unchanged lines", "⋯ 8 unchanged lines"]);
      expect(shownLines(dom)).toEqual(["7", "8", "9", "new", "11", "12", "13"]);
    });

    it("never folds fewer than 4 lines", () => {
      const dom = show(`${lines(1, 6)}\nold\n`, `${lines(1, 6)}\nnew\n`, [hunk(7, 1, 7, 1)], true);

      expect(bars(dom)).toEqual([]);
      expect(shownLines(dom)).toEqual(["1", "2", "3", "4", "5", "6", "new", ""]);
    });

    it("expands a bar's lines when it's clicked", () => {
      const dom = show(OLD, NEW, HUNKS, true);

      (dom.querySelector(".cm-collapsedLines") as HTMLElement).click();

      expect(bars(dom)).toEqual(["⋯ 8 unchanged lines"]);
      expect(shownLines(dom).slice(0, 3)).toEqual(["1", "2", "3"]);
    });

    it("shows the full file when not collapsing", () => {
      const dom = show(OLD, NEW, HUNKS, false);

      expect(bars(dom)).toEqual([]);
      expect(shownLines(dom)).toHaveLength(21);
    });
  });

  describe("gitSplitView", () => {
    let view: ReturnType<typeof gitSplitView> | null = null;
    afterEach(() => view?.destroy());
    const show = (collapse: boolean) => {
      view = gitSplitView({ old: OLD, new: NEW, hunks: HUNKS, collapse, parent: document.body });
      return view;
    };

    it("folds the same runs on both sides", () => {
      const { a, b } = show(true);

      expect([bars(a.dom), bars(b.dom)]).toEqual([
        ["⋯ 6 unchanged lines", "⋯ 8 unchanged lines"],
        ["⋯ 6 unchanged lines", "⋯ 8 unchanged lines"],
      ]);
    });

    it("expands a bar on both sides when it's clicked", () => {
      const { a, b } = show(true);

      (b.dom.querySelector(".cm-collapsedLines") as HTMLElement).click();

      expect([bars(a.dom), bars(b.dom)]).toEqual([["⋯ 8 unchanged lines"], ["⋯ 8 unchanged lines"]]);
    });

    it("folds around a pure insertion at the start and a pure deletion at the end, from git's hunks", () => {
      const cases = [
        { old: `${lines(1, 20)}\n`, now: `new\n${lines(1, 20)}\n`, hunks: [hunk(0, 0, 1, 1)], fold: "⋯ 18 unchanged lines" },
        { old: `${lines(1, 20)}\nold\n`, now: `${lines(1, 20)}\n`, hunks: [hunk(21, 1, 20, 0)], fold: "⋯ 17 unchanged lines" },
      ];
      for (const { old, now, hunks, fold } of cases) {
        view = gitSplitView({ old, new: now, hunks, collapse: true, parent: document.body });

        expect([bars(view.a.dom), bars(view.b.dom)]).toEqual([[fold], [fold]]);
        view.destroy();
        view = null;
      }
    });

    it("shows the full file when not collapsing", () => {
      const { a, b } = show(false);

      expect([bars(a.dom), bars(b.dom)]).toEqual([[], []]);
    });
  });
});
