<script setup lang="ts">
import { computed, getCurrentInstance, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from "vue";
import { storeToRefs } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import ExplainOverlay from "@/components/ExplainOverlay.vue";
import ReviewThreadCard from "@/components/ReviewThreadCard.vue";
import { Button } from "@/components/ui/button";
import { lineCommentRefusal } from "@/lib/commentable";
import { commentBlocks, commentWidgets, type DiffComment, draftComment, newComment } from "@/lib/commentWidgets";
import { linesOf } from "@/lib/suggestion";
import { draftMarkers, sideMarkers, unifiedMarkers } from "@/lib/draftGutter";
import { gitDiffView, gitSplitView, unfoldAt } from "@/lib/gitChunks";
import { type DiffHighlighting, diffHighlighting, PLAIN } from "@/lib/highlight";
import { type AnchoredBox, anchored, explainBoxes, explainWidgets } from "@/lib/explainWidgets";
import { messageOf } from "@/lib/ipc";
import { jumpLine, landOnLine, landOnWidget, type MoveActions, movedBlocks, moveHeaders } from "@/lib/moveHeaders";
import { drawnOld, landUnified, movedAway } from "@/lib/movedAway";
import { hasLine, type OnLine, type Placed, placeOnSide, placeUnified, sideText, threadBlocks, threadWidgets } from "@/lib/threadWidgets";
import { widgetElement } from "@/lib/vueWidget";
import { clearSpacers, keepPlace, letPlaceGo, levelSplit, lineWrapping, wrapSplit, wrapUnified } from "@/lib/wrapLines";
import type { ChangedFile, CommentSide, Draft, FileDiff, Hunk, MovedBlock, MoveSide, ReviewThread } from "@/lib/review";
import { type DiffLayout, useDiffViewStore } from "@/stores/diffView";
import { useExplainStore } from "@/stores/explain";
import { type CommentTarget, useReviewStore } from "@/stores/review";
import { useShellStore } from "@/stores/shell";

const review = useReviewStore();
const explain = useExplainStore();
const { range, currentFile, movesError, collapsedEnds, askedLines, commentedLines, jump, threads, threadsHead, threadsMisplaced, threadsError, drafts, target } = storeToRefs(review);
/** What the boxes under lines need to use the app's stores and router. */
const { appContext } = getCurrentInstance()!;
const shell = useShellStore();
const view = useDiffViewStore();
const { layout, ignoreWhitespace, collapseUnchanged, wrapLines } = storeToRefs(view);

const layouts: { value: DiffLayout; label: string }[] = [
  { value: "unified", label: "Unified" },
  { value: "split", label: "Split" },
];

const unchangedLineOptions: { collapse: boolean; label: string }[] = [
  { collapse: true, label: "Collapse unchanged" },
  { collapse: false, label: "Full file" },
];

const diff = shallowRef<FileDiff | null>(null);
/** The shown diff's hunks with whitespace counted, set with it. The forge counts lines by these. */
const exactHunks = shallowRef<readonly Hunk[]>([]);
/** The shown file's threads: on the whole file, and under their lines. */
const shownThreads = computed(() => (currentFile.value ? review.threadsIn(currentFile.value) : { onFile: [], inline: [] }));

/** Whether each layout has a place for something, none unless the diff is shown as text; `null` while that isn't known. */
const places = computed((): Record<DiffLayout, (item: OnLine) => boolean> | null => {
  const shown = diff.value;
  if (shown?.kind === "text") {
    const [left, right] = [sideText(shown.old), sideText(shown.new)];
    return {
      split: ({ side, line }) => hasLine((side === "left" ? left : right).lines, line ?? 0),
      unified: (item) => placeUnified([item], left, right, shown.hunks, exactHunks.value).length > 0,
    };
  }
  const nowhere = () => false;
  return shown || error.value || (currentFile.value && isSubmodule(currentFile.value)) ? { split: nowhere, unified: nowhere } : null;
});

/** Whether the shown diff has a place for something under its line; `null` while it loads. */
function hasPlace(item: OnLine): boolean | null {
  return places.value && places.value[layout.value](item);
}

/** Line threads by whether they go under their line; the rest are listed at the top with it. */
const inlineThreads = computed(() => shownThreads.value.inline.filter(hasPlace));
const unplaced = computed(() => shownThreads.value.inline.filter((thread) => hasPlace(thread) === false));
/** The shown diff's highlighting, set with it. */
const highlighting = shallowRef<DiffHighlighting>(PLAIN);
const error = ref<string | null>(null);
/** Holds a card for each of `topComments`. */
const top = useTemplateRef<HTMLElement>("top");
const host = useTemplateRef<HTMLElement>("host");
/** The unified view's editor, or the split view's pair. */
let editor: { destroy(): void } | null = null;
/** The line last clicked without shift, which a shift-click extends into a range. */
let rangeStart: { path: string; side: CommentSide; line: number } | null = null;
/** The shown file's moved blocks, by the side their ends are on. */
type FileMoves = { old: readonly MovedBlock[]; new: readonly MovedBlock[] };

/**
 * Each editor showing the diff, where its threads and comments go, how its
 * draft markers, moved blocks and Explain boxes are drawn and its lines
 * wrapped, and in the split view the side it shows.
 */
let shownViews: { view: EditorView; place: <T extends OnLine>(items: readonly T[]) => Placed<T>[]; markers: (drafts: readonly Draft[]) => Extension; moves: (moves: FileMoves) => Extension; boxes: (boxes: readonly AnchoredBox[]) => Extension; wrap: Extension; side?: MoveSide }[] = [];

/** The unified view's editor, or both of the split view's. */
const editors = () => shownViews.map(({ view }) => view);

const fileMoves = computed((): FileMoves => (currentFile.value ? review.movesIn(currentFile.value) : { old: [], new: [] }));

/**
 * Which lines CodeMirror draws in the unified view depends on where blocks
 * left, so moves found later remake it. Compared as text, so finding the
 * same ends again, or none, keeps the editor and its scroll.
 */
const unifiedMoves = computed(() => (layout.value === "unified" ? JSON.stringify(fileMoves.value.old) : null));

/** What the moved blocks' headers do. A block that left the shown file is read from the diff already loaded. */
const moveActions: MoveActions = {
  jump: review.jumpToEnd,
  isCollapsed: review.isCollapsed,
  toggle: review.toggleCollapsed,
  readOld: async (path) => {
    const shown = diff.value;
    return path === currentFile.value?.path && shown?.kind === "text" ? shown.old : review.oldText(path);
  },
};

/** The shown file's pending comments. */
const fileDrafts = computed(() => (drafts.value ?? []).filter((draft) => draft.path === currentFile.value?.path));

/** The shown file's pending comments that have a place in it, then the box for a new one. */
const fileComments = computed(() => {
  const at = target.value;
  const pending = fileDrafts.value.filter(review.isInDiff).map(draftComment);
  return at && at.path === currentFile.value?.path ? [...pending, newComment(at)] : pending;
});
/** Those at the top: on the file, or on a line that isn't shown. */
const topComments = computed(() => fileComments.value.filter((comment) => comment.line === null || hasPlace(comment) === false));
const inlineComments = computed(() => fileComments.value.filter((comment) => comment.line !== null && hasPlace(comment)));

/** The shown file's Explain boxes. */
const fileBoxes = computed(() => explain.boxes.filter((box) => box.path === currentFile.value?.path).map(anchored));

/** Counts loads, so only the latest one started may write its answer. */
let latest = 0;

async function load() {
  const id = ++latest;
  diff.value = null;
  error.value = null;
  const file = currentFile.value;
  if (!range.value || !file || isSubmodule(file)) return;
  try {
    const blobs = { old_blob: file.old_blob, new_blob: file.new_blob };
    const at = range.value;
    const read = (ignore_whitespace: boolean) => invoke<FileDiff>("file_diff", { range: at, blobs, options: { ignore_whitespace } });
    const [found, exact] = await Promise.all([read(ignoreWhitespace.value), ignoreWhitespace.value ? read(false) : null]);
    // The grammar loads before the diff shows, so the editor is made once, highlighted.
    const highlightingFound = found.kind === "text" ? await diffHighlighting(file.path, found.old, found.new) : PLAIN;
    if (id !== latest) return;
    highlighting.value = highlightingFound;
    const counted = exact ?? found;
    exactHunks.value = counted.kind === "text" ? counted.hunks : [];
    diff.value = found;
  } catch (err) {
    if (id === latest) error.value = messageOf(err);
  }
}

// Ignoring whitespace changes git's hunks, so the core is asked again.
watch([currentFile, ignoreWhitespace], load, { immediate: true });

// The editor is made once its element is in the page, and remade for each
// diff, layout and collapse choice.
watch(
  [diff, host, layout, collapseUnchanged, unifiedMoves],
  ([shown, parent, shape, collapse]) => {
    // A question being typed goes on in the new editor.
    const typing = fileBoxes.value.find(({ box }) => widgetElement(box)?.querySelector("textarea")?.matches(":focus"));
    editor?.destroy();
    if (typing) explain.focus(typing.box);
    editor = null;
    shownViews = [];
    rangeStart = null;
    if (shown?.kind !== "text" || !parent) return;
    const basics = [lineNumbers(), EditorView.editable.of(false), highlighting.value.extension];
    const wrapped = (wrap: Extension) => lineWrapping.of(wrapLines.value ? wrap : []);
    const oldText = sideText(shown.old);
    const newText = sideText(shown.new);
    const threadsAt = (place: (all: readonly ReviewThread[]) => Placed<ReviewThread>[]) => threadBlocks.of(drawnThreads(place(inlineThreads.value)));
    const comments = (place: (all: readonly DiffComment[]) => Placed<DiffComment>[]) => commentBlocks.of(commentWidgets(place(inlineComments.value), appContext));
    if (shape === "split") {
      const oldPlace = <T extends OnLine>(all: readonly T[]) => placeOnSide(all.filter(({ side }) => side === "left"), oldText);
      const newPlace = <T extends OnLine>(all: readonly T[]) => placeOnSide(all.filter(({ side }) => side === "right"), newText);
      const oldBoxes = (all: readonly AnchoredBox[]) => explainWidgets(oldPlace(all), appContext);
      const newBoxes = (all: readonly AnchoredBox[]) => explainWidgets(newPlace(all), appContext);
      const oldMarkers = (all: readonly Draft[]) => sideMarkers(all, "LEFT", oldText);
      const newMarkers = (all: readonly Draft[]) => sideMarkers(all, "RIGHT", newText);
      const oldMoves = (moves: FileMoves) => moveHeaders(moves.old, "old", oldText, shown.hunks, moveActions);
      const newMoves = (moves: FileMoves) => moveHeaders(moves.new, "new", newText, shown.hunks, moveActions);
      const wrap = wrapSplit(oldText, newText);
      const split = gitSplitView({
        old: shown.old,
        new: shown.new,
        hunks: shown.hunks,
        extensions: [basics, jumpLine, wrapped(wrap), levelSplit(oldText, newText, shown.hunks)],
        oldExtensions: [threadsAt(oldPlace), comments(oldPlace), draftMarkers.of(oldMarkers(fileDrafts.value)), movedBlocks.of(oldMoves(fileMoves.value)), explainBoxes.of(oldBoxes(fileBoxes.value))],
        newExtensions: [threadsAt(newPlace), comments(newPlace), draftMarkers.of(newMarkers(fileDrafts.value)), movedBlocks.of(newMoves(fileMoves.value)), explainBoxes.of(newBoxes(fileBoxes.value))],
        parent,
        collapse,
      });
      editor = split;
      shownViews = [
        { view: split.a, place: oldPlace, markers: oldMarkers, moves: oldMoves, boxes: oldBoxes, wrap, side: "old" },
        { view: split.b, place: newPlace, markers: newMarkers, moves: newMoves, boxes: newBoxes, wrap, side: "new" },
      ];
      unfoldCards();
      goToJump();
      return;
    }
    const boxes = (all: readonly AnchoredBox[]) => explainWidgets(placeUnified(all, oldText, newText, shown.hunks), appContext);
    const exact = exactHunks.value;
    const place = <T extends OnLine>(all: readonly T[]) => placeUnified(all, oldText, newText, shown.hunks, exact);
    const markers = (all: readonly Draft[]) => unifiedMarkers(all, newText, shown.hunks, exact);
    // A header where a block arrived goes after any deleted lines and threads at the same place.
    const moves = (all: FileMoves) => [moveHeaders(all.new, "new", newText, shown.hunks, moveActions, -0.25), movedAway(all.old, oldText, newText, shown.hunks, moveActions)];
    const drawn = drawnOld(fileMoves.value.old, oldText, shown.hunks);
    const extensions = [basics, jumpLine, wrapped(wrapUnified), gitDiffView(shown.old, shown.hunks, { collapse, drawn }), threadsAt(place), comments(place), draftMarkers.of(markers(fileDrafts.value)), movedBlocks.of(moves(fileMoves.value)), explainBoxes.of(boxes(fileBoxes.value))];
    const unified = new EditorView({ parent, state: EditorState.create({ doc: shown.new, extensions }) });
    editor = unified;
    shownViews = [{ view: unified, place, markers, moves, boxes, wrap: wrapUnified }];
    unfoldCards();
    goToJump();
  },
  { flush: "post" },
);

/** `placed` threads as they're drawn in an editor. */
function drawnThreads(placed: readonly Placed<ReviewThread>[]): Extension {
  return threadWidgets(placed, review.replyToThread, threadsMisplaced.value);
}

/** The comment at the top that `is` finds. */
function topElement(is: (comment: DiffComment) => boolean): Element | undefined {
  return top.value?.children[topComments.value.findIndex(is)];
}

/** The box last scrolled to. */
let revealed: CommentTarget | null = null;

/** Scrolls to the comment box if it was just opened or moved, and only as far as shows it. */
function revealBox() {
  const at = target.value;
  if (!at || at === revealed) return;
  const box = topElement(({ shows }) => shows === at) ?? widgetElement(at);
  // A range's last line can be too far from the line just clicked to be drawn.
  const found = box ? null : placed(({ shows }) => shows === at);
  // One at the top isn't in the page until it's rendered.
  if (!box && !found) return;
  revealed = at;
  letPlaceGo();
  box?.scrollIntoView({ block: "nearest" });
  if (found) landOnWidget(found.view, at, found.at, editors());
}

// Opening the box, saving or dropping a draft, or posting a comment changes the diff without remaking the editor,
// which would lose its scroll. So do the threads when they arrive, as a card holds the reply being written in it.
watch([inlineComments, inlineThreads], ([shown, shownInline]) => {
  const change = () => {
    for (const { view, place, markers } of shownViews) {
      view.dispatch({ effects: [threadBlocks.reconfigure(drawnThreads(place(shownInline))), commentBlocks.reconfigure(commentWidgets(place(shown), appContext)), draftMarkers.reconfigure(markers(fileDrafts.value))] });
    }
    unfoldCards();
  };
  keepPlace(editors(), change, revealBox);
});
// A box at the top isn't in the editor. One that is waits for the editor to settle, which would undo the scroll.
function revealTopBox() {
  if (topElement(({ shows }) => shows === target.value)) revealBox();
}
watch(topComments, revealTopBox, { flush: "post" });
onMounted(revealTopBox);

/** The inline comment that `is` finds, by the editor it's in and its place there. */
function placed(is: (comment: DiffComment) => boolean) {
  for (const { view, place } of shownViews) {
    const [found] = place(inlineComments.value.filter(is));
    if (found) return { view, at: found.at, shows: found.item.shows };
  }
  return null;
}

/** Opens the folds that hide review threads, or text being written, which a new editor folds again. */
function unfoldCards() {
  const unsaved = inlineComments.value.filter(({ draft }) => draft === null || review.edits.has(draft));
  for (const { view, place } of shownViews) {
    for (const { at } of place<OnLine>([...inlineThreads.value, ...unsaved])) unfoldAt(view, at, editors());
  }
}

// Moves found after the diff is shown add their headers to it, and collapsing one hides its lines, also without
// remaking the editor. A thread that arrives keeps an exact move expanded.
watch([fileMoves, collapsedEnds, askedLines, commentedLines, threads], ([shownMoves]) => {
  for (const { view, moves } of shownViews) view.dispatch({ effects: movedBlocks.reconfigure(moves(shownMoves)) });
});

// Nor does asking about a line.
watch(fileBoxes, (shownBoxes) => {
  for (const { view, boxes } of shownViews) view.dispatch({ effects: explainBoxes.reconfigure(boxes(shownBoxes)) });
});

// Wrapping doesn't remake the editor either, so what's expanded stays expanded.
watch(wrapLines, (on) => {
  keepPlace(editors(), () => {
    for (const { view, wrap } of shownViews) view.dispatch({ effects: [lineWrapping.reconfigure(on ? wrap : []), clearSpacers] });
  });
});

// Hiding or showing the panel changes the diff's width, so what's above the code being read, such as
// comments, can take more or fewer rows. This runs just before the page changes.
watch(() => shell.reviewPanelOpen, () => keepPlace(editors(), () => {}));

/** Where the diff last went, and in which editors. */
let landed: { to: typeof jump.value; views: typeof shownViews } | null = null;

/** Goes to the pending comment or the end of a move that was asked for, if its file is the one shown. Otherwise the editor made for that file does. */
function goToJump() {
  const to = jump.value;
  const shown = diff.value;
  if (!to || to.file !== currentFile.value) return;
  letPlaceGo();
  const isWanted = ({ draft }: DiffComment) => "draft" in to && draft === to.draft;
  const card = topElement(isWanted);
  if (card) {
    card.scrollIntoView({ block: "nearest" });
    return review.jumpDone();
  }
  // A new editor lands again, but one that has landed keeps its scroll from then on.
  if (shown?.kind !== "text" || (landed?.to === to && landed.views === shownViews)) return;
  landed = { to, views: shownViews };
  const [only] = shownViews;
  if ("draft" in to) {
    const found = placed(isWanted);
    if (!found) return;
    landOnWidget(found.view, found.shows, found.at, editors());
  } else if (shownViews.length === 1) {
    landUnified(only.view, to.side, to.line, fileMoves.value.old, sideText(shown.old), shown.hunks);
  } else {
    const landing = shownViews.find(({ side }) => side === to.side);
    if (!landing) return;
    landOnLine(landing.view, to.line, editors());
  }
  // The threads move the lines when they arrive, and it has to land again.
  if (threads.value || threadsError.value) review.jumpDone();
}
watch(threads, () => {
  landed = null;
  goToJump();
}, { flush: "post" });
// After the editor's own watcher, so a jump to another file doesn't land in the old one's editor.
watch([jump, topComments], goToJump, { flush: "post" });
onMounted(goToJump);

onBeforeUnmount(() => editor?.destroy());

/** How many lines `doc` has, not counting the empty one after a final newline. */
function lineCount(doc: string): number {
  if (doc === "") return 0;
  return sideText(doc).lines - (doc.endsWith("\n") ? 1 : 0);
}

/**
 * A click on a line number starts a comment on that line, on the old side in
 * the split view's left editor and the new side elsewhere. A shift-click on
 * the same side extends it to a range. Lines GitHub won't take still open the
 * box, which explains and offers a file comment.
 */
function onMousedown(event: MouseEvent) {
  const number = event.target instanceof Element ? event.target.closest(".cm-lineNumbers .cm-gutterElement") : null;
  const file = currentFile.value;
  const shown = diff.value;
  if (!number || !file || shown?.kind !== "text") return;
  const line = Number(number.textContent);
  if (!Number.isInteger(line) || line < 1) return;
  event.preventDefault();
  const side: CommentSide = number.closest(".cm-merge-a") ? "LEFT" : "RIGHT";
  const from = event.shiftKey && rangeStart?.path === file.path && rangeStart.side === side ? rangeStart.line : line;
  if (!event.shiftKey) rangeStart = { path: file.path, side, line };
  const [start, end] = [Math.min(from, line), Math.max(from, line)];
  const counts = { old: lineCount(shown.old), new: lineCount(shown.new) };
  const refusal = lineCommentRefusal(shown.hunks, counts, side, start, end);
  review.startComment({
    path: file.path,
    anchor: { kind: "lines", side, start, end },
    refusal,
    // A suggestion replaces lines in the head, so only the new side gets one.
    suggestionLines: side === "RIGHT" && !refusal ? linesOf(shown.new, start, end) : null,
  });
}

/**
 * Ticks or unticks `file`, then shows the saved state of the file now shown:
 * a failed save leaves the box as it was, and a tick moves on to the next file.
 */
async function toggleViewed(file: ChangedFile, event: Event) {
  const box = event.target as HTMLInputElement;
  await review.toggleViewed(file);
  const shown = currentFile.value;
  box.checked = shown !== null && review.stateOf(shown) === "viewed";
}

/** Why a file on both sides shows no hunks: the same blob, or only whitespace that's ignored changed. */
function unchangedNote(file: ChangedFile): string {
  return file.old_blob === file.new_blob ? "Contents unchanged." : "Whitespace changes only.";
}

function mebibytes(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

/** A changed file with a blob on neither side: the core lists a submodule's commits that way. */
function isSubmodule(file: ChangedFile): boolean {
  return file.old_blob === null && file.new_blob === null;
}
</script>

<template>
  <div
    data-testid="diff-viewer"
    class="text-sm"
  >
    <div
      v-if="currentFile"
      class="mb-2 flex flex-wrap items-center gap-x-4 gap-y-2 whitespace-nowrap"
    >
      <template v-if="!isSubmodule(currentFile)">
        <fieldset class="flex w-fit rounded-lg border p-0.5 text-xs">
          <legend class="sr-only">
            Layout
          </legend>
          <label
            v-for="option in layouts"
            :key="option.value"
            class="cursor-pointer rounded-md px-2 py-0.5 has-checked:bg-accent has-checked:font-medium has-focus-visible:ring-2 has-focus-visible:ring-ring"
          >
            <input
              type="radio"
              name="diff-layout"
              class="sr-only"
              :value="option.value"
              :checked="layout === option.value"
              @change="view.setLayout(option.value)"
            >
            {{ option.label }}
          </label>
        </fieldset>
        <fieldset class="flex w-fit rounded-lg border p-0.5 text-xs">
          <legend class="sr-only">
            Unchanged lines
          </legend>
          <label
            v-for="option in unchangedLineOptions"
            :key="option.label"
            class="cursor-pointer rounded-md px-2 py-0.5 has-checked:bg-accent has-checked:font-medium has-focus-visible:ring-2 has-focus-visible:ring-ring"
          >
            <input
              type="radio"
              name="diff-unchanged-lines"
              class="sr-only"
              :value="option.collapse ? 'collapsed' : 'full'"
              :checked="collapseUnchanged === option.collapse"
              @change="view.setCollapseUnchanged(option.collapse)"
            >
            {{ option.label }}
          </label>
        </fieldset>
        <label class="flex cursor-pointer items-center gap-1.5 text-xs">
          <input
            type="checkbox"
            :checked="ignoreWhitespace"
            @change="view.setIgnoreWhitespace(($event.target as HTMLInputElement).checked)"
          >
          Ignore whitespace
        </label>
        <label class="flex cursor-pointer items-center gap-1.5 text-xs">
          <input
            type="checkbox"
            data-testid="diff-wrap-lines"
            :checked="wrapLines"
            @change="view.setWrapLines(($event.target as HTMLInputElement).checked)"
          >
          Wrap lines
        </label>
      </template>
      <label class="ml-auto flex cursor-pointer items-center gap-1.5 text-xs">
        <input
          type="checkbox"
          data-testid="diff-viewed"
          :checked="review.stateOf(currentFile) === 'viewed'"
          @change="toggleViewed(currentFile, $event)"
        >
        Viewed
      </label>
    </div>
    <p
      v-if="threadsMisplaced && shownThreads.inline.length"
      data-testid="threads-behind"
      class="mb-2 text-amber-700 dark:text-amber-400"
    >
      The PR is at {{ threadsHead?.slice(0, 7) }}, but its worktree is at {{ range?.head_sha.slice(0, 7) }}, so review threads here may be on the wrong lines. Open the PR again to update it.
    </p>
    <div
      v-if="shownThreads.onFile.length || unplaced.length"
      data-testid="file-threads"
      class="mb-2 space-y-2"
    >
      <ReviewThreadCard
        v-for="(thread, i) in shownThreads.onFile"
        :key="`file-${i}`"
        :thread="thread"
        :reply="review.replyToThread"
      />
      <ReviewThreadCard
        v-for="(thread, i) in unplaced"
        :key="`line-${i}`"
        :thread="thread"
        :reply="review.replyToThread"
        :may-be-misplaced="threadsMisplaced"
        with-line
      />
    </div>
    <div
      v-if="topComments.length"
      ref="top"
      data-testid="file-comments"
      class="mb-2 max-w-3xl space-y-2"
    >
      <component
        :is="comment.component"
        v-for="comment in topComments"
        :key="comment.draft ?? 'new'"
        v-bind="comment.props"
        class="scroll-my-4"
      />
    </div>
    <p
      v-if="!currentFile"
      class="text-muted-foreground"
    >
      Select a file to see its changes.
    </p>
    <p
      v-else-if="isSubmodule(currentFile)"
      class="text-muted-foreground"
    >
      Submodule change not shown.
    </p>
    <div
      v-else-if="error"
      class="space-y-2"
    >
      <p
        role="alert"
        class="break-words text-destructive"
      >
        {{ error }}
      </p>
      <Button
        variant="outline"
        size="xs"
        @click="load()"
      >
        Retry
      </Button>
    </div>
    <p
      v-else-if="!diff"
      class="text-muted-foreground"
    >
      Loading…
    </p>
    <p
      v-else-if="diff.kind === 'binary'"
      class="text-muted-foreground"
    >
      Binary file not shown.
    </p>
    <p
      v-else-if="diff.kind === 'too_large'"
      class="text-muted-foreground"
    >
      Too large to show ({{ mebibytes(diff.bytes) }}).
    </p>
    <template v-else>
      <p
        v-if="diff.hunks.length === 0 && currentFile.old_blob && currentFile.new_blob"
        data-testid="diff-note"
        class="mb-2 text-muted-foreground"
      >
        {{ unchangedNote(currentFile) }}
      </p>
      <p
        v-if="movesError"
        data-testid="moves-error"
        class="mb-2 break-words text-muted-foreground"
      >
        Couldn't look for moved code. {{ movesError }}
      </p>
      <p
        v-if="highlighting.tooLarge"
        data-testid="highlight-note"
        class="mb-2 text-muted-foreground"
      >
        Too large to highlight, so shown as plain text.
      </p>
      <ExplainOverlay
        :hunks="diff.hunks"
        :editors="() => shownViews"
        @explain="(hunk, at) => currentFile && explain.pick(currentFile, hunk, at)"
      >
        <div
          ref="host"
          class="overflow-hidden rounded-md border font-mono text-xs [&_.cm-lineNumbers_.cm-gutterElement]:cursor-pointer"
          @mousedown="onMousedown"
        />
      </ExplainOverlay>
    </template>
  </div>
</template>
