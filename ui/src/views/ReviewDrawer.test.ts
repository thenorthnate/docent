import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import { nextTick } from "vue";
import { createMemoryHistory } from "vue-router";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import type { ChangedFile, OpenReview } from "@/lib/review";
import type { ViewedFile } from "@/lib/viewed";
import { useReviewStore } from "@/stores/review";
import { OPEN_REVIEWS_KEY } from "@/stores/shell";

const BASE = "b".repeat(40);
const HEAD = "a".repeat(40);
const PR_PATH = "/review/github.com/octocat/Hello-World/1347";
const OTHER_PATH = "/review/github.com/octocat/Hello-World/7";

const [B1, B2, B3, B4, B5] = ["1", "2", "3", "4", "5"].map((c) => c.repeat(40));

const FILES: ChangedFile[] = [
  { path: "gone.txt", old_path: null, status: "deleted", lines: { added: 0, deleted: 3 }, old_blob: B1, new_blob: null },
  { path: "logo.png", old_path: null, status: "added", lines: null, old_blob: null, new_blob: B2 },
  { path: "src/main.ts", old_path: null, status: "modified", lines: { added: 12, deleted: 4 }, old_blob: B3, new_blob: B4 },
  { path: "src/new.ts", old_path: "lib/old.ts", status: "renamed", lines: { added: 1, deleted: 1 }, old_blob: B5, new_blob: B5 },
];

type Args = Record<string, unknown>;
type Answer = (args: Args) => unknown;

/**
 * The app at `path`, over a fake core. `changed_files` runs `files`; each
 * other command may be overridden in `others`.
 */
async function mountApp(path: string, files: Answer = () => FILES, others: Record<string, Answer> = {}) {
  const asked: Args[] = [];
  const answers: Record<string, Answer> = {
    list_watched_repos: () => [],
    list_open_reviews: () => [],
    open_pr_worktree: () => ({ status: "ready", path: "/w", head_sha: HEAD }),
    viewed_files: () => [],
    pull_overview: () => ({
      title: "Fix",
      author: "mona",
      body: null,
      base_sha: BASE,
      ci: "passing",
      checks: [],
      timeline: [],
      timeline_truncated: false,
    }),
    changed_files: (args) => {
      asked.push(args.range as Args);
      return files(args.range as Args);
    },
    ...others,
  };
  mockIPC((cmd, args) => {
    if (!(cmd in answers)) throw new Error(`unexpected command: ${cmd}`);
    return answers[cmd](args as Args);
  });
  const pinia = createPinia();
  const router = createAppRouter(createMemoryHistory());
  await router.push(path);
  await router.isReady();
  const wrapper = mount(App, { global: { plugins: [pinia, router] }, attachTo: document.body });
  await flushPromises();
  return {
    drawer: () => wrapper.get("[data-testid=drawer]"),
    openReviews: () => wrapper.get("[data-testid=open-reviews]"),
    router,
    asked,
    store: useReviewStore(pinia),
    unmount: () => wrapper.unmount(),
  };
}

enableAutoUnmount(afterEach);
afterEach(() => {
  clearMocks();
  localStorage.clear();
});

