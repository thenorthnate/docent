<script setup lang="ts">
import { computed, ref } from "vue";
import { storeToRefs } from "pinia";
import { ChevronDown } from "@lucide/vue";
import { Button } from "@/components/ui/button";
import { REVIEW_EVENTS, type ReviewEvent } from "@/lib/review";
import { useReviewStore } from "@/stores/review";

/**
 * **Submit review ▾** (PLAN §5.8): sends every pending comment as one review
 * with a verdict and an optional summary. Disabled while any comment is stale.
 */
const review = useReviewStore();
const { range, drafts, hasStale, submitting, submitError } = storeToRefs(review);

const open = ref(false);
const event = ref<ReviewEvent>("comment");
const summary = ref("");

const disabledReason = computed(() => {
  if (hasStale.value) return "Some comments are stale. Place them again or drop them to submit.";
  if (!range.value || drafts.value === null) return "Loading the review…";
  return null;
});

/** Where to finish a pending review started on the web. */
const pullUrl = computed(() => {
  const at = range.value;
  return at ? `https://${at.host}/${at.owner}/${at.repo}/pull/${at.number}` : "";
});

function toggle() {
  if (disabledReason.value) return;
  open.value = !open.value;
}

async function submit() {
  if (await review.submitReview(event.value, summary.value)) {
    open.value = false;
    summary.value = "";
    event.value = "comment";
  }
}
</script>

<template>
  <div
    class="relative"
    @keydown.esc="open = false"
  >
    <Button
      size="sm"
      data-testid="submit-review"
      aria-haspopup="dialog"
      :aria-expanded="open"
      :disabled="disabledReason !== null"
      :title="disabledReason ?? 'Submit your pending comments as one review'"
      @click="toggle"
    >
      Submit review
      <span
        v-if="drafts?.length"
        class="tabular-nums"
      >{{ drafts.length }}</span>
      <ChevronDown aria-hidden="true" />
    </Button>
    <form
      v-if="open"
      data-testid="submit-review-form"
      role="dialog"
      aria-label="Submit review"
      class="absolute right-0 top-full z-20 mt-1 w-80 space-y-3 rounded-md border bg-background p-3 text-sm shadow-md"
      @submit.prevent="submit"
    >
      <textarea
        v-model="summary"
        aria-label="Summary"
        placeholder="Leave a summary (optional)"
        rows="4"
        class="w-full resize-y rounded-md border bg-transparent p-2"
      />
      <fieldset class="space-y-2">
        <legend class="sr-only">
          Verdict
        </legend>
        <label
          v-for="choice in REVIEW_EVENTS"
          :key="choice.value"
          class="flex items-start gap-2"
        >
          <input
            v-model="event"
            type="radio"
            name="review-event"
            :value="choice.value"
            class="mt-1"
          >
          <span>
            <span class="font-medium">{{ choice.label }}</span>
            <span class="block text-xs text-muted-foreground">{{ choice.hint }}</span>
          </span>
        </label>
      </fieldset>
      <div
        v-if="submitError"
        role="alert"
        class="space-y-1 break-words text-destructive"
      >
        <p>{{ submitError.message }}</p>
        <p
          v-if="submitError.kind === 'pending_review'"
          class="select-all font-mono text-xs text-muted-foreground"
        >
          {{ pullUrl }}
        </p>
      </div>
      <div class="flex justify-end gap-2">
        <Button
          type="button"
          variant="ghost"
          size="sm"
          @click="open = false"
        >
          Cancel
        </Button>
        <Button
          type="submit"
          size="sm"
          :disabled="submitting"
        >
          {{ submitting ? "Submitting…" : "Submit review" }}
        </Button>
      </div>
    </form>
  </div>
</template>
