<script setup lang="ts">
import { computed, onMounted, ref, shallowRef, watch } from "vue";
import { RouterLink, useRoute, useRouter } from "vue-router";
import { ChevronDown, ChevronRight, Ellipsis, Hourglass, LoaderCircle, Trash2, Undo2 } from "@lucide/vue";
import { DropdownMenuContent, DropdownMenuItem, DropdownMenuPortal, DropdownMenuRoot, DropdownMenuTrigger } from "reka-ui";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { messageOf } from "@/lib/ipc";
import { caselessKey, pullKey } from "@/lib/pull";
import type { OpenReview } from "@/lib/review";
import { useLifecycleStore } from "@/stores/lifecycle";
import { useReviewStore } from "@/stores/review";
import { useShellStore } from "@/stores/shell";

const route = useRoute();
const router = useRouter();
const lifecycle = useLifecycleStore();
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
    void lifecycle.loadIfStale(found);
  } catch (err) {
    if (id === latest) error.value = messageOf(err);
  }
}

onMounted(load);
// Once a review is ready, its worktree is the most recently opened and the forge has named it.
watch(
  () => review.range,
  (range) => {
    if (range) void load();
  },
);
watch(() => review.worktreesRemoved, load);

/** The main list, then the PRs waiting on their author. Each keeps the core's order; one with no PRs is left out. */
const groups = computed(() => {
  const rows = (reviews.value ?? []).map((item) => {
    const known = lifecycle.lifecycleOf(item);
    const stage = known?.stage;
    /** The head you've seen: for the PR in view, the one it was opened at, as its author may have pushed since the answer. */
    const head = (review.range && caselessKey(review.range) === caselessKey(item) ? review.range : known)?.head_sha;
    /** The head to move it at, if it can be: not your own, which has no other author to wait on. */
    const moveAt = known && !known.yours && (stage === "open" || stage === "updated") ? head : null;
    return { item, stage, moveAt, waits: stage === "waiting" || stage === "moved" };
  });
  return [
    { testid: "open-reviews-list", waiting: false, rows: rows.filter(({ waits }) => !waits) },
    { testid: "open-reviews-waiting", waiting: true, rows: rows.filter(({ waits }) => waits) },
  ].filter((group) => group.rows.length);
});

/** The PR open in Review, keyed without case: forge names ignore it, and the URL may differ from the record. */
const currentKey = computed(() => {
  if (route.name !== "review-pr") return null;
  const { host, owner, repo, number } = route.params as Record<string, string>;
  return caselessKey({ host, owner, repo, number: Number(number) });
});

watch(currentKey, () => {
  review.forgetRefusals();
  lifecycle.moveErrors.clear();
});

function isCurrent(item: OpenReview) {
  return caselessKey(item) === currentKey.value;
}

/**
 * Removes `item`'s worktree. If it's the PR in view, leaves it, as staying
 * would open it again; not if you've moved meanwhile, perhaps back to it.
 */
async function remove(item: OpenReview) {
  let moved = false;
  const stopWatching = router.afterEach((_to, _from, failure) => {
    if (!failure) moved = true;
  });
  const removed = await review.removeWorktree(item);
  stopWatching();
  if (removed && !moved && isCurrent(item)) await router.replace({ name: "review" });
}

/** Why `item`'s worktree couldn't be removed, or the PR moved. */
function refusals(item: OpenReview) {
  return [review.removals.get(pullKey(item)), lifecycle.moveErrors.get(pullKey(item))].filter((why) => why != null);
}

function isRemoving(item: OpenReview) {
  return review.removals.get(pullKey(item)) === null;
}

