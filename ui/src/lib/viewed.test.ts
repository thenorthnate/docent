import { describe, expect, it } from "vitest";
import type { ChangedFile } from "@/lib/review";
import { viewedState, viewedSummary } from "./viewed";

function file(path: string, new_blob: string | null, lines: ChangedFile["lines"] = { added: 1, deleted: 0 }): ChangedFile {
  return { path, old_path: null, status: "modified", lines, old_blob: "o".repeat(40), new_blob };
}

const A = "a".repeat(40);
const B = "b".repeat(40);

describe("viewedState", () => {
  const viewed = new Map<string, string | null>([
    ["same.rs", A],
    ["changed.rs", A],
    ["deleted.rs", null],
  ]);

  it("is viewed while the head blob is the one ticked", () => {
    expect(viewedState(file("same.rs", A), viewed)).toBe("viewed");
    expect(viewedState(file("deleted.rs", null), viewed)).toBe("viewed");
  });

  it("is changed once the head blob differs", () => {
    expect(viewedState(file("changed.rs", B), viewed)).toBe("changed");
    expect(viewedState(file("deleted.rs", B), viewed)).toBe("changed");
  });

  it("is unviewed when never ticked", () => {
    expect(viewedState(file("new.rs", A), viewed)).toBe("unviewed");
  });
});

describe("viewedSummary", () => {
  it("counts viewed files and their added and deleted lines", () => {
    const files = [
      file("viewed.rs", A, { added: 150, deleted: 50 }),
      file("binary.png", A, null),
      file("changed.rs", B, { added: 3, deleted: 4 }),
      file("unviewed.rs", A, { added: 1_000, deleted: 793 }),
    ];
    const viewed = new Map([
      ["viewed.rs", A],
      ["binary.png", A],
      ["changed.rs", A],
    ]);

    expect(viewedSummary(files, viewed)).toBe("2 / 4 files viewed · 200 / 2,000 lines viewed");
  });

  it("says 1 file and 1 line in the singular", () => {
    const files = [file("one.rs", A, { added: 1, deleted: 0 })];

    expect(viewedSummary(files, new Map())).toBe("0 / 1 file viewed · 0 / 1 line viewed");
  });
});
