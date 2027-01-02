import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, OpenReview, PullOverview, SubmittedReview } from "@/lib/review";
import type { PullSummary, Section } from "@/stores/inbox";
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

const open = (number: number): OpenReview => ({ host: "github.com", owner: "octocat", repo: "api", number, title: `PR ${number}` });

/** `number` as an inbox section lists it. The forge may spell the repo in another case than the worktree's record. */
function pull(number: number, overrides: Partial<PullSummary> = {}): PullSummary {
  return {
    host: "github.com", owner: "OctoCat", repo: "API", number, title: `PR ${number}`, author: "mona", created_at: NOW, body: null, details: null,
    updated_since_review: false, moved_by_hand: false, ...overrides,
  };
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
    /** The inbox's sections; those left out are empty. */
    sections: {} as Partial<Record<Section, PullSummary[]>>,
    /** What the inbox's searches fail with. */
    searchFails: null as string | null,
    /** The inbox's searches don't answer until this does. */
    hold: undefined as Promise<void> | undefined,
    calls: [] as string[],
    /** Commands that don't answer until these do. */
    holds: {} as Record<string, Promise<void> | undefined>,
  };
}

async function mountApp(core: ReturnType<typeof fakeCore>, at = path(1347)) {
  const answer = (cmd: string, args: unknown): unknown => {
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
        return { head_sha: HEAD, threads: [], truncated: false };
      case "list_watched_repos":
        return [{ id: 1 }];
      case "list_sections":
        if (core.searchFails) throw core.searchFails;
        return Promise.resolve(core.hold).then(() =>
          (args as { sections: Section[] }).sections.map((section) => ({ pulls: core.sections[section] ?? [], failures: [], incomplete: [] })),
        );
      case "viewed_files":
      case "moved_blocks":
      case "reanchor_drafts":
      case "list_drafts":
        return [];
      default:
        return null;
    }
  };
  mockIPC((cmd, args) => {
    core.calls.push(cmd);
    const held = core.holds[cmd];
    return held ? held.then(() => answer(cmd, args)) : answer(cmd, args);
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
  const numbers = (list: string) => wrapper.findAll(`[data-testid=${list}] [data-testid=review-number]`).map((n) => n.text());
  /** The PRs in Open reviews' main list and in its Waiting on author group, and those marked updated. */
  const groups = () => ({
    main: numbers("open-reviews-list"),
    waiting: numbers("open-reviews-waiting"),
    updated: wrapper.findAll("[data-testid=open-reviews] li").filter((row) => row.find("[data-testid=review-updated]").exists()).map((row) => row.get("[data-testid=review-number]").text()),
  });
  const count = (cmd: string) => core.calls.filter((call) => call === cmd).length;
  return { wrapper, store: useReviewStore(pinia), go, submit, yours, groups, count };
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

  it("still opens the PR if you left and came back before the submit finished", async () => {
    const core = fakeCore();
    const { wrapper, go, submit, yours } = await mountApp(core);
    const release: Record<string, () => void> = {};
    const hold = (cmd: string) => (core.holds[cmd] = new Promise((resolve) => (release[cmd] = resolve)));
    hold("submit_review");
    await submit();
    await go(path(88));
    hold("pull_overview");
    await go(path(1347));

    release.submit_review();
    await flushPromises();
    release.pull_overview();
    await flushPromises();

    expect(yours().text()).toBe("You approved just now");
    expect(wrapper.find("section[aria-label=Timeline]").exists()).toBe(true);
    expect(wrapper.findAll("[data-testid=file-name]")).toHaveLength(2);
  });

  it("doesn't refresh after a submit that failed", async () => {
    const core = fakeCore();
    core.submitFails = { kind: "unreachable", message: "timed out" };
    const { submit } = await mountApp(core);

    await submit();

    expect(core.calls.filter((cmd) => cmd === "pull_overview")).toHaveLength(1);
  });
});

