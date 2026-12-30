import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ReviewThread } from "@/lib/review";
import type { PullSummary, Section } from "@/stores/inbox";

const REVIEW = "/review/github.com/octocat/Hello-World/7";

function pull(number: number, title: string): PullSummary {
  return {
    host: "github.com",
    owner: "octocat",
    repo: "Hello-World",
    number,
    title,
    author: "mona",
    created_at: "2026-11-10T12:00:00Z",
    body: null,
    details: null,
    updated_since_review: false,
    moved_by_hand: false,
  };
}

/** An outdated thread, which the review panel lists with a Reply box. */
const thread: ReviewThread = {
  reply_to: 100, path: "src/greet.rs", side: "right", line: null, start_line: null, original_line: 2, subject: "line",
  resolved: false, diff_hunk: "@@ -2 +2 @@\n-old\n+new", comments: [{ author: "mona", body: "Rename.", at: "2026-11-12T09:00:00Z" }],
};

type Fake = {
  /** Searches don't answer until this does. */
  hold?: Promise<void>;
  /** What every search fails with. */
  searchFails?: string;
  connectFails?: boolean;
  /** What submitting a review fails with. */
  submitFails?: { kind: string; message: string };
  replyFails?: boolean;
};

/**
 * The app at the inbox, over a fake core listing `listed`, which the test can
 * change, under Review requested.
 */
async function mountApp({ hold, searchFails, connectFails, submitFails, replyFails }: Fake = {}) {
  const listed = [pull(1347, "Fix the greeting"), pull(7, "Sharpen the knife")];
  const calls: string[] = [];
  mockIPC((cmd, args) => {
    calls.push(cmd);
    switch (cmd) {
      case "list_watched_repos":
        return [{ id: 1, host: "github.com", owner: "octocat", name: "Hello-World", default_branch: "main", local_path: null }];
      case "list_sections":
        if (searchFails) throw searchFails;
        return Promise.resolve(hold).then(() =>
          (args as { sections: Section[] }).sections.map((section) => ({
            pulls: section === "review_requested" ? [...listed] : [],
            failures: [],
            incomplete: [],
          })),
        );
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: "a".repeat(40) };
      case "pull_overview":
        return { title: "Sharpen the knife", author: "mona", body: null, base_sha: "b".repeat(40), ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "connect_host":
        if (connectFails) throw { kind: "not_saved", message: "Connected, but the host could not be saved." };
        return { host: "github.com", login: "octocat", error: null };
      case "submit_review":
        if (submitFails) throw submitFails;
        return null;
      case "reply_to_thread":
        if (replyFails) throw { kind: "network", message: "timed out" };
        return { author: "octocat", body: "Done.", at: "2026-11-13T12:00:00Z" };
      case "list_accounts":
      case "list_open_reviews":
      case "changed_files":
      case "viewed_files":
      case "moved_blocks":
      case "reanchor_drafts":
      case "list_drafts":
        return [];
      case "review_threads":
        return { head_sha: "a".repeat(40), threads: [thread], truncated: false };
      default:
        return null;
    }
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push("/inbox");
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();

  const go = async (path: string) => {
    await router.push(path);
    await flushPromises();
  };
  /** How many times the core was asked to `cmd`. */
  const count = (cmd: string) => calls.filter((call) => call === cmd).length;
  const rows = () => wrapper.findAll("[data-testid=inbox-row]").map((row) => row.get("p").text());
  const counts = () => wrapper.findAll("[data-testid=inbox-section]").map((section) => section.text());
  const selectedRow = () => wrapper.find("[role=option][aria-selected=true]");
  return { wrapper, listed, go, count, rows, counts, selectedRow };
}

/** Moves the clock on by `seconds`. */
function wait(seconds: number) {
  vi.setSystemTime(Date.now() + seconds * 1000);
}

enableAutoUnmount(afterEach);

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2026-11-13T12:00:00Z"));
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  clearMocks();
});

