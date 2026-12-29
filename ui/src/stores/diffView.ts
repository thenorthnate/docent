import { defineStore } from "pinia";
import { readonly, ref } from "vue";
import { save, stored } from "@/lib/storage";

/** How the diff viewer lays a file's two sides out. */
export type DiffLayout = "unified" | "split";

/** Where each choice lives in `localStorage`. */
export const DIFF_LAYOUT_KEY = "docent.diff.layout";
export const IGNORE_WHITESPACE_KEY = "docent.diff.ignoreWhitespace";
export const COLLAPSE_UNCHANGED_KEY = "docent.diff.collapseUnchanged";
export const WRAP_LINES_KEY = "docent.diff.wrapLines";

/** The diff viewer's layout, whitespace, collapse and wrapping choices, kept for every file and the next launch. */
export const useDiffViewStore = defineStore("diffView", () => {
  const layout = ref<DiffLayout>(stored(DIFF_LAYOUT_KEY) === "split" ? "split" : "unified");
  const ignoreWhitespace = ref(stored(IGNORE_WHITESPACE_KEY) === "true");
  // Collapsed is the default, so only a saved "false" shows the full file.
  const collapseUnchanged = ref(stored(COLLAPSE_UNCHANGED_KEY) !== "false");
  const wrapLines = ref(stored(WRAP_LINES_KEY) === "true");

  function setLayout(next: DiffLayout) {
    layout.value = next;
    save(DIFF_LAYOUT_KEY, next);
  }

  function setIgnoreWhitespace(next: boolean) {
    ignoreWhitespace.value = next;
    save(IGNORE_WHITESPACE_KEY, String(next));
  }

  function setCollapseUnchanged(next: boolean) {
    collapseUnchanged.value = next;
    save(COLLAPSE_UNCHANGED_KEY, String(next));
  }

  function setWrapLines(next: boolean) {
    wrapLines.value = next;
    save(WRAP_LINES_KEY, String(next));
  }

  return {
    layout: readonly(layout),
    ignoreWhitespace: readonly(ignoreWhitespace),
    collapseUnchanged: readonly(collapseUnchanged),
    wrapLines: readonly(wrapLines),
    setLayout,
    setIgnoreWhitespace,
    setCollapseUnchanged,
    setWrapLines,
  };
});
