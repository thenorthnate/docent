import { afterEach, describe, expect, it } from "vitest";
import { flushPromises } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia, setActivePinia } from "pinia";
import { type PullRange, useReviewStore } from "./review";
import type { ChangedFile, Draft, MovedBlock } from "@/lib/review";

const range: PullRange = {
  host: "github.com",
  owner: "octocat",
  repo: "Hello-World",
  number: 7,
  base_sha: "b".repeat(40),
  head_sha: "1".repeat(40),
};

const file: ChangedFile = {
  path: "a.rs",
  old_path: null,
  status: "modified",
  lines: { added: 0, deleted: 3 },
  old_blob: "1".repeat(40),
  new_blob: "2".repeat(40),
};

const moved: MovedBlock = {
  old: { path: "a.rs", start: 2, lines: 3 },
  new: { path: "b.rs", start: 2, lines: 3 },
  kind: "exact",
};

const draft: Draft = {
  id: 1,
  path: "a.rs",
  anchor: { kind: "lines", side: "RIGHT", start: 2, end: 2 },
  body: "Hm.",
  head_sha: "0".repeat(40),
  stale: false,
  kind: null,
};

afterEach(() => {
  clearMocks();
});

describe("review store", () => {
  it("shows the files without waiting for moves, which follow in the background", async () => {
    let releaseMoves: (value: unknown) => void = () => {};
    const asked: unknown[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "changed_files") return [file];
      if (cmd === "viewed_files") return [];
      if (cmd === "moved_blocks") {
        asked.push(args);
        return new Promise((resolve) => (releaseMoves = resolve));
      }
    });
    setActivePinia(createPinia());
    const review = useReviewStore();

    await review.show(range);

    expect(review.files).toEqual([file]);
    expect(review.moves).toBeNull();
    expect(asked).toEqual([{ range }]);
    releaseMoves([moved]);
    await flushPromises();
    expect(review.moves).toEqual([moved]);
  });

  it("keeps a PR's moves from showing on the next PR", async () => {
    let releaseMoves: (value: unknown) => void = () => {};
    mockIPC((cmd) => {
      if (cmd === "changed_files") return [file];
      if (cmd === "viewed_files") return [];
      if (cmd === "moved_blocks") return new Promise((resolve) => (releaseMoves = resolve));
    });
    setActivePinia(createPinia());
    const review = useReviewStore();
    await review.show(range);
    const first = releaseMoves;

    await review.show({ ...range, number: 8 });
    first([moved]);
    await flushPromises();

    expect(review.moves).toBeNull();
  });

  it("says why moves could not be found, and still shows the files", async () => {
    mockIPC((cmd) => {
      if (cmd === "changed_files") return [file];
      if (cmd === "viewed_files") return [];
      if (cmd === "moved_blocks") throw { kind: "worktree_missing", message: "Reopen the PR." };
    });
    setActivePinia(createPinia());
    const review = useReviewStore();

    await review.show(range);
    await flushPromises();

    expect(review.files).toEqual([file]);
    expect(review.moves).toBeNull();
    expect(review.movesError).toBe("Reopen the PR.");
  });

  it("moves the drafts to the head it opens, and shows where they went", async () => {
    const moved = { ...draft, head_sha: range.head_sha, anchor: { kind: "lines", side: "RIGHT", start: 5, end: 5 } };
    const asked: unknown[] = [];
    mockIPC((cmd, args) => {
      if (cmd === "reanchor_drafts") {
        asked.push(args);
        return [moved, { ...draft, id: 2, stale: true }];
      }
      return [];
    });
    setActivePinia(createPinia());
    const review = useReviewStore();

    await review.show(range);
    await flushPromises();

    expect(asked).toEqual([{ range }]);
    expect(review.drafts).toEqual([moved, { ...draft, id: 2, stale: true }]);
    expect(review.hasStale).toBe(true);
    expect(review.draftsError).toBeNull();
  });

  it("still shows the drafts when they can't be moved, and says why", async () => {
    mockIPC((cmd) => {
      if (cmd === "reanchor_drafts") throw { kind: "git_failed", message: "git failed: timed out" };
      if (cmd === "list_drafts") return [draft];
      return [];
    });
    setActivePinia(createPinia());
    const review = useReviewStore();

    await review.show(range);
    await flushPromises();

    expect(review.drafts).toEqual([draft]);
    expect(review.draftsError).toContain("git failed: timed out");
  });
});
