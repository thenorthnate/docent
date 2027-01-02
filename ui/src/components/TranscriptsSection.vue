<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { messageOf } from "@/lib/ipc";

/** How long agent transcripts are kept, and deleting them all (PLAN §5.6). */

/** The most days the core takes. */
const MAX_DAYS = 3650;

/** As it is saved; null until read, or if it can't be. */
const saved = ref<number | null>(null);
/** What is in the box: a number, or `""` when it isn't one. */
const days = ref<number | "">("");
const busy = ref(true);
/** Clear all was pressed, and waits for a yes. */
const asking = ref(false);
const error = ref<string | null>(null);
/** What was just done. */
const done = ref<string | null>(null);

const canSave = computed(() => {
  const wanted = days.value;
  return !busy.value && wanted !== saved.value && Number.isInteger(wanted) && Number(wanted) >= 1 && Number(wanted) <= MAX_DAYS;
});

/** Runs `change`, then says `outcome`, or why it failed. */
async function apply(change: () => Promise<unknown>, outcome: string | null) {
  busy.value = true;
  error.value = null;
  done.value = null;
  try {
    await change();
    done.value = outcome;
  } catch (err) {
    error.value = messageOf(err);
  } finally {
    busy.value = false;
  }
}

async function save() {
  if (!canSave.value) return;
  const wanted = Number(days.value);
  await apply(async () => {
    await invoke("set_transcript_days", { days: wanted });
    saved.value = wanted;
  }, "Saved. Older transcripts are deleted the next time Docent starts.");
}

function ask() {
  asking.value = true;
  done.value = null;
  error.value = null;
}

async function clear() {
  await apply(() => invoke("clear_transcripts"), "Transcripts deleted.");
  asking.value = false;
}

onMounted(() =>
  apply(async () => {
    saved.value = await invoke<number>("transcript_days");
    days.value = saved.value;
  }, null),
);
</script>

<template>
  <section
    aria-labelledby="transcripts-heading"
    class="space-y-3 text-sm"
  >
    <h2
      id="transcripts-heading"
      class="text-base font-semibold"
    >
      Agent transcripts
    </h2>
    <p class="text-muted-foreground">
      What each agent was told, said and did on a PR, as Agent activity shows it. A PR's transcripts are deleted
      sooner if its worktree is removed, which also happens when the PR closes or Docent needs the disk space.
      Deleting a transcript never deletes the Explain answer it led to.
    </p>
    <form
      class="flex flex-wrap items-center gap-2"
      @submit.prevent="save"
    >
      <label class="flex items-center gap-2">
        Keep transcripts for
        <input
          v-model.number="days"
          name="days"
          type="number"
          min="1"
          :max="MAX_DAYS"
          required
          class="h-8 w-20 rounded-lg border bg-background px-2.5 tabular-nums"
        >
        days
      </label>
      <Button
        type="submit"
        variant="outline"
        size="sm"
        :disabled="!canSave"
      >
        Save
      </Button>
    </form>
    <Button
      variant="outline"
      size="sm"
      :disabled="busy || asking"
      @click="ask"
    >
      Clear all
    </Button>
    <div
      v-if="asking"
      data-testid="clear-warning"
      role="alert"
      class="max-w-md space-y-1.5 rounded-md border border-destructive/40 p-2 text-xs"
    >
      <p>
        This deletes the transcripts of every PR, except those of agents still running. It can't be undone.
      </p>
      <div class="flex justify-end gap-1">
        <Button
          variant="ghost"
          size="xs"
          :disabled="busy"
          @click="asking = false"
        >
          Keep them
        </Button>
        <Button
          variant="destructive"
          size="xs"
          :disabled="busy"
          @click="clear"
        >
          Delete all transcripts
        </Button>
      </div>
    </div>
    <p
      v-if="done"
      role="status"
      class="text-muted-foreground"
    >
      {{ done }}
    </p>
    <p
      v-if="error"
      role="alert"
      class="break-words text-destructive"
    >
      {{ error }}
    </p>
  </section>
</template>
