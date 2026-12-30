import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";

const HEAD = "abc1234".padEnd(40, "0");
const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };
const PR_PATH = "/review/github.com/octocat/Hello-World/1347";
const OTHER_PATH = "/review/github.com/octocat/Hello-World/7";
const THREE_DAYS = 3 * 24 * 60 * 60 * 1000;

type Args = Record<string, unknown>;
type Answer = (args: Args) => unknown;

/** The app at `PR_PATH`, over a fake core with two open reviews, where `others` overrides commands. */
async function mountApp(others: Record<string, Answer> = {}) {
  const calls: Array<{ cmd: string; args: Args }> = [];
  let open = [1347, 7];
  const answers: Record<string, Answer> = {
    list_open_reviews: () => open.map((number) => ({ ...PR, number, title: null })),
    open_pr_worktree: () => ({ status: "ready", path: "/w", head_sha: HEAD, last_opened: Date.now() - THREE_DAYS }),
    worktree_disk_use: () => 1_234_000_000,
    remove_pr_worktree: ({ pr }) => {
      open = open.filter((number) => number !== (pr as typeof PR).number);
      return null;
    },
    pull_overview: () => ({
      title: "Fix",
      author: "mona",
      body: null,
      base_sha: "b".repeat(40),
      ci: "passing",
      checks: [],
      timeline: [],
      timeline_truncated: false,
    }),
    changed_files: () => [],
    viewed_files: () => [],
    ...others,
  };
  mockIPC((cmd, args) => {
    calls.push({ cmd, args: args as Args });
    if (!(cmd in answers)) throw new Error(`unexpected command: ${cmd}`);
    return answers[cmd](args as Args);
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push(PR_PATH);
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] } });
  await flushPromises();
  const line = () => wrapper.get("[data-testid=worktree]");
  return {
    wrapper,
    router,
    calls,
    line,
    removeButton: () => line().findAll("button").find((b) => b.text().startsWith("Remov"))!,
    openReviews: () => wrapper.findAll("[data-testid=review-number]").map((el) => el.text()),
  };
}

enableAutoUnmount(afterEach);
afterEach(clearMocks);

describe("PrWorktree", () => {
  it("shows the commit, the disk use and when the PR was last opened", async () => {
    const { line, calls } = await mountApp();

    expect(line().text()).toContain("Worktree ready at abc1234");
    expect(line().text()).toContain("1.2 GB");
    expect(line().text()).toContain("Last opened 3d ago");
    expect(calls).toContainEqual({ cmd: "worktree_disk_use", args: { pr: PR } });
  });

  it("leaves out when it was last opened on a first visit", async () => {
    const { line } = await mountApp({
      open_pr_worktree: () => ({ status: "ready", path: "/w", head_sha: HEAD, last_opened: null }),
    });

    expect(line().text()).toContain("Worktree ready at abc1234");
    expect(line().text()).not.toContain("Last opened");
  });

  it("lists the files while the disk use is still being measured", async () => {
    const { line, calls } = await mountApp({ worktree_disk_use: () => new Promise(() => {}) });

    expect(line().text()).toContain("Worktree ready at abc1234");
    expect(line().text()).not.toContain("GB");
    expect(calls.map((c) => c.cmd)).toContain("changed_files");
  });

  it("leaves out a disk use that can't be measured", async () => {
    const { line } = await mountApp({
      worktree_disk_use: () => {
        throw { kind: "measure_failed", message: "Couldn't measure it" };
      },
    });

    expect(line().text()).toContain("Worktree ready at abc1234");
    expect(line().text()).toContain("Last opened 3d ago");
    expect(line().text()).not.toContain("Couldn't measure it");
    expect(line().find("[role=alert]").exists()).toBe(false);
  });

  it("drops the disk use of a PR that has been left", async () => {
    let answer!: (used: number) => void;
    const measures = [new Promise((r) => (answer = r)), new Promise(() => {})];
    const { line, router } = await mountApp({ worktree_disk_use: () => measures.shift() });

    await router.push(OTHER_PATH);
    await flushPromises();
    answer(5_000_000_000);
    await flushPromises();

    expect(line().text()).toContain("Worktree ready");
    expect(line().text()).not.toContain("5.0 GB");
  });

  it("removes the worktree, goes to the empty Review page and takes the PR out of Open reviews", async () => {
    const { wrapper, router, calls, removeButton, openReviews } = await mountApp();
    expect(openReviews()).toEqual(["#1347", "#7"]);

    await removeButton().trigger("click");
    await flushPromises();

    expect(calls).toContainEqual({ cmd: "remove_pr_worktree", args: { pr: PR } });
    expect(router.currentRoute.value.fullPath).toBe("/review");
    expect(wrapper.text()).toContain("Open a pull request from the Inbox");
    expect(openReviews()).toEqual(["#7"]);
    expect(calls.filter((c) => c.cmd === "open_pr_worktree")).toHaveLength(1);
  });

  it("can't be asked to remove twice", async () => {
    const { removeButton } = await mountApp({ remove_pr_worktree: () => new Promise(() => {}) });

    await removeButton().trigger("click");

    expect(removeButton().attributes("disabled")).toBeDefined();
  });

  it("says why it was not removed, and stays on the PR", async () => {
    const { router, line, removeButton, openReviews } = await mountApp({
      remove_pr_worktree: () => {
        throw { kind: "agent_running", message: "An agent is working on this PR." };
      },
    });

    await removeButton().trigger("click");
    await flushPromises();

    expect(line().get("[role=alert]").text()).toBe("An agent is working on this PR.");
    expect(line().text()).toContain("Worktree ready at abc1234");
    expect(removeButton().attributes("disabled")).toBeUndefined();
    expect(router.currentRoute.value.fullPath).toBe(PR_PATH);
    expect(openReviews()).toEqual(["#1347", "#7"]);
  });

  it("stays on a PR opened while the other was being removed, and still updates Open reviews", async () => {
    let removed!: () => void;
    let open = [1347, 7];
    const { router, removeButton, openReviews } = await mountApp({
      list_open_reviews: () => open.map((number) => ({ ...PR, number, title: null })),
      remove_pr_worktree: () => new Promise((r) => (removed = () => r(null))),
    });

    await removeButton().trigger("click");
    await router.push(OTHER_PATH);
    await flushPromises();
    expect(removeButton().attributes("disabled")).toBeUndefined();
    open = [7];
    removed();
    await flushPromises();

    expect(router.currentRoute.value.fullPath).toBe(OTHER_PATH);
    expect(openReviews()).toEqual(["#7"]);
  });
});