describe("Open reviews' Waiting on author group", () => {
  /** A core with #1347, #88 and #7 open, whose inbox lists `sections`. */
  function coreWith(sections: Partial<Record<Section, PullSummary[]>>) {
    const core = fakeCore();
    core.open = [open(1347), open(88), open(7)];
    core.sections = sections;
    return core;
  }

  /** Moves the clock on by `seconds`. */
  const wait = (seconds: number) => vi.setSystemTime(Date.now() + seconds * 1000);

  it("groups the PRs the inbox has waiting, by review or by hand, and marks those updated since", async () => {
    const { wrapper, groups } = await mountApp(coreWith({
      review_requested: [pull(1347, { updated_since_review: true })],
      waiting_on_author: [pull(88), pull(7, { moved_by_hand: true })],
    }), "/review");

    expect(groups()).toEqual({ main: ["#1347"], waiting: ["#88", "#7"], updated: ["#1347"] });
    expect(wrapper.get("[data-testid=open-reviews-waiting] h4").text()).toBe("Waiting on author 2");
    expect(wrapper.get("[data-testid=review-updated]").text()).toBe("Updated since your review");
  });

  it("has no group when nothing waits, and leaves out PRs that aren't open here", async () => {
    const { wrapper, groups } = await mountApp(coreWith({ waiting_on_author: [pull(500)] }), "/review");

    expect(groups()).toEqual({ main: ["#1347", "#88", "#7"], waiting: [], updated: [] });
    expect(wrapper.find("[data-testid=open-reviews-waiting]").exists()).toBe(false);
  });

  it("collapses with the rest, and is in the heading's count", async () => {
    const { wrapper, groups } = await mountApp(coreWith({ waiting_on_author: [pull(88)] }), "/review");
    const toggle = wrapper.get("[data-testid=open-reviews] h3 button");
    expect(toggle.text()).toBe("Open reviews 3");

    await toggle.trigger("click");

    expect(toggle.text()).toBe("Open reviews 3");
    expect(groups()).toEqual({ main: [], waiting: [], updated: [] });
    expect(wrapper.text()).not.toContain("Waiting on author");
  });

  it("keeps every PR in the main list while the inbox loads", async () => {
    const core = coreWith({ waiting_on_author: [pull(88)] });
    let release: () => void = () => {};
    core.hold = new Promise((resolve) => (release = resolve));
    const { groups } = await mountApp(core, "/review");
    expect(groups().main).toEqual(["#1347", "#88", "#7"]);

    release();
    await flushPromises();

    expect(groups()).toMatchObject({ main: ["#1347", "#7"], waiting: ["#88"] });
  });

  it("keeps every PR in the main list when the inbox can't be read", async () => {
    const core = coreWith({ waiting_on_author: [pull(88)] });
    core.searchFails = "GitHub answered 403.";

    const { groups } = await mountApp(core, "/review");

    expect(groups()).toEqual({ main: ["#1347", "#88", "#7"], waiting: [], updated: [] });
  });

  it("reuses a recent inbox load, and loads again once it's old and another PR is opened", async () => {
    const { go, count } = await mountApp(coreWith({}), "/inbox");
    const searches = count("list_sections");

    await go("/review");
    await go(path(88));
    expect(count("list_sections")).toBe(searches);

    wait(60);
    await go(path(7));
    expect(count("list_sections")).toBe(searches * 2);
  });

  it("doesn't remove closed PRs' worktrees when loading from Review, as one may be open", async () => {
    const { go, count } = await mountApp(coreWith({}));
    expect(count("list_sections")).toBeGreaterThan(0);
    expect(count("remove_closed_worktrees")).toBe(0);

    // The inbox reuses that load, and catches up on the removal once.
    const searches = count("list_sections");
    await go("/inbox");
    expect(count("list_sections")).toBe(searches);
    expect(count("remove_closed_worktrees")).toBe(1);

    await go("/review");
    await go("/inbox");
    expect(count("remove_closed_worktrees")).toBe(1);
  });

  describe("after submitting", () => {
    it("moves the PR there straight away, and keeps it there while GitHub's search lags", async () => {
      const core = coreWith({ review_requested: [pull(1347, { updated_since_review: true })] });
      const { submit, go, groups } = await mountApp(core);
      expect(groups().updated).toEqual(["#1347"]);

      await submit();
      expect(groups()).toEqual({ main: ["#88", "#7"], waiting: ["#1347"], updated: [] });

      // The next load still finds the old request.
      core.sections = { review_requested: [pull(1347)] };
      await go("/review");
      wait(10);
      await go(path(88));
      expect(groups().waiting).toEqual(["#1347"]);
    });

    /** Submits on #1347, then loads the inbox `seconds` later, when it lists `sections`. */
    async function loadAfterSubmit(seconds: number, sections: Partial<Record<Section, PullSummary[]>>) {
      const core = coreWith({ review_requested: [pull(1347)] });
      const app = await mountApp(core);
      await app.submit();
      core.sections = sections;
      wait(seconds);
      await app.go(path(88));
      return app.groups();
    }

    it("brings it back, marked, as soon as a load says the author acted", async () => {
      const groups = await loadAfterSubmit(10, { review_requested: [pull(1347, { updated_since_review: true })] });

      expect(groups).toEqual({ main: ["#1347", "#88", "#7"], waiting: [], updated: ["#1347"] });
    });

    it("goes by the inbox again once its search has had time to catch up", async () => {
      const groups = await loadAfterSubmit(120, { review_requested: [pull(1347)] });

      expect(groups.main).toContain("#1347");
    });

    it("moves it there even if some drafts weren't cleared, but not if the submit failed", async () => {
      for (const [kind, waiting] of [["submitted_not_cleared", ["#1347"]], ["unreachable", []]] as const) {
        const core = coreWith({ review_requested: [pull(1347)] });
        core.submitFails = { kind, message: "failed" };
        const { submit, groups, wrapper } = await mountApp(core);

        await submit();

        expect(groups().waiting).toEqual(waiting);
        wrapper.unmount();
      }
    });

    it("leaves your own PR in the main list, as you're its author", async () => {
      const { submit, groups } = await mountApp(coreWith({ authored: [pull(1347)] }));

      await submit();

      expect(groups().main).toContain("#1347");
    });
  });
});
