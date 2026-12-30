import { defineStore } from "pinia";
import { computed, reactive, ref, shallowRef } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { kindOf, messageOf } from "@/lib/ipc";
import { fileTreeRows } from "@/lib/fileTree";
import type { LineCommentRefusal } from "@/lib/commentable";
import type { ChangedFile, Draft, DraftAnchor, FileDiff, LineAt, MovedBlock, MoveEnd, MoveSide, PullThreads, ReplyResult, ReviewEvent, ReviewThread, ThreadComment } from "@/lib/review";
import { type PullRef, pullKey } from "@/lib/pull";
import { useInboxStore } from "@/stores/inbox";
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

/**
 * What the comment box is for: a place in a file, or lines GitHub won't take
 * a line comment on, when the box offers a comment on the file instead.
 * `suggestionLines` holds the commented lines' current text when a `suggestion`
 * block can replace them: new-side lines GitHub takes a comment on.
 */
export type CommentTarget = {
  path: string;
  anchor: DraftAnchor;
  refusal: LineCommentRefusal | null;
  suggestionLines: string | null;
};

/** The text of a comment box or an edit. It's kept here, as the diff's editor is remade often and its boxes with it. */
export type CommentText = {
  body: string;
  saving: boolean;
  /** Why it couldn't be saved. */
  error: string | null;
  /** Its field is to get the keyboard once it's there, with this selected. It's only taken from another field when `asked` for. */
  focus: { from: number; to: number; asked: boolean } | null;
};

/** The comment being written. */
export type NewComment = CommentText & {
  /** The box shows its rendered Markdown instead of the text. */
  previewing: boolean;
  /** Where the last suggestion block was inserted, which it would replace once posted. */
  suggestedAt: string | null;
};

function textToWrite(body = ""): CommentText {
  return { body, saving: false, error: null, focus: { from: body.length, to: body.length, asked: true } };
}

/** Saves `text` with `save`, unless it's blank or being saved. Resolves what `save` does, or `null` after noting why it failed. */
async function saveText<T>(text: CommentText, save: () => Promise<T>): Promise<T | null> {
  if (text.saving || !text.body.trim()) return null;
  text.saving = true;
  text.error = null;
  try {
    return await save();
  } catch (err) {
    text.error = messageOf(err);
    return null;
  } finally {
    text.saving = false;
  }
}

/** A line of the changed file at `path`. */
type LineIn = LineAt & { path: string };

