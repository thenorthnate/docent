import { afterEach, describe, expect, it, vi } from "vitest";
import { type DOMWrapper, enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, FileDiff, Hunk, PullThreads, ReviewThread } from "@/lib/review";
import { DIFF_LAYOUT_KEY, IGNORE_WHITESPACE_KEY } from "@/stores/diffView";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const PR_PATH = "/review/github.com/octocat/Hello-World/1347";

const FILES: ChangedFile[] = [
  { path: "src/greet.rs", old_path: null, status: "modified", lines: { added: 1, deleted: 1 }, old_blob: "1".repeat(40), new_blob: "2".repeat(40) },
  { path: "src/other.rs", old_path: null, status: "modified", lines: { added: 1, deleted: 1 }, old_blob: "3".repeat(40), new_blob: "4".repeat(40) },
  { path: "logo.png", old_path: null, status: "modified", lines: null, old_blob: "5".repeat(40), new_blob: "6".repeat(40) },
];

// Line 2 changed; lines 1 and 3 are unchanged, and line 4 was added.
const DIFF: FileDiff = {
  kind: "text",
  old: "keep\nold line\nend\n",
  new: "keep\nnew line\nend\nadded\n",
  hunks: [
    { old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 },
    { old_start: 3, old_lines: 0, new_start: 4, new_lines: 1 },
  ],
};

function thread(overrides: Partial<ReviewThread> & { body: string }): ReviewThread {
  const { body, ...rest } = overrides;
  return {
    reply_to: 100,
    path: "src/greet.rs",
    side: "right",
    line: 2,
    start_line: null,
    original_line: 2,
    subject: "line",
    resolved: false,
    diff_hunk: "@@ -1,2 +1,2 @@\n keep\n-old line\n+new line",
    comments: [{ author: "octocat", body, at: "2026-11-11T09:00:00Z" }],
    ...rest,
  };
}

type ReplyArgs = { host: string; owner: string; repo: string; number: number; commentId: number; body: string };

/**
 * The app at the PR, over a fake core whose `review_threads` answers `threads`, or fails when it's a string.
 * `reply_to_thread` answers with `reply`, which by default posts as octocat, and `file_diff` with `diff`. The forge
 * has the PR at `forgeHead`. With `waitForThreads`, they load once `threadsArrive` is called.
 */
async function mountApp(
  threads: ReviewThread[] | string,
  reply: (args: ReplyArgs) => unknown = ({ body }) => ({ author: "octocat", body, at: "2026-12-08T09:00:00Z" }),
  { diff = () => DIFF, forgeHead = HEAD, waitForThreads = false }: { diff?: (ignoreWhitespace: boolean) => FileDiff; forgeHead?: string; waitForThreads?: boolean } = {},
) {
  let arrive = () => {};
  const arrived = waitForThreads ? new Promise<void>((resolve) => (arrive = resolve)) : null;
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
        return (args as { blobs: { new_blob: string } }).blobs.new_blob === FILES[2].new_blob ? { kind: "binary" } : diff((args as { options: { ignore_whitespace: boolean } }).options.ignore_whitespace);
      case "viewed_files":
      case "reanchor_drafts":
      case "list_drafts":
        return [];
      case "pull_trust":
        return { trusted: true, head_repo: "same" };
      case "review_threads": {
        if (typeof threads === "string") throw { kind: "unreachable", message: threads };
        const found = { head_sha: forgeHead, threads, truncated: false } satisfies PullThreads;
        return arrived ? arrived.then(() => found) : found;
      }
      case "reply_to_thread":
        return reply(args as ReplyArgs);
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push(PR_PATH);
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  const select = async (index: number) => {
    await wrapper.get("[data-testid=drawer]").findAll("button[title]")[index].trigger("click");
    await flushPromises();
  };
  return { wrapper, select, viewer: () => wrapper.get("[data-testid=diff-viewer]"), panel: () => wrapper.get("[data-testid=review-panel]"), threadsArrive: async () => (arrive(), flushPromises()) };
}

