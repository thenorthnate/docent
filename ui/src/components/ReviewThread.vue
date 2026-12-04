<script setup lang="ts">
import MarkdownView from "@/components/MarkdownView.vue";
import { formatAge } from "@/lib/age";
import type { ReviewThread } from "@/lib/review";

/** A review thread's comments. A resolved thread starts collapsed. */
defineProps<{ thread: ReviewThread }>();
</script>

<template>
  <details
    data-testid="review-thread"
    class="rounded-md border bg-background font-sans text-sm"
    :open="!thread.resolved"
  >
    <summary class="cursor-pointer px-3 py-1.5 text-muted-foreground select-none">
      <span class="font-medium text-foreground">{{ thread.comments[0].author }}</span>
      <template v-if="thread.comments.length > 1">
        · {{ thread.comments.length }} comments
      </template>
      <span
        v-if="thread.resolved"
        class="ml-2 rounded-full border px-1.5 text-xs"
      >Resolved</span>
    </summary>
    <ol class="divide-y border-t">
      <li
        v-for="(comment, i) in thread.comments"
        :key="i"
        class="space-y-1 px-3 py-2"
      >
        <p class="text-xs text-muted-foreground">
          <span
            data-testid="thread-author"
            class="font-medium text-foreground"
          >{{ comment.author }}</span>
          · <time :datetime="comment.at">{{ formatAge(comment.at) }}</time>
        </p>
        <MarkdownView :source="comment.body" />
      </li>
    </ol>
  </details>
</template>
