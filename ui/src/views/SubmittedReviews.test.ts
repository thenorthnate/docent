import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, OpenReview, PullOverview, SubmittedReview } from "@/lib/review";
import { useReviewStore } from "@/stores/review";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const NOW = "2026-11-13T12:00:00Z";

const path = (number: number) => `/review/github.com/octocat/api/${number}`;

const FILES: ChangedFile[] = ["src/a.ts", "src/b.ts"].map((name, i) => ({
  path: name, old_path: null, status: "modified", lines: { added: 1, deleted: 1 }, old_blob: `${i + 1}`.repeat(40), new_blob: `${i + 3}`.repeat(40),
}));

function overview(overrides: Partial<PullOverview> = {}): PullOverview {
  return { title: "Fix the greeting", author: "mona", body: null, base_sha: BASE, ci: "passing", checks: [], timeline: [], timeline_truncated: false, your_review: null, ...overrides };
}

const approved = (at: string): SubmittedReview => ({ verdict: "approved", at });

/** What the fake core answers, which a test can change as it goes. */
function fakeCore() {
  return {
    overview: overview() as PullOverview | { kind: string; message: string },
    /** What submitting fails with. */
    submitFails: null as { kind: string; message: string } | null,
    /** What the PR's overview becomes once a review is submitted. */
    afterSubmit: overview({
      your_review: approved(NOW),
      timeline: [{ kind: "review", author: "octocat", verdict: "approved", body: "Looks good.", at: NOW }],
    }) as PullOverview | { kind: string; message: string },
    open: [] as OpenReview[],
    calls: [] as string[],
  };
}

async function mountApp(core: ReturnType<typeof fakeCore>, at = path(1347)) {
  mockIPC((cmd) => {
    core.calls.push(cmd);
    switch (cmd) {
      case "list_open_reviews":
        return core.open;
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: HEAD };
      case "pull_overview":
        if ("kind" in core.overview) throw core.overview;
        return core.overview;
      case "submit_review":
        if (core.submitFails) throw core.submitFails;
        core.overview = core.afterSubmit;
        return null;
      case "changed_files":
        return FILES;
      case "file_diff":
        return { kind: "text", old: "old\n", new: "new\n", hunks: [{ old_start: 1, old_lines: 1, new_start: 1, new_lines: 1 }] };
      case "review_threads":
        return { threads: [], truncated: false };
      case "list_watched_repos":
      case "viewed_files":
      case "moved_blocks":
      case "reanchor_drafts":
      case "list_drafts":
        return [];
      default:
        return null;
    }
  });
  const pinia = createPinia();
  const router = createAppRouter(createMemoryHistory());
  await router.push(at);
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [pinia, router] }, attachTo: document.body });
  await flushPromises();
  const go = async (to: string) => {
    await router.push(to);
    await flushPromises();
  };
  const submit = async () => {
    await wrapper.get("[data-testid=submit-review]").trigger("click");
    await wrapper.get("[data-testid=submit-review-form] input[value=approve]").setValue(true);
    await wrapper.get("[data-testid=submit-review-form]").trigger("submit");
    await flushPromises();
  };
  const yours = () => wrapper.find("[data-testid=your-latest-review]");
  return { wrapper, store: useReviewStore(pinia), go, submit, yours };
}

enableAutoUnmount(afterEach);
beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date", "setInterval", "clearInterval"] });
  vi.setSystemTime(new Date(NOW));
});
afterEach(() => {
  vi.useRealTimers();
  clearMocks();
  localStorage.clear();
});

describe("your latest review in the header", () => {
  it.each([
    ["approved", "You approved 5m ago"],
    ["changes_requested", "You requested changes 5m ago"],
    ["commented", "You reviewed 5m ago"],
    ["dismissed", "You had a review dismissed 5m ago"],
  ] as const)("says what a review that was %s said, and when", async (verdict, text) => {
    const core = fakeCore();
    core.overview = overview({ your_review: { verdict, at: "2026-11-13T11:55:00Z" } });

    const { yours } = await mountApp(core);

    expect(yours().text()).toBe(text);
  });

  it("shows nothing for a PR you haven't reviewed", async () => {
    const { yours } = await mountApp(fakeCore());

    expect(yours().exists()).toBe(false);
  });

  it("keeps its age current while the PR stays open", async () => {
    const core = fakeCore();
    core.overview = overview({ your_review: approved(NOW) });
    const { yours } = await mountApp(core);
    expect(yours().text()).toBe("You approved just now");

    vi.advanceTimersByTime(3 * 60_000);
    await flushPromises();

    expect(yours().text()).toBe("You approved 3m ago");
  });
});

describe("after submitting a review", () => {
  it.each([
    ["it", null],
    ["one whose drafts weren't cleared", { kind: "submitted_not_cleared", message: "disk full" }],
  ])("shows %s in the header and the Timeline without reopening the PR", async (_case, submitFails) => {
    const core = fakeCore();
    core.submitFails = submitFails;
    const { wrapper, submit, yours } = await mountApp(core);
    if (submitFails) core.overview = core.afterSubmit;

    await submit();

    expect(yours().text()).toBe("You approved just now");
    expect(wrapper.get("section[aria-label=Timeline]").text()).toContain("Looks good.");
  });

  it("keeps the selected file and the diff, even if the base branch moved meanwhile", async () => {
    const core = fakeCore();
    core.afterSubmit = overview({ your_review: approved(NOW), base_sha: "c".repeat(40) });
    const { wrapper, store, submit, yours } = await mountApp(core);
    store.select(FILES[1]);
    await vi.waitFor(() => expect(wrapper.find(".cm-editor").exists()).toBe(true));
    const editor = wrapper.get(".cm-editor").element;

    await submit();

    expect(yours().exists()).toBe(true);
    expect(store.currentFile).toEqual(FILES[1]);
    expect(wrapper.get(".cm-editor").element).toBe(editor);
    expect(core.calls.filter((cmd) => cmd === "changed_files")).toHaveLength(1);
  });

  it("says so when the page can't be refreshed, keeping what it showed", async () => {
    const core = fakeCore();
    core.afterSubmit = { kind: "unreachable", message: "Could not reach github.com" };
    const { wrapper, submit } = await mountApp(core);

    await submit();

    const alert = wrapper.get("[data-testid=refresh-error]");
    expect(alert.text()).toBe("Review submitted, but this page couldn't be refreshed.");
    expect(alert.attributes("title")).toBe("Could not reach github.com");
    expect(wrapper.find("section[aria-label=Timeline]").exists()).toBe(true);
  });

  it("doesn't refresh after a submit that failed", async () => {
    const core = fakeCore();
    core.submitFails = { kind: "unreachable", message: "timed out" };
    const { submit } = await mountApp(core);

    await submit();

    expect(core.calls.filter((cmd) => cmd === "pull_overview")).toHaveLength(1);
  });
});
