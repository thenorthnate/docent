import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { PullTrust } from "@/stores/trust";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };

type Answer = () => unknown;

/** The app at the PR, over a fake core whose `pull_trust`, `trust_repo` and `trust_head`, and `open_pr_worktree`, run the given answers. */
async function mountApp(pullTrust: Answer, grant: Answer = () => null, worktree: Answer = () => ({ status: "ready", path: "/w", head_sha: HEAD })) {
  const sent: { cmd: string; args: unknown }[] = [];
  mockIPC((cmd, args) => {
    sent.push({ cmd, args });
    switch (cmd) {
      case "list_watched_repos":
      case "list_open_reviews":
      case "viewed_files":
      case "moved_blocks":
      case "reanchor_drafts":
      case "list_drafts":
        return [];
      case "changed_files":
        return [{ path: "logo.png", old_path: null, status: "added", lines: null, old_blob: null, new_blob: HEAD }];
      case "file_diff":
        return { kind: "binary" };
      case "open_pr_worktree":
        return worktree();
      case "pull_overview":
        return { title: "Fix", author: "mona", body: null, base_sha: BASE, ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "review_threads":
        return { head_sha: HEAD, threads: [], truncated: false };
      case "create_draft":
        return { ...(args as { draft: object }).draft, id: 1, stale: false, kind: null };
      case "pull_trust":
        return pullTrust();
      case "trust_repo":
      case "trust_head":
        return grant();
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
    const router = createAppRouter(createMemoryHistory());
  await router.push("/review/github.com/octocat/Hello-World/1347");
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  const argsOf = (cmd: string) => sent.filter((s) => s.cmd === cmd).map((s) => s.args);
  return {
    router,
    argsOf,
    wrapper,
    panel: () => wrapper.get("[data-testid=review-panel]"),
    card: () => wrapper.get("[data-testid=review-panel]").find("[data-testid=trust-card]"),
  };
}

/** The dialog, which is moved to the end of the page. */
function dialog(): HTMLElement | null {
  return document.querySelector("[role=dialog]");
}

async function press(root: Element | null | undefined, label: string) {
  const button = [...(root?.querySelectorAll("button") ?? [])].find((b) => b.textContent?.trim() === label);
  if (!button) throw new Error(`no button ${label}`);
  button.click();
  await flushPromises();
}

/** An answer for a PR whose worktree isn't open, unless `more` says it is. */
const trust = (trusted: boolean, head_repo: PullTrust["head_repo"] = "same", more: Partial<PullTrust> = {}): PullTrust => ({
  trusted,
  head_repo,
  branch: "fix-typo",
  head_sha: null,
  reset: false,
  ...more,
});
const AT_HEAD = { head_sha: HEAD };

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  localStorage.clear();
});

describe("Trust card", () => {
  it("shows under Your review on an untrusted PR, and commenting still works", async () => {
    const { wrapper, panel, card, argsOf } = await mountApp(() => trust(false));

    // Again once the worktree is ready, as opening it can move it to another commit.
    expect(argsOf("pull_trust")).toEqual([{ pr: PR }, { pr: PR }]);
    expect(card().text()).toContain("Agents are off for this PR");
    const yours = panel().get("[data-testid=your-review]").element;
    expect(yours.compareDocumentPosition(card().element) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    await wrapper.get("[aria-label='Comment on file: logo.png']").trigger("click");
    await flushPromises();
    await wrapper.get("[data-testid=comment-box] textarea").setValue("Rename.");
    await wrapper.get("[data-testid=comment-box] form").trigger("submit");
    await flushPromises();
    expect(panel().findAll("[data-testid=review-entry]")).toHaveLength(1);
  });

  it("isn't shown on a trusted PR", async () => {
    const { card } = await mountApp(() => trust(true));

    expect(card().exists()).toBe(false);
  });

  it("trusts the repo from the dialog, which names it and says read-only is best-effort", async () => {
    let trusted = false;
    const { card, argsOf } = await mountApp(
      () => trust(trusted),
      () => void (trusted = true),
    );

    await press(card().element, "Trust…");

    expect(dialog()?.textContent).toContain("octocat/Hello-World on github.com");
    expect(dialog()?.textContent).toMatch(/best-effort, not guaranteed/);
    expect(argsOf("trust_repo")).toEqual([]);

    await press(dialog(), "Trust repo and all future branches");

    expect(argsOf("trust_repo")).toEqual([{ pr: PR }]);
    expect(card().exists()).toBe(false);
    expect(dialog()).toBeNull();
  });

  it("stays untrusted after trusting the repo unless the core says otherwise", async () => {
    const { card, argsOf } = await mountApp(() => trust(false));

    await press(card().element, "Trust…");
    await press(dialog(), "Trust repo and all future branches");

    expect(argsOf("pull_trust")).toHaveLength(3);
    expect(card().exists()).toBe(true);
  });

  it("trusts nothing when the dialog is cancelled", async () => {
    const { card, argsOf } = await mountApp(() => trust(false));

    await press(card().element, "Trust…");
    await press(dialog(), "Cancel");

    expect(dialog()).toBeNull();
    expect(argsOf("trust_repo")).toEqual([]);
    expect(card().exists()).toBe(true);
  });

  it("keeps the dialog open with the reason when the answer can't be saved", async () => {
    const { card } = await mountApp(
      () => trust(false),
      () => {
        throw { kind: "database", message: "Docent's database failed: disk full" };
      },
    );

    await press(card().element, "Trust…");
    await press(dialog(), "Trust repo and all future branches");

    expect(dialog()?.querySelector("[role=alert]")?.textContent).toContain("disk full");
    expect(card().exists()).toBe(true);
  });

  it.each([
    ["fork", "comes from a fork"],
    ["unknown", "can't tell which repo"],
  ] as const)("doesn't offer repo trust on a PR whose head repo is %s, and says why", async (head, reason) => {
    const { card } = await mountApp(() => trust(false, head));

    expect(card().text()).toContain(reason);
    expect(card().findAll("button")).toHaveLength(0);
  });

  it("says why when trust can't be checked, treats the PR as untrusted, and offers Retry", async () => {
    let reachable = false;
    const { card } = await mountApp(() => {
      if (reachable) return trust(true);
      throw { kind: "unreachable", message: "github.com could not be reached." };
    });

    expect(card().text()).toContain("Agents are off for this PR");
    expect(card().get("[role=alert]").text()).toContain("github.com could not be reached.");
    expect(card().findAll("button").map((b) => b.text())).toEqual(["Retry"]);

    reachable = true;
    await press(card().element, "Retry");

    expect(card().exists()).toBe(false);
  });

  it("closes the dialog when another PR opens, so it can't trust a repo it wasn't opened for", async () => {
    const { card, router, argsOf } = await mountApp(() => trust(false));
    await press(card().element, "Trust…");

    await router.push("/review/ghe.corp.test/octocat/Hello-World/9");
    await flushPromises();

    expect(card().exists()).toBe(true);
    expect(dialog()).toBeNull();
    expect(argsOf("trust_repo")).toEqual([]);
  });

  it("keeps one PR's slow save out of the next PR's dialog", async () => {
    let failFirst!: (err: unknown) => void;
    const { card, router, argsOf } = await mountApp(
      () => trust(false),
      () => new Promise((_, reject) => (failFirst = reject)),
    );
    await press(card().element, "Trust…");
    await press(dialog(), "Trust repo and all future branches");
    await router.push("/review/ghe.corp.test/octocat/Hello-World/9");
    await flushPromises();
    await press(card().element, "Trust…");

    failFirst({ kind: "database", message: "disk full" });
    await flushPromises();

    expect(dialog()?.textContent).toContain("octocat/Hello-World on ghe.corp.test");
    expect(dialog()?.querySelector("[role=alert]")).toBeNull();
    await press(dialog(), "Trust repo and all future branches");
    expect(argsOf("trust_repo")).toEqual([{ pr: PR }, { pr: { ...PR, host: "ghe.corp.test", number: 9 } }]);
  });

  it("ignores an answer for a PR that is no longer open", async () => {
    let answerFirst!: (found: PullTrust) => void;
    const first = new Promise<PullTrust>((r) => (answerFirst = r));
    let opened = 0;
    // The first PR asks twice.
    const { card, router } = await mountApp(() => (++opened <= 2 ? first : trust(false)));

    await router.push("/review/github.com/octocat/Hello-World/9");
    await flushPromises();
    answerFirst(trust(true));
    await flushPromises();

    expect(card().exists()).toBe(true);
  });
});

describe("Trusting one branch or PR", () => {
  const choices = () => [...(dialog()?.querySelectorAll("button") ?? [])].map((b) => b.textContent?.trim());

  it("offers the repo or only the branch on a PR from the repo itself, naming the branch and its commit", async () => {
    let trusted = false;
    const { card, argsOf } = await mountApp(
      () => trust(trusted, "same", AT_HEAD),
      () => void (trusted = true),
    );
    await press(card().element, "Trust…");

    expect(choices()).toEqual(["Cancel", "Trust this branch only", "Trust repo and all future branches"]);
    expect(dialog()?.textContent).toMatch(/fix-typo at aaaaaaa/);
    expect(dialog()?.textContent).toMatch(/best-effort, not guaranteed/);

    await press(dialog(), "Trust this branch only");

    expect(argsOf("trust_head")).toEqual([{ pr: PR, headSha: HEAD }]);
    expect(argsOf("trust_repo")).toEqual([]);
    expect(card().exists()).toBe(false);
    expect(dialog()).toBeNull();
  });

  it.each([
    ["fork", "comes from a fork"],
    ["unknown", "can't tell which repo"],
  ] as const)("offers only the PR when the head repo is %s", async (head, reason) => {
    const { card, argsOf } = await mountApp(() => trust(false, head, AT_HEAD));
    expect(card().text()).toContain(reason);

    await press(card().element, "Trust this PR…");

    expect(choices()).toEqual(["Cancel", "Trust this PR"]);
    expect(dialog()?.textContent).toContain("aaaaaaa");

    await press(dialog(), "Trust this PR");

    expect(argsOf("trust_head")).toEqual([{ pr: PR, headSha: HEAD }]);
    expect(argsOf("trust_repo")).toEqual([]);
  });

  it("offers only the repo until the worktree is open", async () => {
    const { card } = await mountApp(() => trust(false));

    await press(card().element, "Trust…");

    expect(choices()).toEqual(["Cancel", "Trust repo and all future branches"]);
  });

  it.each([
    ["same", "New commits reset your trust in this branch"],
    ["fork", "New commits reset your trust in this PR"],
  ] as const)("says after a push that new commits reset the trust (head repo: %s)", async (head, reason) => {
    const { card } = await mountApp(() => trust(false, head, { ...AT_HEAD, reset: true }));

    expect(card().text()).toContain(reason);
    expect(card().findAll("button")).toHaveLength(1);
  });

  it("is untrusted once opening the PR moves its worktree, even if the answer from before comes last", async () => {
    let answerFirst!: (found: PullTrust) => void;
    const answers = [new Promise<PullTrust>((r) => (answerFirst = r)), trust(false, "same", { ...AT_HEAD, reset: true })];
    const { card } = await mountApp(() => answers.shift());

    answerFirst(trust(true, "same", { head_sha: BASE }));
    await flushPromises();

    expect(card().text()).toContain("New commits reset your trust");
  });

  it("closes the dialog when the worktree moves, so it can't trust a commit you weren't asked about", async () => {
    let ready!: (opened: unknown) => void;
    const answers = [trust(false, "fork", { head_sha: BASE }), trust(false, "fork", AT_HEAD)];
    const { card, argsOf } = await mountApp(
      () => answers.shift(),
      undefined,
      () => new Promise((r) => (ready = r)),
    );
    await press(card().element, "Trust this PR…");
    expect(dialog()?.textContent).toContain("bbbbbbb");

    ready({ status: "ready", path: "/w", head_sha: HEAD });
    await flushPromises();

    expect(dialog()).toBeNull();
    expect(argsOf("trust_head")).toEqual([]);
  });

  it("closes the dialog when the PR's trust can't be checked again", async () => {
    let ready!: (opened: unknown) => void;
    let asked = 0;
    const { card } = await mountApp(
      () => {
        if (++asked === 1) return trust(false);
        throw { kind: "unreachable", message: "github.com could not be reached." };
      },
      undefined,
      () => new Promise((r) => (ready = r)),
    );
    await press(card().element, "Trust…");

    ready({ status: "ready", path: "/w", head_sha: HEAD });
    await flushPromises();

    expect(dialog()).toBeNull();
    expect(card().text()).toContain("github.com could not be reached.");
  });

  it("keeps the dialog open with the reason when the core refuses", async () => {
    const { card } = await mountApp(
      () => trust(false, "fork", AT_HEAD),
      () => {
        throw { kind: "head_moved", message: "The PR's worktree isn't at the commit you were asked about any more." };
      },
    );
    await press(card().element, "Trust this PR…");

    await press(dialog(), "Trust this PR");

    expect(dialog()?.querySelector("[role=alert]")?.textContent).toContain("isn't at the commit");
    expect(card().exists()).toBe(true);
  });
});
