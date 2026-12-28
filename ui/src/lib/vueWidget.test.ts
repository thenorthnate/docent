import { describe, expect, it, vi } from "vitest";
import { h } from "vue";
import { VueWidget } from "@/lib/vueWidget";

describe("VueWidget", () => {
  it("tells CodeMirror its height once it has been in the page, instead of leaving it to guess one line", () => {
    const shows = {};
    const widget = () => new VueWidget({ render: () => h("p", "hi") }, {}, "cm-test", shows);
    expect(widget().estimatedHeight).toBe(-1);

    const dom = widget().toDOM();
    vi.spyOn(dom, "getBoundingClientRect").mockReturnValue(new DOMRect(0, 0, 300, 203));
    expect(widget().estimatedHeight).toBe(203);

    widget().destroy(dom);
    expect(widget().estimatedHeight).toBe(203);
  });
});
