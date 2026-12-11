import { describe, expect, it } from "vitest";
import { innerDiff } from "./innerDiff";

/** A block's lines, as the files hold them: the block starts at line 1 of its file. */
const block = (text: string) => ({ text, start: 1, lines: text.split("\n").length });

describe("innerDiff", () => {
  it("lists an edited line as removed and added, numbered in each file", () => {
    const old = { text: "before\nfn total() {\n  add(1);\n}\n", start: 2, lines: 3 };
    const fresh = { text: "fn total() {\n  add(2);\n}\n", start: 1, lines: 3 };

    expect(innerDiff(old, fresh)).toEqual({
      edits: [{ removed: [{ number: 3, text: "  add(1);" }], added: [{ number: 2, text: "  add(2);" }] }],
      whitespace: false,
    });
  });

  it("lists added and dropped lines on their own side", () => {
    const { edits } = innerDiff(block("one\ndropped\ntwo\nthree"), block("one\ntwo\nadded\nthree"));

    expect(edits).toEqual([
      { removed: [{ number: 2, text: "dropped" }], added: [] },
      { removed: [], added: [{ number: 3, text: "added" }] },
    ]);
  });

  it("says when only whitespace changed instead of listing every line", () => {
    expect(innerDiff(block("if a:\n  b()"), block("  if a:\n    b()"))).toEqual({ edits: [], whitespace: true });
  });

  it("lists edits in a re-indented block without its other lines", () => {
    const diff = innerDiff(block("if a:\n  b()\n  c()"), block("  if a:\n    b(1)\n    c()"));

    expect(diff).toEqual({
      edits: [{ removed: [{ number: 2, text: "  b()" }], added: [{ number: 2, text: "    b(1)" }] }],
      whitespace: true,
    });
  });

  it("lists what is left when the ends stop lining up", () => {
    const { edits } = innerDiff(block("one\na\nb\nc"), block("one\nx\ny\nz"));

    expect(edits).toHaveLength(1);
    expect(edits[0].removed.map((line) => line.text)).toEqual(["a", "b", "c"]);
    expect(edits[0].added.map((line) => line.text)).toEqual(["x", "y", "z"]);
  });
});