/** The text of the line or deleted chunk just before each thread in `root`. */
function placedAfter(root: Element): Record<string, string> {
  const placed: Record<string, string> = {};
  for (const card of root.querySelectorAll("[data-testid=review-thread]")) {
    const widget = card.closest(".cm-review-thread");
    const before = widget?.previousElementSibling;
    placed[card.querySelector(".markdown")?.textContent?.trim() ?? ""] = before?.textContent ?? "(none)";
  }
  return placed;
}

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("review threads", () => {
  it("shows each thread under its line in the unified view, under the deleted chunk for the old side", async () => {
    const { select, viewer } = await mountApp([
      thread({ body: "On the new line." }),
      thread({ body: "On the old line.", side: "left" }),
      thread({ body: "On the end, old side.", side: "left", line: 3 }),
      thread({ body: "On the added line.", line: 4 }),
      thread({ body: "Another file.", path: "src/other.rs" }),
    ]);

    await select(0);

    expect(placedAfter(viewer().element)).toEqual({
      "On the new line.": "new line",
      "On the old line.": "old line",
      // An unchanged line on the old side is the same line on the new side.
      "On the end, old side.": "end",
      "On the added line.": "added",
    });
  });

  it("shows each side's threads under their lines in the split view", async () => {
    localStorage.setItem(DIFF_LAYOUT_KEY, "split");
    const { select, viewer } = await mountApp([
      thread({ body: "On the new line." }),
      thread({ body: "On the old line.", side: "left" }),
    ]);

    await select(0);

    expect(placedAfter(viewer().get(".cm-merge-a").element)).toEqual({ "On the old line.": "old line" });
    expect(placedAfter(viewer().get(".cm-merge-b").element)).toEqual({ "On the new line.": "new line" });
  });

  it("shows the author, time and Markdown of every comment", async () => {
    const { select, viewer } = await mountApp([
      {
        ...thread({ body: "Should this be **pub**?" }),
        comments: [
          { author: "octocat", body: "Should this be **pub**?", at: "2026-11-11T09:00:00Z" },
          { author: "mona", body: "Yes.", at: "2026-11-11T10:00:00Z" },
        ],
      },
    ]);

    await select(0);

    const card = viewer().get("[data-testid=review-thread]");
    expect(card.get("strong").text()).toBe("pub");
    expect(card.findAll("[data-testid=thread-author]").map((a) => a.text())).toEqual(["octocat", "mona"]);
    expect(card.find("time").attributes("datetime")).toBe("2026-11-11T09:00:00Z");
  });

  it("shows a resolved thread as resolved, collapsed until opened", async () => {
    const { select, viewer } = await mountApp([thread({ body: "Done.", resolved: true }), thread({ body: "Open.", line: 4 })]);

    await select(0);

    const [resolved, open] = viewer().findAll<HTMLDetailsElement>("[data-testid=review-thread]");
    expect(resolved.text()).toContain("Resolved");
    expect(resolved.element.open).toBe(false);
    expect(open.text()).not.toContain("Resolved");
    expect(open.element.open).toBe(true);
  });

  it("shows file comments at the top of their file", async () => {
    const { select, viewer } = await mountApp([thread({ body: "About the whole file.", subject: "file", line: null, original_line: null, diff_hunk: "" })]);

    await select(0);

    expect(viewer().get("[data-testid=file-threads]").text()).toContain("About the whole file.");
    expect(viewer().find(".cm-review-thread").exists()).toBe(false);
  });

  it("marks a range thread with its lines", async () => {
    const { select, viewer } = await mountApp([thread({ body: "Both lines.", start_line: 1 })]);

    await select(0);

    expect(viewer().get("[data-testid=review-thread] summary").text()).toContain("Lines 1–2");
    expect(placedAfter(viewer().element)).toEqual({ "Both lines.": "new line" });
  });

  it("lists a thread it can't place under a line at the top of its file, with its line", async () => {
    const { select, viewer } = await mountApp([
      thread({ body: "Past the end.", line: 40 }),
      thread({ body: "On a binary file.", path: "logo.png", line: 3 }),
    ]);

    await select(0);
    expect(viewer().get("[data-testid=file-threads]").text()).toContain("Past the end.");
    expect(viewer().get("[data-testid=file-threads]").text()).toContain("Line 40");
    await select(2);

    expect(viewer().text()).toContain("Binary file not shown.");
    expect(viewer().get("[data-testid=file-threads]").text()).toContain("On a binary file.");
  });

  it("lists outdated threads in the panel with their file, original line and code", async () => {
    const { panel, viewer, select } = await mountApp([
      thread({ body: "Was on c.", side: "left", line: null, original_line: 4, diff_hunk: "@@ -1,4 +1,3 @@\n a\n b\n-c" }),
      thread({ body: "On a file the PR no longer changes.", path: "src/gone.rs", line: 7, original_line: 7 }),
      thread({ body: "On a whole file the PR no longer changes.", path: "src/gone.rs", subject: "file", line: null, original_line: null }),
      thread({ body: "Current." }),
    ]);
    await select(0);

    const outdated = panel().get("[data-testid=outdated]");
    const items = outdated.findAll("[data-testid=outdated-thread]");
    expect(items.map((item) => item.get("[data-testid=outdated-place]").text())).toEqual(["src/greet.rs, old line 4", "src/gone.rs, line 7", "src/gone.rs"]);
    expect(items[0].get("pre").text()).toContain("-c");
    expect(items[0].text()).toContain("Was on c.");
    expect(outdated.text()).not.toContain("Current.");
    expect(placedAfter(viewer().element)).toEqual({ "Current.": "new line" });
  });

  it("says when there are no outdated threads, and shows why threads couldn't load", async () => {
    const quiet = await mountApp([]);
    expect(quiet.panel().get("[data-testid=outdated]").text()).toContain("No outdated threads.");
    quiet.wrapper.unmount();

    const failing = await mountApp("github.com could not be reached.");
    expect(failing.panel().get("[role=alert]").text()).toBe("github.com could not be reached.");
  });
});

