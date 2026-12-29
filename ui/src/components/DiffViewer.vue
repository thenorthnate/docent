<script setup lang="ts">
import { computed, getCurrentInstance, onBeforeUnmount, ref, shallowRef, useTemplateRef, watch } from "vue";
import { storeToRefs } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import ExplainOverlay from "@/components/ExplainOverlay.vue";
import ReviewThreadCard from "@/components/ReviewThreadCard.vue";
import { Button } from "@/components/ui/button";
import { lineCommentRefusal } from "@/lib/commentable";
import { linesOf } from "@/lib/suggestion";
import { draftMarkers, sideMarkers, unifiedMarkers } from "@/lib/draftGutter";
import { gitDiffView, gitSplitView } from "@/lib/gitChunks";
import { type DiffHighlighting, diffHighlighting, PLAIN } from "@/lib/highlight";
import { type AnchoredBox, anchored, explainBoxes, explainWidgets } from "@/lib/explainWidgets";
import { messageOf } from "@/lib/ipc";
import { jumpLine, landOnLine, type MoveActions, movedBlocks, moveHeaders } from "@/lib/moveHeaders";
import { drawnOld, landUnified, movedAway } from "@/lib/movedAway";
import { hasLine, placeOnSide, placeUnified, sideText, threadWidgets } from "@/lib/threadWidgets";
import { widgetElement } from "@/lib/vueWidget";
import { keepPlace, lineWrapping, wrapSplit, wrapUnified } from "@/lib/wrapLines";
import type { ChangedFile, CommentSide, Draft, FileDiff, MovedBlock, MoveSide } from "@/lib/review";
import { type DiffLayout, useDiffViewStore } from "@/stores/diffView";
import { useExplainStore } from "@/stores/explain";
import { useReviewStore } from "@/stores/review";

const review = useReviewStore();
const explain = useExplainStore();
const { range, currentFile, movesError, collapsedEnds, askedLines, jump, threads, drafts } = storeToRefs(review);
/** What the boxes under lines need to use the app's stores and router. */
const { appContext } = getCurrentInstance()!;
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
/** The shown file's threads: on the whole file, and under their lines. */
const shownThreads = computed(() => (currentFile.value ? review.threadsIn(currentFile.value) : { onFile: [], inline: [] }));

/**
 * Line threads that can't go under their line, so they're listed at the top
 * with it: the file's diff isn't shown as text, or the line isn't in it.
 */
const unplaced = computed(() => {
  const { inline } = shownThreads.value;
  const file = currentFile.value;
  if (file && isSubmodule(file)) return inline;
  const shown = diff.value;
  if (!shown) return [];
  if (shown.kind !== "text") return inline;
  const lines = { left: sideText(shown.old).lines, right: sideText(shown.new).lines };
  return inline.filter((thread) => !hasLine(lines[thread.side], thread.line ?? 0));
});
/** The shown diff's highlighting, set with it. */
const highlighting = shallowRef<DiffHighlighting>(PLAIN);
const error = ref<string | null>(null);
const host = useTemplateRef<HTMLElement>("host");
/** The unified view's editor, or the split view's pair. */
let editor: { destroy(): void } | null = null;
/** The line last clicked without shift, which a shift-click extends into a range. */
let rangeStart: { path: string; side: CommentSide; line: number } | null = null;
/** The shown file's moved blocks, by the side their ends are on. */
type FileMoves = { old: readonly MovedBlock[]; new: readonly MovedBlock[] };

/**
 * Each editor showing the diff, how its draft markers, moved blocks and
 * Explain boxes are drawn and its lines wrapped, and in the split view the
 * side it shows.
 */
let shownViews: { view: EditorView; markers: (drafts: readonly Draft[]) => Extension; moves: (moves: FileMoves) => Extension; boxes: (boxes: readonly AnchoredBox[]) => Extension; wrap: Extension; side?: MoveSide }[] = [];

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
    const options = { ignore_whitespace: ignoreWhitespace.value };
    const found = await invoke<FileDiff>("file_diff", { range: range.value, blobs, options });
    // The grammar loads before the diff shows, so the editor is made once, highlighted.
    const highlightingFound = found.kind === "text" ? await diffHighlighting(file.path, found.old, found.new) : PLAIN;
    if (id !== latest) return;
    highlighting.value = highlightingFound;
    diff.value = found;
  } catch (err) {
    if (id === latest) error.value = messageOf(err);
  }
}

// Ignoring whitespace changes git's hunks, so the core is asked again.
watch([currentFile, ignoreWhitespace], load, { immediate: true });

