import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, FileDiff, Hunk, MovedBlock, ReviewThread } from "@/lib/review";
import { COLLAPSE_UNCHANGED_KEY, DIFF_LAYOUT_KEY, IGNORE_WHITESPACE_KEY } from "@/stores/diffView";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);

const file = (path: string, blob: string): ChangedFile => ({
  path,
  old_path: null,
  status: "modified",
  lines: { added: 3, deleted: 3 },
  old_blob: blob.repeat(40),
  new_blob: `${blob}f`.repeat(20),
});
const hunk = (old_start: number, old_lines: number, new_start: number, new_lines: number): Hunk => ({ old_start, old_lines, new_start, new_lines });

// `within` moves down a.ts as it is; `total` moves from c.ts to b.ts with a line edited.
const WITHIN = 'function within() {\n  return "still in a.ts";\n}\n';
const total = (n: number) => `export function total() {\n  return addEverythingUp(${n});\n}\n`;
const FILES = [file("src/a.ts", "1"), file("src/b.ts", "2"), file("src/c.ts", "3")];
const DIFFS: Record<string, FileDiff> = {
  [FILES[0].new_blob!]: { kind: "text", old: `// top\n${WITHIN}// mid\n// end\n`, new: `// top\n// mid\n// end\n${WITHIN}`, hunks: [hunk(2, 3, 1, 0), hunk(6, 0, 4, 3)] },
  [FILES[1].new_blob!]: { kind: "text", old: "// b\n", new: `// b\n${total(2)}`, hunks: [hunk(1, 0, 2, 3)] },
  [FILES[2].new_blob!]: { kind: "text", old: `// c\n// c2\n${total(1)}`, new: "// c\n// c2\n", hunks: [hunk(3, 3, 2, 0)] },
};
const MOVES: MovedBlock[] = [
  { old: { path: "src/a.ts", start: 2, lines: 3 }, new: { path: "src/a.ts", start: 4, lines: 3 }, kind: "exact" },
  { old: { path: "src/c.ts", start: 3, lines: 3 }, new: { path: "src/b.ts", start: 2, lines: 3 }, kind: "with_changes" },
];

type Answers = { moves?: () => unknown; diff?: (newBlob: string) => unknown; threads?: () => unknown };

