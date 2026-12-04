<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, useTemplateRef, watch } from "vue";
import { storeToRefs } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import { EditorState } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import ReviewThreadCard from "@/components/ReviewThreadCard.vue";
import { Button } from "@/components/ui/button";
import { gitDiffView, gitSplitView } from "@/lib/gitChunks";
import { type DiffHighlighting, diffHighlighting, PLAIN } from "@/lib/highlight";
import { messageOf } from "@/lib/ipc";
import { hasLine, placeOnSide, placeUnified, sideText, threadWidgets } from "@/lib/threadWidgets";
import type { ChangedFile, FileDiff } from "@/lib/review";
import { type DiffLayout, useDiffViewStore } from "@/stores/diffView";
import { useReviewStore } from "@/stores/review";

const review = useReviewStore();
const { range, currentFile, threads } = storeToRefs(review);
const view = useDiffViewStore();
const { layout, ignoreWhitespace, collapseUnchanged } = storeToRefs(view);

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
  [diff, host, layout, collapseUnchanged, threads],
  ([shown, parent, shape, collapse]) => {
    editor?.destroy();
    editor = null;
    if (shown?.kind !== "text" || !parent) return;
    const basics = [lineNumbers(), EditorView.editable.of(false), highlighting.value.extension];
    const inline = shownThreads.value.inline;
    const oldText = sideText(shown.old);
    const newText = sideText(shown.new);
    if (shape === "split") {
      const onSide = (side: string) => inline.filter((thread) => thread.side === side);
      editor = gitSplitView({
        old: shown.old,
        new: shown.new,
        hunks: shown.hunks,
        extensions: basics,
        oldExtensions: threadWidgets(placeOnSide(onSide("left"), oldText)),
        newExtensions: threadWidgets(placeOnSide(onSide("right"), newText)),
        parent,
        collapse,
      });
      return;
    }
    const threadsShown = threadWidgets(placeUnified(inline, oldText, newText, shown.hunks));
    const extensions = [basics, gitDiffView(shown.old, shown.hunks, { collapse }), threadsShown];
    editor = new EditorView({ parent, state: EditorState.create({ doc: shown.new, extensions }) });
  },
  { flush: "post" },
);

onBeforeUnmount(() => editor?.destroy());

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
      class="mb-2 flex items-center gap-4"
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
      />
      <ReviewThreadCard
        v-for="(thread, i) in unplaced"
        :key="`line-${i}`"
        :thread="thread"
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
        v-if="highlighting.tooLarge"
        data-testid="highlight-note"
        class="mb-2 text-muted-foreground"
      >
        Too large to highlight, so shown as plain text.
      </p>
      <div
        ref="host"
        class="overflow-hidden rounded-md border font-mono text-xs"
      />
    </template>
  </div>
</template>
