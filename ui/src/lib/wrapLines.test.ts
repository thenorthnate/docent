import { afterEach, describe, expect, it, vi } from "vitest";
import { defineComponent, h } from "vue";
import { Decoration, EditorView, WidgetType } from "@codemirror/view";
import { VueWidget } from "@/lib/vueWidget";
import { keepPlace, letPlaceGo, levelLines, type LinePair, rowHeight, rowSpacers } from "@/lib/wrapLines";
import { sideText } from "@/lib/threadWidgets";
import type { Hunk } from "@/lib/review";

const hunk = (old_start: number, old_lines: number, new_start: number, new_lines: number): Hunk => ({ old_start, old_lines, new_start, new_lines });

describe("levelLines", () => {
  it("pairs unchanged lines, and a hunk's lines in order, leaving out those only one side has", () => {
    const old = sideText("same\na1\na2\na3\nsame\nb1");
    const now = sideText("same\nA1\nA2\nsame\nB1\nB2");

    expect(levelLines(old, now, [hunk(2, 3, 2, 2), hunk(6, 1, 5, 2)])).toEqual([
      { old: 1, new: 1, synced: true },
      { old: 2, new: 2, synced: false },
      { old: 3, new: 3, synced: false },
      { old: 5, new: 4, synced: true },
      { old: 6, new: 5, synced: false },
    ]);
  });

  it("pairs only the lines around a hunk that just adds or just deletes", () => {
    expect(levelLines(sideText("gone\nkept\ntoo"), sideText("kept\nfresh\ntoo"), [hunk(1, 1, 0, 0), hunk(2, 0, 2, 1)])).toEqual([
      { old: 2, new: 1, synced: true },
      { old: 3, new: 3, synced: true },
    ]);
  });
});

describe("rowSpacers", () => {
  /** Lines 1 to `count` of one hunk, level with each other. */
  const pairs = (count: number): LinePair[] => Array.from({ length: count }, (_, i) => ({ old: i + 1, new: i + 1, synced: false }));
  const heights = (rows: (number | null)[]) => (line: number) => rows[line - 1];
  const none = { old: new Map(), new: new Map() };
  const spacers = (old: [number, number][], now: [number, number][]) => ({ old: new Map(old), new: new Map(now) });

  it("fills in under the shorter line of each pair", () => {
    const all = { first: 0, last: 2 };
    expect(rowSpacers(pairs(3), all, heights([17, 51, 17]), heights([34, 17, 17]), none)).toEqual(spacers([[1, 17]], [[2, 34]]));
  });

  it("takes away a spacer that's no longer needed", () => {
    expect(rowSpacers(pairs(1), { first: 0, last: 0 }, heights([17]), heights([17]), spacers([[1, 17]], []))).toEqual(none);
  });

  it("skips a pair with a line that's hidden, as in a collapsed move", () => {
    expect(rowSpacers(pairs(1), { first: 0, last: 0 }, heights([null]), heights([34]), none)).toEqual(none);
  });

  it("ignores a fraction of a pixel, but doesn't let them add up", () => {
    expect(rowSpacers(pairs(1), { first: 0, last: 0 }, () => 16.8, () => 17, none)).toEqual(none);
    expect(rowSpacers(pairs(4), { first: 0, last: 3 }, () => 17.75, () => 17, none)).toEqual(spacers([], [[2, 1.5], [4, 1.5]]));
  });

  it("leaves lines that aren't drawn as they are, making up for them all just above the drawn ones", () => {
    const kept = spacers([[1, 10]], [[6, 5]]);
    // Undrawn, the old side is 10 + 20 + 30 - 3 * 17 = 9 ahead, and 10 more with its spacer.
    const old = heights([10, 20, 30, 17, 34, 17]);

    expect(rowSpacers(pairs(6), { first: 3, last: 4 }, old, () => 17, kept)).toEqual(spacers([[1, 10]], [[3, 19], [5, 17], [6, 5]]));
  });

  it("starts afresh where CodeMirror lines the sides up", () => {
    const [one, two, three] = pairs(3);
    const synced = [one, two, { ...three, synced: true }];

    expect(rowSpacers(synced, { first: 2, last: 2 }, heights([99, 99, 17]), () => 17, none)).toEqual(none);
  });
});

