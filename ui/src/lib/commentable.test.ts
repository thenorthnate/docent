import { describe, expect, it } from "vitest";
import { lineCommentRefusal } from "./commentable";
import type { Hunk } from "./review";

/** Line 10 of 30 changed, on both sides. */
const CHANGED_10: Hunk = { old_start: 10, old_lines: 1, new_start: 10, new_lines: 1 };
const LINES = { old: 30, new: 30 };

describe("lineCommentRefusal", () => {
  it("takes the changed lines and the 3 lines either side, on both sides", () => {
    for (const side of ["LEFT", "RIGHT"] as const) {
      for (const line of [7, 8, 10, 12, 13]) {
        expect(lineCommentRefusal([CHANGED_10], LINES, side, line, line), `${side} ${line}`).toBeNull();
      }
      for (const line of [6, 14, 1, 30]) {
        expect(lineCommentRefusal([CHANGED_10], LINES, side, line, line), `${side} ${line}`).toBe("outside_hunk");
      }
    }
  });

  it("counts a pure insertion's context from the line it follows", () => {
    // Two lines added after old line 10, as new lines 11 and 12.
    const added: Hunk = { old_start: 10, old_lines: 0, new_start: 11, new_lines: 2 };

    const takes = (side: "LEFT" | "RIGHT", line: number) => lineCommentRefusal([added], { old: 30, new: 32 }, side, line, line) === null;

    expect([7, 8, 13, 14].map((line) => takes("LEFT", line))).toEqual([false, true, true, false]);
    expect([7, 8, 11, 12, 15, 16].map((line) => takes("RIGHT", line))).toEqual([false, true, true, true, true, false]);
  });

  it("stops at the ends of the file", () => {
    const first: Hunk = { old_start: 1, old_lines: 1, new_start: 1, new_lines: 1 };

    expect(lineCommentRefusal([first], { old: 3, new: 3 }, "RIGHT", 1, 3)).toBeNull();
    expect(lineCommentRefusal([first], { old: 3, new: 3 }, "RIGHT", 4, 4)).toBe("outside_hunk");
    expect(lineCommentRefusal([first], { old: 3, new: 3 }, "RIGHT", 0, 0)).toBe("outside_hunk");
  });

  it("takes a range inside one hunk, merging changes 6 or fewer unchanged lines apart as git does", () => {
    const near: Hunk = { old_start: 17, old_lines: 1, new_start: 17, new_lines: 1 };
    const far: Hunk = { old_start: 18, old_lines: 1, new_start: 18, new_lines: 1 };

    expect(lineCommentRefusal([CHANGED_10], LINES, "RIGHT", 8, 13)).toBeNull();
    expect(lineCommentRefusal([CHANGED_10, near], LINES, "RIGHT", 7, 20)).toBeNull();
    expect(lineCommentRefusal([CHANGED_10, far], LINES, "RIGHT", 10, 18)).toBe("across_hunks");
    expect(lineCommentRefusal([CHANGED_10], LINES, "RIGHT", 12, 15)).toBe("outside_hunk");
  });

  it("refuses everything in a file with no hunks", () => {
    expect(lineCommentRefusal([], LINES, "RIGHT", 1, 1)).toBe("outside_hunk");
  });
});
