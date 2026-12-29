import { afterEach, describe, expect, it, vi } from "vitest";
import { type DOMWrapper, enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import type { Channel } from "@tauri-apps/api/core";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, FileDiff, MovedBlock } from "@/lib/review";
import { DIFF_LAYOUT_KEY } from "@/stores/diffView";
import { useReviewStore } from "@/stores/review";
import { REVIEW_PANEL_KEY } from "@/stores/shell";
import type { PullTrust } from "@/stores/trust";

type Root = Omit<DOMWrapper<Element>, "exists">;

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };

const FILES: ChangedFile[] = [
  { path: "src/greet.rs", old_path: null, status: "modified", lines: { added: 3, deleted: 2 }, old_blob: "1".repeat(40), new_blob: "2".repeat(40) },
];

// Line 2 changed, old line 4 was deleted, and new lines 5 and 6 were added.
const DIFF: FileDiff = {
  kind: "text",
  old: "keep\nold line\nmiddle\ngone\nend\n",
  new: "keep\nnew line\nmiddle\nend\nadded one\nadded two\n",
  hunks: [
    { old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 },
    { old_start: 4, old_lines: 1, new_start: 3, new_lines: 0 },
    { old_start: 5, old_lines: 0, new_start: 5, new_lines: 2 },
  ],
};

type Agent = (say: (text: string) => void) => "finished" | "cancelled" | Promise<"finished" | "cancelled">;

type Core = {
  pullProfile?: () => void;
  trust?: () => PullTrust;
  /** The saved profiles, and the one the repo uses. */
  profiles?: { id: number; name: string }[];
  profile?: number | null;
  setProfile?: () => unknown;
  /** The agent: says things with `say`, and resolves with how it ended or throws. */
  agent?: Agent;
  diff?: FileDiff;
  moves?: MovedBlock[];
};

const TRUSTED: PullTrust = { trusted: true, head_repo: "same" };
const UNTRUSTED: PullTrust = { trusted: false, head_repo: "same" };
const CLAUDE = { id: 4, name: "Claude Code" };

/** The app at the PR with its file open, over a fake core. By default the PR is trusted and its repo uses Claude Code. */
async function mountApp({ pullProfile = () => {}, trust = () => TRUSTED, profiles = [CLAUDE], profile = CLAUDE.id, setProfile = () => null, agent = () => "finished", diff = DIFF, moves = [] }: Core = {}) {
  const sent: { cmd: string; args: unknown }[] = [];
  let used = profile;
  mockIPC((cmd, args) => {
    sent.push({ cmd, args });
    switch (cmd) {
      case "list_watched_repos":
      case "list_open_reviews":
      case "viewed_files":
      case "reanchor_drafts":
        return [];
      case "moved_blocks":
        return moves;
      case "open_pr_worktree":
        return { status: "ready", path: "/w", head_sha: HEAD };
      case "pull_overview":
        return { title: "Fix", author: "mona", body: null, base_sha: BASE, ci: "passing", checks: [], timeline: [], timeline_truncated: false };
      case "changed_files":
        return FILES.map((f) => ({ ...f }));
      case "file_diff":
        return diff;
      case "review_threads":
        return { threads: [], truncated: false };
      case "pull_trust":
        return trust();
      case "trust_repo":
        return null;
      case "list_drafts":
        return [];
      case "submit_review":
        throw { kind: "submitted_not_cleared", message: "Sent, but your comments are still here." };
      case "pull_profile":
        pullProfile();
        return { repo_id: 3, profile_id: used };
      case "list_agent_profiles":
        return profiles;
      case "explain_hunk": {
        const { onText } = args as { onText: Channel<string> };
        return agent((text) => onText.onmessage(text));
      }
      case "cancel_explain":
        return null;
      case "set_repo_profile": {
        const answer = setProfile();
        used = (args as { profile: number }).profile;
        return answer;
      }
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  const router = createAppRouter(createMemoryHistory());
  await router.push("/review/github.com/octocat/Hello-World/1347");
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [createPinia(), router] }, attachTo: document.body });
  await flushPromises();
  await wrapper.get("[data-testid=drawer]").get("button[title]").trigger("click");
  await flushPromises();
  const viewer = () => wrapper.get("[data-testid=diff-viewer]");
  const button = () => viewer().get("[data-testid=explain]");
  const line = (text: string, root: Root = viewer()) => {
    const found = root.findAll(".cm-line, .cm-deletedLine").find((el) => el.text() === text);
    if (!found) throw new Error(`no line ${text}`);
    return found;
  };
  const hover = (text: string, root?: Root) => line(text, root).trigger("mousemove");
  /** Hovers the line reading `text` and clicks its `?`. */
  const pick = async (text: string) => {
    await hover(text);
    await button().trigger("click");
    await flushPromises();
  };
  /** Where the question goes. */
  const box = () => wrapper.get("[data-testid=explain-tab]").get<HTMLTextAreaElement>("textarea");
  return {
    router,
    argsOf: (cmd: string) => sent.filter((s) => s.cmd === cmd).map((s) => s.args),
    viewer,
    button,
    line,
    hover,
    pick,
    /** Picks the line reading `text`, and sends `question` about it with Enter. */
    ask: async (text: string, question = "") => {
      await pick(text);
      await box().setValue(question);
      await box().trigger("keydown", { key: "Enter" });
      await flushPromises();
    },
    box,
    /** Whether the `?` is showing. */
    showing: () => button().attributes("data-shown") === "true",
    panel: () => wrapper.get("[data-testid=review-panel]"),
    toggle: () => wrapper.get("[aria-controls=review-panel]"),
    tab: (name: string) => wrapper.get(`[data-testid=panel-tab-${name}]`),
    explain: () => wrapper.get<HTMLElement>("[data-testid=explain-tab]"),
    findings: () => wrapper.get("[data-testid=findings-tab]"),
  };
}