/** Opens `item` with `navigate`, unless it's being removed, as that would undo it. */
function open(item: OpenReview, event: MouseEvent, navigate: (event: MouseEvent) => unknown) {
  if (isRemoving(item)) event.preventDefault();
  else void navigate(event);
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
          Waiting on author
          <span class="tabular-nums">{{ group.rows.length }}</span>
        </h4>
        <ul
          class="space-y-0.5 text-sm"
          :aria-labelledby="group.waiting ? 'open-reviews-waiting-heading' : 'open-reviews-heading'"
        >
          <li
            v-for="{ item, stage, moveAt } in group.rows"
            :key="pullKey(item)"
            class="group/row relative"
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
                class="block rounded-md px-2 py-1 group-hover/row:bg-accent group-has-data-[state=open]/row:bg-accent aria-[current=page]:bg-accent"
                @click="open(item, $event, navigate)"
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
                  v-if="stage === 'updated'"
                  data-testid="review-updated"
                  class="text-xs font-medium text-primary"
                >Updated since your review</span>
              </a>
            </RouterLink>
            <DropdownMenuRoot>
              <!-- Over the end of the title, so the PR's number stays in view. An entry with no title has only the number's line. -->
              <DropdownMenuTrigger as-child>
                <Button
                  variant="ghost"
                  size="icon-xs"
                  class="absolute right-1 bg-accent opacity-0 hover:bg-background dark:hover:bg-background group-hover/row:opacity-100 focus-visible:opacity-100 disabled:opacity-100 data-[state=open]:opacity-100"
                  :class="item.title === null ? 'top-0' : 'top-4.5'"
                  :aria-label="`Actions for ${item.owner}/${item.repo}#${item.number}`"
                  :disabled="isRemoving(item)"
                >
                  <component
                    :is="isRemoving(item) ? LoaderCircle : Ellipsis"
                    :class="{ 'animate-spin': isRemoving(item) }"
                    aria-hidden="true"
                  />
                </Button>
              </DropdownMenuTrigger>
              <DropdownMenuPortal>
                <DropdownMenuContent
                  align="end"
                  :side-offset="4"
                  class="z-50 w-64 rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md"
                >
                  <DropdownMenuItem
                    v-if="moveAt"
                    class="flex cursor-pointer items-start gap-2 rounded-sm px-2 py-1.5 outline-none data-highlighted:bg-accent"
                    @select="lifecycle.waitOnAuthor(item, moveAt)"
                  >
                    <Hourglass
                      class="mt-0.5 size-4 shrink-0"
                      aria-hidden="true"
                    />
                    <span>
                      Waiting on author
                      <span class="block text-xs text-muted-foreground">Sets it aside until the author acts. Only this machine remembers.</span>
                    </span>
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    v-if="stage === 'moved'"
                    class="flex cursor-pointer items-start gap-2 rounded-sm px-2 py-1.5 outline-none data-highlighted:bg-accent"
                    @select="lifecycle.undoWaitOnAuthor(item)"
                  >
                    <Undo2
                      class="mt-0.5 size-4 shrink-0"
                      aria-hidden="true"
                    />
                    <span>
                      Undo waiting on author
                      <span class="block text-xs text-muted-foreground">Puts it back with your other open reviews.</span>
                    </span>
                  </DropdownMenuItem>
                  <DropdownMenuItem
                    class="flex cursor-pointer items-start gap-2 rounded-sm px-2 py-1.5 outline-none data-highlighted:bg-accent"
                    @select="remove(item)"
                  >
                    <Trash2
                      class="mt-0.5 size-4 shrink-0"
                      aria-hidden="true"
                    />
                    <span>
                      Remove worktree
                      <span class="block text-xs text-muted-foreground">Your comments and Viewed ticks stay for when you open the PR again.</span>
                    </span>
                  </DropdownMenuItem>
                </DropdownMenuContent>
              </DropdownMenuPortal>
            </DropdownMenuRoot>
            <p
              v-for="why in refusals(item)"
              :key="why"
              role="alert"
              class="px-2 pb-1 text-xs break-words text-destructive"
            >
              {{ why }}
            </p>
          </li>
        </ul>
      </div>
    </template>
  </section>
</template>
