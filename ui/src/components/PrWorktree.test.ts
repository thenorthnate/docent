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

/** The app at `PR_PATH`, over a fake core, where `others` overrides commands. */
async function mountApp(others: Record<string, Answer> = {}) {
  const calls: Array<{ cmd: string; args: Args }> = [];
  const answers: Record<string, Answer> = {
    list_open_reviews: () => [],
    open_pr_worktree: () => ({ status: "ready", path: "/w", head_sha: HEAD, last_opened: Date.now() - THREE_DAYS }),
    worktree_disk_use: () => 1_234_000_000,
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
    router,
    calls,
    line,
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
});
