import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import type { Channel } from "@tauri-apps/api/core";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import { useExplainStore } from "@/stores/explain";
import type { SummaryOnOpen } from "@/stores/summary";
import type { PullTrust } from "@/stores/trust";

const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };
const RANGE = { ...PR, base_sha: "b".repeat(40), head_sha: "a".repeat(40) };
const TRUSTED: PullTrust = { trusted: true, head_repo: "same", branch: "fix-typo", head_sha: null, reset: false };
const STARTS: SummaryOnOpen = { summary: null, held_back: null };

type End = "finished" | "cancelled";
type Core = {
  trust?: () => PullTrust;
  onOpen?: () => SummaryOnOpen | Promise<SummaryOnOpen>;
  /** The agent, asked for the `nth` time: says things with `say`, and resolves with how it ended or throws. */
  agent?: (say: (text: string) => void, nth: number) => End | Promise<End>;
};

/** The app at the PR's Overview, over a fake core. By default the PR is trusted and its summary starts by itself. */
async function mountApp({ trust = () => TRUSTED, onOpen = () => STARTS, agent = () => "finished" }: Core = {}) {
  const sent: { cmd: string; args: unknown }[] = [];
  mockIPC((cmd, args) => {
    sent.push({ cmd, args });
    switch (cmd) {
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: RANGE.head_sha };
      case "pull_overview":
        return { title: "Fix", author: "mona", body: "Why.", base_sha: RANGE.base_sha, ci: "passing", checks: [], timeline: [], timeline_truncated: false, your_review: null };
      case "review_threads":
        return { head_sha: RANGE.head_sha, threads: [], truncated: false };
      case "pull_trust":
        return trust();
      case "trust_repo":
      case "cancel_summary":
        return null;
      case "summary_on_open":
        return onOpen();
      case "summarize_pull": {
        const { onText } = args as { onText: Channel<string> };
        return agent((text) => onText.onmessage(text), count("summarize_pull"));
      }
    }
    return [];
  });
  const count = (cmd: string) => sent.filter((one) => one.cmd === cmd).length;
  const router = createAppRouter(createMemoryHistory());
  await router.push("/review/github.com/octocat/Hello-World/1347");
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  const summary = () => wrapper.get('section[aria-label="Summary"]');
  const press = async (label: string) => {
    const found = summary().findAll("button").find((button) => button.text() === label);
    if (!found) throw new Error(`no ${label} in: ${summary().text()}`);
    await found.trigger("click");
    await flushPromises();
  };
  return { wrapper, router, sent, count, summary, press };
}

/** Never ends by itself. */
const working = () => new Promise<End>(() => {});

afterEach(() => clearMocks());
// Registered last so it runs first: unmounting cancels a running summary, over the mocks.
enableAutoUnmount(afterEach);

