import { afterEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount, type DOMWrapper } from "@vue/test-utils";

/** The app, or an element in it. */
type Root = Omit<DOMWrapper<Element>, "exists">;
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, Draft, FileDiff } from "@/lib/review";
import { COLLAPSE_UNCHANGED_KEY, DIFF_LAYOUT_KEY } from "@/stores/diffView";
import { REVIEW_PANEL_KEY } from "@/stores/shell";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const PR_PATH = "/review/github.com/octocat/Hello-World/1347";
const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };

const FILES: ChangedFile[] = [
  { path: "src/greet.rs", old_path: null, status: "modified", lines: { added: 1, deleted: 1 }, old_blob: "1".repeat(40), new_blob: "2".repeat(40) },
  { path: "src/other.rs", old_path: null, status: "modified", lines: { added: 1, deleted: 1 }, old_blob: "3".repeat(40), new_blob: "4".repeat(40) },
];

/** Twelve lines, line 2 changed: GitHub takes comments on lines 1 to 5. */
const lines = (second: string) => ["l1", second, ...Array.from({ length: 10 }, (_, i) => `l${i + 3}`)].join("\n") + "\n";
const DIFF: FileDiff = { kind: "text", old: lines("old"), new: lines("new"), hunks: [{ old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 }] };

function draft(overrides: Partial<Draft>): Draft {
  return { id: 1, path: "src/greet.rs", anchor: { kind: "lines", side: "RIGHT", start: 2, end: 2 }, body: "Rename.", head_sha: HEAD, stale: false, kind: null, ...overrides };
}

/** The app at the PR over a fake core holding `stored` drafts, recording the draft commands it's sent. */
async function mountApp(stored: Draft[] = []) {
  const sent: { cmd: string; args: unknown }[] = [];
  let nextId = 100;
  mockIPC((cmd, args) => {
    switch (cmd) {
      case "list_watched_repos":
      case "list_open_reviews":
        return [];
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: HEAD };
      case "pull_overview":
        return { title: "Fix", author: "mona", body: null, base_sha: BASE, ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "changed_files":
        return FILES.map((f) => ({ ...f }));
      case "file_diff":
        return DIFF;
      case "viewed_files":
        return [];
      case "pull_trust":
        return { trusted: true, head_repo: "same" };
      case "review_threads":
        return { threads: [], truncated: false };
      case "moved_blocks":
        return [];
      case "reanchor_drafts":
        sent.push({ cmd, args });
        return stored;
    }
    sent.push({ cmd, args });
    const input = args as { draft?: Omit<Draft, "id" | "head_sha" | "stale" | "kind">; id?: number; body?: string };
    switch (cmd) {
      case "create_draft":
        return { ...input.draft, id: nextId++, head_sha: HEAD, stale: false, kind: null };
      case "edit_draft":
        return { ...(stored.find((d) => d.id === input.id) ?? draft({})), body: input.body };
      case "delete_draft":
        return null;
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push(PR_PATH);
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  const drawer = () => wrapper.get("[data-testid=drawer]");
  const viewer = () => wrapper.get("[data-testid=diff-viewer]");
  const panel = () => wrapper.get("[data-testid=review-panel]");
  const select = async (index: number) => {
    await drawer().findAll("button[title]")[index].trigger("click");
    await flushPromises();
  };
  /** Clicks line number `line` in `root`, the unified view or one side of the split view. */
  const clickLine = async (line: number, root: Root = viewer(), init: MouseEventInit = {}) => {
    const number = root.findAll(".cm-lineNumbers .cm-gutterElement").find((el) => el.text() === String(line));
    if (!number) throw new Error(`no line number ${line}`);
    number.element.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, ...init }));
    await flushPromises();
  };
  const writeAndSave = async (body: string) => {
    await panel().get("[data-testid=comment-box] textarea").setValue(body);
    await panel().get("[data-testid=comment-box] form").trigger("submit");
    await flushPromises();
  };
  return { wrapper, sent, drawer, viewer, panel, select, clickLine, writeAndSave };
}

