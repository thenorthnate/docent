import { afterEach, describe, expect, it, vi } from "vitest";
import { type DOMWrapper, enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import type { Channel } from "@tauri-apps/api/core";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, FileDiff, KeptAnswer, MovedBlock } from "@/lib/review";
import { DIFF_LAYOUT_KEY } from "@/stores/diffView";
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
  pullProfile?: () => unknown;
  trust?: () => PullTrust;
  /** The saved profiles, and the one the repo uses. */
  profiles?: { id: number; name: string }[];
  profile?: number | null;
  setProfile?: () => unknown;
  /** The agent: says things with `say`, and resolves with how it ended or throws. */
  agent?: Agent;
  diff?: FileDiff;
  moves?: MovedBlock[];
  /** The answers kept from before, or why they can't be read. */
  kept?: () => KeptAnswer[];
};

/** A kept answer about new line 2, unless `about` says otherwise. */
function answered(question: string, answer: string, about: Partial<KeptAnswer> = {}): KeptAnswer {
  return { path: "src/greet.rs", hunk: { old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 }, line: { side: "new", line: 2 }, question, answer, ...about };
}

const TRUSTED: PullTrust = { trusted: true, head_repo: "same", branch: "fix-typo", head_sha: null, reset: false };
const UNTRUSTED: PullTrust = { ...TRUSTED, trusted: false };
const CLAUDE = { id: 4, name: "Claude Code" };

/** The app at the PR with its file open, over a fake core. By default the PR is trusted and its repo uses Claude Code. */
async function mountApp({ pullProfile = () => {}, trust = () => TRUSTED, profiles = [CLAUDE], profile = CLAUDE.id, setProfile = () => null, agent = () => "finished", diff = DIFF, moves = [], kept = () => [] }: Core = {}) {
  const sent: { cmd: string; args: unknown }[] = [];
  let used = profile;
  mockIPC(async (cmd, args) => {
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
        return { head_sha: HEAD, threads: [], truncated: false };
      case "pull_trust":
        return trust();
      case "trust_repo":
        return null;
      case "list_drafts":
        return [];
      case "submit_review":
        throw { kind: "submitted_not_cleared", message: "Sent, but your comments are still here." };
      case "pull_profile":
        await pullProfile();
        return { repo_id: 3, profile_id: used };
      case "list_agent_profiles":
        return profiles;
      case "explain_hunk": {
        const { onText } = args as { onText: Channel<string> };
        return agent((text) => onText.onmessage(text));
      }
      case "kept_answers":
        return kept();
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
  const boxes = () => wrapper.findAll<HTMLElement>("[data-testid=explain-box]");
  /** The box about `place`, or the expanded one. */
  const explain = (place?: string) => {
    const found = boxes().filter((el) => (place ? toggleOf(el).text().endsWith(` ${place}`) : toggleOf(el).attributes("aria-expanded") === "true"));
    if (found.length !== 1) throw new Error(`${found.length} boxes for ${place ?? "what's expanded"}`);
    return found[0];
  };
  const toggleOf = (el: Root) => el.get("[data-testid=explain-toggle]");
  /** Where the question goes. */
  const box = () => explain().get<HTMLTextAreaElement>("textarea");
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
    boxes,
    explain,
    /** The arrow and label of the box about `place`. */
    toggleOf: (place: string) => toggleOf(explain(place)),
    /** The arrow of `question` in the expanded box. */
    questionOf: (question: string) => {
      const found = explain().findAll("[data-testid=explain-question]").find((el) => el.text() === question);
      if (!found) throw new Error(`no question ${question}`);
      return found;
    },
    wrapper,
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
    expect(explain().text()).toContain("old line 4");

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
    const { line, hover, boxes, argsOf } = await mountApp({ trust: () => UNTRUSTED });

    await hover("new line");
    for (const event of ["mousedown", "mouseup", "click"]) await line("new line").trigger(event);
    await flushPromises();

    expect(boxes()).toEqual([]);
    expect(dialog()).toBeNull();
    expect(argsOf("pull_profile")).toEqual([]);
  });
});