function dialog(): HTMLElement | null {
  return document.querySelector("[role=dialog]");
}

afterEach(() => {
  clearMocks();
  localStorage.clear();
});
// Registered last so it runs first: unmounting cancels a running Explain, over the mocks.
enableAutoUnmount(afterEach);

describe("The ? on hovered lines", () => {
  it.each([
    ["new line", "line 2"],
    ["old line", "old line 2"],
    ["gone", "old line 4"],
    ["added two", "line 6"],
  ])("shows on '%s' in unified view and names it", async (text, place) => {
    const { hover, showing, button } = await mountApp();
    expect(showing()).toBe(false);

    await hover(text);

    expect(showing()).toBe(true);
    expect(button().attributes("aria-label")).toBe(`Ask about ${place}`);
  });

  it("shows on changed lines of both sides in split view", async () => {
    localStorage.setItem(DIFF_LAYOUT_KEY, "split");
    const { viewer, hover, showing, button } = await mountApp();

    await hover("gone", viewer().get(".cm-merge-a"));
    expect(showing()).toBe(true);
    expect(button().attributes("aria-label")).toBe("Ask about old line 4");

    await hover("middle", viewer().get(".cm-merge-a"));
    expect(showing()).toBe(false);

    await hover("added one", viewer().get(".cm-merge-b"));
    expect(button().attributes("aria-label")).toBe("Ask about line 5");
  });

  it("tells the deleted lines of a hunk apart, also when a block moved out from between them", async () => {
    const diff: FileDiff = { kind: "text", old: "a\nb\nmoved\nd\ne\n", new: "a\ne\n", hunks: [{ old_start: 2, old_lines: 3, new_start: 1, new_lines: 0 }] };
    const moves: MovedBlock[] = [{ old: { path: "src/greet.rs", start: 3, lines: 1 }, new: { path: "src/other.rs", start: 1, lines: 1 }, kind: "with_changes" }];
    for (const core of [{ diff }, { diff, moves }]) {
      const { hover, button } = await mountApp(core);
      for (const [text, line] of [["b", 2], ["moved", 3], ["d", 4]]) {
        await hover(String(text));
        expect(button().attributes("aria-label")).toBe(`Ask about old line ${line}`);
      }
    }
  });

  it("isn't shown on unchanged lines, or once the pointer leaves the diff", async () => {
    const { hover, showing, button } = await mountApp();

    await hover("new line");
    await hover("middle");
    expect(showing()).toBe(false);

    await hover("new line");
    // Reaching the button itself keeps it.
    await button().trigger("mousemove");
    expect(showing()).toBe(true);
    await button().element.parentElement!.dispatchEvent(new MouseEvent("mouseleave"));
    await flushPromises();
    expect(showing()).toBe(false);
  });

  it("is one tab stop that the arrow keys move between hunks", async () => {
    const { button, showing, explain } = await mountApp();
    const label = () => button().attributes("aria-label");
    expect(button().attributes("tabindex")).toBe("0");

    (button().element as HTMLElement).focus();
    await flushPromises();
    expect(showing()).toBe(true);
    expect(label()).toBe("Ask about line 2");

    await button().trigger("keydown", { key: "ArrowDown" });
    expect(label()).toBe("Ask about old line 4");
    await button().trigger("keydown", { key: "ArrowDown" });
    await button().trigger("keydown", { key: "ArrowDown" });
    expect(label()).toBe("Ask about lines 5–6");
    await button().trigger("keydown", { key: "ArrowUp" });
    expect(label()).toBe("Ask about old line 4");

    await button().trigger("click");
    await flushPromises();
    expect(explain().text()).toContain("src/greet.rs, old line 4");

    (button().element as HTMLElement).blur();
    await flushPromises();
    expect(showing()).toBe(false);
  });

  it("stays put when only the window loses focus", async () => {
    const { button, showing } = await mountApp();
    const element = button().element as HTMLElement;
    element.focus();
    await button().trigger("keydown", { key: "ArrowDown" });

    // The window going to the background blurs the element without taking its focus.
    await button().trigger("blur");

    expect(document.activeElement).toBe(element);
    expect(showing()).toBe(true);
  });

  it("is the only thing in the diff that opens Explain", async () => {
    const { line, hover, tab, argsOf } = await mountApp({ trust: () => UNTRUSTED });

    await hover("new line");
    for (const event of ["mousedown", "mouseup", "click"]) await line("new line").trigger(event);
    await flushPromises();

    expect(tab("explain").attributes("aria-selected")).toBe("false");
    expect(dialog()).toBeNull();
    expect(argsOf("pull_profile")).toEqual([]);
  });
});

