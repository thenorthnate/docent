/** Wraps the diff's long lines onto the next row instead of scrolling them sideways (PLAN §5.4). */
import { Compartment, type Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

/** Holds `wrapLongLines` while wrapping is on, so turning it on and off doesn't remake the editor. */
export const lineWrapping = new Compartment();

export const wrapLongLines: Extension = [EditorView.lineWrapping];
