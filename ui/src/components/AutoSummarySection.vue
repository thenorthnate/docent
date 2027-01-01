<script setup lang="ts">
import { onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";

/** The switch for PR summaries that start by themselves (PLAN §5.12). */

/** As it is saved; null until read. */
const on = ref<boolean | null>(null);
const saving = ref(false);
const error = ref<string | null>(null);

async function change(event: Event) {
  const box = event.target as HTMLInputElement;
  const wanted = box.checked;
  saving.value = true;
  error.value = null;
  try {
    await invoke("set_auto_summary", { on: wanted });
    on.value = wanted;
  } catch (err) {
    error.value = messageOf(err);
    box.checked = !wanted;
  } finally {
    saving.value = false;
  }
}

onMounted(async () => {
  try {
    on.value = await invoke<boolean>("auto_summary");
  } catch (err) {
    error.value = messageOf(err);
  }
});
</script>

<template>
  <section
    aria-labelledby="auto-summary-heading"
    class="space-y-3"
  >
    <h2
      id="auto-summary-heading"
      class="text-base font-semibold"
    >
      PR summaries
    </h2>
    <label class="flex w-fit items-center gap-2 text-sm">
      <input
        type="checkbox"
        :checked="on === true"
        :disabled="on === null || saving"
        @change="change"
      >
      Summarize a PR when I open it
    </label>
    <p class="text-sm text-muted-foreground">
      Your agent summarizes trusted, open PRs that aren't drafts, up to 1,500 changed lines and 50 files.
      You can ask for any other trusted PR's summary on its Overview tab.
    </p>
    <p
      v-if="error"
      role="alert"
      class="text-sm text-destructive"
    >
      {{ error }}
    </p>
  </section>
</template>
