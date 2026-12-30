<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from "vue";
import { formatAge } from "@/lib/age";
import { VERDICT_LABELS, type SubmittedReview } from "@/lib/review";

/** Your latest submitted review and its age, which stays current while the PR is open. */
const props = defineProps<{ review: SubmittedReview }>();

const now = ref(new Date());
const timer = setInterval(() => (now.value = new Date()), 60_000);
onBeforeUnmount(() => clearInterval(timer));

/** When it was submitted, like "5m ago"; empty when the forge's time can't be read. */
const when = computed(() => {
  const age = formatAge(props.review.at, now.value);
  return /^\d/.test(age) ? `${age} ago` : age;
});
</script>

<template>
  <span
    data-testid="your-latest-review"
    class="shrink-0 text-sm text-muted-foreground"
  >
    You {{ VERDICT_LABELS[review.verdict] }}
    <time
      :datetime="review.at"
      :title="review.at"
    >{{ when }}</time>
  </span>
</template>