/** The app at a PR in split view, over a fake core that finds `MOVES`. */
async function mountApp({ moves = () => MOVES, diff = (blob) => DIFFS[blob], threads = () => ({ head_sha: HEAD, threads: [], truncated: false }) }: Answers = {}) {
  mockIPC((cmd, args) => {
    switch (cmd) {
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: HEAD };
      case "pull_overview":
        return { title: "Fix", author: "mona", body: null, base_sha: BASE, ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "changed_files":
        return FILES;
      case "file_diff":
        return diff((args as { blobs: { new_blob: string } }).blobs.new_blob);
      case "moved_blocks":
        return moves();
      case "review_threads":
        return threads();
      case "pull_trust":
        return { trusted: true, head_repo: "same" };
      case "list_watched_repos":
      case "viewed_files":
      case "reanchor_drafts":
        return [];
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  if (localStorage.getItem(DIFF_LAYOUT_KEY) === null) localStorage.setItem(DIFF_LAYOUT_KEY, "split");
  const router = createAppRouter(createMemoryHistory());
  await router.push("/review/github.com/octocat/Hello-World/1347");
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  const select = async (index: number) => {
    await wrapper.get("[data-testid=drawer]").findAll("button[title]")[index].trigger("click");
    await flushPromises();
  };
  const viewer = () => wrapper.get("[data-testid=diff-viewer]");
  /** The lines on one side of the split view, and the headers between them. */
  const side = (name: "a" | "b") =>
    viewer()
      .findAll(`.cm-merge-${name} .cm-line, .cm-merge-${name} [data-testid=move-jump]`)
      .map((row) => row.text());
  /** The arrow of the first moved block on one side of the split view. */
  const arrow = (name: "a" | "b") => viewer().get(`.cm-merge-${name} [data-testid=move-toggle]`);
  return { wrapper, select, viewer, side, arrow };
}

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  localStorage.clear();
});

describe("moved blocks in split view", () => {
  it("puts a header above each end of a block, naming the other end", async () => {
    const { select, side, arrow } = await mountApp();

    await select(0);
    await arrow("a").trigger("click");
    await arrow("b").trigger("click");

    expect(side("a")).toEqual(["// top", "Moved to src/a.ts:4", "function within() {", 'return "still in a.ts";', "}", "// mid", "// end", ""]);
    expect(side("b")).toEqual(["// top", "// mid", "// end", "Moved from src/a.ts:2", "function within() {", 'return "still in a.ts";', "}", ""]);
  });

  it("adds the headers to the diff already shown when the moves are found later", async () => {
    let found: (moves: MovedBlock[]) => void = () => {};
    const { select, side, viewer } = await mountApp({ moves: () => new Promise((resolve) => (found = resolve)) });
    await select(0);
    expect(viewer().find("[data-testid=move-jump]").exists()).toBe(false);
    const editor = viewer().get(".cm-mergeView").element;

    found(MOVES);
    await flushPromises();

    expect(side("a")[1]).toBe("Moved to src/a.ts:4");
    expect(side("b")[3]).toBe("Moved from src/a.ts:2");
    expect(viewer().get(".cm-mergeView").element).toBe(editor);
  });

  it("tints the block's own lines", async () => {
    const { select, viewer, arrow } = await mountApp();

    await select(0);
    await arrow("a").trigger("click");
    await arrow("b").trigger("click");

    const tinted = (name: string) => viewer().findAll(`.cm-merge-${name} .cm-moved-line`).map((line) => line.text());
    expect(tinted("a")).toEqual(["function within() {", 'return "still in a.ts";', "}"]);
    expect(tinted("b")).toEqual(["function within() {", 'return "still in a.ts";', "}"]);
  });

  it("skips a block whose lines the file doesn't have", async () => {
    const beyond: MovedBlock = { old: { path: "src/a.ts", start: 6, lines: 40 }, new: { path: "src/a.ts", start: 90, lines: 40 }, kind: "exact" };
    const { select, side } = await mountApp({ moves: () => [beyond] });

    await select(0);

    expect(side("a")).toHaveLength(7);
    expect(side("b")).toHaveLength(7);
  });

  it("leaves out an end on lines the shown diff counts as unchanged, as when ignoring whitespace", async () => {
    const shown = DIFFS[FILES[0].new_blob!] as Extract<FileDiff, { kind: "text" }>;
    const { select, viewer } = await mountApp({ diff: () => ({ ...shown, hunks: [shown.hunks[0]] }) });

    await select(0);

    expect(viewer().findAll("[data-testid=move-jump]").map((header) => header.text())).toEqual(["Moved to src/a.ts:4"]);
    expect(viewer().find(".cm-merge-b .cm-moved-line").exists()).toBe(false);
  });

  it("says when moved code couldn't be found, and still shows the diff", async () => {
    const { select, viewer, side } = await mountApp({
      moves: () => {
        throw { kind: "worktree_missing", message: "Reopen the PR." };
      },
    });

    await select(0);

    expect(viewer().get("[data-testid=moves-error]").text()).toBe("Couldn't look for moved code. Reopen the PR.");
    expect(side("a")).toHaveLength(7);
  });

  describe("collapsing", () => {
    const thread = (side: "left" | "right", line: number): ReviewThread => ({
      reply_to: null,
      path: "src/a.ts",
      side,
      line,
      start_line: null,
      original_line: line,
      subject: "line",
      resolved: false,
      diff_hunk: "",
      comments: [{ author: "mona", body: "Why here?", at: "2026-12-01T00:00:00Z" }],
    });
    const FILLER = "// filler\n".repeat(12);

    it("starts an exact move collapsed, and expands and collapses each end from its arrow", async () => {
      const { select, side, arrow, viewer } = await mountApp();
      await select(0);
      const editor = viewer().get(".cm-mergeView").element;

      expect(side("a")).toEqual(["// top", "Moved to src/a.ts:4", "// mid", "// end", ""]);
      expect(side("b")).toEqual(["// top", "// mid", "// end", "Moved from src/a.ts:2", ""]);
      const button = arrow("a");
      expect(button.attributes()).toMatchObject({ "aria-expanded": "false", "aria-label": "Show 3 moved lines" });

      await button.trigger("click");
      expect(side("a")).toEqual(["// top", "Moved to src/a.ts:4", "function within() {", 'return "still in a.ts";', "}", "// mid", "// end", ""]);
      expect(side("b")).toHaveLength(5);
      // The same button, so it keeps the keyboard focus.
      expect(arrow("a").element).toBe(button.element);
      expect(button.attributes()).toMatchObject({ "aria-expanded": "true", "aria-label": "Hide 3 moved lines" });

      await button.trigger("click");
      expect(side("a")).toHaveLength(5);
      expect(viewer().get(".cm-mergeView").element).toBe(editor);
    });

    it("starts a move with changes expanded, and keeps what changed in view when collapsed", async () => {
      const { select, side, arrow, viewer } = await mountApp();

      await select(1);
      expect(side("b")).toContain("export function total() {");
      await arrow("b").trigger("click");

      expect(side("b")).toEqual(["// b", "Moved with changes from src/c.ts:3", ""]);
      expect(viewer().findAll("[data-testid=move-diff-line]")).toHaveLength(2);
    });

    it("keeps an expanded block expanded, its lines wrapping too, when wrapping is turned on", async () => {
      const { select, viewer, side, arrow } = await mountApp();
      await select(0);
      await arrow("a").trigger("click");
      const before = side("a");
      expect(before).toContain("function within() {");

      await viewer().get("[data-testid=diff-wrap-lines]").setValue(true);

      expect(side("a")).toEqual(before);
      expect(viewer().findAll(".cm-merge-a .cm-lineWrapping .cm-moved-line")).toHaveLength(3);
      expect(side("b")).toHaveLength(5);
    });

    it("remembers an expanded end when another file is shown", async () => {
      const { select, side, arrow } = await mountApp();
      await select(0);
      await arrow("a").trigger("click");

      await select(1);
      await select(0);

      expect(side("a")).toContain("function within() {");
      expect(side("b")).not.toContain("function within() {");
    });

    it.each(["true", "false"])("is separate from collapsing unchanged lines (%s)", async (collapse) => {
      localStorage.setItem(COLLAPSE_UNCHANGED_KEY, collapse);
      const diff: FileDiff = { kind: "text", old: `${WITHIN}${FILLER}`, new: `${FILLER}${WITHIN}`, hunks: [hunk(1, 3, 0, 0), hunk(15, 0, 13, 3)] };
      const move: MovedBlock = { old: { path: "src/a.ts", start: 1, lines: 3 }, new: { path: "src/a.ts", start: 13, lines: 3 }, kind: "exact" };
      const folds = collapse === "true" ? 2 : 0;
      const { select, side, arrow, viewer } = await mountApp({ moves: () => [move], diff: () => diff });

      await select(0);
      expect(side("a")).not.toContain("function within() {");
      expect(viewer().findAll(".cm-collapsedLines")).toHaveLength(folds);
      const before = side("a").length;

      await arrow("a").trigger("click");
      expect(side("a")).toHaveLength(before + 3);
      expect(viewer().findAll(".cm-collapsedLines")).toHaveLength(folds);
    });

    it("hides only the lines the shown diff changes, so the sides stay in line when ignoring whitespace", async () => {
      const shown = DIFFS[FILES[0].new_blob!] as Extract<FileDiff, { kind: "text" }>;
      const { select, side, arrow } = await mountApp({ diff: () => ({ ...shown, hunks: [hunk(2, 2, 1, 0), shown.hunks[1]] }) });

      await select(0);

      expect(side("a")).toEqual(["// top", "Moved to src/a.ts:4", "}", "// mid", "// end", ""]);
      expect(arrow("a").attributes("aria-label")).toBe("Show 2 moved lines");
    });

    it("starts an end with a review thread on its lines expanded, so the thread isn't hidden", async () => {
      const { select, side, viewer } = await mountApp({ threads: () => ({ head_sha: HEAD, threads: [thread("right", 5)], truncated: false }) });

      await select(0);

      expect(side("b")).toContain("function within() {");
      expect(viewer().find(".cm-merge-b .cm-review-thread").exists()).toBe(true);
      expect(side("a")).not.toContain("function within() {");
    });
  });

  describe("jumping to the other end", () => {
    const landed = (root: Awaited<ReturnType<typeof mountApp>>["viewer"]) =>
      root()
        .findAll(".cm-jump-line")
        .map((line) => [line.element.closest(".cm-merge-a") ? "a" : "b", line.text()]);

    it("goes to the other side of the same file, and back", async () => {
      const { select, viewer } = await mountApp();
      await select(0);
      const editor = viewer().get(".cm-mergeView").element;

      await viewer().get(".cm-merge-a [data-testid=move-jump]").trigger("click");
      await flushPromises();
      expect(landed(viewer)).toEqual([["b", "function within() {"]]);

      await viewer().get(".cm-merge-b [data-testid=move-jump]").trigger("click");
      await flushPromises();
      expect(landed(viewer)).toEqual([["a", "function within() {"]]);
      expect(viewer().get(".cm-mergeView").element).toBe(editor);
    });

    it("opens the other file at the block, and back", async () => {
      const { wrapper, select, viewer } = await mountApp();
      const shown = () => wrapper.get("[data-testid=drawer] button[aria-current=true] [data-testid=file-name]").text();
      await select(1);

      await viewer().get("[data-testid=move-jump]").trigger("click");
      await flushPromises();
      expect(shown()).toBe("c.ts");
      expect(landed(viewer)).toEqual([["a", "export function total() {"]]);

      await viewer().get("[data-testid=move-jump]").trigger("click");
      await flushPromises();
      expect(shown()).toBe("b.ts");
      expect(landed(viewer)).toEqual([["b", "export function total() {"]]);
    });

    it("stays where it landed when the threads load later", async () => {
      let loaded: (threads: unknown) => void = () => {};
      const { select, viewer } = await mountApp({ threads: () => new Promise((resolve) => (loaded = resolve)) });
      await select(0);
      await viewer().get(".cm-merge-a [data-testid=move-jump]").trigger("click");
      await flushPromises();

      loaded({ head_sha: HEAD, threads: [], truncated: false });
      await flushPromises();

      expect(landed(viewer)).toEqual([["b", "function within() {"]]);
    });

    it("unfolds the lines it lands on, on both sides", async () => {
      // b.ts's block was copied from c.ts, where ignoring whitespace leaves it unchanged, so folded.
      localStorage.setItem(IGNORE_WHITESPACE_KEY, "true");
      const filler = "// filler\n".repeat(8);
      const unchanged: FileDiff = { kind: "text", old: `${filler}${total(1)}${filler}`, new: `${filler}${total(1)}${filler}`, hunks: [] };
      const move: MovedBlock = { ...MOVES[1], old: { path: "src/c.ts", start: 9, lines: 3 } };
      const { select, viewer } = await mountApp({ moves: () => [move], diff: (blob) => (blob === FILES[2].new_blob ? unchanged : DIFFS[blob]) });
      await select(1);

      await viewer().get("[data-testid=move-jump]").trigger("click");
      await flushPromises();

      expect(landed(viewer)).toEqual([["a", "export function total() {"]]);
      expect(viewer().findAll(".cm-collapsedLines")).toHaveLength(0);
    });

    it("expands a collapsed end it lands on, and only that one", async () => {
      const { select, side, arrow, viewer } = await mountApp();
      await select(0);

      await viewer().get(".cm-merge-a [data-testid=move-jump]").trigger("click");
      await flushPromises();

      expect(side("b")).toContain("function within() {");
      expect(arrow("b").attributes("aria-expanded")).toBe("true");
      expect(side("a")).not.toContain("function within() {");
    });

    it("unfolds the same lines on both sides below a collapsed move", async () => {
      localStorage.setItem(IGNORE_WHITESPACE_KEY, "true");
      const rest = `${"// filler\n".repeat(8)}${total(1)}${"// filler\n".repeat(8)}`;
      const shown: FileDiff = { kind: "text", old: `${WITHIN}${rest}`, new: rest, hunks: [hunk(1, 3, 0, 0)] };
      const left: MovedBlock = { old: { path: "src/c.ts", start: 1, lines: 3 }, new: MOVES[0].new, kind: "exact" };
      const unchanged: MovedBlock = { ...MOVES[1], old: { path: "src/c.ts", start: 12, lines: 3 } };
      const { select, viewer } = await mountApp({ moves: () => [left, unchanged], diff: (blob) => (blob === FILES[2].new_blob ? shown : DIFFS[blob]) });
      await select(1);

      await viewer().get("[data-testid=move-jump]").trigger("click");
      await flushPromises();

      expect(landed(viewer)).toEqual([["a", "export function total() {"]]);
      expect(viewer().findAll(".cm-collapsedLines")).toHaveLength(0);
    });

    it("is forgotten when another file is picked before the jump lands", async () => {
      let hold = false;
      const { select, viewer } = await mountApp({ diff: (blob) => (hold ? new Promise(() => {}) : DIFFS[blob]) });
      await select(1);

      hold = true;
      await viewer().get("[data-testid=move-jump]").trigger("click");
      hold = false;
      await select(0);
      await select(2);

      expect(viewer().find(".cm-merge-a").exists()).toBe(true);
      expect(landed(viewer)).toEqual([]);
    });
  });

  describe("moved with changes", () => {
    const inner = (root: Awaited<ReturnType<typeof mountApp>>["viewer"]) => root().find("[data-testid=move-diff]");
    const rows = (root: Awaited<ReturnType<typeof mountApp>>["viewer"]) =>
      root()
        .findAll("[data-testid=move-diff-line]")
        .map((row) => row.findAll("span").map((cell) => cell.element.textContent));

    it("shows what changed under the header where the block arrived, with the other file's lines", async () => {
      const { select, viewer } = await mountApp();

      await select(1);

      expect(viewer().get("[data-testid=move-jump]").text()).toBe("Moved with changes from src/c.ts:3");
      expect(rows(viewer)).toEqual([
        ["4", "−", "  return addEverythingUp(1);"],
        ["3", "+", "  return addEverythingUp(2);"],
      ]);
    });

    it("leaves the inner diff out where the block left, and for an exact move", async () => {
      const { select, viewer } = await mountApp();

      await select(2);
      expect(viewer().get("[data-testid=move-jump]").text()).toBe("Moved with changes to src/b.ts:2");
      expect(inner(viewer).exists()).toBe(false);

      await select(0);
      expect(inner(viewer).exists()).toBe(false);
    });

    it("says when only whitespace changed", async () => {
      const indented = total(1).replace(/^(?=.)/gm, "  ");
      const diff = { ...DIFFS[FILES[1].new_blob!], new: `// b\n${indented}` };
      const { select, viewer } = await mountApp({ diff: (blob) => (blob === FILES[1].new_blob ? diff : DIFFS[blob]) });

      await select(1);

      expect(inner(viewer).text()).toBe("Only whitespace changed.");
    });

    it("reads a block moved within a file from the diff already shown", async () => {
      const asked: string[] = [];
      const here = { kind: "text", old: `${total(1)}// b\n// b2\n`, new: `// b\n// b2\n${total(2)}`, hunks: [hunk(1, 3, 0, 0), hunk(5, 0, 3, 3)] };
      const move: MovedBlock = { old: { path: "src/b.ts", start: 1, lines: 3 }, new: { path: "src/b.ts", start: 3, lines: 3 }, kind: "with_changes" };
      const { select, viewer } = await mountApp({
        moves: () => [move],
        diff: (blob) => {
          asked.push(blob);
          return here;
        },
      });

      await select(1);

      expect(rows(viewer).map(([number]) => number)).toEqual(["2", "4"]);
      expect(asked).toEqual([FILES[1].new_blob]);
    });

    it("says when the other file can't be read, and still jumps", async () => {
      const { select, viewer } = await mountApp({
        diff: (blob) => {
          if (blob === FILES[2].new_blob) throw { kind: "worktree_missing", message: "Reopen the PR." };
          return DIFFS[blob];
        },
      });

      await select(1);

      expect(inner(viewer).text()).toBe("Couldn't show what changed. Reopen the PR.");
      expect(viewer().find("[data-testid=move-jump]").exists()).toBe(true);
    });
  });
});

describe("moved blocks in unified view", () => {
  // `within` leaves from between two deleted lines, `// x` and `// y`, and arrives further down.
  const MIDDLE: FileDiff = {
    kind: "text",
    old: `// top\n// x\n${WITHIN}// y\n// end\n`,
    new: `// top\n// z\n// end\n${WITHIN}`,
    hunks: [hunk(2, 5, 2, 1), hunk(7, 0, 4, 3)],
  };
  const AWAY: MovedBlock = { old: { path: "src/a.ts", start: 3, lines: 3 }, new: { path: "src/a.ts", start: 4, lines: 3 }, kind: "exact" };

  /** The app in unified view. */
  async function mountUnified(answers: Answers = {}) {
    localStorage.setItem(DIFF_LAYOUT_KEY, "unified");
    const app = await mountApp(answers);
    /** Every row in order: lines, deleted lines and headers. */
    const rows = () =>
      app
        .viewer()
        .findAll(".cm-line, .cm-deletedLine, [data-testid=move-jump]")
        .map((row) => row.text());
    const arrows = () => app.viewer().findAll("[data-testid=move-toggle]");
    const landed = () =>
      app
        .viewer()
        .findAll(".cm-jump-line, .cm-jump-widget")
        .map((row) => row.find("[data-testid=move-jump]").exists() ? row.get("[data-testid=move-jump]").text() : row.text());
    return { ...app, rows, arrows, landed };
  }
  const middle = { moves: () => [AWAY], diff: () => MIDDLE };

  it("puts the header where a block left among the deleted lines, collapsed, and its lines in place when expanded", async () => {
    const { select, rows, arrows, viewer } = await mountUnified(middle);
    await select(0);
    const editor = viewer().get(".cm-editor").element;

    expect(rows()).toEqual(["// top", "// x", "Moved to src/a.ts:4", "// y", "// z", "// end", "Moved from src/a.ts:3", ""]);
    expect(arrows()[0].attributes()).toMatchObject({ "aria-expanded": "false", "aria-label": "Show 3 moved lines" });

    await arrows()[0].trigger("click");
    expect(rows()).toEqual(["// top", "// x", "Moved to src/a.ts:4", "function within() {", 'return "still in a.ts";', "}", "// y", "// z", "// end", "Moved from src/a.ts:3", ""]);
    expect(viewer().findAll(".cm-deletedLine.cm-moved-line").map((line) => line.text())).toEqual(["function within() {", 'return "still in a.ts";', "}"]);

    await arrows()[1].trigger("click");
    expect(rows().slice(-5)).toEqual(["Moved from src/a.ts:3", "function within() {", 'return "still in a.ts";', "}", ""]);
    expect(viewer().get(".cm-editor").element).toBe(editor);
  });

  it("highlights the changed words of the other deleted lines against the added ones", async () => {
    const { select, viewer } = await mountUnified(middle);
    await select(0);

    // `// x` became `// z`, and `// y` went.
    expect(viewer().findAll(".cm-deletedText").map((text) => text.text())).toEqual(["x", "// y"]);
    expect(viewer().findAll(".cm-changedText").map((text) => text.text())).toEqual(["z"]);
  });

  it("marks the drawn deleted lines in the change gutter", async () => {
    const { select, viewer } = await mountUnified(middle);
    await select(0);

    // `// x` and `// y`; the moved lines are tinted instead.
    expect(viewer().findAll(".cm-changeGutter .cm-drawnDeletedGutter")).toHaveLength(2);
  });

  it("starts a move with changes expanded at both ends, with what changed where it arrived", async () => {
    const { select, rows, arrows, viewer } = await mountUnified();

    await select(2);
    expect(rows()).toEqual(["// c", "// c2", "Moved with changes to src/b.ts:2", "export function total() {", "return addEverythingUp(1);", "}", ""]);
    await arrows()[0].trigger("click");
    expect(rows()).toEqual(["// c", "// c2", "Moved with changes to src/b.ts:2", ""]);

    await select(1);
    expect(rows()).toEqual(["// b", "Moved with changes from src/c.ts:3", "export function total() {", "return addEverythingUp(2);", "}", ""]);
    expect(viewer().findAll("[data-testid=move-diff-line]")).toHaveLength(2);
  });

  it("adds the headers to the diff already shown when the moves are found later", async () => {
    let found: (moves: unknown) => void = () => {};
    const { select, rows } = await mountUnified({ moves: () => new Promise((resolve) => (found = resolve)), diff: () => MIDDLE });
    await select(0);
    expect(rows()).toContain("function within() {");

    found([AWAY]);
    await flushPromises();

    expect(rows()).toEqual(["// top", "// x", "Moved to src/a.ts:4", "// y", "// z", "// end", "Moved from src/a.ts:3", ""]);
  });

  it("keeps the editor when the moves found leave nothing from the shown file", async () => {
    let found: (moves: unknown) => void = () => {};
    const { select, viewer } = await mountUnified({ moves: () => new Promise((resolve) => (found = resolve)) });
    await select(1);
    const editor = viewer().get(".cm-editor").element;

    found([]);
    await flushPromises();

    expect(viewer().get(".cm-editor").element).toBe(editor);
  });

  it.each(["true", "false"])("is separate from collapsing unchanged lines (%s)", async (collapse) => {
    localStorage.setItem(COLLAPSE_UNCHANGED_KEY, collapse);
    const filler = "// filler\n".repeat(12);
    const diff: FileDiff = { kind: "text", old: `${WITHIN}${filler}`, new: `${filler}${WITHIN}`, hunks: [hunk(1, 3, 0, 0), hunk(15, 0, 13, 3)] };
    const move: MovedBlock = { old: { path: "src/a.ts", start: 1, lines: 3 }, new: { path: "src/a.ts", start: 13, lines: 3 }, kind: "exact" };
    const { select, rows, arrows, viewer } = await mountUnified({ moves: () => [move], diff: () => diff });

    await select(0);
    expect(rows()).not.toContain("function within() {");
    expect(viewer().findAll(".cm-collapsedLines")).toHaveLength(collapse === "true" ? 1 : 0);
    const before = rows().length;

    await arrows()[0].trigger("click");
    expect(rows()).toHaveLength(before + 3);
    expect(viewer().findAll(".cm-collapsedLines")).toHaveLength(collapse === "true" ? 1 : 0);
  });

  it("jumps from one end to the other and back", async () => {
    const { select, landed, viewer } = await mountUnified(middle);
    await select(0);

    await viewer().findAll("[data-testid=move-jump]")[0].trigger("click");
    await flushPromises();
    expect(landed()).toEqual(["function within() {"]);

    await viewer().findAll("[data-testid=move-jump]")[1].trigger("click");
    await flushPromises();
    expect(landed()).toEqual(["Moved to src/a.ts:4"]);
    expect(viewer().findAll(".cm-deletedLine.cm-moved-line")).toHaveLength(3);
  });

  it("says when moved code couldn't be found", async () => {
    const { select, viewer } = await mountUnified({
      moves: () => {
        throw { kind: "worktree_missing", message: "Reopen the PR." };
      },
    });

    await select(0);

    expect(viewer().get("[data-testid=moves-error]").text()).toBe("Couldn't look for moved code. Reopen the PR.");
  });
});