describe("PullSummary", () => {
  it("summarizes a PR that qualifies when it opens, above its description", async () => {
    const { wrapper, sent, count, summary } = await mountApp({
      agent: (say) => {
        say("It **rounds** up.");
        return "finished";
      },
    });

    expect(count("summarize_pull")).toBe(1);
    expect(sent.find(({ cmd }) => cmd === "summarize_pull")?.args).toMatchObject({ range: RANGE });
    expect(summary().get("strong").text()).toBe("rounds");
    const sections = wrapper.findAll("main section[aria-label], [role=tabpanel] section[aria-label]").map((el) => el.attributes("aria-label"));
    expect(sections[0]).toBe("Summary");
  });

  it("shows a kept summary without running the agent", async () => {
    const { count, summary } = await mountApp({ onOpen: () => ({ summary: "From before.", held_back: null }) });

    expect(summary().text()).toContain("From before.");
    expect(count("summarize_pull")).toBe(0);
  });

  it.each([
    [{ kind: "draft" }, "draft"],
    [{ kind: "closed" }, "closed"],
    [{ kind: "switched_off" }, "off in Settings"],
    [{ kind: "too_large", lines: 2300, files: 61 }, "2,300 lines in 61 files"],
    [{ kind: "no_profile" }, "no agent profile"],
  ] as const)("waits for the button when held back: %o", async (held_back, why) => {
    const { count, summary, press } = await mountApp({
      onOpen: () => ({ summary: null, held_back }),
      agent: (say) => {
        say("Asked for.");
        return "finished";
      },
    });
    expect(summary().text()).toContain(why);
    expect(count("summarize_pull")).toBe(0);

    await press("Summarize");

    expect(count("summarize_pull")).toBe(1);
    expect(summary().text()).toContain("Asked for.");
    expect(summary().text()).not.toContain(why);
  });

  it("starts once a profile is chosen in an Explain box", async () => {
    let chosen = false;
    const { count, summary } = await mountApp({
      onOpen: () => ({ summary: null, held_back: chosen ? null : { kind: "no_profile" } }),
    });
    const explain = useExplainStore();
    explain.setup = { repo_id: 1, profile_id: null, profiles: [] };

    chosen = true;
    await explain.chooseProfile(3);
    await flushPromises();

    expect(count("summarize_pull")).toBe(1);
    expect(summary().text()).not.toContain("no agent profile");
  });

  it("offers the trust dialog on an untrusted PR, and starts once it's trusted", async () => {
    let trusted = false;
    const { count, summary, press } = await mountApp({ trust: () => ({ ...TRUSTED, trusted }) });
    expect(count("summary_on_open")).toBe(0);
    expect(summary().findAll("button").map((button) => button.text())).toEqual(["Trust…"]);

    await press("Trust…");
    trusted = true;
    const dialog = document.querySelector("[role=dialog]");
    const confirm = [...(dialog?.querySelectorAll("button") ?? [])].find((button) => button.textContent?.includes("Trust repo"));
    confirm?.click();
    await flushPromises();

    expect(count("summarize_pull")).toBe(1);
  });

  it("can be cancelled, keeping what came, and asked for again", async () => {
    const { sent, count, summary, press } = await mountApp({
      agent: (say, nth) => {
        say(nth === 1 ? "Half a" : "Whole.");
        return nth === 1 ? working() : "finished";
      },
    });
    expect(summary().text()).toContain("Half a");

    await press("Cancel");
    expect(sent.find(({ cmd }) => cmd === "cancel_summary")?.args).toEqual({ pr: PR });
    expect(summary().text()).toContain("Half a");
    expect(summary().text()).toContain("Cancelled");

    await press("Summarize");
    expect(count("summarize_pull")).toBe(2);
    expect(summary().text()).toContain("Whole.");
    expect(summary().text()).not.toContain("Half a");
  });

  it("keeps the old summary when a re-run fails, and says why", async () => {
    const { summary, press } = await mountApp({
      onOpen: () => ({ summary: "From before.", held_back: null }),
      agent: (say) => {
        say("New");
        throw { kind: "agent_exited", message: "Out of credits." };
      },
    });

    await press("Re-run");

    expect(summary().text()).toContain("From before.");
    expect(summary().text()).not.toContain("New");
    expect(summary().get("[role=alert]").text()).toBe("Out of credits.");
  });

  it("says why it couldn't be looked up, and can still be asked for", async () => {
    const { count, summary, press } = await mountApp({
      onOpen: () => {
        throw { kind: "unreachable", message: "GitHub didn't answer." };
      },
    });
    expect(summary().get("[role=alert]").text()).toBe("GitHub didn't answer.");

    await press("Summarize");
    expect(count("summarize_pull")).toBe(1);
  });

  it("stops when you leave the PR", async () => {
    const { router, sent, count } = await mountApp({ agent: working });

    await router.push("/settings/repositories");
    await flushPromises();

    expect(sent.find(({ cmd }) => cmd === "cancel_summary")?.args).toEqual({ pr: PR });
    expect(count("summarize_pull")).toBe(1);
  });

  it("drops an answer about the last PR", async () => {
    let answer: (found: SummaryOnOpen) => void = () => {};
    let asked = 0;
    const { router, summary } = await mountApp({
      onOpen: () => (++asked === 1 ? new Promise((resolve) => (answer = resolve)) : { summary: "About 7.", held_back: null }),
    });

    await router.push("/review/github.com/octocat/Hello-World/7");
    await flushPromises();
    answer({ summary: "About 1347.", held_back: null });
    await flushPromises();

    expect(summary().text()).toContain("About 7.");
  });

  it("keeps going while you read the changes", async () => {
    let say: (text: string) => void = () => {};
    const { wrapper, count, summary } = await mountApp({
      agent: (speak) => {
        say = speak;
        return working();
      },
    });
    const tab = (label: string) => wrapper.findAll("[role=tab]").find((one) => one.text() === label)!;

    await tab("Changes").trigger("click");
    say("Meanwhile.");
    await tab("Overview").trigger("click");

    expect(summary().text()).toContain("Meanwhile.");
    expect(count("summarize_pull")).toBe(1);
    expect(count("cancel_summary")).toBe(0);
  });
});