describe("a thread in a collapsed stretch", () => {
  // Line 20 of 40 changed: lines 1 to 16 and 24 to 40 fold.
  const lines = (changed: string) => Array.from({ length: 40 }, (_, i) => (i === 19 ? changed : `line ${i + 1}`)).join("\n");
  const LONG: FileDiff = { kind: "text", old: lines("old"), new: lines("new"), hunks: [{ old_start: 20, old_lines: 1, new_start: 20, new_lines: 1 }] };
  const folds = (root: Pick<DOMWrapper<Element>, "findAll">) => root.findAll(".cm-collapsedLines").map((bar) => bar.text());

  it.each(["unified", "split"])("opens its fold in %s view, and leaves the others", async (layout) => {
    localStorage.setItem(DIFF_LAYOUT_KEY, layout);
    const { select, viewer } = await mountApp([thread({ body: "Far from the change.", line: 5 }), thread({ body: "On the change.", line: 20 })], undefined, { diff: () => LONG });

    await select(0);

    expect(placedAfter(viewer().element)).toEqual({ "Far from the change.": "line 5", "On the change.": "new" });
    // Both sides of the split view, so they stay level.
    expect(folds(viewer())).toEqual(Array(layout === "split" ? 2 : 1).fill("⋯ 17 unchanged lines"));
  });

  it("opens its fold when the threads arrive after the diff", async () => {
    const { select, viewer, threadsArrive } = await mountApp([thread({ body: "Late.", side: "left", line: 30 })], undefined, { diff: () => LONG, waitForThreads: true });
    await select(0);
    expect(folds(viewer())).toHaveLength(2);

    await threadsArrive();

    expect(placedAfter(viewer().element)).toEqual({ "Late.": "line 30" });
    expect(folds(viewer())).toEqual(["⋯ 16 unchanged lines"]);
  });
});

