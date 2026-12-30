import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { Draft, ReviewThread } from "@/lib/review";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };

function draft(overrides: Partial<Draft> = {}): Draft {
  return { id: 1, path: "src/greet.rs", anchor: { kind: "lines", side: "RIGHT", start: 2, end: 2 }, body: "Rename.", head_sha: HEAD, stale: false, kind: null, ...overrides };
}

const THREAD: ReviewThread = {
  reply_to: 100,
  path: "src/greet.rs", side: "right", line: 2, start_line: null, original_line: 2, subject: "line",
  resolved: false, diff_hunk: "@@ -2 +2 @@\n-old\n+new", comments: [{ author: "octocat", body: "Rename.", at: "2026-12-08T09:00:00Z" }],
};

/**
 * The app at the PR over a fake core holding `stored` drafts. `submit` answers
 * `submit_review`: `null` to accept, or the error the core sends.
 */
async function mountApp(stored: Draft[], submit: { kind: string; message: string } | null = null) {
  let drafts = stored;
  let threads: ReviewThread[] = [];
  const sent: { cmd: string; args: unknown }[] = [];
  mockIPC((cmd, args) => {
    sent.push({ cmd, args });
    switch (cmd) {
      case "list_watched_repos":
      case "list_open_reviews":
      case "changed_files":
      case "viewed_files":
      case "moved_blocks":
        return [];
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: HEAD };
      case "pull_overview":
        return { title: "Fix", author: "mona", body: null, base_sha: BASE, ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "review_threads":
        return { head_sha: HEAD, threads, truncated: false };
      case "reanchor_drafts":
      case "list_drafts":
        return drafts;
      case "submit_review":
        if (submit?.kind === "submitted_not_cleared") threads = [THREAD];
        if (submit) throw submit;
        // GitHub now has the comments as threads, and the drafts are gone.
        drafts = [];
        threads = [THREAD];
        return null;
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push("/review/github.com/octocat/Hello-World/1347");
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  const button = () => wrapper.get<HTMLButtonElement>("[data-testid=submit-review]");
  const form = () => wrapper.get("[data-testid=submit-review-form]");
  const open = async () => {
    await button().trigger("click");
    await flushPromises();
  };
  const submitWith = async (event: string, summary: string) => {
    await open();
    await form().get("textarea").setValue(summary);
    await form().get(`input[value=${event}]`).setValue(true);
    await form().trigger("submit");
    await flushPromises();
  };
  return { wrapper, sent, button, form, open, submitWith };
}

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  localStorage.clear();
});

describe("Submit review", () => {
  it("sends the drafts as one review with the chosen verdict and summary, then shows them as threads", async () => {
    const { wrapper, sent, submitWith } = await mountApp([draft(), draft({ id: 2, anchor: { kind: "file" } })]);

    await submitWith("request_changes", "A few things.");

    expect(sent.filter((s) => s.cmd === "submit_review").map((s) => s.args)).toEqual([
      { pr: PR, review: { head_sha: HEAD, event: "request_changes", body: "A few things." } },
    ]);
    const panel = wrapper.get("[data-testid=review-panel]");
    expect(panel.findAll("[data-testid=review-entry]")).toEqual([]);
    expect(sent.filter((s) => s.cmd === "review_threads")).toHaveLength(2);
    expect(wrapper.find("[data-testid=submit-review-form]").exists()).toBe(false);
  });

  it("offers Comment, Approve and Request changes, with Comment first", async () => {
    const { form, open } = await mountApp([draft()]);

    await open();

    const choices = form().findAll<HTMLInputElement>("input[type=radio]");
    expect(choices.map((c) => c.element.value)).toEqual(["comment", "approve", "request_changes"]);
    expect(choices[0].element.checked).toBe(true);
  });

  it("is disabled while any draft is stale", async () => {
    const { button, sent } = await mountApp([draft(), draft({ id: 2, stale: true })]);

    expect(button().element.disabled).toBe(true);
    expect(button().attributes("title")).toContain("stale");
    await button().trigger("click");
    expect(sent.some((s) => s.cmd === "submit_review")).toBe(false);
  });

  it("explains a pending review on the web, keeping the drafts and the summary", async () => {
    const message = "You already have a pending review on octocat/Hello-World#1347. Submit or discard it on github.com, then try again. Your comments here are kept.";
    const { wrapper, form, submitWith } = await mountApp([draft()], { kind: "pending_review", message });

    await submitWith("comment", "Looks good.");

    const alert = form().get("[role=alert]");
    expect(alert.text()).toContain(message);
    expect(alert.text()).toContain("https://github.com/octocat/Hello-World/pull/1347");
    expect(form().get<HTMLTextAreaElement>("textarea").element.value).toBe("Looks good.");
    expect(wrapper.get("[data-testid=review-panel]").findAll("[data-testid=review-entry]")).toHaveLength(1);
  });

  it("treats a review that went out but whose drafts weren't cleared as submitted, saying so", async () => {
    const message = "The review was submitted, but its comments could not be cleared here: disk full";
    const { wrapper, sent, submitWith } = await mountApp([draft()], { kind: "submitted_not_cleared", message });

    await submitWith("approve", "");

    expect(wrapper.find("[data-testid=submit-review-form]").exists()).toBe(false);
    expect(sent.filter((s) => s.cmd === "review_threads")).toHaveLength(2);
    expect(wrapper.get("[data-testid=review-panel]").text()).toContain(message);
  });
});
