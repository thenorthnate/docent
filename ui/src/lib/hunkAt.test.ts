import { describe, expect, it } from "vitest";
import { EditorState } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { changedLineAt } from "@/lib/hunkAt";
import type { Hunk } from "@/lib/review";

describe("changedLineAt", () => {
  it("takes the blank space that levels a wrapped row as part of the line above it", () => {
    const view = new EditorView({ state: EditorState.create({ doc: "same\nchanged\nsame" }) });
    const line = view.contentDOM.children[1];
    const spacer = document.createElement("div");
    spacer.className = "cm-rowSpacer";
    line.after(spacer);
    const hunk: Hunk = { old_start: 2, old_lines: 1, new_start: 2, new_lines: 1 };

    expect(changedLineAt(spacer, { view, side: "new" }, [hunk])).toEqual({ line, at: { side: "new", line: 2 }, hunk });
  });
});