/** The line numbers in `root` that carry a draft marker. */
function marked(root: Root): string[] {
  return root.findAll(".cm-lineNumbers .cm-draft-line").map((el) => el.text());
}

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  localStorage.clear();
});

describe("Your review", () => {
  it("drafts a line comment from a line number, with a gutter marker and a count in the file tree", async () => {
    const { sent, drawer, viewer, panel, select, clickLine, writeAndSave } = await mountApp();
    await select(0);

    await clickLine(2);
    expect(panel().get("[data-testid=comment-box]").text()).toContain("src/greet.rs, line 2");
    await writeAndSave("Rename this.");

    expect(sent.find((s) => s.cmd === "create_draft")?.args).toEqual({
      range: { ...PR, base_sha: BASE, head_sha: HEAD },
      draft: { path: "src/greet.rs", anchor: { kind: "lines", side: "RIGHT", start: 2, end: 2 }, body: "Rename this." },
    });
    expect(panel().find("[data-testid=comment-box]").exists()).toBe(false);
    const listed = panel().findAll("[data-testid=draft]");
    expect(listed.map((d) => d.text())).toEqual([expect.stringContaining("Rename this.")]);
    expect(marked(viewer())).toEqual(["2"]);
    expect(drawer().findAll("[data-testid=file-drafts]").map((c) => c.text())).toEqual(["1"]);
  });

  it("keeps the text being written when another line number is clicked", async () => {
    const { panel, select, clickLine } = await mountApp();
    await select(0);

    await clickLine(2);
    await panel().get("[data-testid=comment-box] textarea").setValue("Half written");
    await clickLine(3);

    expect(panel().get("[data-testid=comment-box]").text()).toContain("src/greet.rs, line 3");
    expect(panel().get<HTMLTextAreaElement>("[data-testid=comment-box] textarea").element.value).toBe("Half written");
  });

  it("brings the comment box into view when a comment starts or moves to another line", async () => {
    const { wrapper, panel, select, clickLine } = await mountApp();
    await select(0);
    await wrapper.get("[aria-controls=review-panel]").trigger("click");
    const box = () => panel().get("[data-testid=comment-box]");
    const shown: boolean[] = [];
    const scrolled = vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(() => void shown.push(box().isVisible()));
    try {
      await clickLine(2);
      expect(scrolled.mock.contexts).toEqual([box().element]);

      await clickLine(3);
      expect(scrolled.mock.contexts).toEqual([box().element, box().element]);
      // Scrolling to a box that isn't showing does nothing.
      expect(shown).toEqual([true, true]);
    } finally {
      scrolled.mockRestore();
    }
  });

  it("shift-clicking a second line number makes a range comment", async () => {
    const { sent, panel, select, clickLine, writeAndSave } = await mountApp();
    await select(0);

    await clickLine(4);
    await clickLine(1, undefined, { shiftKey: true });
    expect(panel().get("[data-testid=comment-box]").text()).toContain("src/greet.rs, lines 1–4");
    await writeAndSave("All of these.");

    const created = sent.find((s) => s.cmd === "create_draft")?.args as { draft: Draft };
    expect(created.draft.anchor).toEqual({ kind: "lines", side: "RIGHT", start: 1, end: 4 });
  });

  it("offers a file comment on a line GitHub won't take", async () => {
    localStorage.setItem(COLLAPSE_UNCHANGED_KEY, "false");
    const { sent, panel, select, clickLine, writeAndSave } = await mountApp();
    await select(0);

    await clickLine(9);
    const box = panel().get("[data-testid=comment-box]");
    expect(box.text()).toContain("changed lines and the 3 lines around them");
    expect(box.find("textarea").exists()).toBe(false);
    await box.get("[data-testid=comment-on-file]").trigger("click");
    expect(panel().get("[data-testid=comment-box]").text()).toContain("src/greet.rs");
    await writeAndSave("About the file.");

    const created = sent.find((s) => s.cmd === "create_draft")?.args as { draft: Draft };
    expect(created.draft.anchor).toEqual({ kind: "file" });
  });

  it("comments on a deleted line in the split view, and says to switch in the unified view", async () => {
    const unified = await mountApp();
    expect(unified.panel().text()).toContain("switch to Split view");
    unified.wrapper.unmount();
    localStorage.setItem(DIFF_LAYOUT_KEY, "split");
    const { sent, viewer, panel, select, clickLine, writeAndSave } = await mountApp([draft({ id: 7, anchor: { kind: "lines", side: "LEFT", start: 2, end: 2 } })]);
    await select(0);

    expect(panel().text()).not.toContain("switch to Split view");
    expect(marked(viewer().get(".cm-merge-a"))).toEqual(["2"]);
    expect(marked(viewer().get(".cm-merge-b"))).toEqual([]);
    await clickLine(2, viewer().get(".cm-merge-a"));
    expect(panel().get("[data-testid=comment-box]").text()).toContain("src/greet.rs, old line 2");
    await writeAndSave("Why remove this?");

    const created = sent.find((s) => s.cmd === "create_draft")?.args as { draft: Draft };
    expect(created.draft.anchor).toEqual({ kind: "lines", side: "LEFT", start: 2, end: 2 });
  });

  it("keeps draft markers and line numbers on their lines when wrapping is turned on", async () => {
    localStorage.setItem(DIFF_LAYOUT_KEY, "split");
    const { viewer, panel, select, clickLine } = await mountApp([draft({ id: 7, anchor: { kind: "lines", side: "RIGHT", start: 2, end: 2 } })]);
    await select(0);
    const numbers = () => viewer().findAll(".cm-merge-b .cm-lineNumbers .cm-gutterElement").map((el) => el.text());
    const before = numbers();

    await viewer().get("[data-testid=diff-wrap-lines]").setValue(true);

    expect(numbers()).toEqual(before);
    expect(marked(viewer().get(".cm-merge-b"))).toEqual(["2"]);
    await clickLine(3, viewer().get(".cm-merge-b"));
    expect(panel().get("[data-testid=comment-box]").text()).toContain("src/greet.rs, line 3");
  });

  it("drafts a file comment from the file tree", async () => {
    const { sent, drawer, panel, writeAndSave } = await mountApp();

    await drawer().get("[aria-label='Comment on file: src/other.rs']").trigger("click");
    await writeAndSave("Split this file.");

    const created = sent.find((s) => s.cmd === "create_draft")?.args as { draft: Draft };
    expect(created.draft).toMatchObject({ path: "src/other.rs", anchor: { kind: "file" } });
    expect(panel().get("[data-testid=draft]").text()).toContain("src/other.rs");
  });

  it("edits and deletes a draft", async () => {
    const { sent, panel } = await mountApp([draft({ id: 3, body: "Frist." }), draft({ id: 4, body: "Second." })]);

    const [first] = panel().findAll("[data-testid=draft]");
    await first.get("[data-testid=edit-draft]").trigger("click");
    await first.get("textarea").setValue("First.");
    await first.get("form").trigger("submit");
    await flushPromises();
    await panel().findAll("[data-testid=draft]")[1].get("[data-testid=delete-draft]").trigger("click");
    await flushPromises();

    expect(sent.filter((s) => !["reanchor_drafts", "kept_answers"].includes(s.cmd))).toEqual([
      { cmd: "edit_draft", args: { id: 3, body: "First." } },
      { cmd: "delete_draft", args: { id: 4 } },
    ]);
    expect(panel().findAll("[data-testid=draft]").map((d) => d.text())).toEqual([expect.stringContaining("First.")]);
  });

  it("flags a stale draft, which can still be edited and deleted, with no gutter marker", async () => {
    const { panel, viewer, select } = await mountApp([draft({ stale: true }), draft({ id: 2, body: "Fresh.", anchor: { kind: "lines", side: "RIGHT", start: 4, end: 4 } })]);
    await select(0);
    expect(marked(viewer())).toEqual(["4"]);

    const [stale, fresh] = panel().findAll("[data-testid=draft]");
    expect(stale.text()).toContain("Stale");
    expect(stale.find("[data-testid=edit-draft]").exists()).toBe(true);
    expect(stale.find("[data-testid=delete-draft]").exists()).toBe(true);
    expect(fresh.text()).not.toContain("Stale");
  });

  it("previews the comment as escaped Markdown, keeping the text to go on writing", async () => {
    const { panel, select, clickLine } = await mountApp();
    await select(0);
    await clickLine(2);
    const box = () => panel().get("[data-testid=comment-box]");
    await box().get("textarea").setValue("**Bold** <img src=x onerror=alert(1)>");

    await box().get("[data-testid=comment-preview-tab]").trigger("click");
    expect(box().find("textarea").exists()).toBe(false);
    const preview = box().get("[data-testid=comment-preview]");
    expect(preview.get("strong").text()).toBe("Bold");
    expect(preview.find("img").exists()).toBe(false);
    expect(preview.text()).toContain("<img src=x onerror=alert(1)>");

    await box().get("[data-testid=comment-write-tab]").trigger("click");
    expect(box().get<HTMLTextAreaElement>("textarea").element.value).toBe("**Bold** <img src=x onerror=alert(1)>");
  });

  it("inserts a suggestion block holding the commented lines at the cursor", async () => {
    const { sent, panel, select, clickLine, writeAndSave } = await mountApp();
    await select(0);
    await clickLine(1);
    await clickLine(3, undefined, { shiftKey: true });
    const textarea = panel().get<HTMLTextAreaElement>("[data-testid=comment-box] textarea");
    await textarea.setValue("Simpler:");
    textarea.element.setSelectionRange(8, 8);

    await panel().get("[data-testid=insert-suggestion]").trigger("click");
    expect(textarea.element.value).toBe("Simpler:\n```suggestion\nl1\nnew\nl3\n```\n");
    await writeAndSave(textarea.element.value);

    const created = sent.find((s) => s.cmd === "create_draft")?.args as { draft: Draft };
    expect(created.draft.body).toContain("```suggestion\nl1\nnew\nl3\n```");
  });

  it("warns when the comment moves away from the lines its suggestion was written for", async () => {
    const { panel, select, clickLine } = await mountApp();
    await select(0);
    await clickLine(2);
    await panel().get("[data-testid=insert-suggestion]").trigger("click");
    expect(panel().find("[data-testid=suggestion-moved]").exists()).toBe(false);

    await clickLine(3);
    expect(panel().get("[data-testid=suggestion-moved]").text()).toContain("line 2");
    await clickLine(2);
    expect(panel().find("[data-testid=suggestion-moved]").exists()).toBe(false);
  });

  it("offers no suggestion on a file comment or an old-side line", async () => {
    localStorage.setItem(DIFF_LAYOUT_KEY, "split");
    const { drawer, viewer, panel, select, clickLine } = await mountApp();
    await select(0);

    await clickLine(2, viewer().get(".cm-merge-b"));
    expect(panel().find("[data-testid=insert-suggestion]").exists()).toBe(true);
    await clickLine(2, viewer().get(".cm-merge-a"));
    expect(panel().find("[data-testid=insert-suggestion]").exists()).toBe(false);
    await drawer().get("[aria-label='Comment on file: src/other.rs']").trigger("click");
    expect(panel().find("[data-testid=insert-suggestion]").exists()).toBe(false);
  });

  it("collapses and reopens the panel, remembered, and opens it to write a comment", async () => {
    const { wrapper, panel, select, clickLine } = await mountApp();
    await select(0);

    await wrapper.get("[aria-label='Hide review panel']").trigger("click");
    expect(panel().isVisible()).toBe(false);
    expect(localStorage.getItem(REVIEW_PANEL_KEY)).toBe("false");
    await clickLine(2);
    expect(panel().isVisible()).toBe(true);
    await panel().get("[data-testid=comment-box] textarea").setValue("Keep me");
    await wrapper.get("[aria-label='Hide review panel']").trigger("click");
    await wrapper.get("[aria-label='Show review panel']").trigger("click");
    expect(panel().isVisible()).toBe(true);
    expect(panel().get<HTMLTextAreaElement>("[data-testid=comment-box] textarea").element.value).toBe("Keep me");
    wrapper.unmount();

    localStorage.setItem(REVIEW_PANEL_KEY, "false");
    const reopened = await mountApp();
    expect(reopened.panel().isVisible()).toBe(false);
  });
});
