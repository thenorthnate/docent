<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { RouterLink } from "vue-router";
import { storeToRefs } from "pinia";
import { invoke } from "@tauri-apps/api/core";
import MarkdownView from "@/components/MarkdownView.vue";
import TrustCard from "@/components/TrustCard.vue";
import { Button } from "@/components/ui/button";
import { hunkPlace } from "@/lib/hunkAt";
import { messageOf } from "@/lib/ipc";
import type { ProfileChoice } from "@/lib/profileChoices";
import { useExplainStore } from "@/stores/explain";
import { useTrustStore } from "@/stores/trust";

/**
 * The review panel's Explain tab (PLAN §5.5): the hunk whose `?` was clicked,
 * and the agent's answer. Before that, what is still missing for an agent to
 * explain it: trust in the PR, then a profile for its repo.
 */
const explain = useExplainStore();
const { subject, run } = storeToRefs(explain);
const { pr, trust, error: trustError } = storeToRefs(useTrustStore());
const trusted = computed(() => trust.value?.trusted === true);

/** The PR's repo and the profile it uses, as `pull_profile` reports them, and the saved profiles. */
type Setup = { repo_id: number; profile_id: number | null; profiles: ProfileChoice[] };
/** `null` until read. */
const setup = shallowRef<Setup | null>(null);
const error = ref<string | null>(null);
const saving = ref(false);
const profile = computed(() => setup.value?.profiles.find((p) => p.id === setup.value?.profile_id));

/** How the answer is going. */
const status = computed(() => {
  const name = profile.value?.name;
  if (run.value?.state === "finished") return `Explained by ${name}`;
  if (run.value?.state === "failed") return `${name} didn't finish`;
  if (run.value?.state === "cancelled") return "Cancelled";
  return run.value?.text ? `${name} is explaining…` : `Asking ${name}…`;
});

/** Counts loads, so only the latest one started may write its answer. */
let latest = 0;

async function load() {
  const id = ++latest;
  error.value = null;
  if (!subject.value || !trusted.value) {
    setup.value = null;
    return;
  }
  try {
    const [used, profiles] = await Promise.all([
      invoke<Omit<Setup, "profiles">>("pull_profile", { pr: pr.value }),
      invoke<ProfileChoice[]>("list_agent_profiles"),
    ]);
    if (id !== latest) return;
    setup.value = { ...used, profiles };
    if (profile.value && !run.value) void explain.start();
  } catch (err) {
    if (id !== latest) return;
    setup.value = null;
    error.value = messageOf(err);
  }
}
// Asked again for each `?`, as the profile may have changed in Settings.
watch([subject, trusted], load, { immediate: true });

// Leaving the review page. Coming back opens the PR afresh, with no hunk asked about.
onBeforeUnmount(explain.forget);

/** Saves the choice as the repo's own profile. */
async function choose(event: Event) {
  const select = event.target as HTMLSelectElement;
  const chosen = Number(select.value);
  // Shows what is saved until the choice is, in case that fails.
  select.value = "";
  const at = setup.value;
  if (!at || saving.value) return;
  saving.value = true;
  try {
    await invoke("set_repo_profile", { id: at.repo_id, profile: chosen });
    await load();
  } catch (err) {
    if (setup.value === at) error.value = messageOf(err);
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <div class="space-y-3">
    <p
      v-if="subject"
      data-testid="explain-place"
      class="truncate font-mono text-xs text-muted-foreground"
      :title="`${subject.file.path}, ${hunkPlace(subject.hunk)}`"
    >
      {{ subject.file.path }}, {{ hunkPlace(subject.hunk) }}
    </p>
    <p
      v-else
      class="text-muted-foreground"
    >
      Hover a changed line and click ? to have an agent explain it.
    </p>
    <TrustCard />
    <template v-if="subject">
      <p
        v-if="!trust && !trustError"
        class="text-muted-foreground"
      >
        Checking whether this PR is trusted…
      </p>
      <template v-if="error">
        <p
          role="alert"
          class="break-words text-destructive"
        >
          {{ error }}
        </p>
        <Button
          v-if="!setup"
          variant="outline"
          size="xs"
          @click="load"
        >
          Retry
        </Button>
      </template>
      <template v-if="setup">
        <template v-if="profile">
          <MarkdownView
            v-if="run?.text"
            data-testid="explain-answer"
            :source="run.text"
          />
          <p
            v-if="run?.state === 'failed'"
            role="alert"
            class="break-words text-destructive"
          >
            {{ run.error }}
          </p>
          <div class="flex items-center justify-between gap-2">
            <p
              role="status"
              class="min-w-0 truncate text-xs text-muted-foreground"
            >
              {{ status }}
            </p>
            <Button
              v-if="run?.state === 'running'"
              variant="outline"
              size="xs"
              @click="explain.cancel"
            >
              Cancel
            </Button>
            <Button
              v-else-if="run && run.state !== 'finished'"
              variant="outline"
              size="xs"
              @click="explain.start"
            >
              {{ run.state === "failed" ? "Retry" : "Ask again" }}
            </Button>
          </div>
        </template>
        <label
          v-else-if="setup.profiles.length"
          class="block space-y-1.5"
        >
          <span>
            Choose the agent profile for {{ pr?.owner }}/{{ pr?.repo }}. You can change it in Settings → Repositories.
          </span>
          <select
            :disabled="saving"
            class="h-7 w-full rounded-lg border bg-background px-2 text-xs"
            @change="choose"
          >
            <option
              value=""
              disabled
              selected
            >
              Choose a profile
            </option>
            <option
              v-for="p in setup.profiles"
              :key="p.id"
              :value="p.id"
            >
              {{ p.name }}
            </option>
          </select>
        </label>
        <p v-else>
          Explain needs an agent profile, and none are saved.
          <RouterLink
            :to="{ name: 'settings-agents' }"
            class="underline underline-offset-2"
          >
            Add one in Settings
          </RouterLink>
        </p>
      </template>
    </template>
  </div>
</template>