describe("coming back to the inbox", () => {
  it("shows the same rows, counts and selected row without searching again, within a minute", async () => {
    const { wrapper, go, count, rows, counts, selectedRow } = await mountApp();
    await wrapper.findAll("[data-testid=inbox-row]")[1].trigger("click");
    const searches = count("list_sections");
    const before = { rows: rows(), counts: counts() };
    expect(before.rows).toEqual(["Fix the greeting", "Sharpen the knife"]);

    await go(REVIEW);
    wait(59);
    await go("/inbox");

    expect(count("list_sections")).toBe(searches);
    expect({ rows: rows(), counts: counts() }).toEqual(before);
    expect(selectedRow().text()).toContain("Sharpen the knife");
    expect(wrapper.get("[data-testid=inbox-preview]").text()).toContain("Sharpen the knife");
  });

  it("searches again after a minute, keeping the selected row", async () => {
    const { wrapper, listed, go, rows, selectedRow } = await mountApp();
    await wrapper.findAll("[data-testid=inbox-row]")[1].trigger("click");

    await go(REVIEW);
    listed.unshift(pull(9, "Newly requested"));
    wait(60);
    await go("/inbox");

    expect(rows()).toEqual(["Newly requested", "Fix the greeting", "Sharpen the knife"]);
    expect(selectedRow().text()).toContain("Sharpen the knife");
  });

  it("searches again on Refresh, however recent the last load", async () => {
    const { wrapper, listed, go, rows } = await mountApp();
    await go(REVIEW);
    listed.unshift(pull(9, "Newly requested"));
    await go("/inbox");
    expect(rows()).not.toContain("Newly requested");

    await wrapper.get("button[aria-label='Refresh inbox']").trigger("click");
    await flushPromises();

    expect(rows()).toContain("Newly requested");
  });

  it("checks for closed PRs' worktrees with each load, not when reusing one", async () => {
    const { go, count } = await mountApp();

    await go(REVIEW);
    await go("/inbox");
    expect(count("remove_closed_worktrees")).toBe(1);

    await go(REVIEW);
    wait(60);
    await go("/inbox");
    expect(count("remove_closed_worktrees")).toBe(2);
  });

  it("waits for a load still running instead of starting another, even a slow one", async () => {
    let release: () => void = () => {};
    const { go, count, rows } = await mountApp({ hold: new Promise((resolve) => (release = resolve)) });
    const searches = count("list_sections");

    await go(REVIEW);
    wait(90);
    await go("/inbox");
    expect(count("list_sections")).toBe(searches);

    release();
    await flushPromises();
    expect(rows()).toEqual(["Fix the greeting", "Sharpen the knife"]);
  });

  it("scrolls the selected row back into view", async () => {
    const { wrapper, go, selectedRow } = await mountApp();
    await wrapper.findAll("[data-testid=inbox-row]")[1].trigger("click");
    await go(REVIEW);
    const scrolled = vi.spyOn(Element.prototype, "scrollIntoView");

    await go("/inbox");

    expect(scrolled.mock.contexts).toEqual([selectedRow().element]);
  });

  async function submitReview(wrapper: Awaited<ReturnType<typeof mountApp>>["wrapper"]) {
    await wrapper.get("[data-testid=submit-review]").trigger("click");
    await flushPromises();
    await wrapper.get("[data-testid=submit-review-form] textarea").setValue("Looks good.");
    await wrapper.get("[data-testid=submit-review-form]").trigger("submit");
    await flushPromises();
  }

  it.each([
    ["submitting a review", undefined],
    ["submitting one whose drafts weren't cleared", { kind: "submitted_not_cleared", message: "disk full" }],
    // It may have gone out all the same, if only GitHub's answer was lost.
    ["a submit that failed", { kind: "network", message: "timed out" }],
  ])("searches again after %s", async (_case, submitFails) => {
    const { wrapper, listed, go, rows } = await mountApp({ submitFails });
    await go(REVIEW);
    await submitReview(wrapper);
    listed.pop();

    await go("/inbox");

    expect(rows()).toEqual(["Fix the greeting"]);
  });

  // GitHub may count a reply as a review, which moves the PR.
  it.each([
    ["replying to a thread", false],
    ["a reply that failed", true],
  ])("searches again after %s", async (_case, replyFails) => {
    const { wrapper, listed, go, count, rows } = await mountApp({ replyFails });
    await go(REVIEW);
    await wrapper.get("[data-testid=reply-box] textarea").setValue("Done.");
    await wrapper.get("[data-testid=reply-box]").trigger("submit");
    await flushPromises();
    expect(count("reply_to_thread")).toBe(1);
    listed.pop();

    await go("/inbox");

    expect(rows()).toEqual(["Fix the greeting"]);
  });

  // A host can connect but fail to be saved, so a failure counts too.
  it.each([
    ["connecting a host", false],
    ["a connect that failed", true],
  ])("searches again after %s in Settings", async (_case, connectFails) => {
    const { wrapper, listed, go, rows } = await mountApp({ connectFails });
    await go("/settings/accounts");
    await wrapper.get("#account-host").setValue("github.com");
    await wrapper.get("form").trigger("submit");
    await flushPromises();
    listed.unshift(pull(9, "From the new host"));

    await go("/inbox");

    expect(rows()).toContain("From the new host");
  });

  it("searches again when a load still running is already out of date", async () => {
    const { wrapper, go, count } = await mountApp({ hold: new Promise(() => {}) });
    const searches = count("list_sections");
    await go(REVIEW);
    await submitReview(wrapper);

    await go("/inbox");

    expect(count("list_sections")).toBe(searches * 2);
  });

  it("reuses a load that failed, still showing why, so it doesn't add to a rate limit", async () => {
    const { wrapper, go, count } = await mountApp({ searchFails: "GitHub answered 403." });
    const searches = count("list_sections");

    await go(REVIEW);
    await go("/inbox");

    expect(count("list_sections")).toBe(searches);
    expect(wrapper.get("[role=alert]").text()).toContain("GitHub answered 403.");
  });

  it("searches again when the clock was set back, rather than waiting for it to catch up", async () => {
    const { go, count } = await mountApp();
    const searches = count("list_sections");

    await go(REVIEW);
    wait(-3600);
    await go("/inbox");

    expect(count("list_sections")).toBe(searches * 2);
  });
});
