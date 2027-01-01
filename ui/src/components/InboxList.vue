<script setup lang="ts">
import { computed, nextTick, onMounted, watch } from "vue";
import { storeToRefs } from "pinia";
import { RouterLink } from "vue-router";
import { Button } from "@/components/ui/button";
import { formatAge } from "@/lib/age";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { CI_ICONS, CI_LABELS, REVIEW_LABELS, pullKey, sizeBreakdown, sizeLabel } from "@/lib/pull";
import { SECTION_EMPTY, SECTION_LABELS } from "@/lib/sections";
import { useInboxStore, type PullSummary, type ReviewState } from "@/stores/inbox";

/** The selected PR's key, from `pullKey`; `null` when none is. */
const selectedPull = defineModel<string | null>("selectedPull", { default: null });
const emit = defineEmits<{ open: [pull: PullSummary] }>();

const inbox = useInboxStore();
const { selectedSection, selected, hasWatchedRepos, loading, moveError } = storeToRefs(inbox);
const pulls = computed(() => selectedSection.value.pulls);
const failures = computed(() => selectedSection.value.failures);
const incomplete = computed(() => selectedSection.value.incomplete);
const error = computed(() => selectedSection.value.error);

/** Each review state's chip colour. */
const REVIEW_TONES: Record<ReviewState, string> = {
  approved: "text-emerald-600 dark:text-emerald-400",
  changes_requested: "text-destructive",
  review_required: "text-muted-foreground",
  reviewed: "text-muted-foreground",
  no_reviews: "text-muted-foreground",
};

/** Rows name their host only when the PRs span more than one. */
const showHost = computed(() => new Set(pulls.value.map((pr) => pr.host)).size > 1);

/** Each row's element id, so the listbox can point at the selected one. */
const rowId = (index: number) => `inbox-row-${index}`;
const selectedIndex = computed(() => pulls.value.findIndex((pr) => pullKey(pr) === selectedPull.value));

// Keep the selected row on screen as j/k move it, and on coming back to the inbox.
watch(selectedIndex, async (index) => {
  if (index === -1) return;
  await nextTick();
  document.getElementById(rowId(index))?.scrollIntoView({ block: "nearest" });
}, { immediate: true });

onMounted(() => inbox.loadIfStale());
</script>

