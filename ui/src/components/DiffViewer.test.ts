import { afterEach, describe, expect, it, vi } from "vitest";
import { type DOMWrapper, enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, FileDiff } from "@/lib/review";
import { COLLAPSE_UNCHANGED_KEY, DIFF_LAYOUT_KEY, IGNORE_WHITESPACE_KEY, WRAP_LINES_KEY } from "@/stores/diffView";
import { useReviewStore } from "@/stores/review";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const PR_PATH = "/review/github.com/octocat/Hello-World/1347";
const RANGE = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347, base_sha: BASE, head_sha: HEAD };

const file = (path: string, old_blob: string | null, new_blob: string | null): ChangedFile => ({
  path,
  old_path: null,
  status: "modified",
  lines: { added: 1, deleted: 1 },
  old_blob,
  new_blob,
});

// Two names that aren't UTF-8 and look the same once their bad bytes are replaced, a submodule, a pure rename, then code.
const FILES = [
  file("bad\u{fffd}.txt", "1".repeat(40), "2".repeat(40)),
  file("bad\u{fffd}.txt", null, "3".repeat(40)),
  file("vendored-lib", null, null),
  file("z.txt", "4".repeat(40), "4".repeat(40)),
  file("zone.ts", "5".repeat(40), "6".repeat(40)),
];

const TEXT: FileDiff = {
  kind: "text",
  old: "keep\nold line\nend\n",
  new: "keep\nnew line\nend\n",
  hunks: [{ old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 }],
};

const CODE: FileDiff = {
  kind: "text",
  old: "// keep\nlet old = 1;\nexport {};\n",
  new: "// keep\nconst fresh = 2;\nexport {};\n",
  hunks: [{ old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 }],
};

type Args = Record<string, unknown>;