describe("The box under a line", () => {
  /** What comes right after the line reading `text`, leaving out the split view's spacers. */
  const under = ({ line }: App, text: string, root?: Root) => line(text, root).element.nextElementSibling;
  type App = Awaited<ReturnType<typeof mountApp>>;

  it("isn't there until the line is asked about", async () => {
    expect((await mountApp()).boxes()).toEqual([]);
  });

  it("opens under the line whose ? is clicked, leaving the review panel as it was", async () => {
    localStorage.setItem(REVIEW_PANEL_KEY, "false");
    const app = await mountApp();

    await app.pick("added one");

    expect(app.panel().isVisible()).toBe(false);
    expect(under(app, "added one")?.contains(app.explain("line 5").element)).toBe(true);
    expect(app.explain().text()).toContain("Claude Code");
  });

  it("goes under the deleted lines it's among in unified view, and right under the line in split view", async () => {
    const app = await mountApp();
    await app.pick("old line");
    const chunk = app.line("old line").element.closest(".cm-deletedChunk");
    expect(chunk?.nextElementSibling?.contains(app.explain("old line 2").element)).toBe(true);
    app.wrapper.unmount();

    localStorage.setItem(DIFF_LAYOUT_KEY, "split");
    const split = await mountApp();
    const old = split.viewer().get(".cm-merge-a");
    await split.hover("old line", old);
    await split.button().trigger("click");
    await flushPromises();
    expect(under(split, "old line", old)?.contains(split.explain("old line 2").element)).toBe(true);
  });

  it("goes under the hunk when the hunk was chosen from the keyboard", async () => {
    const app = await mountApp();
    (app.button().element as HTMLElement).focus();
    for (let i = 0; i < 2; i++) await app.button().trigger("keydown", { key: "ArrowDown" });
    await app.button().trigger("click");
    await flushPromises();

    expect(under(app, "added two")?.contains(app.explain("lines 5–6").element)).toBe(true);
  });

  it("goes once it's closed or left with nothing in it, but not with a question half written", async () => {
    const app = await mountApp();
    await app.pick("new line");
    await app.toggleOf("line 2").trigger("click");
    expect(app.boxes()).toEqual([]);

    await app.pick("new line");
    await app.pick("added one");
    expect(app.boxes()).toHaveLength(1);

    await app.box().setValue("Half a question");
    await app.toggleOf("line 5").trigger("click");
    expect(app.toggleOf("line 5").text()).toBe("Unsent question · line 5");
    await app.pick("added one");
    expect(app.box().element.value).toBe("Half a question");
  });

  it("goes when another PR opens", async () => {
    const { pick, router, boxes } = await mountApp();
    await pick("new line");

    await router.push("/review/github.com/octocat/Hello-World/9");
    await flushPromises();

    expect(boxes()).toEqual([]);
  });

  it("keeps the keyboard in its field when the diff is remade", async () => {
    const app = await mountApp();
    await app.pick("new line");
    await app.box().setValue("Why this");
    const before = app.box().element;

    await app.wrapper.get("[name=diff-layout][value=split]").setValue();
    await flushPromises();

    expect(app.box().element).not.toBe(before);
    expect(app.box().element.value).toBe("Why this");
    expect(document.activeElement).toBe(app.box().element);
  });

  it("doesn't take the keyboard when the diff is remade and it didn't have it", async () => {
    const app = await mountApp();
    await app.pick("new line");
    app.box().element.blur();

    await app.wrapper.get("[name=diff-layout][value=split]").setValue();
    await flushPromises();

    expect(document.activeElement).not.toBe(app.box().element);
  });

  it("asks for the open PR's profile, not one still being read for the last PR", async () => {
    const reads: (() => void)[] = [];
    const app = await mountApp({ kept: () => [answered("Why?", "Because.")], pullProfile: () => new Promise<void>((resolve) => reads.push(resolve)) });
    await app.pick("new line");
    expect(reads).toHaveLength(1);

    await app.router.push("/review/github.com/octocat/Other/9");
    await flushPromises();
    reads[0]();
    await flushPromises();
    await app.wrapper.get("[data-testid=drawer]").get("button[title]").trigger("click");
    await flushPromises();
    await app.toggleOf("line 2").trigger("click");
    await flushPromises();

    expect(app.argsOf("pull_profile")).toEqual([{ pr: PR }, { pr: { ...PR, repo: "Other", number: 9 } }]);
    expect(app.explain().text()).not.toContain("Claude Code");
  });

  it("stays, with its question, when the diff is laid out again", async () => {
    const app = await mountApp({ agent: (say) => (say("It greets."), "finished") });
    await app.ask("new line", "Why?");

    await app.viewer().get("input[value=split]").trigger("change");
    await flushPromises();

    expect(app.explain("line 2").text()).toContain("It greets.");
  });
});

