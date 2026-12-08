import { describe, expect, it } from "vitest";
import { insertBlock, linesOf, suggestionBlock } from "./suggestion";

describe("linesOf", () => {
  const doc = "one\ntwo\nthree\n";

  it("reads lines start to end, counted from 1", () => {
    expect(linesOf(doc, 2, 3)).toBe("two\nthree");
    expect(linesOf(doc, 1, 1)).toBe("one");
  });

  it("keeps a carriage return's line text without it", () => {
    expect(linesOf("a\r\nb\r\n", 1, 2)).toBe("a\nb");
  });
});

describe("suggestionBlock", () => {
  it("wraps the code in a suggestion fence", () => {
    expect(suggestionBlock("let x = 1;")).toBe("```suggestion\nlet x = 1;\n```");
  });

  it("uses a longer fence than any backtick run in the code", () => {
    expect(suggestionBlock("```js\nx\n```")).toBe("````suggestion\n```js\nx\n```\n````");
  });
});

describe("insertBlock", () => {
  const block = "```suggestion\nx\n```";

  it("fills an empty comment with the block", () => {
    expect(insertBlock("", 0, 0, block)).toEqual({ text: `${block}\n`, cursor: block.length + 1 });
  });

  it("puts the block on lines of its own at the cursor", () => {
    const text = "Beforeafter";
    const { text: out, cursor } = insertBlock(text, 6, 6, block);
    expect(out).toBe(`Before\n${block}\nafter`);
    expect(out.slice(cursor)).toBe("after");
  });

  it("replaces the selection, adding no newline where one already is", () => {
    expect(insertBlock("a\nSEL\nb", 2, 5, block).text).toBe(`a\n${block}\nb`);
  });
});
