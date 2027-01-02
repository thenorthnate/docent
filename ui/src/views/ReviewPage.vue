<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { RouterLink, useRoute } from "vue-router";
import { invoke } from "@tauri-apps/api/core";
import { PanelRightClose, PanelRightOpen } from "@lucide/vue";
import AgentActivity from "@/components/AgentActivity.vue";
import DiffViewer from "@/components/DiffViewer.vue";
import PrWorktree from "@/components/PrWorktree.vue";
import PullOverview from "@/components/PullOverview.vue";
import ReviewPanel from "@/components/ReviewPanel.vue";
import SubmitReview from "@/components/SubmitReview.vue";
import YourLatestReview from "@/components/YourLatestReview.vue";
import { Button } from "@/components/ui/button";
import { messageOf } from "@/lib/ipc";
import { CI_ICONS, CI_LABELS, pullKey } from "@/lib/pull";
import type { PullOverview as Overview } from "@/lib/review";
import { useExplainStore } from "@/stores/explain";
import { useReviewStore } from "@/stores/review";
import { useShellStore } from "@/stores/shell";
import { useSummaryStore } from "@/stores/summary";
import { useTrustStore } from "@/stores/trust";

const route = useRoute();
const review = useReviewStore();
const explain = useExplainStore();
const summary = useSummaryStore();
const shell = useShellStore();
const trust = useTrustStore();

// An error with your comments as a whole shows the panel tab that says so.
watch(
  () => review.draftsError,
  (failed) => {
    if (failed) shell.showPanelTab("findings");
  },
);

/** The opened PR, from the `review-pr` route; `null` on plain `/review`. */
const pr = computed(() => {
  if (route.name !== "review-pr") return null;
  const { host, owner, repo, number } = route.params as Record<string, string>;
  return { host, owner, repo, number: Number(number) };
});

const overview = ref<Overview | null>(null);
const error = ref<string | null>(null);
const loading = ref(false);
/** Why the page couldn't be read again after a submit. What it showed stays. */
const refreshError = ref<string | null>(null);

/**
 * The base the diff compares, as the forge gave it when the PR was opened. A
 * later read may find the base branch moved, which mustn't reload the files
 * and lose your place.
 */
const baseSha = ref<string | null>(null);

/** The head the PR's worktree is at, once it's ready. */
const headSha = ref<string | null>(null);

/** Counts loads, so only the latest one started may write its answer. */
let latest = 0;

const TABS = [
  { id: "overview", label: "Overview" },
  { id: "changes", label: "Changes" },
] as const;
const tab = ref<(typeof TABS)[number]["id"]>("overview");

// Picking a file in the drawer shows its changes.
watch(
  () => review.currentFile,
  (file) => {
    if (file) tab.value = "changes";
  },
);
// So does going to a place in the diff or starting a comment, though its file may be the one already picked.
watch([() => review.jump, () => review.target], ([jump, target]) => {
  if (jump || target) tab.value = "changes";
});

/** Fields that take typed text, where `v` is a letter. A focused checkbox or radio isn't one. */
const TEXT_FIELDS = "textarea, select, input:not([type=checkbox], [type=radio], [type=button], [type=submit])";

/** `v` ticks or unticks the current file Viewed, unless a field has the keyboard or a shortcut is meant. */
function onKeydown(event: KeyboardEvent) {
  if (event.key !== "v" || event.repeat || event.metaKey || event.ctrlKey || event.altKey) return;
  const target = event.target;
  if (target instanceof HTMLElement && (target.isContentEditable || target.closest(TEXT_FIELDS))) return;
  const file = review.currentFile;
  if (!file) return;
  event.preventDefault();
  void review.toggleViewed(file);
}
// Coming back opens the PR afresh.
onBeforeUnmount(explain.forget);
onBeforeUnmount(summary.forget);
onMounted(() => window.addEventListener("keydown", onKeydown));
onBeforeUnmount(() => window.removeEventListener("keydown", onKeydown));

/** Reads `opened` for the first time. */
async function read(opened: NonNullable<typeof pr.value>) {
  const id = ++latest;
  loading.value = true;
  error.value = null;
  try {
    const found = await invoke<Overview>("pull_overview", opened);
    if (id !== latest) return;
    overview.value = found;
    baseSha.value = found.base_sha;
  } catch (err) {
    if (id === latest) error.value = messageOf(err);
  } finally {
    if (id === latest) loading.value = false;
  }
}

// Keyed on the PR itself, so a route change that keeps the same PR doesn't refetch.
watch(
  () => (pr.value ? pullKey(pr.value) : null),
  async () => {
    const opened = pr.value;
    // Whatever is still being read is for another PR.
    latest++;
    loading.value = false;
    overview.value = null;
    baseSha.value = null;
    refreshError.value = null;
    headSha.value = null;
    tab.value = "overview";
    error.value = null;
    // On its own, so the card doesn't wait for the overview or the worktree.
    void trust.show(opened);
    if (opened) await read(opened);
  },
  { immediate: true },
);

// Opening the worktree can move it to another commit, and trust in a branch or fork PR is for one commit.
watch(headSha, (sha) => {
  if (sha) void trust.load();
});

