<script setup lang="ts">
import { computed, nextTick, useTemplateRef } from "vue";
import { storeToRefs } from "pinia";
import MarkdownView from "@/components/MarkdownView.vue";
import { Button } from "@/components/ui/button";
import type { LineCommentRefusal } from "@/lib/commentable";
import { linesOfAnchor, placeOfAnchor } from "@/lib/review";
import { insertBlock, suggestionBlock } from "@/lib/suggestion";
import { useTextFocus } from "@/lib/textFocus";
import { type CommentTarget, useReviewStore } from "@/stores/review";

/**
 * The box a new comment is written in, under its last line in the diff or at
 * the top of its file (PLAN §5.8). Its text is in the store, as the diff
 * remakes the box.
 */
const { target } = defineProps<{ target: CommentTarget }>();

const review = useReviewStore();
const { comment, currentFile } = storeToRefs(review);

const REFUSALS: Record<LineCommentRefusal, string> = {
  outside_hunk: "GitHub only takes line comments on changed lines and the 3 lines around them.",
  across_hunks: "GitHub only takes a range comment within one hunk.",
};

const TABS = [
  { id: "write", label: "Write", previewing: false },
  { id: "preview", label: "Preview", previewing: true },
];

const textarea = useTemplateRef<HTMLTextAreaElement>("textarea");
useTextFocus(textarea, () => comment.value);

/** The comment moved away from the lines its suggestion block holds, so posting it would overwrite other lines. */
const suggestionMoved = computed(() => {
  const { suggestedAt: at = null, body = "" } = comment.value ?? {};
  return at !== null && placeOfAnchor(target.path, target.anchor) !== at && /`{3,}suggestion/.test(body);
});

/** Puts a `suggestion` block holding the commented lines at the cursor, replacing any selection. */
async function insertSuggestion() {
  const code = target.suggestionLines;
  const box = textarea.value;
  if (code === null || !box || !comment.value) return;
  const inserted = insertBlock(comment.value.body, box.selectionStart, box.selectionEnd, suggestionBlock(code));
  comment.value.body = inserted.text;
  comment.value.suggestedAt = placeOfAnchor(target.path, target.anchor);
  await nextTick();
  box.focus();
  box.setSelectionRange(inserted.cursor, inserted.cursor);
}
</script>

<template>
  <section
    v-if="comment"
    data-testid="comment-box"
    aria-label="New comment"
    class="space-y-2 rounded-md border bg-background p-2 font-sans text-sm"
  >
    <p class="text-xs text-muted-foreground first-letter:uppercase">
      {{ linesOfAnchor(target.anchor) }}
    </p>
    <template v-if="target.refusal">
      <p>{{ REFUSALS[target.refusal] }} Comment on the whole file instead?</p>
      <p
        v-if="comment.error"
        role="alert"
        class="break-words text-destructive"
      >
        {{ comment.error }}
      </p>
      <div class="flex gap-2">
        <Button
          size="xs"
          data-testid="comment-on-file"
          @click="currentFile && review.commentOnFile(currentFile)"
        >
          Comment on file
        </Button>
        <Button
          variant="ghost"
          size="xs"
          :disabled="comment.saving"
          @click="review.cancelComment()"
        >
          Cancel
        </Button>
      </div>
    </template>
    <form
      v-else
      class="space-y-2"
      @submit.prevent="review.saveComment()"
    >
      <div
        role="tablist"
        class="flex gap-1"
      >
        <Button
          v-for="tab in TABS"
          :key="tab.id"
          type="button"
          role="tab"
          size="xs"
          :data-testid="`comment-${tab.id}-tab`"
          :variant="comment.previewing === tab.previewing ? 'secondary' : 'ghost'"
          :aria-selected="comment.previewing === tab.previewing"
          @click="comment.previewing = tab.previewing"
        >
          {{ tab.label }}
        </Button>
      </div>
      <div
        v-if="comment.previewing"
        data-testid="comment-preview"
        class="min-h-24 rounded-md border px-2 py-1"
      >
        <MarkdownView
          v-if="comment.body.trim()"
          :source="comment.body"
        />
        <p
          v-else
          class="text-muted-foreground"
        >
          Nothing to preview.
        </p>
      </div>
      <textarea
        v-else
        ref="textarea"
        v-model="comment.body"
        aria-label="Comment"
        rows="4"
        :readonly="comment.saving"
        class="block w-full rounded-md border bg-background px-2 py-1 font-sans text-sm"
        placeholder="Leave a comment"
      />
      <p
        v-if="suggestionMoved"
        role="alert"
        data-testid="suggestion-moved"
        class="text-xs text-amber-600 dark:text-amber-400"
      >
        The suggestion was written for {{ comment.suggestedAt }}. Applied here, it would replace these lines instead.
      </p>
      <p
        v-if="comment.error"
        role="alert"
        class="break-words text-destructive"
      >
        {{ comment.error }}
      </p>
      <div class="flex flex-wrap gap-2">
        <Button
          v-if="target.suggestionLines !== null && !comment.previewing"
          type="button"
          variant="outline"
          size="xs"
          data-testid="insert-suggestion"
          :disabled="comment.saving"
          title="Suggest a change to these lines, which the author can apply on GitHub"
          @click="insertSuggestion"
        >
          Insert suggestion
        </Button>
        <Button
          type="submit"
          size="xs"
          :disabled="comment.saving || !comment.body.trim()"
        >
          Add to review
        </Button>
        <Button
          type="button"
          variant="outline"
          size="xs"
          data-testid="comment-now"
          title="Post this comment right away, without the rest of your review"
          :disabled="comment.saving || !comment.body.trim()"
          @click="review.postComment()"
        >
          Comment now
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="xs"
          :disabled="comment.saving"
          @click="review.cancelComment()"
        >
          Cancel
        </Button>
      </div>
    </form>
  </section>
</template>
