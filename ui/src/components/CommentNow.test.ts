import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, Draft, DraftAnchor, FileDiff, ReviewThread } from "@/lib/review";
import { COLLAPSE_UNCHANGED_KEY, DIFF_LAYOUT_KEY } from "@/stores/diffView";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };

const FILE: ChangedFile = { path: "src/greet.rs", old_path: null, status: "modified", lines: { added: 1, deleted: 1 }, old_blob: "1".repeat(40), new_blob: "2".repeat(40) };
const DIFF: FileDiff = { kind: "text", old: "l1\nold\nl3\nl4\nl5\nl6\nl7\nl8\n", new: "l1\nnew\nl3\nl4\nl5\nl6\nl7\nl8\n", hunks: [{ old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 }] };
const DRAFT: Draft = { id: 1, path: FILE.path, anchor: { kind: "file" }, body: "A draft.", head_sha: HEAD, stale: false, kind: null };

type PostArgs = { pr: typeof PR; headSha: string; comment: { path: string; anchor: DraftAnchor; body: string } };

function thread(anchor: DraftAnchor, body: string, id: number): ReviewThread {
  const on = anchor.kind === "lines" ? anchor : null;
  return {
    reply_to: id, path: FILE.path, side: on?.side === "LEFT" ? "left" : "right", line: on?.end ?? null, start_line: on && on.start !== on.end ? on.start : null,
    original_line: on?.end ?? null, subject: on ? "line" : "file", resolved: false, diff_hunk: "", comments: [{ author: "octocat", body, at: "2026-12-08T09:00:00Z" }],
  };
}

