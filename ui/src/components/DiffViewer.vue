<script setup lang="ts">
import { onBeforeUnmount, ref, shallowRef, useTemplateRef, watch } from "vue";
import { storeToRefs } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import { EditorState } from "@codemirror/state";
import { EditorView, lineNumbers } from "@codemirror/view";
import { Button } from "@/components/ui/button";
import { gitDiffView, gitSplitView } from "@/lib/gitChunks";
import { type DiffHighlighting, diffHighlighting } from "@/lib/highlight";
import { messageOf } from "@/lib/ipc";
import type { ChangedFile, FileDiff } from "@/lib/review";
import { type DiffLayout, useDiffViewStore } from "@/stores/diffView";
import { useReviewStore } from "@/stores/review";

const review = useReviewStore();
const { range, currentFile } = storeToRefs(review);
const view = useDiffViewStore();
const { layout, ignoreWhitespace } = storeToRefs(view);

const layouts: { value: DiffLayout; label: string }[] = [
  { value: "unified", label: "Unified" },
  { value: "split", label: "Split" },
];

const diff = shallowRef<FileDiff | null>(null);
/** The shown diff's highlighting, set with it. */
let highlighting: DiffHighlighting = { extension: [], tooLarge: false };
const tooLargeToHighlight = ref(false);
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
    const shading = found.kind === "text" ? await diffHighlighting(file.path, found.old, found.new) : { extension: [], tooLarge: false };
    if (id !== latest) return;
    highlighting = shading;
    tooLargeToHighlight.value = shading.tooLarge;
    diff.value = found;
  } catch (err) {
    if (id === latest) error.value = messageOf(err);
  }
}

// Ignoring whitespace changes git's hunks, so the core is asked again.
watch([currentFile, ignoreWhitespace], load, { immediate: true });

// The editor is made once its element is in the page, and remade for each diff and layout.
watch(
  [diff, host, layout],
  ([shown, parent, shape]) => {
    editor?.destroy();
    editor = null;
    if (shown?.kind !== "text" || !parent) return;
    const basics = [lineNumbers(), EditorView.editable.of(false), highlighting.extension];
    if (shape === "split") {
      editor = gitSplitView({ old: shown.old, new: shown.new, hunks: shown.hunks, extensions: basics, parent });
      return;
    }
    const extensions = [basics, gitDiffView(shown.old, shown.hunks)];
    editor = new EditorView({ parent, state: EditorState.create({ doc: shown.new, extensions }) });
  },
  { flush: "post" },
);

onBeforeUnmount(() => editor?.destroy());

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
      v-if="currentFile && !isSubmodule(currentFile)"
      class="mb-2 flex items-center gap-4"
    >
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
      <label class="flex cursor-pointer items-center gap-1.5 text-xs">
        <input
          type="checkbox"
          :checked="ignoreWhitespace"
          @change="view.setIgnoreWhitespace(($event.target as HTMLInputElement).checked)"
        >
        Ignore whitespace
      </label>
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
        v-if="tooLargeToHighlight"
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
