/**
 * The comment box and the pending comments, as block widgets under their last
 * lines in the diff (PLAN §5.8). Placed as review threads are, but in a
 * compartment, so writing one doesn't remake the editor and lose its scroll.
 */
import type { AppContext, Component } from "vue";
import { Compartment, type Extension } from "@codemirror/state";
import { Decoration, EditorView } from "@codemirror/view";
import CommentBox from "@/components/CommentBox.vue";
import DraftCard from "@/components/DraftCard.vue";
import { fitToScreen } from "@/lib/fitToScreen";
import type { DiffSide, Draft, DraftAnchor } from "@/lib/review";
import type { Placed } from "@/lib/threadWidgets";
import { VueWidget } from "@/lib/vueWidget";
import type { CommentTarget } from "@/stores/review";

/** Holds each editor's comments. */
export const commentBlocks = new Compartment();

/** A pending comment, or the box for a new one, which has no `draft` ID, and its last line; `null` when it's on the file. */
export type DiffComment = { shows: Draft | CommentTarget; draft: number | null; component: Component; props: Record<string, unknown>; side: DiffSide; line: number | null };

const lastLine = (anchor: DraftAnchor) => ({
  side: anchor.kind === "lines" && anchor.side === "LEFT" ? ("left" as const) : ("right" as const),
  line: anchor.kind === "lines" ? anchor.end : null,
});

export function draftComment(draft: Draft): DiffComment {
  return { shows: draft, draft: draft.id, component: DraftCard, props: { draft }, ...lastLine(draft.anchor) };
}

export function newComment(target: CommentTarget): DiffComment {
  return { shows: target, draft: null, component: CommentBox, props: { target }, ...lastLine(target.anchor) };
}

/** Shows `placed` comments. They use the app's stores, through its `context`. */
export function commentWidgets(placed: readonly Placed<DiffComment>[], context: AppContext): Extension {
  const ranges = placed.map(({ item: { shows, component, props }, at, side }) => {
    const widget = new VueWidget(component, props, "cm-comment cm-on-screen", shows, context);
    return Decoration.widget({ widget, block: true, side }).range(at);
  });
  return [fitToScreen, EditorView.decorations.of(Decoration.set(ranges, true))];
}
