<script setup lang="ts">
import { computed, onMounted, ref, shallowRef } from "vue";
import { ChevronDown, ChevronRight } from "@lucide/vue";
import { type InnerDiff, innerDiff } from "@/lib/innerDiff";
import { messageOf } from "@/lib/ipc";
import type { MovedBlock, MoveSide } from "@/lib/review";

/**
 * The header above one end of a moved block, with an arrow that collapses and
 * expands the block. Where a block that changed on the way arrived, it also
 * shows what changed. Paths and lines came from the PR, so they're shown as
 * text only.
 */
const { move, side, lines, newText, readOld, isCollapsed, onToggle, onJump } = defineProps<{
  move: MovedBlock;
  /** The end this header is above. */
  side: MoveSide;
  /** How many lines collapsing hides. */
  lines: number;
  /** The new side of the file the block arrived in. Read only for the new end. */
  newText: string;
  /** Reads the old side of the file at a path. */
  readOld: (path: string) => Promise<string>;
  /** Read here rather than passed as a value, so the header follows it without being remade. */
  isCollapsed: (move: MovedBlock, side: MoveSide) => boolean;
  onToggle: (move: MovedBlock, side: MoveSide) => void;
  onJump: (move: MovedBlock, side: MoveSide) => void;
}>();

const collapsed = computed(() => isCollapsed(move, side));
const toggleLabel = computed(() => `${collapsed.value ? "Show" : "Hide"} ${lines} moved ${lines === 1 ? "line" : "lines"}`);

const changed = computed(() => move.kind === "with_changes");
const other = computed(() => (side === "new" ? move.old : move.new));
const label = computed(() => `${changed.value ? "Moved with changes" : "Moved"} ${side === "new" ? "from" : "to"}`);

/** What changed; `null` until the other end is read, and where it isn't shown. */
const changes = shallowRef<InnerDiff | null>(null);
const error = ref<string | null>(null);

/** Each edit's lines, removed then added. */
const rows = computed(() =>
  (changes.value?.edits ?? []).flatMap(({ removed, added }) => [
    ...removed.map((line) => ({ ...line, sign: "−", tone: "bg-red-500/15" })),
    ...added.map((line) => ({ ...line, sign: "+", tone: "bg-emerald-500/15" })),
  ]),
);

onMounted(async () => {
  if (side !== "new" || !changed.value) return;
  try {
    changes.value = innerDiff({ ...move.old, text: await readOld(move.old.path) }, { ...move.new, text: newText });
  } catch (err) {
    error.value = messageOf(err);
  }
});
</script>

<template>
  <div class="flex items-center gap-1">
    <button
      type="button"
      data-testid="move-toggle"
      class="shrink-0 cursor-pointer rounded hover:bg-accent"
      :aria-expanded="!collapsed"
      :aria-label="toggleLabel"
      :title="toggleLabel"
      @click="onToggle(move, side)"
    >
      <component
        :is="collapsed ? ChevronRight : ChevronDown"
        class="size-3.5"
        aria-hidden="true"
      />
    </button>
    <button
      type="button"
      data-testid="move-jump"
      class="min-w-0 cursor-pointer truncate hover:underline"
      title="Jump to the other end"
      @click="onJump(move, side === 'new' ? 'old' : 'new')"
    >
      {{ label }} <span class="font-medium">{{ other.path }}:{{ other.start }}</span>
    </button>
  </div>
  <div
    v-if="changes || error"
    data-testid="move-diff"
    class="mt-1 text-foreground"
  >
    <p v-if="error">
      Couldn't show what changed. {{ error }}
    </p>
    <template v-else-if="changes">
      <div
        v-if="rows.length"
        class="overflow-x-auto rounded border bg-background"
      >
        <div
          v-for="(row, i) in rows"
          :key="i"
          data-testid="move-diff-line"
          class="flex w-max min-w-full gap-2 px-2 whitespace-pre in-[.cm-lineWrapping]:w-auto in-[.cm-lineWrapping]:whitespace-break-spaces"
          :class="row.tone"
        >
          <span class="min-w-8 shrink-0 text-right text-muted-foreground tabular-nums">{{ row.number }}</span>
          <span class="shrink-0">{{ row.sign }}</span>
          <span>{{ row.text }}</span>
        </div>
      </div>
      <p v-if="changes.whitespace">
        {{ rows.length ? "Whitespace changed on other lines." : "Only whitespace changed." }}
      </p>
    </template>
  </div>
</template>