describe("Explain tab", () => {
  it("opens for the hunk whose ? is clicked, showing the panel if it was collapsed", async () => {
    localStorage.setItem(REVIEW_PANEL_KEY, "false");
    const { pick, panel, tab, explain, findings } = await mountApp();

    await pick("added one");

    expect(panel().isVisible()).toBe(true);
    expect(tab("explain").attributes("aria-selected")).toBe("true");
    expect(findings().isVisible()).toBe(false);
    expect(explain().text()).toContain("src/greet.rs, line 5");
    expect(explain().text()).toContain("Claude Code");
  });

  it("says how to use it before anything is asked", async () => {
    const { tab, explain } = await mountApp();

    await tab("explain").trigger("click");

    expect(explain().text()).toContain("Hover a changed line and click ?");
  });

  it("keeps a comment being written when switching tabs, and a new comment shows Findings", async () => {
    const { pick, viewer, tab, findings } = await mountApp();
    const clickNumber = async (n: string) => {
      const number = viewer().findAll(".cm-lineNumbers .cm-gutterElement").find((el) => el.text() === n)!;
      await number.trigger("mousedown");
      await flushPromises();
    };
    await clickNumber("2");
    await findings().get("[data-testid=comment-box] textarea").setValue("Half a thought");

    await pick("new line");
    expect(findings().isVisible()).toBe(false);
    await tab("findings").trigger("click");

    const text = () => findings().get<HTMLTextAreaElement>("[data-testid=comment-box] textarea").element.value;
    expect(findings().isVisible()).toBe(true);
    expect(text()).toBe("Half a thought");

    await tab("explain").trigger("click");
    await clickNumber("1");
    expect(findings().isVisible()).toBe(true);
    expect(text()).toBe("Half a thought");
  });

  it("gives way to Findings when something goes wrong with your comments", async () => {
    const { pick, findings } = await mountApp();
    await pick("new line");

    await useReviewStore().submitReview("comment", "");
    await flushPromises();

    expect(findings().isVisible()).toBe(true);
    expect(findings().get("[role=alert]").text()).toContain("still here");
  });

  it("forgets the hunk when another PR opens", async () => {
    const { pick, router, explain } = await mountApp();
    await pick("new line");

    await router.push("/review/github.com/octocat/Hello-World/9");
    await flushPromises();

    expect(explain().text()).not.toContain("src/greet.rs");
  });
});