describe("Questions asked before", () => {
  const TWO = [answered("Why this name?", "It **greets**."), answered("", "It renames."), answered("Why here?", "At the end.", { hunk: { old_start: 5, old_lines: 0, new_start: 5, new_lines: 2 }, line: { side: "new", line: 5 } })];

  it("show as a collapsed box under their line when the PR opens, starting no agent", async () => {
    const app = await mountApp({ kept: () => TWO });

    expect(app.argsOf("kept_answers")).toEqual([{ range: { ...PR, base_sha: BASE, head_sha: HEAD } }]);
    expect(app.boxes()).toHaveLength(2);
    expect(app.toggleOf("line 2").text()).toBe("2 questions · line 2");
    expect(app.toggleOf("line 5").text()).toBe("1 question · line 5");
    expect(app.toggleOf("line 2").attributes("aria-expanded")).toBe("false");
    expect(app.explain("line 2").text()).not.toContain("Why this name?");
    expect(app.argsOf("explain_hunk")).toEqual([]);
  });

  it("are listed by ?, each with an arrow that shows and hides its answer", async () => {
    const app = await mountApp({ kept: () => TWO });

    await app.pick("new line");

    expect(app.explain("line 2").findAll("[data-testid=explain-question]").map((q) => q.text())).toEqual(["Why this name?", "Explain this change"]);
    expect(app.explain().text()).not.toContain("greets");
    expect(document.activeElement).toBe(app.box().element);

    await app.questionOf("Why this name?").trigger("click");
    expect(app.questionOf("Why this name?").attributes("aria-expanded")).toBe("true");
    expect(app.explain().get("strong").text()).toBe("greets");
    expect(app.explain().text()).not.toContain("It renames.");

    await app.questionOf("Why this name?").trigger("click");
    expect(app.explain().find("strong").exists()).toBe(false);
    expect(app.argsOf("explain_hunk")).toEqual([]);
  });

  it("are listed by the box's own arrow too, which asks nothing about trust", async () => {
    const app = await mountApp({ kept: () => TWO, trust: () => UNTRUSTED });

    await app.toggleOf("line 2").trigger("click");
    await app.questionOf("Why this name?").trigger("click");

    expect(app.explain().text()).toContain("greets");
    expect(app.explain().text()).not.toContain("Re-run");
    expect(dialog()).toBeNull();
  });

  it("show their answer when asked again, without running the agent", async () => {
    const app = await mountApp({ kept: () => TWO });

    await app.ask("new line", " Why this name? ");

    expect(app.explain().get("strong").text()).toBe("greets");
    expect(app.box().element.value).toBe("");
    expect(app.argsOf("explain_hunk")).toEqual([]);
  });

  it("get a fresh answer in place of the old one from Re-run", async () => {
    const app = await mountApp({ kept: () => TWO, agent: (say) => (say("A fresh one."), "finished") });
    await app.pick("new line");
    await app.questionOf("Why this name?").trigger("click");

    await app.explain().findAll("button").find((b) => b.text() === "Re-run")!.trigger("click");
    await flushPromises();

    expect(app.argsOf("explain_hunk")).toEqual([expect.objectContaining({ request: expect.objectContaining({ question: "Why this name?", line: { side: "new", line: 2 } }) })]);
    expect(app.explain().text()).toContain("A fresh one.");
    expect(app.explain().text()).not.toContain("greets");
    expect(app.toggleOf("line 2").text()).toBe("2 questions · line 2");
  });

  it("keep the old answer when Re-run fails, and say why", async () => {
    const app = await mountApp({
      kept: () => TWO,
      agent: (say) => {
        say("Half");
        throw { kind: "agent_exited", message: "out of credits" };
      },
    });
    await app.pick("new line");
    await app.questionOf("Why this name?").trigger("click");

    await app.explain().findAll("button").find((b) => b.text() === "Re-run")!.trigger("click");
    await flushPromises();

    expect(app.explain().get("[role=alert]").text()).toContain("out of credits");
    expect(app.explain().get("strong").text()).toBe("greets");
    expect(app.explain().text()).not.toContain("Half");
  });

  it("are read again once a profile is chosen, as its answers may have been kept", async () => {
    let chosen = false;
    const app = await mountApp({ profile: null, setProfile: () => ((chosen = true), null), kept: () => (chosen ? TWO : []) });
    await app.pick("new line");

    await app.explain().get("select").setValue(String(CLAUDE.id));
    await flushPromises();

    expect(app.toggleOf("line 2").text()).toBe("2 questions · line 2");
  });

  it("that can't be read say so in the box, which still takes a question", async () => {
    const app = await mountApp({
      kept: () => {
        throw { kind: "database", message: "disk full" };
      },
    });

    await app.pick("new line");

    expect(app.explain().get("[role=alert]").text()).toContain("disk full");
    expect(app.explain().find("textarea").exists()).toBe(true);
  });

  it("aren't hidden by a moved block, which starts expanded", async () => {
    const moves: MovedBlock[] = [{ old: { path: "src/other.rs", start: 1, lines: 2 }, new: { path: "src/greet.rs", start: 5, lines: 2 }, kind: "exact" }];
    const plain = await mountApp({ moves });
    expect(() => plain.line("added one")).toThrow();
    plain.wrapper.unmount();

    const app = await mountApp({ moves, kept: () => TWO });

    expect(() => app.line("added one")).not.toThrow();
    expect(app.toggleOf("line 5").text()).toBe("1 question · line 5");
  });
});