describe("threads with whitespace ignored", () => {
  const hunk = (old_start: number, old_lines: number, new_start: number, new_lines: number): Hunk => ({ old_start, old_lines, new_start, new_lines });
  // `b` is only indented, and `e` changed.
  const SIDES = { kind: "text" as const, old: "a\nb\nc\nd\ne\n", new: "a\n  b\nc\nd\nE\n" };
  const diff = (ignored: boolean): FileDiff => ({ ...SIDES, hunks: ignored ? [hunk(5, 1, 5, 1)] : [hunk(2, 1, 2, 1), hunk(5, 1, 5, 1)] });
  const THREADS = [
    thread({ body: "On the old indent.", side: "left", line: 2 }),
    thread({ body: "On the new indent.", line: 2 }),
    thread({ body: "On an unchanged line.", side: "left", line: 3 }),
    thread({ body: "On a deleted line.", side: "left", line: 5 }),
  ];

  it("lists one on an old line the unified view doesn't draw at the top of the file, with its line", async () => {
    localStorage.setItem(IGNORE_WHITESPACE_KEY, "true");
    const { select, viewer } = await mountApp(THREADS, undefined, { diff });

    await select(0);

    const top = viewer().get("[data-testid=file-threads]");
    expect(top.findAll("[data-testid=review-thread]")).toHaveLength(1);
    expect(top.text()).toContain("On the old indent.");
    expect(top.text()).toContain("Old line 2");
    expect(placedAfter(viewer().get(".cm-editor").element)).toEqual({ "On the new indent.": "  b", "On an unchanged line.": "c", "On a deleted line.": "e" });
  });

  it("puts it back under its line once whitespace is shown, or in the split view", async () => {
    localStorage.setItem(IGNORE_WHITESPACE_KEY, "true");
    const { select, viewer } = await mountApp(THREADS, undefined, { diff });
    await select(0);

    await viewer().get("input[value=split]").setValue();
    await flushPromises();
    expect(viewer().find("[data-testid=file-threads]").exists()).toBe(false);
    expect(placedAfter(viewer().get(".cm-merge-a").element)).toMatchObject({ "On the old indent.": "b" });

    await viewer().get("input[value=unified]").setValue();
    await viewer().get("input[type=checkbox]").setValue(false);
    await flushPromises();
    expect(viewer().find("[data-testid=file-threads]").exists()).toBe(false);
    expect(placedAfter(viewer().get(".cm-editor").element)).toMatchObject({ "On the old indent.": "b" });
  });

  it("places one on an unchanged old line by git's exact hunks, not where ignoring whitespace lines it up", async () => {
    localStorage.setItem(IGNORE_WHITESPACE_KEY, "true");
    // Exactly, `x` is the last line; ignoring whitespace, it's the indented one before it.
    const moved = (ignored: boolean): FileDiff => ({ kind: "text", old: "a\nx", new: "a\n x\nx", hunks: ignored ? [hunk(2, 0, 3, 1)] : [hunk(1, 0, 2, 1)] });
    const { select, viewer } = await mountApp([thread({ body: "On x.", side: "left", line: 2 })], undefined, { diff: moved });

    await select(0);

    const lines = viewer().findAll(".cm-line").map((line) => line.element);
    expect(viewer().get(".cm-review-thread").element.previousElementSibling).toBe(lines[2]);
  });
});

describe("threads placed for another head", () => {
  const NEWER = "c".repeat(40);

  it("says that the file's line threads may be misplaced, above the diff and on each", async () => {
    const onFile = { subject: "file" as const, line: null, original_line: null, diff_hunk: "" };
    const { select, viewer } = await mountApp([thread({ body: "On a line." }), thread({ body: "Past the end.", line: 40 }), thread({ body: "On the file.", ...onFile })], undefined, { forgeHead: NEWER });

    await select(0);

    const note = viewer().get("[data-testid=threads-behind]").text();
    expect(note).toContain("ccccccc");
    expect(note).toContain("aaaaaaa");
    const marked = viewer().findAll("[data-testid=review-thread]").filter((card) => card.get("summary").text().includes("Line may be wrong"));
    expect(marked.map((card) => card.get(".markdown").text()).sort()).toEqual(["On a line.", "Past the end."]);
    // A file with no line threads has nothing to be misplaced.
    await select(1);
    expect(viewer().find("[data-testid=threads-behind]").exists()).toBe(false);
  });

  it("says nothing when the worktree is at the forge's head", async () => {
    const { select, viewer } = await mountApp([thread({ body: "On a line." })]);
    await select(0);
    expect(viewer().find("[data-testid=threads-behind]").exists()).toBe(false);
    expect(viewer().text()).not.toContain("Line may be wrong");
  });
});

describe("a thread among lines wider than the diff", () => {
  it("is as wide as the part of the diff on screen, after the line numbers", async () => {
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(600);
    vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(40);
    const { select, viewer } = await mountApp([thread({ body: "Long." })]);

    await select(0);

    await vi.waitFor(() => expect(viewer().get<HTMLElement>(".cm-scroller").element.style.getPropertyValue("--screen-width")).toBe("560px"));
    expect(viewer().get(".cm-review-thread").classes()).toContain("cm-on-screen");
  });
});

