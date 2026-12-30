import { afterEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount, type DOMWrapper } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, Draft, FileDiff, MovedBlock } from "@/lib/review";
import { COLLAPSE_UNCHANGED_KEY, DIFF_LAYOUT_KEY } from "@/stores/diffView";

/** The app, or an element in it. */
type Root = Omit<DOMWrapper<Element>, "exists">;

const HEAD = "a".repeat(40);
const PATH = "src/greet.rs";

const file = (path: string, blob: string): ChangedFile => ({
  path,
  old_path: null,
  status: "modified",
  lines: { added: 1, deleted: 3 },
  old_blob: blob.repeat(40),
  new_blob: blob.repeat(40).replace(/^./, "f"),
});
const FILES = [file("assets/logo.png", "1"), file(PATH, "2"), file("src/other.rs", "3")];

/** Forty lines a side after the first: old lines 2 to 4 become new line 2, and nothing else changes. */
const REST = Array.from({ length: 40 }, (_, i) => `same ${i}`).join("\n") + "\n";
const DIFF: FileDiff = { kind: "text", old: `top\nold a\nold b\nold c\n${REST}`, new: `top\nnew\n${REST}`, hunks: [{ old_start: 2, old_lines: 3, new_start: 2, new_lines: 1 }] };

function draft(overrides: Partial<Draft> = {}): Draft {
  return { id: 1, path: PATH, anchor: { kind: "lines", side: "RIGHT", start: 2, end: 2 }, body: "Rename.", head_sha: HEAD, stale: false, kind: null, ...overrides };
}
const onLine = (line: number, side: "LEFT" | "RIGHT" = "RIGHT"): Draft["anchor"] => ({ kind: "lines", side, start: line, end: line });

type Options = { moves?: MovedBlock[]; diff?: FileDiff; waitForThreads?: boolean; waitForMoves?: boolean };

/**
 * The app at the PR with `stored` drafts. Commands in `failing` are refused.
 * With `waitForThreads` or `waitForMoves`, those load once `threadsArrive` or
 * `movesArrive` is called.
 */
