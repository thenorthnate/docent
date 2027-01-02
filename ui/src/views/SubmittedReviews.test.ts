import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, OpenReview, PullOverview, SubmittedReview } from "@/lib/review";
import type { PullLifecycle } from "@/stores/lifecycle";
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

/** Where `number` stands. The forge may spell the repo in another case than the worktree's record. */
function at(number: number, stage: PullLifecycle["stage"], overrides: Partial<PullLifecycle> = {}): PullLifecycle {
  return { host: "github.com", owner: "OctoCat", repo: "API", number, stage, yours: false, head_sha: HEAD, ...overrides };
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
    /** Where the PRs in Open reviews stand; those left out are on a host that failed. */
    lifecycle: [] as PullLifecycle[],
    /** What asking where they stand fails with. */
    lifecycleFails: null as string | null,
    /** What a move, or undoing one, fails with. */
    moveFails: null as { kind: string; message: string } | null,
    /** The moves and undone moves, as the core was asked for them. */
    moves: [] as { cmd: string; args: unknown }[],
    calls: [] as string[],
    /** Commands that don't answer until these do. */
    holds: {} as Record<string, Promise<void> | undefined>,
  };
}

async function mountApp(core: ReturnType<typeof fakeCore>, start = path(1347)) {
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
        return { threads: [], truncated: false };
      case "list_watched_repos":
        return [{ id: 1, host: "github.com", owner: "octocat", name: "api", default_branch: "main", local_path: null, profile_id: null }];
      case "list_accounts":
        return [{ host: "github.com", login: "octocat", error: null }];
      case "list_account_profiles":
      case "list_agent_profiles":
        return [];
      case "list_sections":
        return (args as { sections: string[] }).sections.map(() => ({ pulls: [], failures: [], incomplete: [] }));
      case "review_lifecycle":
        if (core.lifecycleFails) throw core.lifecycleFails;
        return core.lifecycle;
      case "wait_on_author":
      case "undo_wait_on_author":
        core.moves.push({ cmd, args });
        if (core.moveFails) throw core.moveFails;
        return null;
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
  await router.push(start);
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
  const entry = (number: number) => wrapper.findAll("[data-testid=open-reviews] li").find((row) => row.get("[data-testid=review-number]").text() === `#${number}`)!;
  const menuItems = () => [...document.querySelectorAll<HTMLElement>("[role=menuitem]")];
  /** Opens `number`'s menu, and says what is in it. */
  const openMenu = async (number: number) => {
    await entry(number).get("button").trigger("keydown", { key: "Enter" });
    await flushPromises();
    return menuItems().map((item) => item.querySelector("span")!.firstChild!.textContent!.trim());
  };
  const choose = async (number: number, label: string) => {
    await openMenu(number);
    menuItems().find((item) => item.textContent!.trim().startsWith(label))!.click();
    await flushPromises();
  };
  const count = (cmd: string) => core.calls.filter((call) => call === cmd).length;
  return { wrapper, store: useReviewStore(pinia), go, submit, yours, groups, count, entry, openMenu, choose };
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
  /** A core with #1347, #88 and #7 open, which stand as `lifecycle` says. */
  function coreWith(...lifecycle: PullLifecycle[]) {
    const core = fakeCore();
    core.open = [open(1347), open(88), open(7)];
    core.lifecycle = lifecycle;
    return core;
  }

  /** Moves the clock on by `seconds`. */
  const wait = (seconds: number) => vi.setSystemTime(Date.now() + seconds * 1000);
  const ALL = { main: ["#1347", "#88", "#7"], waiting: [], updated: [] };

  it("groups the PRs that wait, by review or by hand, and marks those updated since", async () => {
    const { wrapper, groups } = await mountApp(coreWith(at(1347, "updated"), at(88, "waiting"), at(7, "moved")), "/review");

    expect(groups()).toEqual({ main: ["#1347"], waiting: ["#88", "#7"], updated: ["#1347"] });
    expect(wrapper.get("[data-testid=open-reviews-waiting] h4").text()).toBe("Waiting on author 2");
    expect(wrapper.get("[data-testid=review-updated]").text()).toBe("Updated since your review");
  });

  it("has no group when nothing waits", async () => {
    const { wrapper, groups } = await mountApp(coreWith(at(1347, "open"), at(88, "open"), at(7, "open")), "/review");

    expect(groups()).toEqual(ALL);
    expect(wrapper.find("[data-testid=open-reviews-waiting]").exists()).toBe(false);
  });

  it("collapses with the rest, and is in the heading's count", async () => {
    const { wrapper, groups } = await mountApp(coreWith(at(88, "waiting")), "/review");
    const toggle = wrapper.get("[data-testid=open-reviews] h3 button");
    expect(toggle.text()).toBe("Open reviews 3");

    await toggle.trigger("click");

    expect(toggle.text()).toBe("Open reviews 3");
    expect(groups()).toEqual({ main: [], waiting: [], updated: [] });
    expect(wrapper.text()).not.toContain("Waiting on author");
  });

  it("keeps every PR in the main list, with no move to offer, until it's known where they stand", async () => {
    const core = coreWith(at(1347, "open"), at(88, "waiting"));
    let release: () => void = () => {};
    core.holds.review_lifecycle = new Promise((resolve) => (release = resolve));
    const { groups, openMenu } = await mountApp(core, "/review");
    expect(groups()).toEqual(ALL);
    expect(await openMenu(1347)).toEqual(["Remove worktree"]);

    release();
    await flushPromises();

    expect(groups()).toMatchObject({ main: ["#1347", "#7"], waiting: ["#88"] });
  });

  it("keeps every PR in the main list when that can't be read, or its host failed", async () => {
    const core = coreWith(at(88, "waiting"));
    core.lifecycleFails = "Docent's database failed: locked";
    const failed = await mountApp(core, "/review");
    expect(failed.groups()).toEqual(ALL);
    failed.wrapper.unmount();

    // The other hosts' PRs are left out of the answer.
    const { groups, openMenu } = await mountApp(coreWith(at(88, "waiting")), "/review");
    expect(groups()).toEqual({ main: ["#1347", "#7"], waiting: ["#88"], updated: [] });
    expect(await openMenu(7)).toEqual(["Remove worktree"]);
  });

  it("doesn't read the inbox, and reuses a recent answer until it's old and another PR is opened", async () => {
    const { go, count } = await mountApp(coreWith(), "/review");
    await go(path(88));
    expect(count("review_lifecycle")).toBe(1);

    wait(60);
    await go(path(7));

    expect(count("review_lifecycle")).toBe(2);
    expect(count("list_sections")).toBe(0);
    expect(count("remove_closed_worktrees")).toBe(0);
  });

  it("asks again, however recent the answer, once a PR it didn't cover is opened", async () => {
    const core = coreWith(at(88, "waiting"));
    core.open = [open(88)];
    const { go, groups } = await mountApp(core, "/review");
    core.open = [open(1347), open(88)];
    core.lifecycle = [at(1347, "updated"), at(88, "waiting")];

    await go(path(1347));

    expect(groups()).toEqual({ main: ["#1347"], waiting: ["#88"], updated: ["#1347"] });
  });

  it.each([
    ["connecting a host", "/settings/accounts", "#account-host"],
    ["watching a repo", "/settings/repositories", "#watch-repo"],
  ])("asks again, however recent the answer, after %s", async (_case, settings, field) => {
    const core = coreWith();
    const { wrapper, go, groups } = await mountApp(core, "/review");
    core.lifecycle = [at(88, "waiting")];
    await go(settings);
    await wrapper.get(field).setValue("octocat/api");
    await wrapper.get(field).element.closest("form")!.dispatchEvent(new Event("submit"));
    await flushPromises();

    await go("/review");

    expect(groups().waiting).toEqual(["#88"]);
  });

  it("asks nothing when there are no open reviews", async () => {
    const core = fakeCore();
    const { count } = await mountApp(core, "/review");

    expect(count("review_lifecycle")).toBe(0);
  });

  describe("after submitting", () => {
    it("asks again straight away, so the PR moves there", async () => {
      const core = coreWith(at(1347, "updated"));
      const { submit, groups } = await mountApp(core);
      expect(groups().updated).toEqual(["#1347"]);
      core.lifecycle = [at(1347, "waiting")];

      await submit();

      expect(groups()).toEqual({ main: ["#88", "#7"], waiting: ["#1347"], updated: [] });
    });

    // It may have gone out all the same, if only GitHub's answer was lost.
    it("asks again even if the submit failed", async () => {
      const core = coreWith(at(1347, "open"));
      core.submitFails = { kind: "unreachable", message: "timed out" };
      const { submit, groups } = await mountApp(core);
      core.lifecycle = [at(1347, "waiting")];

      await submit();

      expect(groups().waiting).toEqual(["#1347"]);
    });

    it("drops an answer asked for before it", async () => {
      const core = coreWith(at(1347, "open"));
      let release: () => void = () => {};
      core.holds.review_lifecycle = new Promise((resolve) => (release = resolve));
      const { submit, groups } = await mountApp(core);
      core.holds.review_lifecycle = undefined;
      core.lifecycle = [at(1347, "waiting")];
      await submit();
      expect(groups().waiting).toEqual(["#1347"]);

      core.lifecycle = [at(1347, "open")];
      release();
      await flushPromises();

      expect(groups().waiting).toEqual(["#1347"]);
    });
  });

  describe("moving a PR by hand", () => {
    const prRef = (number: number) => ({ host: "github.com", owner: "octocat", repo: "api", number });

    it("moves it from its menu at the head it was seen at, whether or not it's the PR in view", async () => {
      const core = coreWith(at(1347, "updated"), at(88, "open", { head_sha: "d".repeat(40) }));
      const { groups, choose, openMenu } = await mountApp(core);
      let release: () => void = () => {};
      core.holds.review_lifecycle = new Promise((resolve) => (release = resolve));

      await choose(88, "Waiting on author");

      expect(core.moves).toEqual([{ cmd: "wait_on_author", args: { pr: prRef(88), head: "d".repeat(40) } }]);
      // Straight away, before the forge has been asked again.
      expect(groups()).toEqual({ main: ["#1347", "#7"], waiting: ["#88"], updated: ["#1347"] });

      core.lifecycle = [at(1347, "updated"), at(88, "moved")];
      release();
      await flushPromises();
      expect(groups().waiting).toEqual(["#88"]);
      expect(await openMenu(88)).toEqual(["Undo waiting on author", "Remove worktree"]);
    });

    // Its author may have pushed since the answer came, and you've read that commit.
    it("moves the PR in view at the head it was opened at", async () => {
      const core = coreWith(at(1347, "open", { head_sha: "d".repeat(40) }));
      const { choose } = await mountApp(core);

      await choose(1347, "Waiting on author");

      expect(core.moves).toEqual([{ cmd: "wait_on_author", args: { pr: prRef(1347), head: HEAD } }]);
    });

    it("undoes the move from the same menu", async () => {
      const core = coreWith(at(1347, "open"), at(88, "moved"));
      const { groups, choose } = await mountApp(core);
      core.lifecycle = [at(1347, "open"), at(88, "updated")];

      await choose(88, "Undo waiting on author");

      expect(core.moves).toEqual([{ cmd: "undo_wait_on_author", args: { pr: prRef(88) } }]);
      expect(groups()).toEqual({ main: ["#1347", "#88", "#7"], waiting: [], updated: ["#88"] });
    });

    it("offers neither on a PR that waits because of your review, nor on your own", async () => {
      const { openMenu, wrapper } = await mountApp(coreWith(at(1347, "waiting"), at(88, "open", { yours: true })));

      expect(await openMenu(1347)).toEqual(["Remove worktree"]);
      wrapper.unmount();
      const again = await mountApp(coreWith(at(1347, "waiting"), at(88, "open", { yours: true })));
      expect(await again.openMenu(88)).toEqual(["Remove worktree"]);
    });

    it("says under the entry why it failed, until it is tried again", async () => {
      const core = coreWith(at(88, "open"));
      core.moveFails = { kind: "not_watched", message: "octocat/api isn't watched." };
      const { groups, choose, entry } = await mountApp(core);

      await choose(88, "Waiting on author");
      expect(entry(88).get("[role=alert]").text()).toBe("octocat/api isn't watched.");
      expect(groups().waiting).toEqual([]);

      core.moveFails = null;
      core.lifecycle = [at(88, "moved")];
      await choose(88, "Waiting on author");
      expect(entry(88).find("[role=alert]").exists()).toBe(false);
    });

    it("stops saying why once you go to another PR", async () => {
      const core = coreWith(at(88, "open"));
      core.moveFails = { kind: "not_watched", message: "octocat/api isn't watched." };
      const { go, choose, entry } = await mountApp(core);
      await choose(88, "Waiting on author");

      await go(path(7));

      expect(entry(88).find("[role=alert]").exists()).toBe(false);
    });

    // The inbox's own sections place moved PRs too.
    it("has the inbox load again on the next visit", async () => {
      const { go, choose, count } = await mountApp(coreWith(at(88, "open")), "/inbox");
      const searches = count("list_sections");
      await go("/review");
      await choose(88, "Waiting on author");

      await go("/inbox");

      expect(count("list_sections")).toBe(searches * 2);
    });
  });
});