describe("Scrolling beside the diff", () => {
  /** The area that scrolls `el`. */
  const scrollerOf = ({ element }: Root) => element.closest(".overflow-y-auto")!;

  it("scrolls the diff, Findings and Explain apart, with the tabs and the panel's button in none of them", async () => {
    const { viewer, tab, findings, explain, toggle } = await mountApp();

    const areas = [viewer(), findings(), explain()].map(scrollerOf);

    expect(new Set(areas).size).toBe(3);
    for (const area of areas) {
      expect(areas.filter((other) => area.contains(other))).toEqual([area]);
      expect(area.contains(tab("findings").element)).toBe(false);
      // In reach from anywhere in the diff, so hiding the panel doesn't lose the place.
      expect(area.contains(toggle().element)).toBe(false);
    }
  });

  it("keeps the code where it is on screen when the panel is hidden or shown", async () => {
    const { viewer, panel, toggle } = await mountApp();
    const area = scrollerOf(viewer());
    // With the panel, what's above the code wraps onto one more row of 15px.
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      if (!this.matches(".cm-line")) return new DOMRect();
      return new DOMRect(0, (panel().isVisible() ? 815 : 800) - area.scrollTop, 100, 16);
    });
    try {
      area.scrollTop = 700;
      await toggle().trigger("click");
      await flushPromises();
      expect(area.scrollTop).toBe(685);

      await toggle().trigger("click");
      await flushPromises();
      expect(area.scrollTop).toBe(700);

      // At the top, what's above the code stays in view instead.
      area.scrollTop = 0;
      await toggle().trigger("click");
      await toggle().trigger("click");
      await flushPromises();
      expect(area.scrollTop).toBe(0);
    } finally {
      vi.restoreAllMocks();
    }
  });

  it("lets the keyboard reach Explain to scroll it", async () => {
    const { tab, explain } = await mountApp();
    await tab("explain").trigger("click");

    explain().element.focus();

    expect(document.activeElement).toBe(explain().element);
  });

  it("shows another hunk's explanation from the top, leaving Findings where it was", async () => {
    const { ask, tab, findings, explain } = await mountApp();
    await ask("new line");
    findings().element.scrollTop = 40;
    explain().element.scrollTop = 300;

    await tab("findings").trigger("click");
    await tab("explain").trigger("click");
    expect(explain().element.scrollTop).toBe(300);

    await tab("findings").trigger("click");
    // As in a browser, a hidden tab can't be scrolled, and keeps the place it had.
    let place = 300;
    Object.defineProperty(explain().element, "scrollTop", {
      get: () => place,
      set: (to: number) => {
        if (explain().isVisible()) place = to;
      },
    });
    await ask("added one");
    expect(explain().element.scrollTop).toBe(0);
    expect(findings().element.scrollTop).toBe(40);
  });
});

