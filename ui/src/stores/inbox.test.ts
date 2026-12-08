import { afterEach, describe, expect, it } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia, setActivePinia } from "pinia";
import { useInboxStore } from "./inbox";

const watchedRepo = { id: 1, host: "github.com", owner: "octocat", name: "Hello-World" };
const requested = {
  host: "github.com",
  owner: "octocat",
  repo: "Hello-World",
  number: 1,
  title: "Requested",
  author: "mona",
  created_at: "2026-11-10T12:00:00Z",
};

afterEach(() => {
  clearMocks();
});

describe("inbox store", () => {
  it("shows each section as soon as it answers, not when the slowest one does", async () => {
    let releaseAssigned: (value: unknown) => void = () => {};
    mockIPC((cmd, args) => {
      if (cmd === "list_watched_repos") return [watchedRepo];
      const { sections } = args as { sections: string[] };
      // A host that takes its whole timeout to answer Assigned.
      if (sections.includes("assigned")) return new Promise((resolve) => (releaseAssigned = resolve));
      return sections.map((section) => ({ pulls: section === "review_requested" ? [requested] : [], failures: [] }));
    });
    setActivePinia(createPinia());
    const inbox = useInboxStore();

    const load = inbox.load();
    await flushPromises();

    expect(inbox.selectedSection.pulls).toEqual([requested]);
    expect(inbox.sections.assigned.loaded).toBe(false);
    expect(inbox.loading).toBe(true);

    releaseAssigned([{ pulls: [requested], failures: [] }]);
    await load;

    expect(inbox.sections.assigned.pulls).toEqual([requested]);
    expect(inbox.loading).toBe(false);
  });

  it("asks for the review lifecycle's groups in one call, and files each answer under its own section", async () => {
    const asked: string[][] = [];
    const waiting = { ...requested, number: 2, title: "Waiting" };
    mockIPC((cmd, args) => {
      if (cmd === "list_watched_repos") return [watchedRepo];
      if (cmd !== "list_sections") return null;
      const { sections } = args as { sections: string[] };
      asked.push(sections);
      return sections.map((section) => ({
        pulls: section === "review_requested" ? [requested] : section === "waiting_on_author" ? [waiting] : [],
        failures: [],
        incomplete: [],
      }));
    });
    setActivePinia(createPinia());
    const inbox = useInboxStore();

    await inbox.load();

    expect(asked).toContainEqual(["review_requested", "waiting_on_author"]);
    expect(asked.flat().sort()).toEqual(["assigned", "authored", "mentioned", "review_requested", "waiting_on_author"]);
    expect(inbox.sections.review_requested.pulls).toEqual([requested]);
    expect(inbox.sections.waiting_on_author.pulls).toEqual([waiting]);
    expect(inbox.sections.assigned).toMatchObject({ pulls: [], loaded: true });
  });

  it("shows a failed lifecycle call's error in both of its groups, and only there", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "list_watched_repos") return [watchedRepo];
      if (cmd !== "list_sections") return null;
      const { sections } = args as { sections: string[] };
      if (sections.includes("review_requested")) throw "Docent's database failed: locked";
      return sections.map(() => ({ pulls: [requested], failures: [] }));
    });
    setActivePinia(createPinia());
    const inbox = useInboxStore();

    await inbox.load();

    expect(inbox.sections.review_requested).toMatchObject({ pulls: [], error: "Docent's database failed: locked" });
    expect(inbox.sections.waiting_on_author).toMatchObject({ pulls: [], error: "Docent's database failed: locked" });
    expect(inbox.sections.assigned).toMatchObject({ pulls: [requested], error: null });
  });

  it("shows an error for a section the core left without an answer", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "list_watched_repos") return [watchedRepo];
      if (cmd !== "list_sections") return null;
      const { sections } = args as { sections: string[] };
      // One answer short.
      return sections.slice(1).map(() => ({ pulls: [], failures: [] }));
    });
    setActivePinia(createPinia());
    const inbox = useInboxStore();

    await inbox.load();

    expect(inbox.sections.waiting_on_author.error).toBe("Docent got no answer for this section.");
    expect(inbox.sections.review_requested.error).toBeNull();
  });

  it("starts removing closed PRs' worktrees on every load, without waiting for it", async () => {
    const calls: string[] = [];
    mockIPC((cmd) => {
      calls.push(cmd);
      if (cmd === "remove_closed_worktrees") return new Promise(() => {});
      if (cmd === "list_watched_repos") return [];
      return { pulls: [], failures: [] };
    });
    setActivePinia(createPinia());
    const inbox = useInboxStore();

    await inbox.load();
    await inbox.load();

    expect(calls.filter((cmd) => cmd === "remove_closed_worktrees")).toHaveLength(2);
    expect(inbox.loading).toBe(false);
  });

  it("still loads when removing closed PRs' worktrees fails", async () => {
    mockIPC((cmd, args) => {
      if (cmd === "remove_closed_worktrees") throw new Error("database failed");
      if (cmd === "list_watched_repos") return [watchedRepo];
      const { sections } = args as { sections: string[] };
      return sections.map(() => ({ pulls: [requested], failures: [] }));
    });
    setActivePinia(createPinia());
    const inbox = useInboxStore();

    await inbox.load();
    await flushPromises();

    expect(inbox.selectedSection.pulls).toEqual([requested]);
    expect(inbox.selectedSection.error).toBeNull();
  });
});