describe("ReviewDrawer", () => {
  it("asks for the files between the forge's base and the worktree's head", async () => {
    const { asked } = await mountApp(PR_PATH);

    expect(asked).toEqual([
      { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347, base_sha: BASE, head_sha: HEAD },
    ]);
  });

  it("lists each file in its folder with its status and line counts", async () => {
    const { drawer } = await mountApp(PR_PATH);

    const text = (part: string) =>
      drawer()
        .findAll(`[data-testid=file-${part}]`)
        .map((el) => el.text());
    expect(drawer().get("#changed-files-heading").text()).toBe("Files changed 4");
    expect(text("folder")).toEqual(["src"]);
    expect(text("name")).toEqual(["main.ts", "new.ts", "gone.txt", "logo.png"]);
    expect(text("status")).toEqual(["M", "R", "D", "A"]);
    expect(text("lines")).toEqual(["+12 −4", "+1 −1", "+0 −3", "binary"]);
  });

  it("shows where a renamed file came from", async () => {
    const { drawer } = await mountApp(PR_PATH);

    const renamed = drawer().findAll("button").find((b) => b.text().includes("new.ts"))!;
    expect(renamed.text()).toContain("from lib/old.ts");
    expect(renamed.attributes("title")).toBe("Renamed: lib/old.ts → src/new.ts");
  });

  it("makes the selected file the current one", async () => {
    const { drawer, store } = await mountApp(PR_PATH);
    expect(store.currentFile).toBeNull();

    await drawer().findAll("button").find((b) => b.text().includes("main.ts"))!.trigger("click");

    expect(store.currentFile).toEqual(FILES[2]);
    const current = drawer().findAll("[aria-current=true]");
    expect(current.map((b) => b.get("[data-testid=file-name]").text())).toEqual(["main.ts"]);
  });

  it("waits for the worktree before listing files", async () => {
    const { drawer, asked } = await mountApp(PR_PATH, undefined, { open_pr_worktree: () => new Promise(() => {}) });

    expect(asked).toEqual([]);
    expect(drawer().text()).toContain("Files show once the worktree is ready.");
  });

  it("shows the core's error and retries on request", async () => {
    let failing = true;
    const { drawer } = await mountApp(PR_PATH, () => {
      if (failing) throw { kind: "git_failed", message: "git failed: no merge base" };
      return FILES;
    });
    expect(drawer().get("[role=alert]").text()).toBe("git failed: no merge base");

    failing = false;
    await drawer().findAll("button").find((b) => b.text() === "Retry")!.trigger("click");
    await flushPromises();

    expect(drawer().findAll("[data-testid=file-name]")).toHaveLength(4);
  });

  it("says when the PR changes no files", async () => {
    const { drawer } = await mountApp(PR_PATH, () => []);

    expect(drawer().text()).toContain("No files changed.");
  });

  it("drops the files and selection of a PR that was left, even if they answer late", async () => {
    let answerFirst: (files: ChangedFile[]) => void = () => {};
    const { drawer, router, store } = await mountApp(PR_PATH, (range) =>
      range.number === 1347 ? new Promise((resolve) => (answerFirst = resolve)) : [FILES[0]],
    );

    await router.push(OTHER_PATH);
    await flushPromises();
    store.select(FILES[0]);
    answerFirst(FILES);
    await flushPromises();

    expect(drawer().findAll("[data-testid=file-name]").map((el) => el.text())).toEqual(["gone.txt"]);

    await router.push(PR_PATH);
    await flushPromises();
    expect(store.currentFile).toBeNull();
    expect(drawer().findAll("[data-testid=file-name]")).toHaveLength(0);
  });

  it("lists nothing when no PR is open", async () => {
    const { drawer, router, asked } = await mountApp(PR_PATH);

    await router.push("/review");
    await flushPromises();

    expect(asked).toHaveLength(1);
    expect(drawer().find("#changed-files-heading").exists()).toBe(false);
  });
});

/** A fake core that keeps Viewed ticks, as `viewed_files` lists them, and records each `set_file_viewed`. */
function viewedCore(ticked: ViewedFile[]) {
  const saved: Args[] = [];
  const others: Record<string, Answer> = {
    viewed_files: () => ticked,
    set_file_viewed: (args) => void saved.push(args),
  };
  return { saved, others };
}

const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };

type Drawer = Awaited<ReturnType<typeof mountApp>>["drawer"];

