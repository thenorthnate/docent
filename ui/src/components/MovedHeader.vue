<script setup lang="ts">
import { computed } from "vue";
import type { MovedBlock, MoveSide } from "@/lib/review";

/** The header above one end of a moved block. Paths came from the PR, so they're shown as text only. */
const { move, side, onJump } = defineProps<{
  move: MovedBlock;
  /** The end this header is above. */
  side: MoveSide;
  onJump: (move: MovedBlock, side: MoveSide) => void;
}>();

const changed = computed(() => move.kind === "with_changes");
const other = computed(() => (side === "new" ? move.old : move.new));
const label = computed(() => `${changed.value ? "Moved with changes" : "Moved"} ${side === "new" ? "from" : "to"}`);
</script>

<template>
  <button
    type="button"
    data-testid="move-jump"
    class="block max-w-full cursor-pointer truncate hover:underline"
    title="Jump to the other end"
    @click="onJump(move, side === 'new' ? 'old' : 'new')"
  >
    {{ label }} <span class="font-medium">{{ other.path }}:{{ other.start }}</span>
  </button>
</template>
