<script setup lang="ts">
import { computed } from "vue";
import { storeToRefs } from "pinia";
import { MessageSquarePlus } from "@lucide/vue";
import { Button } from "@/components/ui/button";
import { fileTreeRows } from "@/lib/fileTree";
import { FILE_STATUSES, type ChangedFile } from "@/lib/review";
import { viewedSummary } from "@/lib/viewed";
import { useReviewStore } from "@/stores/review";

const review = useReviewStore();
const { range, files, error, currentFile, viewed, viewedError, draftCounts } = storeToRefs(review);

const rows = computed(() => fileTreeRows(files.value ?? []));
const summary = computed(() => viewedSummary(files.value ?? [], viewed.value));

/** Indents a row, up to a limit: a PR can nest folders deeper than the drawer is wide. */
function indent(depth: number) {
  return { paddingLeft: `${0.5 + Math.min(depth, 8) * 0.75}rem` };
}

/** Ticks or unticks `file`, then shows its saved state: a failed save leaves it as it was. */
async function toggle(file: ChangedFile, event: Event) {
  const box = event.target as HTMLInputElement;
  await review.toggleViewed(file);
  box.checked = review.stateOf(file) === "viewed";
}

function describe(file: ChangedFile): string {
  const path = file.old_path === null ? file.path : `${file.old_path} → ${file.path}`;
  return `${FILE_STATUSES[file.status].label}: ${path}`;
}
</script>

<template>
  <section
    aria-labelledby="changed-files-heading"
    class="space-y-1"
  >
    <h3
      id="changed-files-heading"
      class="text-xs font-semibold tracking-wide text-muted-foreground uppercase"
    >
      Files changed
      <span
        v-if="files"
        class="tabular-nums"
      >{{ files.length }}</span>
    </h3>
    <div
      v-if="error"
      class="space-y-2 text-sm"
    >
      <p
        role="alert"
        class="break-words text-destructive"
      >
        {{ error }}
      </p>
      <Button
        variant="outline"
        size="xs"
        @click="review.load()"
      >
        Retry
      </Button>
    </div>
    <p
      v-else-if="!files"
      class="text-sm text-muted-foreground"
    >
      {{ range ? "Loading…" : "Files show once the worktree is ready." }}
    </p>
    <p
      v-else-if="files.length === 0"
      class="text-sm text-muted-foreground"
    >
      No files changed.
    </p>
    <template v-else>
      <p
        data-testid="viewed-summary"
        class="text-xs text-muted-foreground tabular-nums"
      >
        {{ summary }}
      </p>
      <p
        v-if="viewedError"
        role="alert"
        class="break-words text-sm text-destructive"
      >
        {{ viewedError }}
      </p>
    </template>
    <ul
      v-if="files && files.length > 0 && !error"
      class="space-y-0.5 text-sm"
    >
      <li
        v-for="row in rows"
        :key="row.key"
        :data-viewed="row.file ? review.stateOf(row.file) : undefined"
        class="data-[viewed=viewed]:opacity-60"
      >
        <div
          v-if="!row.file"
          data-testid="file-folder"
          class="truncate py-0.5 text-muted-foreground"
          :style="indent(row.depth)"
          :title="row.key"
        >
          {{ row.name }}
        </div>
        <div
          v-else
          class="group flex items-start gap-1.5"
          :style="indent(row.depth)"
        >
          <input
            type="checkbox"
            class="mt-1 shrink-0"
            :aria-label="`Viewed: ${row.file.path}`"
            :checked="review.stateOf(row.file) === 'viewed'"
            @change="toggle(row.file, $event)"
          >
          <button
            type="button"
            :aria-current="row.file === currentFile"
            :title="describe(row.file)"
            class="min-w-0 flex-1 rounded-md py-0.5 pr-2 pl-1 text-left hover:bg-accent aria-[current=true]:bg-accent aria-[current=true]:font-medium"
            @click="review.select(row.file)"
          >
            <span class="flex items-center gap-2">
              <span
                data-testid="file-status"
                class="shrink-0 font-mono text-xs"
                :class="FILE_STATUSES[row.file.status].tone"
              >{{ FILE_STATUSES[row.file.status].letter }}</span>
              <span
                data-testid="file-name"
                class="min-w-0 flex-1 truncate"
              >{{ row.name }}</span>
              <span
                v-if="draftCounts.get(row.file.path)"
                data-testid="file-drafts"
                class="shrink-0 rounded-full bg-primary/10 px-1.5 text-xs text-primary tabular-nums"
                :title="`Pending comments: ${draftCounts.get(row.file.path)}`"
              >{{ draftCounts.get(row.file.path) }}</span>
              <span
                data-testid="file-lines"
                class="shrink-0 text-xs text-muted-foreground tabular-nums"
              >{{ row.file.lines ? `+${row.file.lines.added} −${row.file.lines.deleted}` : "binary" }}</span>
            </span>
            <span
              v-if="row.file.old_path !== null"
              class="block truncate pl-4 text-xs text-muted-foreground"
            >from {{ row.file.old_path }}</span>
            <span
              v-if="review.stateOf(row.file) === 'changed'"
              class="block pl-4 text-xs text-amber-600 dark:text-amber-400"
            >changed since viewed</span>
          </button>
          <Button
            variant="ghost"
            size="icon-xs"
            class="mt-0.5 opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
            :aria-label="`Comment on file: ${row.file.path}`"
            @click="review.startComment({ path: row.file.path, anchor: { kind: 'file' }, refusal: null })"
          >
            <MessageSquarePlus aria-hidden="true" />
          </Button>
        </div>
      </li>
    </ul>
  </section>
</template>