describe("Viewed", () => {
  const rowOf = (drawer: Drawer, name: string) =>
    drawer()
      .findAll("li")
      .find((li) => li.find("[data-testid=file-name]").exists() && li.get("[data-testid=file-name]").text() === name)!;
  const box = (drawer: Drawer, name: string) =>
    rowOf(drawer, name).get<HTMLInputElement>("input[type=checkbox]");

  it("ticks files viewed at their head blob, and unticks one that changed since", async () => {
    const { others } = viewedCore([
      { path: "src/main.ts", blob_id: B4 },
      { path: "gone.txt", blob_id: null },
      { path: "src/new.ts", blob_id: B1 },
    ]);
    const { drawer } = await mountApp(PR_PATH, undefined, others);

    expect(box(drawer, "main.ts").element.checked).toBe(true);
    expect(box(drawer, "gone.txt").element.checked).toBe(true);
    expect(box(drawer, "new.ts").element.checked).toBe(false);
    expect(rowOf(drawer, "new.ts").text()).toContain("changed since viewed");
    expect(rowOf(drawer, "main.ts").text()).not.toContain("changed since viewed");
    expect(rowOf(drawer, "main.ts").attributes("data-viewed")).toBe("viewed");
    expect(drawer().get("[data-testid=viewed-summary]").text()).toBe("2 / 4 files viewed · 19 / 21 lines viewed");
  });

  it("saves a tick with the file's head blob and counts it", async () => {
    const { saved, others } = viewedCore([]);
    const { drawer } = await mountApp(PR_PATH, undefined, others);

    await box(drawer, "main.ts").setValue(true);
    await flushPromises();
    await box(drawer, "gone.txt").setValue(true);
    await flushPromises();
    await box(drawer, "main.ts").setValue(false);
    await flushPromises();

    expect(saved).toEqual([
      { pr: PR, path: "src/main.ts", blob: B4, viewed: true },
      { pr: PR, path: "gone.txt", blob: null, viewed: true },
      { pr: PR, path: "src/main.ts", blob: B4, viewed: false },
    ]);
    expect(box(drawer, "main.ts").element.checked).toBe(false);
    expect(drawer().get("[data-testid=viewed-summary]").text()).toBe("1 / 4 files viewed · 3 / 21 lines viewed");
  });

  it("moves on to the next unviewed file in the tree when the current one is ticked", async () => {
    const { others } = viewedCore([{ path: "gone.txt", blob_id: null }]);
    const { drawer, store } = await mountApp(PR_PATH, undefined, others);
    store.select(FILES[3]);

    await box(drawer, "new.ts").setValue(true);
    await flushPromises();
    expect(store.currentFile?.path).toBe("logo.png");

    await box(drawer, "main.ts").setValue(true);
    await flushPromises();
    expect(store.currentFile?.path).toBe("logo.png");
  });

  it("toggles the current file with v, but not while typing", async () => {
    const { saved, others } = viewedCore([]);
    const { drawer, store } = await mountApp(PR_PATH, undefined, others);
    store.select(FILES[2]);
    await flushPromises();
    const input = document.createElement("input");
    document.body.append(input);

    input.dispatchEvent(new KeyboardEvent("keydown", { key: "v", bubbles: true }));
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "v", metaKey: true, bubbles: true }));
    await flushPromises();
    expect(saved).toEqual([]);

    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "v", bubbles: true }));
    await flushPromises();

    expect(saved).toEqual([{ pr: PR, path: "src/main.ts", blob: B4, viewed: true }]);
    expect(box(drawer, "main.ts").element.checked).toBe(true);
    input.remove();
  });

  it("ignores a second toggle while the first is still saving", async () => {
    const { saved, others } = viewedCore([]);
    const { store } = await mountApp(PR_PATH, undefined, others);
    store.select(FILES[2]);
    await flushPromises();

    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "v", bubbles: true }));
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "v", bubbles: true }));
    await flushPromises();

    expect(saved).toHaveLength(1);
  });

  it("still toggles with v after a Viewed checkbox was clicked", async () => {
    const { saved, others } = viewedCore([]);
    const { drawer, store } = await mountApp(PR_PATH, undefined, others);
    store.select(FILES[2]);
    await flushPromises();

    box(drawer, "gone.txt").element.dispatchEvent(new KeyboardEvent("keydown", { key: "v", bubbles: true }));
    await flushPromises();

    expect(saved).toEqual([{ pr: PR, path: "src/main.ts", blob: B4, viewed: true }]);
  });

  it("lists the files even if their Viewed ticks can't be read", async () => {
    const { drawer } = await mountApp(PR_PATH, undefined, {
      viewed_files: () => {
        throw { kind: "database", message: "Docent's database failed: locked" };
      },
    });

    expect(drawer().findAll("[data-testid=file-name]")).toHaveLength(4);
    expect(drawer().get("[role=alert]").text()).toBe("Docent's database failed: locked");
    expect(drawer().get("[data-testid=viewed-summary]").text()).toBe("0 / 4 files viewed · 0 / 21 lines viewed");
  });

  it("shows why a tick could not be saved, and leaves the box as it was", async () => {
    const { drawer } = await mountApp(PR_PATH, undefined, {
      set_file_viewed: () => {
        throw { kind: "database", message: "Docent's database failed: locked" };
      },
    });

    await box(drawer, "main.ts").setValue(true);
    await flushPromises();

    expect(drawer().get("[role=alert]").text()).toBe("Docent's database failed: locked");
    expect(box(drawer, "main.ts").element.checked).toBe(false);
  });
});