// The editor is made once its element is in the page, and remade for each
// diff, layout and collapse choice, and when the threads arrive.
watch(
  [diff, host, layout, collapseUnchanged, threads, unifiedMoves],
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
    const inline = shownThreads.value.inline;
    const oldText = sideText(shown.old);
    const newText = sideText(shown.new);
    if (shape === "split") {
      const onSide = (side: string) => inline.filter((thread) => thread.side === side);
      const oldBoxes = (all: readonly AnchoredBox[]) => explainWidgets(placeOnSide(all.filter(({ side }) => side === "left"), oldText), appContext);
      const newBoxes = (all: readonly AnchoredBox[]) => explainWidgets(placeOnSide(all.filter(({ side }) => side === "right"), newText), appContext);
      const oldMarkers = (all: readonly Draft[]) => sideMarkers(all, "LEFT", oldText);
      const newMarkers = (all: readonly Draft[]) => sideMarkers(all, "RIGHT", newText);
      const oldMoves = (moves: FileMoves) => moveHeaders(moves.old, "old", oldText, shown.hunks, moveActions);
      const newMoves = (moves: FileMoves) => moveHeaders(moves.new, "new", newText, shown.hunks, moveActions);
      const wrap = wrapSplit(oldText, newText, shown.hunks);
      const split = gitSplitView({
        old: shown.old,
        new: shown.new,
        hunks: shown.hunks,
        extensions: [basics, jumpLine, wrapped(wrap)],
        oldExtensions: [threadWidgets(placeOnSide(onSide("left"), oldText), review.replyToThread), draftMarkers.of(oldMarkers(fileDrafts.value)), movedBlocks.of(oldMoves(fileMoves.value)), explainBoxes.of(oldBoxes(fileBoxes.value))],
        newExtensions: [threadWidgets(placeOnSide(onSide("right"), newText), review.replyToThread), draftMarkers.of(newMarkers(fileDrafts.value)), movedBlocks.of(newMoves(fileMoves.value)), explainBoxes.of(newBoxes(fileBoxes.value))],
        parent,
        collapse,
      });
      editor = split;
      shownViews = [
        { view: split.a, markers: oldMarkers, moves: oldMoves, boxes: oldBoxes, wrap, side: "old" },
        { view: split.b, markers: newMarkers, moves: newMoves, boxes: newBoxes, wrap, side: "new" },
      ];
      goToJump();
      return;
    }
    const threadsShown = threadWidgets(placeUnified(inline, oldText, newText, shown.hunks), review.replyToThread);
    const boxes = (all: readonly AnchoredBox[]) => explainWidgets(placeUnified(all, oldText, newText, shown.hunks), appContext);
    const markers = (all: readonly Draft[]) => unifiedMarkers(all, newText, shown.hunks);
    // A header where a block arrived goes after any deleted lines and threads at the same place.
    const moves = (all: FileMoves) => [moveHeaders(all.new, "new", newText, shown.hunks, moveActions, -0.25), movedAway(all.old, oldText, newText, shown.hunks, moveActions)];
    const drawn = drawnOld(fileMoves.value.old, oldText, shown.hunks);
    const extensions = [basics, jumpLine, wrapped(wrapUnified), gitDiffView(shown.old, shown.hunks, { collapse, drawn }), threadsShown, draftMarkers.of(markers(fileDrafts.value)), movedBlocks.of(moves(fileMoves.value)), explainBoxes.of(boxes(fileBoxes.value))];
    const unified = new EditorView({ parent, state: EditorState.create({ doc: shown.new, extensions }) });
    editor = unified;
    shownViews = [{ view: unified, markers, moves, boxes, wrap: wrapUnified }];
    goToJump();
  },
  { flush: "post" },
);

// Saving or dropping a draft moves the markers without remaking the editor, which would lose its scroll.
watch(fileDrafts, (shownDrafts) => {
  for (const { view, markers } of shownViews) view.dispatch({ effects: draftMarkers.reconfigure(markers(shownDrafts)) });
});

// Moves found after the diff is shown add their headers to it, and collapsing one hides its lines, also without remaking the editor.
watch([fileMoves, collapsedEnds, askedLines], ([shownMoves]) => {
  for (const { view, moves } of shownViews) view.dispatch({ effects: movedBlocks.reconfigure(moves(shownMoves)) });
});

// Nor does asking about a line.
watch(fileBoxes, (shownBoxes) => {
  for (const { view, boxes } of shownViews) view.dispatch({ effects: explainBoxes.reconfigure(boxes(shownBoxes)) });
});

// Wrapping doesn't remake the editor either, so what's expanded stays expanded.
watch(wrapLines, (on) => {
  keepPlace(shownViews.map(({ view }) => view), () => {
    for (const { view, wrap } of shownViews) view.dispatch({ effects: lineWrapping.reconfigure(on ? wrap : []) });
  });
});

/** Goes to the end of a move that was asked for, if its file is the one shown. Otherwise the editor made for that file does. */
function goToJump() {
  const to = jump.value;
  const shown = diff.value;
  if (!to || shown?.kind !== "text" || to.file !== currentFile.value) return;
  const [only] = shownViews;
  if (shownViews.length === 1) {
    landUnified(only.view, to.side, to.line, fileMoves.value.old, sideText(shown.old), shown.hunks);
  } else {
    const landing = shownViews.find(({ side }) => side === to.side);
    if (!landing) return;
    landOnLine(landing.view, to.line, shownViews.map(({ view }) => view));
  }
  // The threads remake the editor when they arrive, and the new one has to land again.
  if (threads.value) review.jumpDone();
}
// After the editor's own watcher, so a jump to another file doesn't land in the old one's editor.
watch(jump, goToJump, { flush: "post" });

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
        with-line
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
