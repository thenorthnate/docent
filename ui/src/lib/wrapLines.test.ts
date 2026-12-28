import { describe, expect, it } from "vitest";
import { levelLines, type LinePair, rowSpacers } from "@/lib/wrapLines";
import { sideText } from "@/lib/threadWidgets";
import type { Hunk } from "@/lib/review";

const hunk = (old_start: number, old_lines: number, new_start: number, new_lines: number): Hunk => ({ old_start, old_lines, new_start, new_lines });

describe("levelLines", () => {
  it("pairs a hunk's lines in order, leaving out those only one side has", () => {
    const old = sideText("same\na1\na2\na3\nsame\nb1");
    const now = sideText("same\nA1\nA2\nsame\nB1\nB2");

    expect(levelLines(old, now, [hunk(2, 3, 2, 2), hunk(6, 1, 5, 2)])).toEqual([
      { old: 1, new: 1, same: true },
      { old: 2, new: 2, same: false },
      { old: 3, new: 3, same: false },
      { old: 5, new: 4, same: true },
      { old: 6, new: 5, same: false },
    ]);
  });

  it("pairs only the lines around a hunk that just adds or just deletes", () => {
    expect(levelLines(sideText("gone\nkept"), sideText("kept\nfresh"), [hunk(1, 1, 0, 0), hunk(2, 0, 2, 1)])).toEqual([{ old: 2, new: 1, same: true }]);
  });

  it("tells unchanged lines whose ignored whitespace differs, as they can wrap differently", () => {
    const old = sideText("  a\nold\nb");
    const now = sideText("a\nnew\nextra\nb");

    expect(levelLines(old, now, [hunk(2, 1, 2, 2)])).toEqual([
      { old: 1, new: 1, same: false },
      { old: 2, new: 2, same: false },
      { old: 3, new: 4, same: true },
    ]);
  });
});

describe("rowSpacers", () => {
  const pair = (line: number): LinePair => ({ old: line, new: line, same: false });
  const heights = (rows: Record<number, number | null>) => (line: number) => rows[line];

  it("fills in under the shorter line of each pair", () => {
    const spacers = rowSpacers([pair(1), pair(2), pair(3)], heights({ 1: 17, 2: 51, 3: 17 }), heights({ 1: 34, 2: 17, 3: 17 }));

    expect(spacers).toEqual({ old: [[1, 17]], new: [[2, 34]] });
  });

  it("skips a pair with a line that's hidden, as in a collapsed move", () => {
    expect(rowSpacers([pair(1)], heights({ 1: null }), heights({ 1: 34 }))).toEqual({ old: [], new: [] });
  });

  it("ignores the fractions of a pixel that heights are rounded by", () => {
    expect(rowSpacers([pair(1)], heights({ 1: 16.8 }), heights({ 1: 17 }))).toEqual({ old: [], new: [] });
  });
});