const REVIEWS: OpenReview[] = [
  { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347, title: "Fix the greeting" },
  { host: "ghe.corp.test", owner: "corp", repo: "api", number: 7, title: null },
];

describe("Open reviews", () => {
  it("lists each worktree on disk in the core's order, with repo, number and title", async () => {
    const { openReviews } = await mountApp("/review", undefined, { list_open_reviews: () => REVIEWS });

    const rows = openReviews().findAll("li");
    expect(rows.map((r) => r.get("[data-testid=review-repo]").text())).toEqual(["octocat/Hello-World", "corp/api"]);
    expect(rows.map((r) => r.get("[data-testid=review-number]").text())).toEqual(["#1347", "#7"]);
    expect(rows[0].get("[data-testid=review-title]").text()).toBe("Fix the greeting");
    expect(rows[1].find("[data-testid=review-title]").exists()).toBe(false);
  });

  it("opens a review on click and marks the current one", async () => {
    const { openReviews, router } = await mountApp("/review", undefined, { list_open_reviews: () => REVIEWS });
    expect(openReviews().findAll("[aria-current=page]")).toHaveLength(0);

    await openReviews().findAll("a")[1].trigger("click");
    await flushPromises();

    expect(router.currentRoute.value.path).toBe("/review/ghe.corp.test/corp/api/7");
    const current = openReviews().findAll("[aria-current=page]");
    expect(current.map((a) => a.get("[data-testid=review-number]").text())).toEqual(["#7"]);
  });

  it("marks the review the app opened on, whatever case its URL uses", async () => {
    const { openReviews } = await mountApp("/review/GitHub.com/OctoCat/hello-world/1347", undefined, {
      list_open_reviews: () => REVIEWS,
    });

    const current = openReviews().findAll("[aria-current=page]");
    expect(current.map((a) => a.get("[data-testid=review-number]").text())).toEqual(["#1347"]);
  });

  describe("removing a worktree", () => {
    const label = "Actions for octocat/Hello-World#1347";
    const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };
    const AGENT = { kind: "agent_running", message: "An agent is working on this PR." };

    /** The app at `path` with `REVIEWS` open, where `remove` answers each removal, after which the PR leaves the list. */
    async function mountRemovable(path: string, remove: () => unknown = () => null) {
      let open = REVIEWS;
      const asked: Args[] = [];
      const app = await mountApp(path, undefined, {
        list_open_reviews: () => open,
        remove_pr_worktree: async (args) => {
          asked.push(args);
          await remove();
          open = open.filter((item) => item.number !== (args.pr as typeof PR).number);
          return null;
        },
      });
      const button = () => app.openReviews().get<HTMLButtonElement>(`button[aria-label="${label}"]`);
      const numbers = () => app.openReviews().findAll("[data-testid=review-number]").map((el) => el.text());
      const removeItem = () => document.body.querySelector<HTMLElement>("[role=menuitem]");
      /** Opens the entry's menu and picks Remove worktree. */
      const pickRemove = async () => {
        await button().trigger("click");
        await flushPromises();
        removeItem()!.click();
        await nextTick();
      };
      return { ...app, asked, button, removeItem, pickRemove, numbers };
    }

    it("takes two clicks: the button only opens a menu, which Escape closes", async () => {
      const { button, removeItem, asked, numbers, router } = await mountRemovable(PR_PATH);
      expect(removeItem()).toBeNull();

      await button().trigger("click");
      await flushPromises();
      expect(removeItem()!.textContent).toContain("Remove worktree");
      expect(removeItem()!.textContent).toContain("Its agent activity is deleted");
      expect(asked).toEqual([]);

      removeItem()!.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
      await flushPromises();
      expect(removeItem()).toBeNull();
      expect(asked).toEqual([]);
      expect(numbers()).toEqual(["#1347", "#7"]);
      expect(router.currentRoute.value.fullPath).toBe(PR_PATH);
    });

    it("removes the PR in view, and goes to the empty Review page", async () => {
      const { pickRemove, asked, numbers, router } = await mountRemovable(PR_PATH);

      await pickRemove();
      await flushPromises();

      expect(asked).toEqual([{ pr: PR }]);
      expect(numbers()).toEqual(["#7"]);
      expect(router.currentRoute.value.fullPath).toBe("/review");
    });

    it("removes another PR without leaving the one in view", async () => {
      const { pickRemove, numbers, router } = await mountRemovable(OTHER_PATH);

      await pickRemove();
      await flushPromises();

      expect(numbers()).toEqual(["#7"]);
      expect(router.currentRoute.value.fullPath).toBe(OTHER_PATH);
    });

    it("can't be asked twice while it is being removed", async () => {
      const { pickRemove, button } = await mountRemovable(PR_PATH, () => new Promise(() => {}));

      await pickRemove();

      expect(button().element.disabled).toBe(true);
    });

    it("says under the entry why it was refused, until it is tried again", async () => {
      const answers = [() => Promise.reject(AGENT), () => new Promise(() => {})];
      const { pickRemove, openReviews, numbers, router } = await mountRemovable(PR_PATH, () => answers.shift()!());

      await pickRemove();
      await flushPromises();

      const entry = openReviews().findAll("li")[0];
      expect(entry.get("[role=alert]").text()).toBe(AGENT.message);
      expect(numbers()).toEqual(["#1347", "#7"]);
      expect(router.currentRoute.value.fullPath).toBe(PR_PATH);

      await pickRemove();
      expect(entry.find("[role=alert]").exists()).toBe(false);
    });

    it.each([
      ["another PR", OTHER_PATH, OTHER_PATH],
      ["the PR in view", PR_PATH, "/review"],
    ])("isn't undone by a click on the entry meanwhile, on %s", async (_, from, to) => {
      let removed!: (answer: null) => void;
      const { pickRemove, openReviews, numbers, router } = await mountRemovable(from, () => new Promise((r) => (removed = r)));

      await pickRemove();
      await openReviews().findAll("a")[0].trigger("click");
      await flushPromises();
      expect(router.currentRoute.value.fullPath).toBe(from);
      removed(null);
      await flushPromises();

      expect(numbers()).toEqual(["#7"]);
      expect(router.currentRoute.value.fullPath).toBe(to);
    });

    it("stops saying why once you go to another PR, as the agent may be done", async () => {
      const { pickRemove, openReviews, router } = await mountRemovable(PR_PATH, () => Promise.reject(AGENT));
      await pickRemove();
      await flushPromises();
      expect(openReviews().find("li [role=alert]").exists()).toBe(true);

      await router.push(OTHER_PATH);
      await flushPromises();

      expect(openReviews().find("li [role=alert]").exists()).toBe(false);
    });

    it("still says why after the page was left while it waited", async () => {
      let refuse!: (why: unknown) => void;
      const { pickRemove, openReviews, router } = await mountRemovable(PR_PATH, () => new Promise((_, r) => (refuse = r)));

      await pickRemove();
      await router.push("/settings");
      refuse(AGENT);
      await flushPromises();
      await router.push("/review");
      await flushPromises();

      expect(openReviews().get("li [role=alert]").text()).toBe(AGENT.message);
    });

    it("stays on the PR if it was left and opened again meanwhile", async () => {
      let removed!: (answer: null) => void;
      const { pickRemove, router } = await mountRemovable(PR_PATH, () => new Promise((r) => (removed = r)));

      await pickRemove();
      await router.push(OTHER_PATH);
      await router.push(PR_PATH);
      removed(null);
      await flushPromises();

      expect(router.currentRoute.value.fullPath).toBe(PR_PATH);
    });
  });

  it("asks again once the opened review is ready, as it is now the most recent", async () => {
    let asked = 0;
    let ready: (opened: unknown) => void = () => {};
    const { openReviews } = await mountApp(PR_PATH, undefined, {
      open_pr_worktree: () => new Promise((resolve) => (ready = resolve)),
      list_open_reviews: () => (++asked === 1 ? REVIEWS.slice(1) : REVIEWS),
    });
    expect(openReviews().findAll("li")).toHaveLength(1);

    ready({ status: "ready", path: "/w", head_sha: HEAD });
    await flushPromises();

    expect(asked).toBe(2);
    expect(openReviews().findAll("li")).toHaveLength(2);
  });

  it("says when no worktrees are on disk", async () => {
    const { openReviews } = await mountApp("/review");

    expect(openReviews().text()).toContain("No open reviews.");
  });

  it("shows the core's error", async () => {
    const { openReviews } = await mountApp("/review", undefined, {
      list_open_reviews: () => {
        throw { kind: "database", message: "Docent's database failed: locked" };
      },
    });

    expect(openReviews().get("[role=alert]").text()).toBe("Docent's database failed: locked");
  });

  describe("collapsing", () => {
    type OpenReviews = Awaited<ReturnType<typeof mountApp>>["openReviews"];
    const toggle = (openReviews: OpenReviews) => openReviews().get("h3 button");

    it("starts expanded, and the heading hides and shows the list", async () => {
      const { openReviews } = await mountApp("/review", undefined, { list_open_reviews: () => REVIEWS });
      expect(toggle(openReviews).attributes("aria-expanded")).toBe("true");
      expect(openReviews().findAll("li")).toHaveLength(2);

      await toggle(openReviews).trigger("click");
      expect(toggle(openReviews).attributes("aria-expanded")).toBe("false");
      expect(openReviews().findAll("li")).toHaveLength(0);

      await toggle(openReviews).trigger("click");
      expect(toggle(openReviews).attributes("aria-expanded")).toBe("true");
      expect(openReviews().findAll("li")).toHaveLength(2);
    });

    it("counts the open reviews, expanded or collapsed", async () => {
      const { openReviews } = await mountApp("/review", undefined, { list_open_reviews: () => REVIEWS });
      expect(toggle(openReviews).text()).toBe("Open reviews 2");

      await toggle(openReviews).trigger("click");

      expect(toggle(openReviews).text()).toBe("Open reviews 2");
    });

    it("shows no count until the reviews have loaded", async () => {
      const { openReviews } = await mountApp("/review", undefined, { list_open_reviews: () => new Promise(() => {}) });

      expect(toggle(openReviews).text()).toBe("Open reviews");
    });

    it.each([
      { clicks: 1, expanded: "false" },
      { clicks: 2, expanded: "true" },
    ])("remembers the choice for the next launch after $clicks click(s)", async ({ clicks, expanded }) => {
      const others = { list_open_reviews: () => REVIEWS };
      const first = await mountApp("/review", undefined, others);
      for (let i = 0; i < clicks; i++) await toggle(first.openReviews).trigger("click");
      first.unmount();

      const next = await mountApp("/review", undefined, others);

      expect(toggle(next.openReviews).attributes("aria-expanded")).toBe(expanded);
    });

    it("still shows a load error when collapsed", async () => {
      localStorage.setItem(OPEN_REVIEWS_KEY, "false");
      const { openReviews } = await mountApp("/review", undefined, {
        list_open_reviews: () => {
          throw { kind: "database", message: "Docent's database failed: locked" };
        },
      });

      expect(toggle(openReviews).attributes("aria-expanded")).toBe("false");
      expect(openReviews().get("[role=alert]").text()).toBe("Docent's database failed: locked");
    });

    it("toggles with a native button, so Enter and Space work too", async () => {
      const { openReviews } = await mountApp("/review");

      expect(toggle(openReviews).element).toBeInstanceOf(HTMLButtonElement);
    });
  });
});
