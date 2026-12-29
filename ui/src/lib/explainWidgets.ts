/**
 * The box under each line that was asked about, as a block widget (PLAN
 * §5.5). Placed as review threads are, but in a compartment, so asking about
 * a line doesn't remake the editor and lose its scroll.
 */
import type { AppContext } from "vue";
import { Compartment, type Extension } from "@codemirror/state";
import { Decoration, EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import ExplainBoxCard from "@/components/ExplainBox.vue";
import type { DiffSide } from "@/lib/review";
import type { Placed } from "@/lib/threadWidgets";
import { VueWidget } from "@/lib/vueWidget";
import type { ExplainBox } from "@/stores/explain";

/** Holds each editor's boxes. */
export const explainBoxes = new Compartment();

/** A box and the line it goes under. */
export type AnchoredBox = { box: ExplainBox; side: DiffSide; line: number };

/** Where `box` goes: under its line, or without one the last line of its hunk, an old one if it only deletes. */
export function anchored(box: ExplainBox): AnchoredBox {
  const { at, hunk } = box;
  if (at) return { box, side: at.side === "old" ? "left" : "right", line: at.line };
  if (hunk.new_lines > 0) return { box, side: "right", line: hunk.new_start + hunk.new_lines - 1 };
  return { box, side: "left", line: hunk.old_start + hunk.old_lines - 1 };
}

/**
 * The box reads as prose, not code. It fits the part of the diff on screen
 * and stays there while long lines scroll sideways; any wider, and typing in
 * it would scroll the code.
 */
const boxTheme = EditorView.theme({
  ".cm-explain": {
    position: "sticky",
    left: "var(--explain-left, 0px)",
    width: "var(--explain-width, 100%)",
    maxWidth: "48rem",
    boxSizing: "border-box",
    whiteSpace: "normal",
    padding: "2px 8px",
  },
});

/** Tells the theme where the code on screen starts, after the gutters, and how wide it is. */
const fitToScreen = ViewPlugin.fromClass(
  class {
    constructor(view: EditorView) {
      this.measure(view);
    }

    update({ geometryChanged, view }: ViewUpdate) {
      if (geometryChanged) this.measure(view);
    }

    measure(view: EditorView) {
      view.requestMeasure({
        key: this,
        read: ({ scrollDOM }) => [scrollDOM.querySelector<HTMLElement>(".cm-gutters")?.offsetWidth ?? 0, scrollDOM.clientWidth],
        write: ([gutters, width], { scrollDOM }) => {
          if (!width) return;
          scrollDOM.style.setProperty("--explain-left", `${gutters}px`);
          scrollDOM.style.setProperty("--explain-width", `${width - gutters}px`);
        },
      });
    }
  },
);

/** Shows `placed` boxes. They use the app's stores, through its `context`. */
export function explainWidgets(placed: readonly Placed<AnchoredBox>[], context: AppContext): Extension {
  const ranges = placed.map(({ item: { box }, at, side }) => {
    const widget = new VueWidget(ExplainBoxCard, { box }, "cm-explain", box, context);
    return Decoration.widget({ widget, block: true, side }).range(at);
  });
  return [boxTheme, fitToScreen, EditorView.decorations.of(Decoration.set(ranges, true))];
}