describe("replying to a thread", () => {
  /** Types `body` into `card`'s reply box and sends it. */
  async function replyIn(card: Omit<DOMWrapper<Element>, "exists">, body: string) {
    await card.get("[data-testid=reply-box] textarea").setValue(body);
    await card.get("[data-testid=reply-box] button[type=submit]").trigger("submit");
    await flushPromises();
  }

  it("posts a reply to an inline thread and shows it", async () => {
    const posted: ReplyArgs[] = [];
    const { select, viewer } = await mountApp([thread({ body: "Should this be pub?", reply_to: 2500000001 })], (args) => {
      posted.push(args);
      return { author: "octocat", body: args.body, at: "2026-12-08T09:00:00Z" };
    });
    await select(0);

    const card = viewer().get("[data-testid=review-thread]");
    await replyIn(card, "Yes, fixed.");

    expect(posted).toEqual([{ host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347, commentId: 2500000001, body: "Yes, fixed." }]);
    const latest = viewer().get("[data-testid=review-thread]");
    expect(latest.findAll("[data-testid=thread-author]").map((a) => a.text())).toEqual(["octocat", "octocat"]);
    expect(latest.text()).toContain("Yes, fixed.");
    expect(latest.get<HTMLTextAreaElement>("[data-testid=reply-box] textarea").element.value).toBe("");
  });

  it("posts a reply to an outdated thread in the panel", async () => {
    const posted: ReplyArgs[] = [];
    const { panel, select } = await mountApp([thread({ body: "Was on c.", side: "left", line: null, original_line: 4, reply_to: 7 })], (args) => {
      posted.push(args);
      return { author: "mona", body: args.body, at: "2026-12-08T09:00:00Z" };
    });
    await select(0);

    await replyIn(panel().get("[data-testid=outdated-thread]"), "Still relevant?");

    expect(posted.map((args) => [args.commentId, args.body])).toEqual([[7, "Still relevant?"]]);
    expect(panel().get("[data-testid=outdated-thread]").text()).toContain("Still relevant?");
  });

  it("keeps the reply and shows why when it can't be posted", async () => {
    const { select, viewer } = await mountApp([thread({ body: "Hm." })], () => {
      throw { kind: "http_status", message: "github.com answered with HTTP 422." };
    });
    await select(0);

    const card = viewer().get("[data-testid=review-thread]");
    await replyIn(card, "My careful reply.");

    expect(card.get("[role=alert]").text()).toBe("github.com answered with HTTP 422.");
    expect(card.get<HTMLTextAreaElement>("[data-testid=reply-box] textarea").element.value).toBe("My careful reply.");
    expect(card.findAll("[data-testid=thread-author]")).toHaveLength(1);
  });

  it("still shows a posted reply after leaving the file and coming back", async () => {
    const { select, viewer } = await mountApp([thread({ body: "Hm." })]);
    await select(0);
    await replyIn(viewer().get("[data-testid=review-thread]"), "Answered.");

    await select(1);
    await select(0);

    expect(viewer().get("[data-testid=review-thread]").text()).toContain("Answered.");
  });

  it("shows each file's own thread when moving between files with a reply in progress", async () => {
    const onFile = { subject: "file" as const, line: null, original_line: null, diff_hunk: "" };
    const { select, viewer } = await mountApp([
      thread({ body: "About greet.", ...onFile }),
      thread({ body: "About other.", path: "src/other.rs", ...onFile }),
    ]);
    await select(0);
    const files = () => viewer().get("[data-testid=file-threads]");
    await replyIn(files(), "Replied on greet.");
    await files().get("[data-testid=reply-box] textarea").setValue("Half-written.");

    await select(1);

    expect(files().text()).toContain("About other.");
    expect(files().text()).not.toContain("Replied on greet.");
    expect(files().get<HTMLTextAreaElement>("[data-testid=reply-box] textarea").element.value).toBe("");
  });

  it("offers no reply box on a thread the forge gave no comment ID for, or for a blank reply", async () => {
    const { select, viewer } = await mountApp([thread({ body: "No ID.", reply_to: null }), thread({ body: "Has one.", line: 4 })]);
    await select(0);

    const [withoutId, withId] = viewer().findAll("[data-testid=review-thread]");
    expect(withoutId.find("[data-testid=reply-box]").exists()).toBe(false);
    await withId.get("[data-testid=reply-box] textarea").setValue("   ");
    expect(withId.get("[data-testid=reply-box] button[type=submit]").attributes("disabled")).toBeDefined();
  });
});
