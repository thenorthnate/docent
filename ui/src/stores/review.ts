import { defineStore } from "pinia";
import { computed, ref, shallowRef } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";
import { fileTreeRows } from "@/lib/fileTree";
import type { ChangedFile, MovedBlock, PullThreads, ReviewThread } from "@/lib/review";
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

  /** The blocks moved within and between the files; `null` until found, which may take a while. */
  const moves = shallowRef<MovedBlock[] | null>(null);
  /** Why moves could not be found. */
  const movesError = ref<string | null>(null);

  /** Each ticked path's head-side blob when it was ticked. */
  const viewed = shallowRef<ReadonlyMap<string, string | null>>(new Map());
  /** Why the last tick or untick could not be saved. */
  const viewedError = ref<string | null>(null);

  /** The PR's review threads; `null` until they've loaded. */
  const threads = shallowRef<ReviewThread[] | null>(null);
  /** The forge has more threads than were fetched. */
  const threadsTruncated = ref(false);
  /** Why the threads could not be read. */
  const threadsError = ref<string | null>(null);

  /**
   * Where the diff shows `thread`: on its file, under its line, or listed as
   * outdated, when GitHub no longer places it on a line or its file is no
   * longer in the diff.
   */
  function placeOf(thread: ReviewThread, paths: ReadonlySet<string>): "file" | "inline" | "outdated" {
    if (!paths.has(thread.path)) return "outdated";
    if (thread.subject === "file") return "file";
    return thread.line === null ? "outdated" : "inline";
  }

  /** Threads the diff can't show, once the files are known. */
  const outdated = computed(() => {
    if (!files.value) return [];
    const paths = new Set(files.value.map((file) => file.path));
    return (threads.value ?? []).filter((thread) => placeOf(thread, paths) === "outdated");
  });

  /** The threads the diff shows in `file`: on the file itself, and inline under their lines. */
  function threadsIn(file: ChangedFile): { onFile: ReviewThread[]; inline: ReviewThread[] } {
    const paths = new Set([file.path]);
    const here = (threads.value ?? []).filter((thread) => thread.path === file.path);
    return {
      onFile: here.filter((thread) => placeOf(thread, paths) === "file"),
      inline: here.filter((thread) => placeOf(thread, paths) === "inline"),
    };
  }

  /** Paths whose tick or untick is being saved. */
  const saving = new Set<string>();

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
    moves.value = null;
    movesError.value = null;
    threads.value = null;
    threadsTruncated.value = false;
    threadsError.value = null;
    if (!range.value) return;
    // The ticks, moves and threads load on their own, so failing to read them still shows the files.
    void loadViewed(id, range.value);
    void loadMoves(id, range.value);
    void loadThreads(id, range.value);
    try {
      const found = await invoke<ChangedFile[]>("changed_files", { range: range.value });
      if (id === latest) files.value = found;
    } catch (err) {
      if (id === latest) error.value = messageOf(err);
    }
  }

  async function loadViewed(id: number, at: PullRange) {
    try {
      const ticked = await invoke<ViewedFile[]>("viewed_files", { pr: prOf(at) });
      if (id === latest) viewed.value = new Map(ticked.map((file) => [file.path, file.blob_id]));
    } catch (err) {
      if (id === latest) viewedError.value = messageOf(err);
    }
  }

  async function loadMoves(id: number, at: PullRange) {
    try {
      const found = await invoke<MovedBlock[]>("moved_blocks", { range: at });
      if (id === latest) moves.value = found;
    } catch (err) {
      if (id === latest) movesError.value = messageOf(err);
    }
  }

  async function loadThreads(id: number, at: PullRange) {
    try {
      const found = await invoke<PullThreads>("review_threads", prOf(at));
      if (id !== latest) return;
      threads.value = found.threads;
      threadsTruncated.value = found.truncated;
    } catch (err) {
      if (id === latest) threadsError.value = messageOf(err);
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
    // A second toggle before the first is saved would save the same tick twice.
    if (!at || saving.has(file.path)) return;
    const tick = stateOf(file) !== "viewed";
    viewedError.value = null;
    saving.add(file.path);
    try {
      await invoke("set_file_viewed", { pr: prOf(at), path: file.path, blob: file.new_blob, viewed: tick });
    } catch (err) {
      if (range.value === at) viewedError.value = messageOf(err);
      return;
    } finally {
      saving.delete(file.path);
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

  return {
    range,
    files,
    error,
    currentFile,
    moves,
    movesError,
    viewed,
    viewedError,
    threads,
    threadsTruncated,
    threadsError,
    outdated,
    threadsIn,
    load,
    show,
    select,
    stateOf,
    toggleViewed,
  };
});