describe("Scrolling beside the diff", () => {
  /** The area that scrolls `el`. */
  const scrollerOf = ({ element }: Root) => element.closest(".overflow-y-auto")!;

  it("scrolls the diff and Findings apart, with the tabs and the panel's button in neither", async () => {
    const { viewer, tab, findings, toggle } = await mountApp();

    const areas = [viewer(), findings()].map(scrollerOf);

    expect(new Set(areas).size).toBe(2);
    for (const area of areas) {
      expect(areas.filter((other) => area.contains(other))).toEqual([area]);
      expect(area.contains(tab("findings").element)).toBe(false);
      // In reach from anywhere in the diff, so hiding the panel doesn't lose the place.
      expect(area.contains(toggle().element)).toBe(false);
    }
  });

  it("keeps the code where it is on screen when the panel is hidden or shown", async () => {
    const { viewer, panel, toggle } = await mountApp();
    const area = scrollerOf(viewer()) as HTMLElement;
    area.style.overflowY = "auto";
    Object.defineProperties(area, { scrollHeight: { value: 2000 }, clientHeight: { value: 600 } });
    // With the panel, what's above the code wraps onto one more row of 15px.
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      if (!this.matches(".cm-line, .cm-deletedLine")) return new DOMRect(0, 0, 100, 600);
      return new DOMRect(0, (panel().isVisible() ? 815 : 800) - area.scrollTop, 100, 16);
    });
    try {
      area.scrollTop = 700;
      await toggle().trigger("click");
      await vi.waitFor(() => expect(area.scrollTop).toBe(685));

      await toggle().trigger("click");
      await vi.waitFor(() => expect(area.scrollTop).toBe(700));

      // At the top, what's above the code stays in view instead.
      area.scrollTop = 0;
      await toggle().trigger("click");
      await toggle().trigger("click");
      await new Promise((resolve) => setTimeout(resolve, 100));
      expect(area.scrollTop).toBe(0);
    } finally {
      vi.restoreAllMocks();
    }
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

  it("opens the trust dialog on a fork PR, offering only the PR", async () => {
    const { pick } = await mountApp({ trust: () => ({ ...UNTRUSTED, head_repo: "fork", head_sha: "a".repeat(40) }) });

    await pick("new line");

    expect(dialog()?.textContent).toContain("Trust this PR");
    expect(dialog()?.textContent).not.toContain("Trust repo");
  });

  it.each([
    ["a fork PR whose worktree isn't open", (): PullTrust => ({ ...UNTRUSTED, head_repo: "fork" }), "comes from a fork"],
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
    expect(app.explain().get("[data-testid=explain-question]").text()).toBe("Explain this change");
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
    expect(app.explain().find("[data-testid=explain-question]").exists()).toBe(false);
    expect(app.box().element.value).toBe("Why this name?");
    expect(buttonIn(app, "Retry")).toBeUndefined();
  });

  it("takes another question about the same line, which stops the first and is listed after it", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line", "Why this name?");
    await runs[0].say("The first.");

    await app.box().setValue("Could it be shorter?");
    await buttonIn(app, "Ask Claude Code")!.trigger("click");
    await runs[0].say(" Too late.");
    await runs[0].end("cancelled");
    await runs[1].say("The second.");

    expect(app.explain().findAll("[data-testid=explain-question]").map((q) => q.text())).toEqual(["Why this name?", "Could it be shorter?"]);
    expect(app.explain().findAll("[role=status]").map((el) => el.text())).toEqual(["Cancelled", "Claude Code is answering…"]);
    expect(app.explain().text()).toContain("The second.");
    expect(app.explain().text()).not.toContain("Too late.");
    // The core stops the first by itself, and a cancel sent now could stop the second.
    expect(app.argsOf("cancel_explain")).toEqual([]);
  });

  it("never offers the box on an untrusted PR", async () => {
    const app = await mountApp({ trust: () => UNTRUSTED });

    await app.pick("new line");

    expect(app.explain().find("textarea").exists()).toBe(false);
    expect(app.argsOf("explain_hunk")).toEqual([]);
  });

  it("goes on when another line is picked, until something is asked there", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line", "Why this name?");
    await runs[0].say("The first.");

    await app.pick("gone");
    expect(app.argsOf("cancel_explain")).toEqual([]);
    expect(app.toggleOf("line 2").text()).toBe("Answering… · line 2");

    // Both boxes are open.
    const other = app.explain("old line 4");
    await other.get("textarea").setValue("Why did it go?");
    await other.get("textarea").trigger("keydown", { key: "Enter" });
    await runs[1].say("The second.");

    expect(app.explain("line 2").get("[role=status]").text()).toBe("Cancelled");
    expect(app.explain("line 2").text()).toContain("The first.");
    expect(app.explain("old line 4").text()).toContain("The second.");
  });

  it("goes on when the ? of the line being asked about is clicked again", async () => {
    const { agent, runs } = agentByHand();
    const app = await mountApp({ agent });
    await app.ask("new line");
    await runs[0].say("Half");

    await app.pick("new line");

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
