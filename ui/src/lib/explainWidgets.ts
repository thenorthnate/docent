/**
 * The box under each line that was asked about, as a block widget (PLAN
 * §5.5). Placed as review threads are, but in a compartment, so asking about
 * a line doesn't remake the editor and lose its scroll.
 */
import type { AppContext } from "vue";
import { Compartment, type Extension } from "@codemirror/state";
import { Decoration, EditorView } from "@codemirror/view";
import ExplainBoxCard from "@/components/ExplainBox.vue";
import { fitToScreen } from "@/lib/fitToScreen";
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

/** Shows `placed` boxes. They use the app's stores, through its `context`. */
export function explainWidgets(placed: readonly Placed<AnchoredBox>[], context: AppContext): Extension {
  const ranges = placed.map(({ item: { box }, at, side }) => {
    const widget = new VueWidget(ExplainBoxCard, { box }, "cm-explain cm-on-screen", box, context);
    return Decoration.widget({ widget, block: true, side }).range(at);
  });
  return [fitToScreen, EditorView.decorations.of(Decoration.set(ranges, true))];
}