/** Reads the PR again after your review went out, for the header and Timeline to show it. */
async function refresh(opened: NonNullable<typeof pr.value>) {
  // You left and came back while it was sent, and what's being read may predate it.
  if (!overview.value) return read(opened);
  const id = ++latest;
  refreshError.value = null;
  try {
    const found = await invoke<Overview>("pull_overview", opened);
    if (id === latest) overview.value = found;
  } catch (err) {
    if (id === latest) refreshError.value = messageOf(err);
  }
}
watch(
  () => review.submitted,
  (at) => {
    if (at && pr.value && pullKey(at) === pullKey(pr.value)) void refresh(pr.value);
  },
);

// The drawer's files: known once the forge has given the base and the worktree the head.
watch(
  [() => (pr.value ? pullKey(pr.value) : null), baseSha, headSha],
  ([, base_sha, head_sha]) => {
    void review.show(pr.value && base_sha && head_sha ? { ...pr.value, base_sha, head_sha } : null);
  },
  { immediate: true },
);
</script>

<template>
  <div
    v-if="pr"
    class="flex h-full"
  >
    <div class="flex min-w-0 flex-1 flex-col">
      <!-- Stays in view, so the panel can be hidden from anywhere in the diff. On one row, its border lines up with the panel's tabs. -->
      <header class="flex shrink-0 flex-wrap items-center justify-between gap-x-4 gap-y-2 border-b px-6 pt-4 pb-2">
        <nav
          aria-label="Breadcrumb"
          class="min-w-0"
        >
          <ol class="flex items-center gap-2 text-sm text-muted-foreground">
            <li>
              <RouterLink
                to="/inbox"
                class="hover:text-foreground hover:underline"
              >
                Inbox
              </RouterLink>
            </li>
            <li class="shrink-0 before:mr-2 before:content-['›']">
              {{ pr.owner }}/{{ pr.repo }}
            </li>
            <li
              aria-current="page"
              class="truncate font-medium text-foreground before:mr-2 before:font-normal before:text-muted-foreground before:content-['›']"
            >
              <template v-if="overview">
                {{ overview.title }}
              </template>
              #{{ pr.number }}
            </li>
          </ol>
        </nav>
        <div class="ml-auto flex shrink-0 items-center gap-3">
          <span
            v-if="overview"
            data-testid="ci-status"
            class="flex shrink-0 items-center gap-1.5 text-sm"
            :class="CI_ICONS[overview.ci].tone"
          >
            <component
              :is="CI_ICONS[overview.ci].icon"
              class="size-4"
              aria-hidden="true"
            />
            {{ CI_LABELS[overview.ci] }}
          </span>
          <span
            v-if="refreshError"
            role="alert"
            data-testid="refresh-error"
            class="text-sm text-destructive"
            :title="refreshError"
          >Review submitted, but this page couldn't be refreshed.</span>
          <YourLatestReview
            v-else-if="overview?.your_review"
            :review="overview.your_review"
          />
          <SubmitReview />
          <Button
            variant="ghost"
            size="icon-sm"
            aria-controls="review-panel"
            :aria-expanded="shell.reviewPanelOpen"
            :aria-label="shell.reviewPanelOpen ? 'Hide review panel' : 'Show review panel'"
            :title="shell.reviewPanelOpen ? 'Hide review panel' : 'Show review panel'"
            @click="shell.setReviewPanelOpen(!shell.reviewPanelOpen)"
          >
            <component
              :is="shell.reviewPanelOpen ? PanelRightClose : PanelRightOpen"
              aria-hidden="true"
            />
          </Button>
        </div>
      </header>

      <div
        class="min-h-0 flex-1 space-y-4 overflow-y-auto overscroll-contain px-6 pt-4 pb-6"
      >
        <PrWorktree
          :host="pr.host"
          :owner="pr.owner"
          :repo="pr.repo"
          :number="pr.number"
          @ready="headSha = $event"
        />

        <div
          role="tablist"
          class="flex gap-4 border-b text-sm"
        >
          <button
            v-for="item in TABS"
            :key="item.id"
            role="tab"
            :aria-selected="tab === item.id"
            class="-mb-px border-b-2 border-transparent pb-2 text-muted-foreground aria-selected:border-foreground aria-selected:font-medium aria-selected:text-foreground"
            @click="tab = item.id"
          >
            {{ item.label }}
          </button>
        </div>

        <DiffViewer
          v-if="tab === 'changes'"
          role="tabpanel"
        />
        <p
          v-else-if="error"
          role="alert"
          class="text-sm text-destructive"
        >
          {{ error }}
        </p>
        <p
          v-else-if="loading"
          class="text-sm text-muted-foreground"
        >
          Loading…
        </p>
        <PullOverview
          v-else-if="overview"
          role="tabpanel"
          :overview="overview"
        />
      </div>
      <AgentActivity :pr="pr" />
    </div>
    <ReviewPanel
      v-show="shell.reviewPanelOpen"
      id="review-panel"
      class="w-88 shrink-0 border-l"
    />
  </div>
  <div
    v-else
    class="p-6"
  >
    <h1 class="text-lg font-semibold">
      Review
    </h1>
    <p class="text-sm text-muted-foreground">
      Open a pull request from the Inbox to review it.
    </p>
  </div>
</template>
