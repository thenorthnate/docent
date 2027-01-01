<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, watch } from "vue";
import { RouterLink, useRoute } from "vue-router";
import { ChevronDown, ChevronRight } from "@lucide/vue";
import { invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";
import { pullKey } from "@/lib/pull";
import type { OpenReview } from "@/lib/review";
import { SECTION_LABELS } from "@/lib/sections";
import { useInboxStore } from "@/stores/inbox";
import { useReviewStore } from "@/stores/review";
import { useShellStore } from "@/stores/shell";

const route = useRoute();
const inbox = useInboxStore();
const review = useReviewStore();
const shell = useShellStore();

/** `null` until they've loaded. */
const reviews = shallowRef<OpenReview[] | null>(null);
const error = ref<string | null>(null);

/** Counts loads, so only the latest one started may write its answer. */
let latest = 0;

async function load() {
  const id = ++latest;
  try {
    const found = await invoke<OpenReview[]>("list_open_reviews");
    if (id !== latest) return;
    reviews.value = found;
    error.value = null;
  } catch (err) {
    if (id === latest) error.value = messageOf(err);
  }
}

/** The groups below go by the inbox's sections. */
const loadInbox = () => inbox.loadIfStale({ keepWorktrees: true });

onMounted(() => {
  void load();
  void loadInbox();
});
// Once a review is ready, its worktree is the most recently opened and the forge has named it.
watch(
  () => review.range,
  (range) => {
    if (!range) return;
    void load();
    void loadInbox();
  },
);
watch(() => review.worktreesRemoved, load);

/** The main list, then the PRs waiting on their author. Each keeps the core's order; one with no PRs is left out. */
const groups = computed(() => {
  const rows = (reviews.value ?? []).map((item) => ({ item, lifecycle: inbox.lifecycleOf(item) }));
  return [
    { testid: "open-reviews-list", waiting: false, rows: rows.filter(({ lifecycle }) => lifecycle !== "waiting") },
    { testid: "open-reviews-waiting", waiting: true, rows: rows.filter(({ lifecycle }) => lifecycle === "waiting") },
  ].filter((group) => group.rows.length);
});

/** The PR open in Review, keyed without case: forge names ignore it, and the URL may differ from the record. */
const currentKey = computed(() => {
  if (route.name !== "review-pr") return null;
  const { host, owner, repo, number } = route.params as Record<string, string>;
  return pullKey({ host, owner, repo, number: Number(number) }).toLowerCase();
});

function isCurrent(item: OpenReview) {
  return pullKey(item).toLowerCase() === currentKey.value;
}

function reviewRoute(item: OpenReview) {
  const { host, owner, repo } = item;
  return { name: "review-pr", params: { host, owner, repo, number: String(item.number) } };
}
</script>

<template>
  <section
    data-testid="open-reviews"
    aria-labelledby="open-reviews-heading"
    class="space-y-1"
  >
    <h3
      id="open-reviews-heading"
      class="text-xs font-semibold tracking-wide text-muted-foreground uppercase"
    >
      <button
        type="button"
        :aria-expanded="shell.openReviewsExpanded"
        class="flex w-full cursor-pointer items-center gap-1 rounded-sm text-left uppercase hover:text-foreground"
        @click="shell.setOpenReviewsExpanded(!shell.openReviewsExpanded)"
      >
        <component
          :is="shell.openReviewsExpanded ? ChevronDown : ChevronRight"
          class="size-3.5 shrink-0"
          aria-hidden="true"
        />
        <span>
          Open reviews
          <span
            v-if="reviews"
            class="tabular-nums"
          >{{ reviews.length }}</span>
        </span>
      </button>
    </h3>
    <p
      v-if="error"
      role="alert"
      class="text-sm break-words text-destructive"
    >
      {{ error }}
    </p>
    <template v-else-if="shell.openReviewsExpanded">
      <p
        v-if="!reviews"
        class="text-sm text-muted-foreground"
      >
        Loading…
      </p>
      <p
        v-else-if="reviews.length === 0"
        class="text-sm text-muted-foreground"
      >
        No open reviews.
      </p>
      <div
        v-for="group in groups"
        v-else
        :key="group.testid"
        :data-testid="group.testid"
        :class="{ 'pl-3 text-muted-foreground': group.waiting }"
      >
        <h4
          v-if="group.waiting"
          id="open-reviews-waiting-heading"
          class="px-2 pt-1 text-xs font-medium"
        >
          {{ SECTION_LABELS.waiting_on_author }}
          <span class="tabular-nums">{{ group.rows.length }}</span>
        </h4>
        <ul
          class="space-y-0.5 text-sm"
          :aria-labelledby="group.waiting ? 'open-reviews-waiting-heading' : 'open-reviews-heading'"
        >
          <li
            v-for="{ item, lifecycle } in group.rows"
            :key="pullKey(item)"
          >
            <RouterLink
              v-slot="{ href, navigate }"
              :to="reviewRoute(item)"
              custom
            >
              <a
                :href="href"
                :aria-current="isCurrent(item) ? 'page' : undefined"
                :title="pullKey(item)"
                class="block rounded-md px-2 py-1 hover:bg-accent aria-[current=page]:bg-accent"
                @click="navigate"
              >
                <span class="flex items-center gap-2 text-xs text-muted-foreground">
                  <span
                    data-testid="review-repo"
                    class="min-w-0 flex-1 truncate"
                  >{{ item.owner }}/{{ item.repo }}</span>
                  <span
                    data-testid="review-number"
                    class="shrink-0 tabular-nums"
                  >#{{ item.number }}</span>
                </span>
                <span
                  v-if="item.title !== null"
                  data-testid="review-title"
                  class="block truncate"
                >{{ item.title }}</span>
                <span
                  v-if="lifecycle === 'updated'"
                  data-testid="review-updated"
                  class="text-xs font-medium text-primary"
                >Updated since your review</span>
              </a>
            </RouterLink>
          </li>
        </ul>
      </div>
    </template>
  </section>
</template>