describe("Explain on an untrusted PR", () => {
  it("opens the trust dialog, trusting nothing until it's confirmed, then goes on to the profile", async () => {
    let trusted = false;
    const { pick, box, argsOf, explain } = await mountApp({ trust: () => (trusted ? TRUSTED : UNTRUSTED) });

    await pick("new line");

    expect(dialog()?.textContent).toContain("octocat/Hello-World on github.com");
    expect(argsOf("trust_repo")).toEqual([]);
    expect(argsOf("pull_profile")).toEqual([]);

    trusted = true;
    [...dialog()!.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Trust repo and all future branches")!.click();
    await flushPromises();

    expect(argsOf("trust_repo")).toEqual([{ pr: PR }]);
    expect(dialog()).toBeNull();
    expect(explain().find("[data-testid=trust-card]").exists()).toBe(false);
    expect(explain().text()).toContain("Claude Code");
    await vi.waitFor(() => expect(document.activeElement).toBe(box().element));
  });

  it("shows the trust card, and no profile, when the dialog is cancelled", async () => {
    const { pick, argsOf, explain } = await mountApp({ trust: () => UNTRUSTED, profile: null });
    await pick("new line");

    [...dialog()!.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Cancel")!.click();
    await flushPromises();

    expect(explain().get("[data-testid=trust-card]").text()).toContain("Agents are off for this PR");
    expect(explain().find("select").exists()).toBe(false);
    expect(argsOf("trust_repo")).toEqual([]);
  });

  it("gives the keyboard back to the ?, on the same hunk, when the dialog closes", async () => {
    const { button } = await mountApp({ trust: () => UNTRUSTED });
    (button().element as HTMLElement).focus();
    await button().trigger("keydown", { key: "ArrowDown" });
    await button().trigger("click");
    await flushPromises();
    expect(dialog()?.contains(document.activeElement)).toBe(true);

    [...dialog()!.querySelectorAll("button")].find((b) => b.textContent?.trim() === "Cancel")!.click();

    await vi.waitFor(() => expect(document.activeElement).toBe(button().element));
    expect(button().attributes("aria-label")).toBe("Ask about old line 4");
  });

  it.each([
    ["a fork PR", (): PullTrust => ({ trusted: false, head_repo: "fork" }), "comes from a fork"],
    [
      "a PR whose trust can't be checked",
      (): PullTrust => {
        throw { kind: "unreachable", message: "github.com could not be reached." };
      },
      "github.com could not be reached.",
    ],
  ])("offers no dialog on %s, and says why", async (_, trust, reason) => {
    const { pick, explain, argsOf } = await mountApp({ trust });

    await pick("new line");

    expect(dialog()).toBeNull();
    expect(explain().text()).toContain(reason);
    expect(argsOf("pull_profile")).toEqual([]);
  });
});

describe("Explain with no profile", () => {
  it("says why when the profile can't be read, dropping the last one, and offers Retry", async () => {
    let fails = false;
    const { pick, explain } = await mountApp({
      pullProfile: () => {
        if (fails) throw { kind: "database", message: "disk full" };
      },
    });
    await pick("new line");
    fails = true;
    await pick("gone");
    expect(explain().get("[role=alert]").text()).toContain("disk full");
    expect(explain().text()).not.toContain("Claude Code");

    fails = false;
    await explain().findAll("button").find((b) => b.text() === "Retry")!.trigger("click");
    await flushPromises();
    expect(explain().text()).toContain("Claude Code");
  });

  it("offers the saved profiles and saves the choice for the repo", async () => {
    const { pick, explain, argsOf } = await mountApp({ profile: null, profiles: [CLAUDE, { id: 7, name: "Kiro" }] });
    await pick("new line");
    expect(explain().findAll("option").map((o) => o.text())).toEqual(["Choose a profile", "Claude Code", "Kiro"]);
    expect(argsOf("set_repo_profile")).toEqual([]);

    await explain().get("select").setValue("7");
    await flushPromises();

    expect(argsOf("set_repo_profile")).toEqual([{ id: 3, profile: 7 }]);
    expect(explain().find("select").exists()).toBe(false);
    expect(explain().text()).toContain("Kiro");
  });

  it("leads to Settings when no profiles are saved", async () => {
    const { pick, explain, router } = await mountApp({ profile: null, profiles: [] });
    await pick("new line");

    expect(explain().find("select").exists()).toBe(false);
    await explain().get("a").trigger("click");
    await vi.waitFor(() => expect(router.currentRoute.value.name).toBe("settings-agents"));
  });

  it("says why when the choice can't be saved, and still offers it", async () => {
    const { pick, explain } = await mountApp({
      profile: null,
      setProfile: () => {
        throw { kind: "database", message: "disk full" };
      },
    });
    await pick("new line");

    await explain().get("select").setValue("4");
    await flushPromises();

    expect(explain().get("[role=alert]").text()).toContain("disk full");
    expect(explain().find("select").exists()).toBe(true);
  });
});

describe("Asking about a hunk", () => {
  /** An agent whose answers the test gives by hand, one per question asked. */
  function agentByHand() {
    const runs: { say: (text: string) => Promise<unknown>; end: (how: "finished" | "cancelled") => Promise<unknown>; fail: (message: string) => Promise<unknown> }[] = [];
    const agent: Agent = (say) =>
      new Promise((resolve, reject) => {
        runs.push({
          say: (text) => (say(text), flushPromises()),
          end: (how) => (resolve(how), flushPromises()),
          fail: (message) => (reject({ kind: "agent_exited", message }), flushPromises()),
        });
      });
    return { agent, runs };
  }

  type App = Awaited<ReturnType<typeof mountApp>>;
  const buttonIn = ({ explain }: App, name: string) => explain().findAll("button").find((b) => b.text() === name);

  it("waits for a question, with the cursor in the box", async () => {
    const app = await mountApp();

    await app.pick("new line");

    expect(document.activeElement).toBe(app.box().element);
    expect(app.argsOf("explain_hunk")).toEqual([]);
  });

  it("asks the question with the lines it's about, and shows the answer as it streams in", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });

    await app.ask("new line", " Why this name? ");

    const file = FILES[0];
    expect(app.argsOf("explain_hunk")).toEqual([
      expect.objectContaining({
        request: {
          range: { ...PR, base_sha: BASE, head_sha: HEAD },
          path: file.path,
          blobs: { old_blob: file.old_blob, new_blob: file.new_blob },
          hunk: { old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 },
          line: { side: "new", line: 2 },
          question: "Why this name?",
        },
      }),
    ]);
    expect(app.explain().get("[data-testid=explain-question]").text()).toBe("Why this name?");
    expect(app.box().element.value).toBe("");
    expect(app.explain().get("[role=status]").text()).toContain("Asking Claude Code");

    await runs[0].say("It **gre");
    expect(app.explain().text()).toContain("gre");
    await runs[0].say("ets** you.");
    expect(app.explain().get("strong").text()).toBe("greets");
    expect(buttonIn(app, "Cancel")).toBeDefined();

    await runs[0].end("finished");
    expect(app.explain().text()).toContain("greets you.");
    expect(buttonIn(app, "Cancel")).toBeUndefined();
  });

  it("escapes HTML in the answer, as in forge content", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line");

    await runs[0].say("<img src=x onerror=alert(1)>");

    expect(app.explain().find("img").exists()).toBe(false);
    expect(app.explain().text()).toContain("<img src=x");
  });

  it("takes a question once a profile is chosen", async () => {
    const app = await mountApp({ profile: null });
    await app.pick("new line");
    expect(app.explain().find("textarea").exists()).toBe(false);

    await app.explain().get("select").setValue(String(CLAUDE.id));
    await flushPromises();

    expect(document.activeElement).toBe(app.box().element);
    expect(app.argsOf("explain_hunk")).toEqual([]);
  });

  it("has the hunk explained when no question is written", async () => {
    const app = await mountApp();

    await app.pick("new line");
    await buttonIn(app, "Ask Claude Code")!.trigger("click");
    await flushPromises();

    expect(app.argsOf("explain_hunk")).toEqual([expect.objectContaining({ request: expect.objectContaining({ question: "" }) })]);
    expect(app.explain().find("[data-testid=explain-question]").exists()).toBe(false);
  });

  it("names no line when the hunk was chosen from the keyboard", async () => {
    const app = await mountApp();
    (app.button().element as HTMLElement).focus();
    await app.button().trigger("click");
    await flushPromises();

    await app.box().trigger("keydown", { key: "Enter" });

    expect(app.argsOf("explain_hunk")).toEqual([expect.objectContaining({ request: expect.objectContaining({ line: null }) })]);
  });

  it.each([
    ["Shift+Enter, which starts a new line", { key: "Enter", shiftKey: true }],
    ["the Enter that ends an input method's word", { key: "Enter", isComposing: true }],
    ["the same Enter as WebKit reports it", { key: "Enter", keyCode: 229 }],
    ["a held Enter, such as the one that pressed ?", { key: "Enter", repeat: true }],
  ])("isn't sent by %s", async (_, key) => {
    const app = await mountApp();
    await app.pick("new line");
    await app.box().setValue("Why");

    await app.box().trigger("keydown", key);

    expect(app.argsOf("explain_hunk")).toEqual([]);
  });

  it("keeps the question just asked when Enter is pressed twice", async () => {
    const { agent } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line", "Why this name?");

    await app.box().trigger("keydown", { key: "Enter" });
    await flushPromises();

    expect(app.argsOf("explain_hunk")).toHaveLength(1);
    expect(app.explain().get("[data-testid=explain-question]").text()).toBe("Why this name?");
  });

  it("gives back a question that was too long to send", async () => {
    const app = await mountApp({
      agent: () => {
        throw { kind: "question_too_long", message: "That question is too long to send." };
      },
    });

    await app.ask("new line", "Why this name?");

    expect(app.explain().get("[role=alert]").text()).toContain("too long");
    expect(app.box().element.value).toBe("Why this name?");
    expect(buttonIn(app, "Retry")).toBeUndefined();
  });

  it("takes another question about the same line, which replaces the first", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line", "Why this name?");
    await runs[0].say("The first.");

    await app.box().setValue("Could it be shorter?");
    await buttonIn(app, "Ask Claude Code")!.trigger("click");
    await runs[0].end("cancelled");
    await runs[1].say("The second.");

    expect(app.explain().get("[data-testid=explain-question]").text()).toBe("Could it be shorter?");
    expect(app.explain().text()).toContain("The second.");
    expect(app.explain().text()).not.toContain("The first.");
  });

  it("keeps a question being written when another line is picked, but not another PR", async () => {
    const app = await mountApp();
    await app.pick("new line");
    await app.box().setValue("Half a question");

    await app.pick("added one");
    expect(app.box().element.value).toBe("Half a question");

    await app.router.push("/review/github.com/octocat/Hello-World/9");
    await flushPromises();
    expect(app.explain().find("textarea").exists()).toBe(false);
    await app.router.push("/review/github.com/octocat/Hello-World/1347");
    await flushPromises();
    expect(app.explain().find("textarea").exists()).toBe(false);
  });

  it("never offers the box on an untrusted PR", async () => {
    const app = await mountApp({ trust: () => UNTRUSTED });

    await app.pick("new line");

    expect(app.explain().find("textarea").exists()).toBe(false);
    expect(app.argsOf("explain_hunk")).toEqual([]);
  });

  it("cancels the last question when another line is picked, and drops its answer", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line");
    await runs[0].say("The first.");

    await app.ask("gone");
    expect(app.argsOf("cancel_explain")).toEqual([{ pr: PR }]);
    await runs[0].say(" More of the first.");
    await runs[0].end("cancelled");
    await runs[1].say("The second.");

    expect(app.explain().text()).toContain("old line 4");
    expect(app.explain().text()).toContain("The second.");
    expect(app.explain().text()).not.toContain("first");
    expect(buttonIn(app, "Cancel")).toBeDefined();
  });

  it("goes on when the ? of the line being asked about is clicked again", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line");
    await runs[0].say("Half");
    await app.tab("findings").trigger("click");

    await app.pick("new line");

    expect(app.explain().isVisible()).toBe(true);
    expect(document.activeElement).toBe(app.box().element);
    expect(app.explain().text()).toContain("Half");
    expect(app.argsOf("explain_hunk")).toHaveLength(1);
    expect(app.argsOf("cancel_explain")).toEqual([]);
  });

  it("stops at Cancel, keeping what was said, and can ask again", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line");
    await runs[0].say("Half");

    await buttonIn(app, "Cancel")!.trigger("click");
    await flushPromises();

    expect(app.argsOf("cancel_explain")).toEqual([{ pr: PR }]);
    expect(app.explain().text()).toContain("Half");
    expect(app.explain().text()).toContain("Cancelled");
    await runs[0].end("cancelled");

    await buttonIn(app, "Ask again")!.trigger("click");
    await flushPromises();
    await runs[1].say("Whole");
    expect(app.explain().text()).toContain("Whole");
    expect(app.explain().text()).not.toContain("Half");
  });

  it("says why it failed, after what was said, and retries", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line", "Why this name?");
    await runs[0].say("Half");

    await runs[0].fail("The agent stopped: out of credits");

    expect(app.explain().get("[role=alert]").text()).toContain("out of credits");
    expect(app.explain().text()).toContain("Half");
    await buttonIn(app, "Retry")!.trigger("click");
    await flushPromises();
    expect(app.argsOf("explain_hunk")).toEqual(Array(2).fill(expect.objectContaining({ request: expect.objectContaining({ question: "Why this name?" }) })));
    expect(app.explain().find("[role=alert]").exists()).toBe(false);
  });

  it("is cancelled when the PR is left", async () => {
    const { agent } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line");

    await app.router.push("/inbox");
    await flushPromises();

    expect(app.argsOf("cancel_explain")).toEqual([{ pr: PR }]);
  });
});