<template>
  <section
    aria-labelledby="inbox-list-heading"
    class="space-y-2"
  >
    <div class="flex items-center justify-between gap-2">
      <h2
        id="inbox-list-heading"
        class="text-sm font-semibold"
      >
        {{ SECTION_LABELS[selected] }}
      </h2>
      <Button
        variant="ghost"
        size="xs"
        aria-label="Refresh inbox"
        :disabled="loading"
        @click="inbox.load()"
      >
        {{ loading ? "Refreshing…" : "Refresh" }}
      </Button>
    </div>
    <p
      v-if="hasWatchedRepos === false"
      data-testid="inbox-no-repos"
      class="text-sm text-muted-foreground"
    >
      Watch a repo in
      <RouterLink
        :to="{ name: 'settings-repositories' }"
        class="font-medium text-foreground underline underline-offset-2"
      >
        Settings → Repositories
      </RouterLink>
      to see its PRs here.
    </p>
    <template v-else-if="hasWatchedRepos">
      <!-- Every field below came from the forge: text interpolation only, never v-html. -->
      <ul
        v-if="pulls.length"
        role="listbox"
        tabindex="0"
        aria-labelledby="inbox-list-heading"
        :aria-activedescendant="selectedIndex === -1 ? undefined : rowId(selectedIndex)"
        class="divide-y rounded-md border"
      >
        <li
          v-for="(pr, index) in pulls"
          :id="rowId(index)"
          :key="pullKey(pr)"
          role="option"
          :aria-selected="index === selectedIndex"
          data-testid="inbox-row"
          class="cursor-default space-y-1 px-3 py-2 text-sm select-none aria-selected:bg-accent"
          @click="selectedPull = pullKey(pr)"
          @dblclick="emit('open', pr)"
        >
          <div class="flex items-center gap-1.5 text-xs text-muted-foreground">
            <Tooltip v-if="pr.details">
              <TooltipTrigger as-child>
                <span
                  data-testid="row-ci"
                  class="shrink-0"
                  :class="CI_ICONS[pr.details.ci].tone"
                >
                  <component
                    :is="CI_ICONS[pr.details.ci].icon"
                    class="size-3.5"
                    aria-hidden="true"
                  />
                  <span class="sr-only">{{ CI_LABELS[pr.details.ci] }}</span>
                </span>
              </TooltipTrigger>
              <TooltipContent>{{ CI_LABELS[pr.details.ci] }}</TooltipContent>
            </Tooltip>
            <span class="min-w-0 truncate">
              <template v-if="showHost">{{ pr.host }}:</template>{{ pr.owner }}/{{ pr.repo }} · {{ pr.author }}
            </span>
            <time
              class="ml-auto shrink-0 tabular-nums"
              :datetime="pr.created_at"
              :title="pr.created_at"
            >{{ formatAge(pr.created_at) }}</time>
          </div>
          <p class="truncate font-medium">
            {{ pr.title }}
          </p>
          <div
            v-if="pr.details || pr.updated_since_review || pr.moved_by_hand"
            class="flex flex-wrap items-center gap-1.5 text-xs"
          >
            <span
              v-if="pr.updated_since_review"
              data-testid="row-updated"
              class="rounded-sm bg-primary/10 px-1.5 font-medium text-primary"
            >Updated since your review</span>
            <span
              v-if="pr.details"
              data-testid="row-review"
              class="rounded-sm border px-1.5"
              :class="REVIEW_TONES[pr.details.review]"
            >{{ REVIEW_LABELS[pr.details.review] }}</span>
            <Tooltip v-if="pr.details">
              <TooltipTrigger as-child>
                <span
                  data-testid="row-size"
                  class="rounded-sm bg-muted px-1.5 tabular-nums"
                >{{ sizeLabel(pr.details) }}</span>
              </TooltipTrigger>
              <TooltipContent>{{ sizeBreakdown(pr.details) }}</TooltipContent>
            </Tooltip>
            <!-- A move needs the head commit, which comes with the details. -->
            <Button
              v-if="selected === 'review_requested' && pr.details"
              data-testid="row-wait"
              variant="ghost"
              size="xs"
              class="ml-auto"
              title="Set it aside until the author acts. Only this machine remembers."
              @click.stop="inbox.waitOnAuthor(pr, pr.details.head_sha)"
              @dblclick.stop
            >
              Waiting on author
            </Button>
            <Button
              v-if="selected === 'waiting_on_author' && pr.moved_by_hand"
              data-testid="row-back"
              variant="ghost"
              size="xs"
              class="ml-auto"
              @click.stop="inbox.backToInbox(pr)"
              @dblclick.stop
            >
              Back to inbox
            </Button>
          </div>
        </li>
      </ul>
      <!-- Only claim there's nothing when every host answered in full. -->
      <p
        v-else-if="!failures.length && !incomplete.length && !error"
        class="text-sm text-muted-foreground"
      >
        {{ SECTION_EMPTY[selected] }}
      </p>
      <p
        v-for="host in incomplete"
        :key="host"
        data-testid="inbox-incomplete"
        class="text-xs text-muted-foreground"
      >
        {{ host }} didn't return all its results, so some PRs may be missing.
      </p>
    </template>
    <div
      v-if="error || failures.length || moveError"
      role="alert"
      class="space-y-1 text-sm text-destructive"
    >
      <p v-if="moveError">
        {{ moveError }}
      </p>
      <p v-if="error">
        {{ error }}
      </p>
      <p
        v-for="failure in failures"
        :key="failure.host"
      >
        {{ failure.error.message }}
      </p>
    </div>
  </section>
</template>
