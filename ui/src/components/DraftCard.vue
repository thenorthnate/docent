<script setup lang="ts">
import DraftActions from "@/components/DraftActions.vue";
import MarkdownView from "@/components/MarkdownView.vue";
import { type Draft, linesOfAnchor } from "@/lib/review";
import { useReviewStore } from "@/stores/review";

/** A pending comment in the diff, under its last line or at the top of its file (PLAN §5.8). */
defineProps<{ draft: Draft }>();
const { edits } = useReviewStore();
</script>

<template>
  <article
    data-testid="draft"
    class="space-y-1 rounded-md border bg-background px-3 py-2 font-sans text-sm"
  >
    <p class="flex items-center gap-2 text-xs text-muted-foreground">
      <span class="rounded-full border border-primary px-1.5 text-primary">Pending</span>
      <span class="first-letter:uppercase">{{ linesOfAnchor(draft.anchor) }}</span>
    </p>
    <MarkdownView
      v-if="!edits.has(draft.id)"
      :source="draft.body"
    />
    <DraftActions :draft="draft" />
  </article>
</template>
