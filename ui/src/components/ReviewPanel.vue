<script setup lang="ts">
import { nextTick, useTemplateRef, watch } from "vue";
import { storeToRefs } from "pinia";
import ExplainTab from "@/components/ExplainTab.vue";
import ReviewThreadCard from "@/components/ReviewThreadCard.vue";
import TrustCard from "@/components/TrustCard.vue";
import TrustDialog from "@/components/TrustDialog.vue";
import YourReview from "@/components/YourReview.vue";
import type { ReviewThread } from "@/lib/review";
import { useExplainStore } from "@/stores/explain";
import { useReviewStore } from "@/stores/review";
import { type PanelTab, useShellStore } from "@/stores/shell";

/**
 * The right-hand panel of the review page (PLAN §5.4). Findings has Your
 * review, the trust card while the PR is untrusted, then the threads the diff
 * can't show. Explain is about the hunk whose `?` was clicked.
 */
const shell = useShellStore();
const TABS: { id: PanelTab; label: string }[] = [
  { id: "findings", label: "Findings" },
  { id: "explain", label: "Explain" },
];

const review = useReviewStore();
const { outdated, threads, threadsError, threadsTruncated } = storeToRefs(review);
const { replyToThread } = review;

const explain = useExplainStore();
const explainTab = useTemplateRef("explainTab");
// Each hunk asked about reads from the top.
watch(
  () => explain.subject,
  async () => {
    // Vue shows a hidden tab after its `post` watchers run, and a hidden tab can't be scrolled.
    await nextTick();
    if (explainTab.value) explainTab.value.$el.scrollTop = 0;
  },
);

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
    class="flex flex-col text-sm"
  >
    <div
      role="tablist"
      aria-label="Review panel"
      class="flex shrink-0 gap-4 border-b px-4 pt-6"
    >
      <button
        v-for="{ id, label } in TABS"
        :id="`panel-tab-${id}`"
        :key="id"
        type="button"
        role="tab"
        :data-testid="`panel-tab-${id}`"
        :aria-selected="shell.panelTab === id"
        :aria-controls="`panel-${id}`"
        class="-mb-px border-b-2 border-transparent pb-2 text-muted-foreground aria-selected:border-foreground aria-selected:font-medium aria-selected:text-foreground"
        @click="shell.showPanelTab(id)"
      >
        {{ label }}
      </button>
    </div>
    <!-- Hidden, not removed, so a comment being written is still there on return. Each tab scrolls on its own and keeps its place. -->
    <div
      v-show="shell.panelTab === 'findings'"
      id="panel-findings"
      role="tabpanel"
      aria-labelledby="panel-tab-findings"
      data-testid="findings-tab"
      class="min-h-0 flex-1 space-y-3 overflow-y-auto overscroll-contain px-4 pt-3 pb-6"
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
    </div>
    <!-- `tabindex` lets the keyboard scroll a long explanation, which may hold nothing to focus. -->
    <ExplainTab
      v-show="shell.panelTab === 'explain'"
      id="panel-explain"
      ref="explainTab"
      role="tabpanel"
      aria-labelledby="panel-tab-explain"
      data-testid="explain-tab"
      tabindex="0"
      class="min-h-0 flex-1 overflow-y-auto overscroll-contain px-4 pt-3 pb-6"
    />
    <TrustDialog />
  </aside>
</template>