async function mountApp(stored: Draft[] = [], { moves = [], diff = DIFF, waitForThreads = false, waitForMoves = false }: Options = {}) {
  const failing = new Set<string>();
  let threadsArrive = () => {};
  let movesArrive = () => {};
  const threads = { head_sha: HEAD, threads: [], truncated: false };
  mockIPC((cmd, args) => {
    if (failing.has(cmd)) throw { kind: "store", message: `${cmd} failed` };
    const input = args as { draft?: object; id?: number; body?: string; blobs?: { old_blob: string } };
    switch (cmd) {
      case "list_watched_repos":
      case "list_open_reviews":
      case "viewed_files":
      case "kept_answers":
        return [];
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: HEAD };
      case "pull_overview":
        return { title: "Fix", author: "mona", body: null, base_sha: "b".repeat(40), ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "changed_files":
        return FILES;
      case "file_diff":
        return input.blobs?.old_blob.startsWith("1") ? { kind: "binary" } : diff;
      case "pull_trust":
        return { trusted: true, head_repo: "same" };
      case "review_threads":
        return waitForThreads ? new Promise((resolve) => (threadsArrive = () => resolve(threads))) : threads;
      case "moved_blocks":
        return waitForMoves ? new Promise((resolve) => (movesArrive = () => resolve(moves))) : moves;
      case "reanchor_drafts":
        return stored;
      case "create_draft":
        return { ...input.draft, id: 100, head_sha: HEAD, stale: false, kind: null };
      case "edit_draft":
        return { ...stored.find(({ id }) => id === input.id), body: input.body };
      case "delete_draft":
        return null;
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push("/review/github.com/octocat/Hello-World/1347");
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  const viewer = () => wrapper.get("[data-testid=diff-viewer]");
  const open = async (path: string) => {
    await wrapper.get(`[data-testid=drawer] button[title='Modified: ${path}']`).trigger("click");
    await flushPromises();
  };
  const clickLine = async (line: number, root: Root = viewer()) => {
    const number = root.findAll(".cm-lineNumbers .cm-gutterElement").find((el) => el.text() === String(line));
    if (!number) throw new Error(`no line number ${line}`);
    number.element.dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
    await flushPromises();
  };
  const box = () => viewer().get("[data-testid=comment-box]");
  const cards = () => viewer().findAll("[data-testid=draft]");
  const entries = () => wrapper.findAll("[data-testid=review-entry]");
  const text = (root: Root) => root.get<HTMLTextAreaElement>("textarea").element;
  const choose = async (label: string) => {
    const option = viewer().findAll("label").find((el) => el.text() === label);
    await option!.get("input").setValue();
    await flushPromises();
  };
  return { wrapper, viewer, open, clickLine, box, cards, entries, text, choose, failing, threadsArrive: async () => (threadsArrive(), flushPromises()), movesArrive: async () => (movesArrive(), flushPromises()) };
}

/** The text of what is drawn just above `inside`, a box or a comment. */
function above(inside: Root): string {
  return inside.element.closest(".cm-on-screen")?.previousElementSibling?.textContent ?? "";
}

/** The elements scrolled to from here on. */
function scrolledTo() {
  const spy = vi.spyOn(Element.prototype, "scrollIntoView").mockImplementation(() => {});
  return (inside: Root) => spy.mock.contexts.some((element) => (element as Element).contains(inside.element));
}
/** Lets the diff settle after it scrolls. */
const settle = async () => {
  await new Promise((resolve) => setTimeout(resolve, 150));
  await flushPromises();
};

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  localStorage.clear();
  vi.restoreAllMocks();
});

describe("Pending comments in the diff", () => {
  it("shows them as escaped Markdown, marked Pending", async () => {
    const { open, cards } = await mountApp([draft({ body: "**Rename** <img src=x>" })]);
    await open(PATH);

    const [card] = cards();
    expect(card.text()).toContain("Pending");
    expect(card.get("strong").text()).toBe("Rename");
    expect(card.find("img").exists()).toBe(false);
  });

  it("puts one on a deleted line under its deleted chunk in unified view, and under the line in split view", async () => {
    const { open, viewer, cards, choose } = await mountApp([draft({ anchor: onLine(3, "LEFT") })]);
    await open(PATH);
    expect(above(cards()[0])).toBe("old aold bold c");

    await choose("Split");
    expect(above(viewer().get(".cm-merge-a [data-testid=draft]"))).toBe("old b");
    expect(viewer().find(".cm-merge-b [data-testid=draft]").exists()).toBe(false);
  });

  it("lists file comments, and line comments whose line can't be shown, at the top of the file", async () => {
    const { open, viewer } = await mountApp([
      draft({ body: "On the file.", anchor: { kind: "file" } }),
      draft({ id: 2, body: "Past the end.", anchor: onLine(900) }),
      draft({ id: 3, body: "On the image.", path: "assets/logo.png", anchor: onLine(1) }),
    ]);
    const top = () => viewer().findAll("[data-testid=file-comments] [data-testid=draft]").map((card) => card.text());

    await open(PATH);
    expect(top()).toEqual([expect.stringContaining("On the file."), expect.stringMatching(/line 900.*Past the end\./s)]);
    await open("assets/logo.png");
    expect(top()).toEqual([expect.stringMatching(/line 1.*On the image\./s)]);
  });

  it("writes, edits and deletes a comment on a file with no text diff", async () => {
    const { wrapper, open, viewer, box, cards } = await mountApp([draft({ path: "assets/logo.png", anchor: { kind: "file" } })]);
    await open(PATH);

    await wrapper.get("[aria-label='Comment on file: assets/logo.png']").trigger("click");
    await flushPromises();
    expect(viewer().text()).toContain("Binary file not shown.");
    await box().get("textarea").setValue("Too big.");
    await box().get("form").trigger("submit");
    await flushPromises();
    expect(cards().map((card) => card.text())).toEqual([expect.stringContaining("Rename."), expect.stringContaining("Too big.")]);

    await cards()[0].get("[data-testid=edit-draft]").trigger("click");
    await cards()[0].get("textarea").setValue("Smaller?");
    await cards()[0].get("form").trigger("submit");
    await flushPromises();
    expect(cards()[0].text()).toContain("Smaller?");
    await cards()[1].get("[data-testid=delete-draft]").trigger("click");
    await flushPromises();
    expect(cards()).toHaveLength(1);
  });

  it("opens a file from the tree to comment on it, even from the Overview", async () => {
    const { wrapper, open, viewer } = await mountApp();
    await open(PATH);
    await wrapper.findAll("[role=tab]").find((tab) => tab.text() === "Overview")!.trigger("click");

    await wrapper.get(`[aria-label='Comment on file: ${PATH}']`).trigger("click");
    await flushPromises();
    expect(viewer().find("[data-testid=file-comments] [data-testid=comment-box]").exists()).toBe(true);
  });
});

describe("The comment box's place", () => {
  it.each([PATH, "assets/logo.png"])("is scrolled to at the top of the file already open, %s", async (path) => {
    const { wrapper, open, box } = await mountApp();
    await open(path);
    const reached = scrolledTo();
    await wrapper.get(`[aria-label='Comment on file: ${path}']`).trigger("click");
    await settle();
    expect(reached(box())).toBe(true);
  });

  it.each(["box", "draft"])("isn't hidden by an exact move found later: %s", async (shown) => {
    const diff: FileDiff = { kind: "text", old: `top\nold\n${REST}`, new: `top\nn1\nn2\nn3\n${REST}`, hunks: [{ old_start: 2, old_lines: 1, new_start: 2, new_lines: 3 }] };
    const move: MovedBlock = { old: { path: "src/other.rs", start: 2, lines: 3 }, new: { path: PATH, start: 2, lines: 3 }, kind: "exact" };
    const { viewer, open, clickLine, box, cards, movesArrive } = await mountApp([], { diff, moves: [move], waitForMoves: true });
    await open(PATH);
    await clickLine(3);
    await box().get("textarea").setValue("Why here?");
    if (shown === "draft") {
      await box().get("form").trigger("submit");
      await flushPromises();
    }

    await movesArrive();

    expect(viewer().find("[data-testid=move-toggle]").exists()).toBe(true);
    expect(shown === "box" ? above(box()) : above(cards()[0])).toBe("n2");
  });
});

describe("Unsaved text", () => {
  const changes: [string, (app: Awaited<ReturnType<typeof mountApp>>) => Promise<unknown>][] = [
    ["the layout changes", ({ choose }) => choose("Split")],
    ["unchanged lines are shown", ({ choose }) => choose("Full file")],
    ["whitespace is ignored", ({ choose }) => choose("Ignore whitespace")],
    ["another file is shown and this one again", async ({ open }) => (await open("src/other.rs"), await open(PATH))],
  ];

  it.each(changes)("stays in the box when %s", async (_, change) => {
    const app = await mountApp();
    await app.open(PATH);
    await app.clickLine(2);
    await app.box().get("textarea").setValue("Half written");
    const before = app.box().element;

    await change(app);

    // Otherwise this shows nothing: the text would survive in an element that was kept.
    expect(app.box().element).not.toBe(before);
    expect(app.text(app.box()).value).toBe("Half written");
  });

  it.each(changes)("stays in an edit when %s", async (_, change) => {
    const app = await mountApp([draft()]);
    await app.open(PATH);
    await app.cards()[0].get("[data-testid=edit-draft]").trigger("click");
    await app.cards()[0].get("textarea").setValue("Half edited");

    await change(app);

    expect(app.text(app.cards()[0]).value).toBe("Half edited");
  });

  it("stays, with the keyboard and the cursor, when the threads arrive", async () => {
    const { open, clickLine, box, text, threadsArrive } = await mountApp([], { waitForThreads: true });
    await open(PATH);
    await clickLine(2);
    await box().get("textarea").setValue("Half written");
    text(box()).setSelectionRange(4, 4);

    await threadsArrive();

    expect(text(box()).value).toBe("Half written");
    expect(document.activeElement).toBe(text(box()));
    expect(text(box()).selectionStart).toBe(4);
  });

  it("isn't lost when a box and an edit are open and one is saved", async () => {
    const { open, clickLine, box, cards, text } = await mountApp([draft()]);
    await open(PATH);
    await clickLine(3);
    await box().get("textarea").setValue("New one");
    await cards()[0].get("[data-testid=edit-draft]").trigger("click");
    await cards()[0].get("textarea").setValue("Edited");

    await cards()[0].get("form").trigger("submit");
    await flushPromises();

    expect(cards()[0].text()).toContain("Edited");
    expect(text(box()).value).toBe("New one");
  });

  it("isn't in the next comment after Cancel", async () => {
    const { open, clickLine, box, text } = await mountApp();
    await open(PATH);
    await clickLine(2);
    await box().get("textarea").setValue("Never mind");
    await box().findAll("button").find((button) => button.text() === "Cancel")!.trigger("click");
    await clickLine(2);
    expect(text(box()).value).toBe("");
  });
});

describe("A failed save", () => {
  it("keeps the text and says why in the box, leaving the panel hidden", async () => {
    const { wrapper, open, clickLine, box, cards, text, failing } = await mountApp();
    await open(PATH);
    await wrapper.get("[aria-label='Hide review panel']").trigger("click");
    await clickLine(2);
    await box().get("textarea").setValue("Rename this.");
    failing.add("create_draft");
    await box().get("form").trigger("submit");
    await flushPromises();

    expect(box().get("[role=alert]").text()).toBe("create_draft failed");
    expect(text(box()).value).toBe("Rename this.");
    expect(wrapper.get("[data-testid=review-panel]").isVisible()).toBe(false);

    failing.clear();
    await box().get("form").trigger("submit");
    await flushPromises();
    expect(cards()).toHaveLength(1);
  });

  it("says why by the comment when an edit or a delete fails", async () => {
    const { open, cards, text, failing } = await mountApp([draft()]);
    await open(PATH);
    failing.add("edit_draft").add("delete_draft");

    await cards()[0].get("[data-testid=delete-draft]").trigger("click");
    await flushPromises();
    expect(cards()[0].get("[role=alert]").text()).toBe("delete_draft failed");
    await cards()[0].get("[data-testid=edit-draft]").trigger("click");
    await cards()[0].get("textarea").setValue("Edited");
    await cards()[0].get("form").trigger("submit");
    await flushPromises();
    expect(cards()[0].get("[role=alert]").text()).toBe("edit_draft failed");
    expect(text(cards()[0]).value).toBe("Edited");
  });
});

describe("Your review's list", () => {
  it("says where each comment is and its first line", async () => {
    const { entries } = await mountApp([draft({ body: "\nRename.\nIt shadows." }), draft({ id: 2, anchor: { kind: "file" } })]);
    expect(entries()[0].text()).toMatch(/src\/greet\.rs, line 2.*Rename\./s);
    expect(entries()[0].text()).not.toContain("It shadows.");
    expect(entries()).toHaveLength(2);
  });

  it("goes to a comment in another file, from the Overview", async () => {
    const { entries, cards } = await mountApp([draft()]);
    const reached = scrolledTo();
    await entries()[0].get("button").trigger("click");
    await flushPromises();
    await settle();
    expect(reached(cards()[0])).toBe(true);
  });

  it("doesn't go back there when another comment starts before the threads arrive", async () => {
    const { open, entries, cards, clickLine, box } = await mountApp([draft()], { waitForThreads: true });
    await open(PATH);
    await entries()[0].get("button").trigger("click");
    await settle();

    const reached = scrolledTo();
    await clickLine(4);
    await settle();
    expect(reached(box())).toBe(true);
    expect(reached(cards()[0])).toBe(false);
  });

  it("goes to a comment again once the threads arrive, as they can push it away", async () => {
    const { open, entries, cards, threadsArrive } = await mountApp([draft()], { waitForThreads: true });
    await open(PATH);
    await entries()[0].get("button").trigger("click");
    await settle();

    const reached = scrolledTo();
    await threadsArrive();
    await settle();
    expect(reached(cards()[0])).toBe(true);
  });

  it("goes to a file comment", async () => {
    const { entries, cards } = await mountApp([draft({ anchor: { kind: "file" } })]);
    const reached = scrolledTo();
    await entries()[0].get("button").trigger("click");
    await flushPromises();
    expect(reached(cards()[0])).toBe(true);
  });

  it("opens the fold that hides a comment", async () => {
    localStorage.setItem(DIFF_LAYOUT_KEY, "split");
    localStorage.setItem(COLLAPSE_UNCHANGED_KEY, "true");
    const { open, entries, cards } = await mountApp([draft({ anchor: onLine(20) })]);
    await open(PATH);
    expect(cards()).toHaveLength(0);

    await entries()[0].get("button").trigger("click");
    await settle();
    expect(above(cards()[0])).toBe("same 17");
  });

  it("expands a collapsed move that hides a comment, which otherwise starts expanded", async () => {
    const move: MovedBlock = { old: { path: "src/other.rs", start: 2, lines: 1 }, new: { path: PATH, start: 2, lines: 1 }, kind: "exact" };
    const { viewer, open, entries, cards } = await mountApp([draft()], { moves: [move] });
    await open(PATH);
    expect(cards()).toHaveLength(1);
    expect(viewer().findAll(".cm-line").map((line) => line.text())).toContain("new");

    await viewer().get("[data-testid=move-toggle]").trigger("click");
    expect(viewer().findAll(".cm-line").map((line) => line.text())).not.toContain("new");
    await entries()[0].get("button").trigger("click");
    await settle();
    expect(viewer().findAll(".cm-line").map((line) => line.text())).toContain("new");
    expect(cards()).toHaveLength(1);
  });

  it("keeps Edit and Delete on a comment whose file isn't in the PR", async () => {
    const { entries } = await mountApp([draft({ path: "gone.rs" })]);
    expect(entries()[0].find("[data-testid=edit-draft]").exists()).toBe(true);
    expect(entries()[0].find("[data-testid=delete-draft]").exists()).toBe(true);
  });
});
