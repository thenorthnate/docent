<script setup lang="ts">
import { storeToRefs } from "pinia";
import DraftActions from "@/components/DraftActions.vue";
import { type Draft, placeOfAnchor } from "@/lib/review";
import { useDiffViewStore } from "@/stores/diffView";
import { useReviewStore } from "@/stores/review";

/**
 * The right-hand panel's Your review section (PLAN §5.8): a list of the
 * pending comments, which are shown in full in the diff. Those the diff has no
 * place for can be edited and deleted here.
 */
const review = useReviewStore();
const { drafts, draftsError, files, error } = storeToRefs(review);
const { layout } = storeToRefs(useDiffViewStore());

function firstLine(draft: Draft): string {
  return draft.body.trim().split("\n")[0];
}

/** While the files load, a comment may still turn out to have its place. */
function isOnlyHere(draft: Draft): boolean {
  return draft.stale || ((files.value !== null || error.value !== null) && !review.isInDiff(draft));
}
</script>

<template>
  <section
    data-testid="your-review"
    class="space-y-2"
  >
    <h2 class="font-medium">
      Your review
      <span
        v-if="drafts?.length"
        class="text-muted-foreground tabular-nums"
      >{{ drafts.length }}</span>
    </h2>
    <p class="text-xs text-muted-foreground">
      Click a line number to comment, or shift-click a second for a range.
      <template v-if="layout === 'unified'">
        To comment on a deleted line, switch to Split view.
      </template>
    </p>
    <p
      v-if="draftsError"
      role="alert"
      class="break-words text-destructive"
    >
      {{ draftsError }}
    </p>
    <p
      v-else-if="drafts?.length === 0"
      class="text-muted-foreground"
    >
      No pending comments.
    </p>
    <ol
      v-if="drafts?.length"
      class="space-y-1"
    >
      <li
        v-for="draft in drafts"
        :key="draft.id"
        data-testid="review-entry"
        class="space-y-1 rounded-md border p-2"
      >
        <button
          type="button"
          class="block w-full text-left hover:underline"
          :title="placeOfAnchor(draft.path, draft.anchor)"
          @click="review.showDraft(draft)"
        >
          <span class="flex items-center gap-2">
            <span class="min-w-0 flex-1 truncate font-mono text-xs text-muted-foreground">{{ placeOfAnchor(draft.path, draft.anchor) }}</span>
            <span
              v-if="draft.stale"
              class="shrink-0 rounded-full border border-amber-600 px-1.5 text-xs text-amber-600 dark:border-amber-400 dark:text-amber-400"
              title="Its lines or file changed after you wrote it. Comment again on the new version and delete this one before submitting."
            >Stale</span>
          </span>
          <span class="block truncate">{{ firstLine(draft) }}</span>
        </button>
        <DraftActions
          v-if="isOnlyHere(draft)"
          :draft="draft"
        />
      </li>
    </ol>
  </section>
</template>