/** The app at the PR, over a fake core whose `file_diff` runs `diff`. */
async function mountApp(diff: (args: Args) => unknown) {
  const asked: Args[] = [];
  const viewed: Args[] = [];
  mockIPC((cmd, args) => {
    switch (cmd) {
      case "list_watched_repos":
        return [];
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: HEAD };
      case "pull_overview":
        return { title: "Fix", author: "mona", body: null, base_sha: BASE, ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "changed_files":
        return FILES.map((f) => ({ ...f }));
      case "file_diff":
        asked.push(args as Args);
        return diff(args as Args);
      case "viewed_files":
        return [];
      case "set_file_viewed":
        viewed.push(args as Args);
        return null;
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push(PR_PATH);
  await router.isReady();
  const pinia = createPinia();
  const wrapper = mount(App, { global: { plugins: [pinia, router] }, attachTo: document.body });
  await flushPromises();
  const select = async (index: number) => {
    await wrapper.get("[data-testid=drawer]").findAll("button[title]")[index].trigger("click");
    await flushPromises();
  };
  return { wrapper, asked, viewed, select, store: useReviewStore(pinia), viewer: () => wrapper.get("[data-testid=diff-viewer]") };
}

const SHOWN = { ignore_whitespace: false };

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  localStorage.clear();
});

describe("DiffViewer", () => {
  it("offers the Viewed box for a submodule, whose diff isn't shown", async () => {
    const { select, viewer } = await mountApp(() => TEXT);

    await select(2);

    expect(viewer().text()).toContain("Submodule change not shown.");
    expect(viewer().find("[data-testid=diff-viewed]").exists()).toBe(true);
    expect(viewer().find("input[name=diff-layout]").exists()).toBe(false);
  });

  it("ticks the shown file Viewed from its header and moves on to the next file", async () => {
    const { select, store, viewed, viewer } = await mountApp(() => TEXT);
    await select(3);
    const box = () => viewer().get<HTMLInputElement>("[data-testid=diff-viewed]");
    expect(box().element.checked).toBe(false);

    await box().setValue(true);
    await flushPromises();

    expect(viewed).toEqual([{ pr: { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 }, path: "z.txt", blob: "4".repeat(40), viewed: true }]);
    expect(store.currentFile?.path).toBe("zone.ts");
    expect(box().element.checked).toBe(false);
  });

  it("shows the selected file's diff from git's hunks, read-only", async () => {
    const { asked, select, viewer } = await mountApp(() => TEXT);

    await select(0);

    expect(asked).toEqual([{ range: RANGE, blobs: { old_blob: "1".repeat(40), new_blob: "2".repeat(40) }, options: SHOWN }]);
    expect(viewer().get(".cm-content").text()).toContain("new line");
    expect(viewer().get(".cm-deletedChunk").text()).toBe("old line");
    expect(viewer().get(".cm-content").attributes("contenteditable")).toBe("false");
  });

  it("shows each look-alike file's own diff", async () => {
    const { asked, select, viewer } = await mountApp((args) => {
      const blobs = args.blobs as Args;
      return { ...TEXT, new: `keep\n${String(blobs.new_blob).slice(0, 1)} line\nend\n` };
    });

    await select(1);

    expect(asked.map((args) => args.blobs)).toEqual([{ old_blob: null, new_blob: "3".repeat(40) }]);
    expect(viewer().get(".cm-content").text()).toContain("3 line");
  });

  it("shows a placeholder for binary and very large files", async () => {
    const answers: FileDiff[] = [{ kind: "binary" }, { kind: "too_large", bytes: 6_500_000 }];
    const { select, viewer } = await mountApp(() => answers.shift());

    await select(0);
    expect(viewer().text()).toContain("Binary file not shown.");
    await select(1);
    expect(viewer().text()).toContain("Too large to show (6.2 MiB).");
    expect(viewer().find(".cm-editor").exists()).toBe(false);
  });

  it("shows the core's error and retries on request", async () => {
    let failing = true;
    const { select, viewer } = await mountApp(() => {
      if (failing) throw { kind: "worktree_missing", message: "The PR's worktree is gone." };
      return TEXT;
    });
    await select(0);
    expect(viewer().get("[role=alert]").text()).toBe("The PR's worktree is gone.");

    failing = false;
    await viewer().get("button").trigger("click");
    await flushPromises();

    expect(viewer().get(".cm-content").text()).toContain("new line");
  });

  it("drops a late answer for a file no longer selected", async () => {
    let answerFirst: (diff: FileDiff) => void = () => {};
    const { select, viewer } = await mountApp((args) =>
      (args.blobs as Args).old_blob ? new Promise((resolve) => (answerFirst = resolve)) : { kind: "text", old: "second\n", new: "second\n", hunks: [] },
    );

    await select(0);
    await select(1);
    answerFirst(TEXT);
    await flushPromises();

    expect(viewer().get(".cm-content").text()).toBe("second");
  });

  it("says when a submodule's change can't be shown, without asking the core", async () => {
    const { asked, select, viewer } = await mountApp(() => TEXT);

    await select(2);

    expect(asked).toEqual([]);
    expect(viewer().text()).toContain("Submodule change not shown.");
    expect(viewer().find(".cm-editor").exists()).toBe(false);
  });

  it("says when a file's contents didn't change, as in a pure rename", async () => {
    const { select, viewer } = await mountApp(() => ({ kind: "text", old: "same\n", new: "same\n", hunks: [] }));

    await select(3);

    expect(viewer().get("[data-testid=diff-note]").text()).toBe("Contents unchanged.");
    expect(viewer().get(".cm-content").text()).toBe("same");
  });

  it("keeps the selected file when the list is read again", async () => {
    const { select, store, viewer } = await mountApp(() => TEXT);
    await select(1);

    await store.load();
    await flushPromises();

    expect(store.currentFile).toEqual(FILES[1]);
    expect(viewer().find(".cm-content").exists()).toBe(true);
  });

  it("switches to a side-by-side view and keeps it across files and restarts", async () => {
    const first = await mountApp(() => TEXT);
    await first.select(0);
    expect(first.viewer().findAll(".cm-editor")).toHaveLength(1);

    await first.viewer().get("input[value=split]").setValue();
    await flushPromises();
    expect(first.viewer().findAll(".cm-editor")).toHaveLength(2);
    expect(first.viewer().get(".cm-merge-a .cm-content").text()).toContain("old line");
    expect(first.viewer().get(".cm-merge-b .cm-content").text()).toContain("new line");
    await first.select(1);
    expect(first.viewer().findAll(".cm-editor")).toHaveLength(2);
    first.wrapper.unmount();

    const again = await mountApp(() => TEXT);
    await again.select(0);
    expect(again.viewer().findAll(".cm-editor")).toHaveLength(2);
    expect((again.viewer().get("input[value=split]").element as HTMLInputElement).checked).toBe(true);
  });

  it("asks the core to ignore whitespace, and for the exact hunks threads are placed by, and keeps that across files and restarts", async () => {
    const first = await mountApp(() => TEXT);
    await first.select(0);

    await first.viewer().get("input[type=checkbox]").setValue(true);
    await flushPromises();
    await first.select(1);
    first.wrapper.unmount();
    const again = await mountApp(() => TEXT);
    await again.select(0);

    const ignoring = { ignore_whitespace: true };
    expect(first.asked.map((args) => args.options)).toEqual([SHOWN, ignoring, SHOWN, ignoring, SHOWN]);
    expect(again.asked.map((args) => args.options)).toEqual([ignoring, SHOWN]);
    expect((again.viewer().get("input[type=checkbox]").element as HTMLInputElement).checked).toBe(true);
  });

  it("says when ignoring whitespace leaves nothing to show", async () => {
    localStorage.setItem(IGNORE_WHITESPACE_KEY, "true");
    const { select, viewer } = await mountApp(() => ({ kind: "text", old: "a  b\n", new: "a b\n", hunks: [] }));

    await select(0);
    expect(viewer().get("[data-testid=diff-note]").text()).toBe("Whitespace changes only.");
    await select(3);
    expect(viewer().get("[data-testid=diff-note]").text()).toBe("Contents unchanged.");
  });

  describe("collapsing unchanged lines", () => {
    // Line 10 of 20 changed: 6 lines fold above it and 8 below.
    const numbered = (from: number, to: number) => Array.from({ length: to - from + 1 }, (_, i) => `${from + i}\n`).join("");
    const LONG: FileDiff = {
      kind: "text",
      old: `${numbered(1, 9)}old\n${numbered(11, 20)}`,
      new: `${numbered(1, 9)}new\n${numbered(11, 20)}`,
      hunks: [{ old_start: 10, old_lines: 1, new_start: 10, new_lines: 1 }],
    };
    const bars = (viewer: ReturnType<Awaited<ReturnType<typeof mountApp>>["viewer"]>) =>
      viewer.findAll(".cm-collapsedLines").map((bar) => bar.text());
    const FOLDED = ["⋯ 6 unchanged lines", "⋯ 8 unchanged lines"];

    it("collapses by default, in unified and split view", async () => {
      const { select, viewer } = await mountApp(() => LONG);
      await select(0);
      expect(bars(viewer())).toEqual(FOLDED);
      expect((viewer().get("input[value=collapsed]").element as HTMLInputElement).checked).toBe(true);

      await viewer().get("input[value=split]").setValue();
      await flushPromises();

      expect(bars(viewer())).toEqual([...FOLDED, ...FOLDED]);
    });

    it("shows the full file on request and keeps that across files, layouts and restarts", async () => {
      const first = await mountApp(() => LONG);
      await first.select(0);

      await first.viewer().get("input[value=full]").setValue();
      await flushPromises();
      expect(bars(first.viewer())).toEqual([]);
      expect(first.viewer().findAll(".cm-line")[0].text()).toBe("1");
      await first.select(1);
      expect(bars(first.viewer())).toEqual([]);
      await first.viewer().get("input[value=split]").setValue();
      await flushPromises();
      expect(bars(first.viewer())).toEqual([]);
      first.wrapper.unmount();

      const again = await mountApp(() => LONG);
      await again.select(0);
      expect(bars(again.viewer())).toEqual([]);
      expect((again.viewer().get("input[value=full]").element as HTMLInputElement).checked).toBe(true);

      await again.viewer().get("input[value=collapsed]").setValue();
      await flushPromises();
      expect(bars(again.viewer())).toEqual([...FOLDED, ...FOLDED]);
    });

    it("expands a bar's lines when it's clicked", async () => {
      const { select, viewer } = await mountApp(() => LONG);
      await select(0);

      await viewer().get(".cm-collapsedLines").trigger("click");

      expect(bars(viewer())).toEqual(["⋯ 8 unchanged lines"]);
      expect(viewer().findAll(".cm-line")[0].text()).toBe("1");
    });

    it("collapses when the saved choice is unreadable", async () => {
      localStorage.setItem(COLLAPSE_UNCHANGED_KEY, "maybe");
      const { select, viewer } = await mountApp(() => LONG);

      await select(0);

      expect(bars(viewer())).toEqual(FOLDED);
    });
  });

  describe("wrapping long lines", () => {
    type Viewer = Pick<DOMWrapper<Element>, "get" | "findAll">;
    /** Whether each editor shown wraps its lines. */
    const wrapping = (viewer: Viewer) => viewer.findAll(".cm-content").map((content) => content.classes("cm-lineWrapping"));
    const box = (viewer: Viewer) => viewer.get<HTMLInputElement>("[data-testid=diff-wrap-lines]");

    it("is off until asked for, then kept across files, layouts and restarts", async () => {
      const first = await mountApp(() => TEXT);
      await first.select(0);
      expect(box(first.viewer()).element.checked).toBe(false);
      expect(wrapping(first.viewer())).toEqual([false]);

      await box(first.viewer()).setValue(true);
      expect(wrapping(first.viewer())).toEqual([true]);
      await first.select(1);
      expect(wrapping(first.viewer())).toEqual([true]);
      await first.viewer().get("input[value=split]").setValue();
      await flushPromises();
      expect(wrapping(first.viewer())).toEqual([true, true]);
      first.wrapper.unmount();

      const again = await mountApp(() => TEXT);
      await again.select(0);
      expect(box(again.viewer()).element.checked).toBe(true);
      expect(wrapping(again.viewer())).toEqual([true, true]);
    });

    it.each(["unified", "split"])("turns on and off without remaking the %s view or asking the core again", async (layout) => {
      localStorage.setItem(DIFF_LAYOUT_KEY, layout);
      const { asked, select, viewer } = await mountApp(() => TEXT);
      await select(0);
      const editors = () => viewer().findAll(".cm-editor").map((editor) => editor.element);
      const before = editors();

      await box(viewer()).setValue(true);
      expect(wrapping(viewer())).toEqual(before.map(() => true));
      await box(viewer()).setValue(false);

      expect(wrapping(viewer())).toEqual(before.map(() => false));
      expect(editors().every((editor, i) => editor === before[i])).toBe(true);
      expect(asked).toHaveLength(1);
    });

    it("wraps deleted lines in the unified view, which are drawn inside its wrapping content", async () => {
      localStorage.setItem(WRAP_LINES_KEY, "true");
      const { select, viewer } = await mountApp(() => TEXT);

      await select(0);

      expect(viewer().get(".cm-lineWrapping .cm-deletedChunk").text()).toBe("old line");
    });

    it("stays off when the saved choice is unreadable", async () => {
      localStorage.setItem(WRAP_LINES_KEY, "maybe");
      const { select, viewer } = await mountApp(() => TEXT);

      await select(0);

      expect(wrapping(viewer())).toEqual([false]);
    });
  });

  it("falls back to the unified view, showing whitespace, when the saved choices are unreadable", async () => {
    localStorage.setItem(DIFF_LAYOUT_KEY, "sideways");
    localStorage.setItem(IGNORE_WHITESPACE_KEY, "yes");
    const { asked, select, viewer } = await mountApp(() => TEXT);

    await select(0);

    expect(viewer().findAll(".cm-editor")).toHaveLength(1);
    expect(asked.map((args) => args.options)).toEqual([SHOWN]);
  });

  describe("syntax highlighting", () => {
    /** The text of each token `selector` finds in `root`, once the language has loaded. */
    const tokens = async (root: () => Pick<DOMWrapper<Element>, "find" | "findAll">, selector: string) => {
      await vi.waitFor(() => expect(root().find(selector).exists()).toBe(true));
      return root().findAll(selector).map((token) => token.text());
    };

    it("highlights code in the unified view, deleted lines too", async () => {
      const { select, viewer } = await mountApp(() => CODE);

      await select(4);

      expect(await tokens(viewer, ".cm-content .tok-keyword")).toContain("const");
      expect(await tokens(viewer, ".cm-deletedChunk .tok-keyword")).toContain("let");
      expect(await tokens(viewer, ".cm-content .tok-comment")).toContain("// keep");
    });

    it("highlights both sides of the split view", async () => {
      localStorage.setItem(DIFF_LAYOUT_KEY, "split");
      const { select, viewer } = await mountApp(() => CODE);

      await select(4);

      expect(await tokens(viewer, ".cm-merge-a .tok-keyword")).toContain("let");
      expect(await tokens(viewer, ".cm-merge-b .tok-keyword")).toContain("const");
    });

    it("shows a file of an unknown type as plain text", async () => {
      const { select, viewer } = await mountApp(() => CODE);

      await select(0);

      expect(viewer().get(".cm-content").text()).toContain("const fresh");
      expect(viewer().find("[class*=tok-]").exists()).toBe(false);
      expect(viewer().find("[data-testid=highlight-note]").exists()).toBe(false);
    });

    it("shows a side over 20,000 lines as plain text, with a note", async () => {
      const big = "const x = 1;\n".repeat(20_001);
      const { select, viewer } = await mountApp(() => ({ kind: "text", old: big, new: big, hunks: [] }));

      await select(4);

      expect(viewer().get("[data-testid=highlight-note]").text()).toBe("Too large to highlight, so shown as plain text.");
      expect(viewer().find(".cm-editor").exists()).toBe(true);
      expect(viewer().find("[class*=tok-]").exists()).toBe(false);
    });

    it("adds no note to a large file that has no grammar anyway", async () => {
      const big = "plain\n".repeat(20_001);
      const { select, viewer } = await mountApp(() => ({ kind: "text", old: big, new: big, hunks: [] }));

      await select(0);

      expect(viewer().find(".cm-editor").exists()).toBe(true);
      expect(viewer().find("[data-testid=highlight-note]").exists()).toBe(false);
    });
  });
});