describe("rowHeight", () => {
  afterEach(() => document.body.replaceChildren());

  it("counts the cards under a line, but not the spacers or what's above it", () => {
    /** 50px high, once it has been drawn. */
    const card = (): WidgetType => new VueWidget(defineComponent(() => () => h("p")), {}, "card", {});
    const spacer = new (class extends WidgetType {
      toDOM = () => document.createElement("div");
      get estimatedHeight() {
        return 30;
      }
    })();
    vi.spyOn(VueWidget.prototype, "estimatedHeight", "get").mockReturnValue(50);
    const at = (pos: number, side: number, widget: WidgetType) => Decoration.widget({ widget, block: true, side }).range(pos);
    const decorations = Decoration.set([at(2, -1, card()), at(3, 0.5, spacer), at(3, 1, card()), at(3, 1, card())], true);
    const view = new EditorView({ parent: document.body, doc: "a\nb\nc", extensions: EditorView.decorations.of(decorations) });

    const line = rowHeight(view, 1)!;
    expect(line).toBeGreaterThan(0);
    expect(rowHeight(view, 2)).toBe(line + 100);
    vi.restoreAllMocks();
  });
});

describe("keepPlace", () => {
  afterEach(() => {
    vi.restoreAllMocks();
    document.body.replaceChildren();
  });

  /** A page 100px high, scrolled to `scrollTop`, over an editor whose lines are `rows.height` high. happy-dom has no layout, so it's made up here. */
  function page(lines: number, scrollTop: number) {
    const rows = { height: 20 };
    const scroller = document.body.appendChild(document.createElement("div"));
    scroller.style.overflowY = "auto";
    Object.defineProperties(scroller, { scrollHeight: { get: () => lines * rows.height }, clientHeight: { value: 100 } });
    const view = new EditorView({ parent: scroller, doc: Array.from({ length: lines }, (_, i) => `line ${i + 1}`).join("\n") });
    vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
      const index = [...view.contentDOM.children].indexOf(this);
      return index === -1 ? new DOMRect(0, 0, 100, 100) : new DOMRect(0, index * rows.height - scroller.scrollTop, 100, rows.height);
    });
    scroller.scrollTop = scrollTop;
    const topOf = (line: number) => view.contentDOM.children[line - 1].getBoundingClientRect().top;
    return { rows, scroller, view, topOf };
  }

  it("keeps the first line fully in view where it was when the lines above it grow or shrink", () => {
    const { rows, view, topOf } = page(20, 110);
    expect(topOf(7)).toBe(10);

    keepPlace([view], () => (rows.height = 60));
    expect(topOf(7)).toBe(10);

    keepPlace([view], () => (rows.height = 20));
    expect(topOf(7)).toBe(10);
  });

  it("goes to the start of a line that filled the page", () => {
    const { rows, view, topOf } = page(5, 350);
    rows.height = 300;
    expect(topOf(2)).toBe(-50);

    keepPlace([view], () => (rows.height = 20));

    expect(topOf(2)).toBe(0);
  });

  it("lets go once the page can't scroll any further", async () => {
    const { rows, scroller, view, topOf } = page(20, 110);
    let top = 0;
    // The page got too short for the line to go back.
    Object.defineProperty(scroller, "scrollTop", { get: () => top, set: (to: number) => (top = Math.min(to, 40)) });
    const frames = vi.spyOn(window, "requestAnimationFrame");
    scroller.scrollTop = 40;
    expect(topOf(3)).toBe(0);

    keepPlace([view], () => (rows.height = 60));
    await vi.waitFor(() => expect(frames.mock.results.length).toBeGreaterThanOrEqual(3));
    await new Promise((resolve) => setTimeout(resolve, 200));

    expect(frames.mock.calls.length).toBeLessThan(6);
  });

  it("says when the lines have settled", async () => {
    const { rows, view } = page(20, 110);
    const settled = vi.fn();
    keepPlace([view], () => (rows.height = 60), settled);
    expect(settled).not.toHaveBeenCalled();
    await vi.waitFor(() => expect(settled).toHaveBeenCalledOnce());
  });

  it("doesn't undo a scroll made after letting go", async () => {
    const { rows, scroller, view } = page(20, 110);
    const settled = vi.fn();
    keepPlace([view], () => (rows.height = 60), settled);
    letPlaceGo();
    scroller.scrollTop = 500;
    await new Promise((resolve) => setTimeout(resolve, 200));
    expect(scroller.scrollTop).toBe(500);
    expect(settled).not.toHaveBeenCalled();
  });

  it("stays at the top of the page", () => {
    const { rows, scroller, view } = page(20, 0);
    keepPlace([view], () => (rows.height = 60));
    expect(scroller.scrollTop).toBe(0);
  });

  it("still makes the change when nothing scrolls", () => {
    const { scroller, view } = page(3, 0);
    scroller.style.overflowY = "visible";
    const change = vi.fn();

    keepPlace([view], change);

    expect(change).toHaveBeenCalledOnce();
  });
});
