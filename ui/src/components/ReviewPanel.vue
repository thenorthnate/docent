<script setup lang="ts">
import { storeToRefs } from "pinia";
import ReviewThreadCard from "@/components/ReviewThreadCard.vue";
import TrustCard from "@/components/TrustCard.vue";
import YourReview from "@/components/YourReview.vue";
import type { ReviewThread } from "@/lib/review";
import { useReviewStore } from "@/stores/review";

/**
 * The right-hand panel of the review page (PLAN §5.4): Your review, the trust
 * card while the PR is untrusted, then the threads the diff can't show. The
 * agents' tabs join it later.
 */
const review = useReviewStore();
const { outdated, threads, threadsError, threadsTruncated } = storeToRefs(review);
const { replyToThread } = review;

/** How many lines of the diff hunk show, ending at the line the thread was on. */
const CODE_LINES = 4;

/** Where a thread was: its file, and its line in the diff it was written against, on the old side or the new. */
function placeOf(thread: ReviewThread): string {
  if (thread.subject === "file" || thread.original_line === null) return thread.path;
  return `${thread.path}, ${thread.side === "left" ? "old line" : "line"} ${thread.original_line}`;
}

/** The last lines of the thread's diff hunk, without the `@@` header. */
function codeOf(thread: ReviewThread): string {
  const lines = thread.diff_hunk.split("\n").filter((line) => !line.startsWith("@@"));
  return lines.slice(-CODE_LINES).join("\n");
}
</script>

<template>
  <aside
    data-testid="review-panel"
    class="space-y-3 text-sm"
  >
    <YourReview />
    <TrustCard />
    <p
      v-if="threadsError"
      role="alert"
      class="break-words text-destructive"
    >
      {{ threadsError }}
    </p>
    <p
      v-if="threadsTruncated"
      class="text-muted-foreground"
    >
      This PR has more review threads than Docent shows.
    </p>
    <section
      v-if="threads"
      data-testid="outdated"
      class="space-y-2"
    >
      <h2 class="font-medium">
        Outdated
      </h2>
      <p
        v-if="outdated.length === 0"
        class="text-muted-foreground"
      >
        No outdated threads.
      </p>
      <ol
        v-else
        class="space-y-3"
      >
        <li
          v-for="(thread, i) in outdated"
          :key="i"
          data-testid="outdated-thread"
          class="space-y-1"
        >
          <p
            data-testid="outdated-place"
            class="truncate font-mono text-xs text-muted-foreground"
            :title="placeOf(thread)"
          >
            {{ placeOf(thread) }}
          </p>
          <pre
            v-if="codeOf(thread)"
            class="overflow-x-auto rounded-md border bg-muted/40 px-2 py-1 font-mono text-xs"
          >{{ codeOf(thread) }}</pre>
          <ReviewThreadCard
            :thread="thread"
            :reply="replyToThread"
          />
        </li>
      </ol>
    </section>
  </aside>
</template>
