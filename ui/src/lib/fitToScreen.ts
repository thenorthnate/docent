/**
 * Block widgets as wide as the part of the diff on screen, for class
 * `cm-on-screen`. They stay there while long lines scroll sideways; any
 * wider, and typing in one would scroll the code.
 */
import type { Extension } from "@codemirror/state";
import { EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

/** The widget reads as prose, not code. */
const onScreenTheme = EditorView.theme({
  ".cm-on-screen": {
    position: "sticky",
    left: "var(--screen-left, 0px)",
    width: "var(--screen-width, 100%)",
    maxWidth: "48rem",
    boxSizing: "border-box",
    whiteSpace: "normal",
    padding: "2px 8px",
  },
});

/** Tells the theme where the code on screen starts, after the gutters, and how wide it is. */
const measureScreen = ViewPlugin.fromClass(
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
          scrollDOM.style.setProperty("--screen-left", `${gutters}px`);
          scrollDOM.style.setProperty("--screen-width", `${width - gutters}px`);
        },
      });
    }
  },
);

/** Widgets that use it can each bring it: an editor takes it once. */
export const fitToScreen: Extension = [onScreenTheme, measureScreen];
