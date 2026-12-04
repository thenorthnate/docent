import { defineStore } from "pinia";
import { computed, ref, shallowRef } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";
import { fileTreeRows } from "@/lib/fileTree";
import type { ChangedFile } from "@/lib/review";
import { type ViewedFile, type ViewedState, viewedState } from "@/lib/viewed";

/** The PR being reviewed, and the commits its diff compares. */
export type PullRange = {
  host: string;
  owner: string;
  repo: string;
  number: number;
  base_sha: string;
  head_sha: string;
};

/** The open PR's changed files, the one being viewed, and those ticked Viewed. */
export const useReviewStore = defineStore("review", () => {
  const range = ref<PullRange | null>(null);
  /** `null` until they've loaded. */
  const files = shallowRef<ChangedFile[] | null>(null);
  const error = ref<string | null>(null);
  const current = shallowRef<ChangedFile | null>(null);
  /**
   * The selected file in the current list, found by path and blobs: two names
   * that aren't UTF-8 can read the same, but then differ in their blobs, or
   * have the same diff.
   */
  const currentFile = computed(() => {
    const wanted = current.value;
    if (!wanted) return null;
    const same = (file: ChangedFile) =>
      file.path === wanted.path && file.old_blob === wanted.old_blob && file.new_blob === wanted.new_blob;
    return files.value?.find(same) ?? null;
  });

  /** Each ticked path's head-side blob when it was ticked. */
  const viewed = shallowRef<ReadonlyMap<string, string | null>>(new Map());
  /** Why the last tick or untick could not be saved. */
  const viewedError = ref<string | null>(null);

  /** Counts loads, so only the latest one started may write its answer. */
  let latest = 0;

  function prOf(at: PullRange) {
    return { host: at.host, owner: at.owner, repo: at.repo, number: at.number };
  }

  /** Reads the files in the current range. */
  async function load() {
    const id = ++latest;
    files.value = null;
    error.value = null;
    viewedError.value = null;
    viewed.value = new Map();
    if (!range.value) return;
    try {
      const [found, ticked] = await Promise.all([
        invoke<ChangedFile[]>("changed_files", { range: range.value }),
        invoke<ViewedFile[]>("viewed_files", { pr: prOf(range.value) }),
      ]);
      if (id !== latest) return;
      viewed.value = new Map(ticked.map((file) => [file.path, file.blob_id]));
      files.value = found;
    } catch (err) {
      if (id === latest) error.value = messageOf(err);
    }
  }

  /** Switches to `next`, or to nothing, forgetting the last range's files and selection. */
  async function show(next: PullRange | null) {
    range.value = next;
    current.value = null;
    await load();
  }

  function select(file: ChangedFile) {
    current.value = file;
  }

  function stateOf(file: ChangedFile): ViewedState {
    return viewedState(file, viewed.value);
  }

  /**
   * Ticks `file` Viewed at its head-side blob, or unticks it if it is viewed.
   * Ticking the current file moves on to the next unviewed one in the tree.
   */
  async function toggleViewed(file: ChangedFile) {
    const at = range.value;
    if (!at) return;
    const tick = stateOf(file) !== "viewed";
    viewedError.value = null;
    try {
      await invoke("set_file_viewed", { pr: prOf(at), path: file.path, blob: file.new_blob, viewed: tick });
    } catch (err) {
      if (range.value === at) viewedError.value = messageOf(err);
      return;
    }
    if (range.value !== at) return;
    const next = new Map(viewed.value);
    if (tick) next.set(file.path, file.new_blob);
    else next.delete(file.path);
    viewed.value = next;
    if (tick && file === currentFile.value) {
      const following = nextUnviewed(file);
      if (following) current.value = following;
    }
  }

  /** The first unviewed file after `file` in tree order, wrapping round to the top. */
  function nextUnviewed(file: ChangedFile): ChangedFile | null {
    const inTree = fileTreeRows(files.value ?? []).flatMap((row) => (row.file ? [row.file] : []));
    const at = inTree.indexOf(file);
    const after = [...inTree.slice(at + 1), ...inTree.slice(0, at)];
    return after.find((other) => stateOf(other) !== "viewed") ?? null;
  }

  return { range, files, error, currentFile, viewed, viewedError, load, show, select, stateOf, toggleViewed };
});
