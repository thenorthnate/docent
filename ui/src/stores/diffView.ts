import { defineStore } from "pinia";
import { readonly, ref } from "vue";

/** How the diff viewer lays a file's two sides out. */
export type DiffLayout = "unified" | "split";

/** Where each choice lives in `localStorage`. */
export const DIFF_LAYOUT_KEY = "docent.diff.layout";
export const IGNORE_WHITESPACE_KEY = "docent.diff.ignoreWhitespace";
export const COLLAPSE_UNCHANGED_KEY = "docent.diff.collapseUnchanged";

/** `localStorage`'s value for `key`, or `null` when storage is blocked. */
function stored(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function save(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value);
  } catch (error) {
    console.error("Could not save the diff view choice", error);
  }
}

/** The diff viewer's layout, whitespace and collapse choices, kept for every file and the next launch. */
export const useDiffViewStore = defineStore("diffView", () => {
  const layout = ref<DiffLayout>(stored(DIFF_LAYOUT_KEY) === "split" ? "split" : "unified");
  const ignoreWhitespace = ref(stored(IGNORE_WHITESPACE_KEY) === "true");
  // Collapsed is the default, so only a saved "false" shows the full file.
  const collapseUnchanged = ref(stored(COLLAPSE_UNCHANGED_KEY) !== "false");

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

  return {
    layout: readonly(layout),
    ignoreWhitespace: readonly(ignoreWhitespace),
    collapseUnchanged: readonly(collapseUnchanged),
    setLayout,
    setIgnoreWhitespace,
    setCollapseUnchanged,
  };
});