/** The app at the PR's one file, over a fake core with `existing` threads and one draft. `post` answers `post_comment`. */
async function mountApp(post: (args: PostArgs) => unknown = ({ comment }) => thread(comment.anchor, comment.body, 200), existing: ReviewThread[] | Promise<ReviewThread[]> = []) {
  const posted: PostArgs[] = [];
  mockIPC(async (cmd, args) => {
    switch (cmd) {
      case "list_watched_repos":
      case "list_open_reviews":
      case "viewed_files":
      case "moved_blocks":
      case "kept_answers":
        return [];
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: HEAD };
      case "pull_overview":
        return { title: "Fix", author: "mona", body: null, base_sha: BASE, ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "changed_files":
        return [{ ...FILE }];
      case "file_diff":
        return DIFF;
      case "pull_trust":
        return { trusted: true, head_repo: "same" };
      case "review_threads":
        return { head_sha: HEAD, threads: await existing, truncated: false };
      case "reanchor_drafts":
        return [DRAFT];
      case "post_comment":
        posted.push(args as PostArgs);
        return post(args as PostArgs);
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push("/review/github.com/octocat/Hello-World/1347");
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  await wrapper.get("[data-testid=drawer]").findAll("button[title]")[0].trigger("click");
  await flushPromises();
  const viewer = () => wrapper.get("[data-testid=diff-viewer]");
  const box = () => viewer().get("[data-testid=comment-box]");
  const clickLine = async (line: number, side = "", init: MouseEventInit = {}) => {
    const number = viewer().findAll(`${side} .cm-lineNumbers .cm-gutterElement`).find((el) => el.text() === String(line));
    number!.element.dispatchEvent(new MouseEvent("mousedown", { bubbles: true, ...init }));
    await flushPromises();
  };
  const commentNow = async (body: string) => {
    await box().get("textarea").setValue(body);
    await box().get("[data-testid=comment-now]").trigger("click");
    await flushPromises();
  };
  return { wrapper, posted, viewer, box, clickLine, commentNow };
}

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  localStorage.clear();
});

describe("Comment now", () => {
  it("posts a line comment and shows it under its line in place of the box, leaving the pending comments alone", async () => {
    const { wrapper, posted, viewer, clickLine, commentNow } = await mountApp();

    await clickLine(2);
    await commentNow("Rename this.");

    expect(posted).toEqual([
      { pr: PR, headSha: HEAD, comment: { path: FILE.path, anchor: { kind: "lines", side: "RIGHT", start: 2, end: 2 }, body: "Rename this." } },
    ]);
    const card = viewer().get(".cm-review-thread");
    expect(card.text()).toContain("Rename this.");
    expect(card.element.previousElementSibling?.textContent).toBe("new");
    expect(viewer().find("[data-testid=comment-box]").exists()).toBe(false);
    expect(wrapper.findAll("[data-testid=review-entry]").map((entry) => entry.text())).toEqual([expect.stringContaining("A draft.")]);
  });

  it("posts a range on the old side in the split view", async () => {
    localStorage.setItem(DIFF_LAYOUT_KEY, "split");
    const { posted, viewer, clickLine, commentNow } = await mountApp();

    await clickLine(1, ".cm-merge-a");
    await clickLine(2, ".cm-merge-a", { shiftKey: true });
    await commentNow("Why remove this?");

    expect(posted[0].comment.anchor).toEqual({ kind: "lines", side: "LEFT", start: 1, end: 2 });
    expect(viewer().get(".cm-merge-a .cm-review-thread").text()).toContain("Lines 1–2");
    expect(viewer().find(".cm-merge-b .cm-review-thread").exists()).toBe(false);
  });

  it("posts a file comment and shows it at the top of the file", async () => {
    const { wrapper, posted, viewer, commentNow } = await mountApp();

    await wrapper.get("[aria-label='Comment on file: src/greet.rs']").trigger("click");
    await commentNow("Split this file.");

    expect(posted[0].comment.anchor).toEqual({ kind: "file" });
    expect(viewer().get("[data-testid=file-threads]").text()).toContain("Split this file.");
  });

  it("keeps the text in the box with the error when it can't be posted, until it is", async () => {
    let fail = true;
    const { viewer, box, clickLine, commentNow } = await mountApp(({ comment }) => {
      if (fail) throw { kind: "unreachable", message: "Could not reach github.com." };
      return thread(comment.anchor, comment.body, 200);
    });

    await clickLine(2);
    await commentNow("Rename this.");

    expect(box().get("[role=alert]").text()).toBe("Could not reach github.com.");
    expect(box().get<HTMLTextAreaElement>("textarea").element.value).toBe("Rename this.");
    expect(viewer().find(".cm-review-thread").exists()).toBe(false);

    fail = false;
    await box().get("[data-testid=comment-now]").trigger("click");
    await flushPromises();
    expect(viewer().findAll(".cm-review-thread")).toHaveLength(1);
    await clickLine(3);
    expect(viewer().text()).not.toContain("Could not reach github.com.");
  });

  it("can't be changed, sent again or cancelled while it's posting", async () => {
    let answer: (posted: ReviewThread) => void = () => {};
    const { posted, viewer, box, clickLine, commentNow } = await mountApp(() => new Promise<ReviewThread>((resolve) => (answer = resolve)));

    await clickLine(2);
    await commentNow("Rename this.");

    expect(box().get("textarea").attributes("readonly")).toBeDefined();
    const buttons = box().findAll<HTMLButtonElement>("button:not([role=tab])");
    expect(buttons.map((b) => b.element.disabled)).toEqual(buttons.map(() => true));
    // Moving it to another line keeps the box open, but what it holds has gone out.
    await clickLine(3);
    answer(thread(posted[0].comment.anchor, "Rename this.", 200));
    await flushPromises();
    expect(posted).toHaveLength(1);
    expect(viewer().find("[data-testid=comment-box]").exists()).toBe(false);
  });

  it("keeps a reply being written in another thread", async () => {
    const { viewer, clickLine, commentNow } = await mountApp(undefined, [thread({ kind: "lines", side: "RIGHT", start: 3, end: 3 }, "Already here.", 100)]);
    await viewer().get(".cm-review-thread textarea").setValue("Half a reply");

    await clickLine(2);
    await commentNow("Rename this.");

    const cards = viewer().findAll(".cm-review-thread");
    expect(cards.map((card) => card.find("textarea").element.value)).toEqual(["", "Half a reply"]);
  });

  it("shows the comment once, whether threads that load after it was posted have it or not", async () => {
    for (const included of [false, true]) {
      let load: (threads: ReviewThread[]) => void = () => {};
      const { wrapper, viewer, clickLine, commentNow } = await mountApp(undefined, new Promise((resolve) => (load = resolve)));
      await clickLine(2);
      await commentNow("Rename this.");
      expect(viewer().findAll(".cm-review-thread")).toHaveLength(1);

      const other = thread({ kind: "lines", side: "RIGHT", start: 3, end: 3 }, "Already here.", 100);
      load(included ? [other, thread({ kind: "lines", side: "RIGHT", start: 2, end: 2 }, "Rename this.", 200)] : [other]);
      await flushPromises();

      const shown = viewer().findAll(".cm-review-thread .markdown").map((comment) => comment.text());
      expect(shown, `included: ${included}`).toEqual(["Rename this.", "Already here."]);
      wrapper.unmount();
    }
  });

  it("shows the comment once when the threads that load before the answer already have it", async () => {
    let load: (threads: ReviewThread[]) => void = () => {};
    let answer: (posted: ReviewThread) => void = () => {};
    const { viewer, clickLine, commentNow } = await mountApp(
      () => new Promise<ReviewThread>((resolve) => (answer = resolve)),
      new Promise((resolve) => (load = resolve)),
    );
    const posted = () => thread({ kind: "lines", side: "RIGHT", start: 2, end: 2 }, "Rename this.", 200);
    await clickLine(2);
    await commentNow("Rename this.");

    load([posted()]);
    await flushPromises();
    answer(posted());
    await flushPromises();

    expect(viewer().findAll(".cm-review-thread")).toHaveLength(1);
  });

  it("shows the comment even when the other threads couldn't load", async () => {
    const failed = Promise.reject({ kind: "unreachable", message: "Could not reach github.com." });
    const { viewer, clickLine, commentNow } = await mountApp(undefined, failed);

    await clickLine(2);
    await commentNow("Rename this.");

    expect(viewer().get(".cm-review-thread").text()).toContain("Rename this.");
  });

  it("keeps the text and shows the error when it was moved to a line GitHub won't take while posting", async () => {
    localStorage.setItem(COLLAPSE_UNCHANGED_KEY, "false");
    let refuse: (err: unknown) => void = () => {};
    const { box, clickLine, commentNow } = await mountApp(() => new Promise((_, reject) => (refuse = reject)));
    await clickLine(2);
    await commentNow("Rename this.");

    await clickLine(8);
    const cancel = box().findAll<HTMLButtonElement>("button").find((button) => button.text() === "Cancel");
    expect(cancel?.element.disabled).toBe(true);
    refuse({ kind: "unreachable", message: "Could not reach github.com." });
    await flushPromises();

    expect(box().get("[role=alert]").text()).toBe("Could not reach github.com.");
    await clickLine(2);
    expect(box().get<HTMLTextAreaElement>("textarea").element.value).toBe("Rename this.");
  });

  it("is off for a blank comment", async () => {
    const { box, clickLine } = await mountApp();

    await clickLine(2);
    await box().get("textarea").setValue(" \n");

    expect(box().get<HTMLButtonElement>("[data-testid=comment-now]").element.disabled).toBe(true);
  });
});