/** Where the diff is to go in `file`: the end of a move, or a pending comment. */
type Jump = { file: ChangedFile } & ({ side: MoveSide; line: number } | { draft: number });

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

  /**
   * The moves with an end in `file`: the blocks that left its old side, and
   * those that arrived on its new one. Moves name files by path, so a file
   * whose path reads the same as another's has none: they could be either's.
   */
  function movesIn(file: ChangedFile): { old: MovedBlock[]; new: MovedBlock[] } {
    const found = fileAt(file.path) ? (moves.value ?? []) : [];
    return {
      old: found.filter((move) => move.old.path === file.path),
      new: found.filter((move) => move.new.path === file.path),
    };
  }

  /** The one changed file at `path`, or `null` when none or several read that way. */
  function fileAt(path: string): ChangedFile | null {
    const [found, ...others] = (files.value ?? []).filter((file) => file.path === path);
    return found && others.length === 0 ? found : null;
  }

  /** The ends of moves collapsed (`true`) or expanded (`false`) by hand or by a jump. */
  const collapsedEnds = shallowRef<ReadonlyMap<MoveEnd, boolean>>(new Map());

  /**
   * Whether the end of `move` on `side` hides its lines behind its header. An
   * exact move needs no review, so it starts collapsed, unless that would hide
   * a review thread, a pending comment or an Explain answer.
   */
  function isCollapsed(move: MovedBlock, side: MoveSide): boolean {
    const end = move[side];
    return collapsedEnds.value.get(end) ?? (move.kind === "exact" && !hasThread(end, side) && !holdsAny(askedLines.value, end, side) && !holdsAny(commentedLines.value, end, side));
  }

  function setCollapsed(end: MoveEnd, collapsed: boolean) {
    collapsedEnds.value = new Map(collapsedEnds.value).set(end, collapsed);
  }

  /** Collapses the end of `move` on `side`, or expands it. */
  function toggleCollapsed(move: MovedBlock, side: MoveSide) {
    setCollapsed(move[side], !isCollapsed(move, side));
  }

  /** Whether a review thread is shown under one of the lines of `end`, which is on `side`. */
  function hasThread({ path, start, lines }: MoveEnd, side: MoveSide): boolean {
    const file = fileAt(path);
    if (!file) return false;
    const threadSide = side === "old" ? "left" : "right";
    return threadsIn(file).inline.some(({ side: on, line }) => on === threadSide && line !== null && start <= line && line < start + lines);
  }

  /** The lines with an Explain answer kept from before, for `isCollapsed`. */
  const askedLines = shallowRef<readonly LineIn[]>([]);

  /** The lines commented on since the PR was opened, or before, for `isCollapsed`. Deleting a comment keeps its line, so as not to collapse the code being read. */
  const commentedLines = shallowRef<readonly LineIn[]>([]);

  /** Whether one of `lines` is in the end of a move on `side`. */
  function holdsAny(lines: readonly LineIn[], end: MoveEnd, side: MoveSide): boolean {
    return lines.some((at) => at.path === end.path && at.side === side && end.start <= at.line && at.line < end.start + end.lines);
  }

  /** The old side of each file read for a move, by path, so several blocks from one file read it once. */
  const oldTexts = new Map<string, Promise<string>>();

  /** The old side of the changed file at `path`, as the moves' lines count it. */
  function oldText(path: string): Promise<string> {
    const read = oldTexts.get(path) ?? readOldText(path);
    oldTexts.set(path, read);
    // A failed read is forgotten, so showing the block again retries it.
    read.catch(() => {
      if (oldTexts.get(path) === read) oldTexts.delete(path);
    });
    return read;
  }

  async function readOldText(path: string): Promise<string> {
    const file = fileAt(path);
    if (!range.value || !file) throw new Error("Its file isn't in this diff.");
    const blobs = { old_blob: file.old_blob, new_blob: file.new_blob };
    const diff = await invoke<FileDiff>("file_diff", { range: range.value, blobs, options: { ignore_whitespace: false } });
    if (diff.kind !== "text") throw new Error("Its file can't be shown as text.");
    return diff.old;
  }

  /** Where the diff should go once it shows its file; `null` when nowhere. */
  const jump = shallowRef<Jump | null>(null);

  /** Opens the file holding the end of `move` on `side` and expands that end, for the diff to go to it. */
  function jumpToEnd(move: MovedBlock, side: MoveSide) {
    const file = fileAt(move[side].path);
    if (!file) return;
    current.value = file;
    setCollapsed(move[side], false);
    jump.value = { file, side, line: move[side].start };
  }

  /** Whether the diff has a place for `draft`. A stale one's lines are from an older diff. */
  function isInDiff(draft: Draft): boolean {
    return !draft.stale && (files.value ?? []).some((file) => file.path === draft.path);
  }

  /** Opens the file `draft` is on, and expands any move that hides it, for the diff to go to it. */
  function showDraft(draft: Draft) {
    const file = files.value?.find((changed) => changed.path === draft.path);
    if (!file) return;
    select(file);
    if (!isInDiff(draft)) return;
    const at = lineOf(draft);
    for (const side of ["old", "new"] as const) {
      for (const move of movesIn(file)[side]) if (at && holdsAny([at], move[side], side)) setCollapsed(move[side], false);
    }
    jump.value = { file, draft: draft.id };
  }

  /** The line `draft` goes under; `null` for a file comment. */
  function lineOf({ path, anchor }: Pick<Draft, "path" | "anchor">): LineIn | null {
    return anchor.kind === "lines" ? { path, side: anchor.side === "LEFT" ? "old" : "new", line: anchor.end } : null;
  }

  /** The diff went where it was asked to. */
  function jumpDone() {
    jump.value = null;
  }

  /** Each ticked path's head-side blob when it was ticked. */
  const viewed = shallowRef<ReadonlyMap<string, string | null>>(new Map());
  /** Why the last tick or untick could not be saved. */
  const viewedError = ref<string | null>(null);

  /** The PR's review threads; `null` until they've loaded. */
  const threads = shallowRef<ReviewThread[] | null>(null);
  /** The PR's head on the forge when `threads` were read. */
  const threadsHead = ref<string | null>(null);
  /** The forge counted the threads' lines at another head than the one shown, so they may be off. */
  const threadsMisplaced = computed(() => threadsHead.value !== null && range.value !== null && threadsHead.value !== range.value.head_sha);
  /** The threads started by comments posted from here, which threads read before then lack. */
  let posted: ReviewThread[] = [];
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

  /**
   * Posts `body` as a reply to `thread` right away. The reply is added to the
   * thread object itself rather than by replacing `threads`, which would
   * rebuild the diff and lose text typed in other threads' Reply boxes; the
   * card shows it, and a rebuilt diff finds it on the thread.
   */
  async function replyToThread(thread: ReviewThread, body: string): Promise<ReplyResult> {
    const at = range.value;
    if (!at || thread.reply_to === null) return { ok: false, error: "This thread can't be replied to." };
    try {
      const comment = await invoke<ThreadComment>("reply_to_thread", { ...prOf(at), commentId: thread.reply_to, body });
      thread.comments = [...thread.comments, comment];
      return { ok: true, comment };
    } catch (err) {
      return { ok: false, error: messageOf(err) };
    } finally {
      // GitHub may count the reply as a review, so the PR now waits on its
      // author. As in `submitReview`, a failed one may have gone out.
      useInboxStore().markStale();
    }
  }

  /** The PR's pending comments, oldest first; `null` until they've loaded. */
  const drafts = shallowRef<Draft[] | null>(null);
  /** Why the drafts could not be read, moved to this commit, or cleared once submitted. */
  const draftsError = ref<string | null>(null);
  /** Where the comment being written goes; `null` when none is. */
  const target = shallowRef<CommentTarget | null>(null);
  /** What the comment being written says so far, wherever its box is. */
  const comment = ref<NewComment | null>(null);
  /** The edits not yet saved, by draft. */
  const edits = reactive(new Map<number, CommentText>());
  /** Why drafts couldn't be deleted, by draft. */
  const deleteErrors = reactive(new Map<number, string>());

  /** How many pending comments each path has. */
  const draftCounts = computed(() => {
    const counts = new Map<string, number>();
    for (const draft of drafts.value ?? []) counts.set(draft.path, (counts.get(draft.path) ?? 0) + 1);
    return counts;
  });

  /** Some pending comment is stale, which blocks submitting. */
  const hasStale = computed(() => (drafts.value ?? []).some((draft) => draft.stale));
  /** A review is being submitted. */
  const submitting = ref(false);
  /** Why the last review was not submitted, as the core's `{ kind, message }`. */
  const submitError = shallowRef<{ kind: string; message: string } | null>(null);

  /** The PR a review was last submitted on, set anew each time one goes out. */
  const submitted = shallowRef<PullRange | null>(null);

  /** Paths whose tick or untick is being saved. */
  const saving = new Set<string>();

  /** Counts loads, so only the latest one started may write its answer. */
  let latest = 0;

  function prOf(at: PullRef) {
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
    collapsedEnds.value = new Map();
    jump.value = null;
    oldTexts.clear();
    threads.value = null;
    threadsHead.value = null;
    posted = [];
    threadsTruncated.value = false;
    threadsError.value = null;
    drafts.value = null;
    draftsError.value = null;
    commentedLines.value = [];
    cancelComment();
    submitError.value = null;
    if (!range.value) return;
    // The ticks, moves, threads and drafts load on their own, so failing to read them still shows the files.
    void loadViewed(id, range.value);
    void loadMoves(id, range.value);
    void loadThreads(id, range.value);
    void reanchorDrafts(id, range.value);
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

  /** `found`, then any threads posted from here that it lacks. */
  function withPosted(found: ReviewThread[]): ReviewThread[] {
    const ids = new Set(found.map((thread) => thread.reply_to));
    return [...found, ...posted.filter((thread) => !ids.has(thread.reply_to))];
  }

  async function loadThreads(id: number, at: PullRange) {
    try {
      const found = await invoke<PullThreads>("review_threads", prOf(at));
      if (id !== latest) return;
      threads.value = withPosted(found.threads);
      threadsHead.value = found.head_sha;
      threadsTruncated.value = found.truncated;
    } catch (err) {
      if (id === latest) threadsError.value = messageOf(err);
    }
  }

  /**
   * Moves the drafts written on other commits to the ones opened, marking
   * those whose lines changed stale, and shows them all. If they can't be moved,
   * shows them where they were and says why.
   */
  async function reanchorDrafts(id: number, at: PullRange) {
    try {
      const found = await invoke<Draft[]>("reanchor_drafts", { range: at });
      if (id === latest) drafts.value = found;
    } catch (err) {
      if (id !== latest) return;
      await loadDrafts(id, at);
      // Failing to read them at all says more.
      if (id === latest && draftsError.value === null) {
        draftsError.value = `Your comments couldn't be moved to this commit. ${messageOf(err)}`;
      }
    }
    if (id !== latest) return;
    const commented = (drafts.value ?? []).flatMap((draft) => (draft.stale ? [] : (lineOf(draft) ?? [])));
    commentedLines.value = [...commentedLines.value, ...commented];
  }

  async function loadDrafts(id: number, at: PullRange) {
    try {
      const found = await invoke<Draft[]>("list_drafts", { pr: prOf(at) });
      if (id === latest) drafts.value = found;
    } catch (err) {
      if (id === latest) draftsError.value = messageOf(err);
    }
  }

  /** Opens the comment box on `next`, or moves it there with its text. */
  function startComment(next: CommentTarget) {
    target.value = next;
    // The diff goes to the box now, not back to the last place asked for.
    jump.value = null;
    // Moves may still be found, and one here mustn't start collapsed over the box.
    const at = lineOf(next);
    if (at) commentedLines.value = [...commentedLines.value, at];
    if (comment.value) comment.value.focus = textToWrite(comment.value.body).focus;
    else comment.value = { ...textToWrite(), previewing: false, suggestedAt: null };
  }

  /** Opens `file`, with the comment box on the whole of it. */
  function commentOnFile(file: ChangedFile) {
    select(file);
    startComment({ path: file.path, anchor: { kind: "file" }, refusal: null, suggestionLines: null });
  }

  function cancelComment() {
    target.value = null;
    comment.value = null;
  }

  /** Saves the comment being written as a draft on the commits the diff compares, and closes its box. */
  async function saveComment() {
    const at = range.value;
    const writing = target.value;
    const text = comment.value;
    if (!at || !writing || !text || writing.refusal) return;
    const draft = { path: writing.path, anchor: writing.anchor, body: text.body };
    const saved = await saveText(text, () => invoke<Draft>("create_draft", { range: at, draft }));
    if (!saved || range.value !== at) return;
    drafts.value = [...(drafts.value ?? []), saved];
    // It may have been cancelled meanwhile, and another started.
    if (comment.value === text) cancelComment();
  }

  /**
   * Posts the comment being written right away, on its own, and shows it as a
   * thread in place of its box. If it can't be posted, the box says why. What
   * the box holds has gone out once it's posted, so it closes even if it was
   * moved to another line meanwhile.
   */
  async function postComment() {
    const at = range.value;
    const writing = target.value;
    const text = comment.value;
    if (!at || !writing || !text || writing.refusal) return;
    const input = { path: writing.path, anchor: writing.anchor, body: text.body };
    const thread = await saveText(text, async () => {
      try {
        return await invoke<ReviewThread>("post_comment", { pr: prOf(at), headSha: at.head_sha, comment: input });
      } finally {
        // As in `submitReview`: the PR now waits on its author, and a failed one may have gone out.
        useInboxStore().markStale();
      }
    });
    if (!thread || range.value !== at) return;
    if (comment.value === text) cancelComment();
    // A jump still waiting for the threads would scroll away from it.
    jumpDone();
    posted.push(thread);
    threads.value = withPosted(threads.value ?? []);
  }

  /** Opens `draft`'s text for editing in its place. */
  function startEdit(draft: Draft) {
    deleteErrors.delete(draft.id);
    edits.set(draft.id, textToWrite(draft.body));
  }

  function cancelEdit(id: number) {
    edits.delete(id);
  }

  /** Replaces draft `id`'s body with its edit. */
  async function saveEdit(id: number) {
    const at = range.value;
    const text = edits.get(id);
    if (!text) return;
    const saved = await saveText(text, () => invoke<Draft>("edit_draft", { id, body: text.body }));
    if (!saved) return;
    if (edits.get(id) === text) edits.delete(id);
    if (range.value === at) drafts.value = (drafts.value ?? []).map((draft) => (draft.id === id ? saved : draft));
  }

  async function deleteDraft(id: number) {
    const at = range.value;
    deleteErrors.delete(id);
    try {
      await invoke("delete_draft", { id });
      if (range.value === at) drafts.value = (drafts.value ?? []).filter((draft) => draft.id !== id);
    } catch (err) {
      deleteErrors.set(id, messageOf(err));
    }
  }

  /**
   * Submits all pending comments as one review with `event` and the summary
   * `body`, then reloads the drafts and threads. Resolves whether it was
   * submitted; if not, the drafts are kept and `submitError` says why.
   */
  async function submitReview(event: ReviewEvent, body: string): Promise<boolean> {
    const at = range.value;
    if (!at || submitting.value || hasStale.value) return false;
    submitting.value = true;
    submitError.value = null;
    /** It went out, but some drafts are still here: said under Your review, so they aren't sent twice unawares. */
    let notCleared: string | null = null;
    try {
      await invoke("submit_review", { pr: prOf(at), review: { head_sha: at.head_sha, event, body } });
    } catch (err) {
      if (kindOf(err) === "submitted_not_cleared") {
        notCleared = messageOf(err);
      } else {
        if (range.value === at) submitError.value = { kind: kindOf(err), message: messageOf(err) };
        return false;
      }
    } finally {
      submitting.value = false;
      // The PR now waits on its author. Even after a failure: the review may
      // have gone out, if only the forge's answer was lost.
      useInboxStore().markStale();
    }
    useInboxStore().markReviewed(at);
    submitted.value = { ...at };
    if (range.value !== at) return true;
    await Promise.all([loadDrafts(latest, at), loadThreads(latest, at)]);
    if (notCleared && range.value === at) draftsError.value = notCleared;
    return true;
  }

  /** Switches to `next`, or to nothing, forgetting the last range's files and selection. */
  async function show(next: PullRange | null) {
    range.value = next;
    current.value = null;
    await load();
  }

  function select(file: ChangedFile) {
    current.value = file;
    jump.value = null;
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
      if (following) select(following);
    }
  }

  /** Counts the worktrees removed, for Open reviews to reload after each. */
  const worktreesRemoved = ref(0);

  /**
   * The worktrees being removed, by `pullKey`, with `null`, and those that
   * weren't, with why not. Kept here, so leaving the page doesn't lose it.
   */
  const removals = reactive(new Map<string, string | null>());

  /** Forgets why worktrees weren't removed, as that may no longer hold. */
  function forgetRefusals() {
    for (const [key, why] of removals) if (why !== null) removals.delete(key);
  }

  /** Removes `pr`'s worktree. Resolves whether it went. */
  async function removeWorktree(pr: PullRef): Promise<boolean> {
    const key = pullKey(pr);
    if (removals.get(key) === null) return false;
    removals.set(key, null);
    try {
      await invoke("remove_pr_worktree", { pr: prOf(pr) });
    } catch (err) {
      removals.set(key, messageOf(err));
      return false;
    }
    removals.delete(key);
    worktreesRemoved.value++;
    return true;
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
    movesIn,
    collapsedEnds,
    isCollapsed,
    toggleCollapsed,
    askedLines,
    commentedLines,
    oldText,
    jump,
    jumpToEnd,
    isInDiff,
    showDraft,
    jumpDone,
    viewed,
    viewedError,
    threads,
    threadsHead,
    threadsMisplaced,
    threadsTruncated,
    threadsError,
    outdated,
    threadsIn,
    replyToThread,
    drafts,
    draftsError,
    draftCounts,
    target,
    comment,
    edits,
    deleteErrors,
    startComment,
    commentOnFile,
    cancelComment,
    saveComment,
    postComment,
    startEdit,
    cancelEdit,
    saveEdit,
    deleteDraft,
    hasStale,
    submitting,
    submitError,
    submitted,
    submitReview,
    load,
    show,
    select,
    stateOf,
    toggleViewed,
    worktreesRemoved,
    removals,
    forgetRefusals,
    removeWorktree,
  };
});
