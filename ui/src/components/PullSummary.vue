<script setup lang="ts">
import { computed } from "vue";
import { RouterLink } from "vue-router";
import { storeToRefs } from "pinia";
import MarkdownView from "@/components/MarkdownView.vue";
import TrustCard from "@/components/TrustCard.vue";
import { Button } from "@/components/ui/button";
import { useSummaryStore } from "@/stores/summary";
import { useTrustStore } from "@/stores/trust";

/** The agent's summary of the open PR (PLAN §5.4), or the trust card while the PR is untrusted. */
const summary = useSummaryStore();
const { trusted, state, text, error, heldBack } = storeToRefs(summary);
const { pr, trust, error: trustError } = storeToRefs(useTrustStore());

/** Why it didn't start by itself. */
const why = computed(() => {
  const held = heldBack.value;
  switch (held?.kind) {
    case "draft":
      return "This PR is a draft, so it isn't summarized until you ask.";
    case "closed":
      return "This PR is closed, so it isn't summarized until you ask.";
    case "switched_off":
      return "Automatic summaries are off in Settings.";
    case "too_large":
      return `This PR changes ${held.lines.toLocaleString("en-US")} lines in ${held.files} files, so it isn't summarized until you ask.`;
    case "untrusted":
      return "Agents don't run on this PR until you trust it.";
    default:
      return null;
  }
});

const status = computed(() => {
  switch (state.value) {
    case "waiting":
      return "Waiting for the PR's files…";
    case "checking":
      return "Looking for a summary…";
    case "running":
      return text.value ? "Your agent is writing…" : "Asking your agent…";
    case "finished":
      return "Written by your agent";
    case "cancelled":
      return "Cancelled";
    case "failed":
      return "No summary";
    default:
      return "";
  }
});
</script>

<template>
  <section
    aria-label="Summary"
    class="space-y-2 rounded-md border p-4 text-sm"
  >
    <h2 class="font-semibold">
      Summary
    </h2>
    <template v-if="trusted">
      <MarkdownView
        v-if="text"
        data-testid="summary-text"
        :source="text"
      />
      <p
        v-if="heldBack?.kind === 'no_profile'"
        class="text-muted-foreground"
      >
        {{ pr?.owner }}/{{ pr?.repo }} has no agent profile.
        <RouterLink
          :to="{ name: 'settings-repositories' }"
          class="underline underline-offset-2"
        >
          Choose one in Settings
        </RouterLink>
      </p>
      <p
        v-else-if="why"
        class="text-muted-foreground"
      >
        {{ why }}
      </p>
      <p
        v-if="error"
        role="alert"
        class="break-words text-destructive"
      >
        {{ error }}
      </p>
      <div class="flex items-center justify-between gap-2">
        <p
          role="status"
          class="text-xs text-muted-foreground"
        >
          {{ status }}
        </p>
        <Button
          v-if="state === 'running'"
          variant="outline"
          size="xs"
          @click="summary.cancel"
        >
          Cancel
        </Button>
        <Button
          v-else-if="state !== 'waiting' && state !== 'checking'"
          variant="outline"
          size="xs"
          @click="summary.summarize"
        >
          {{ state === "finished" ? "Re-run" : "Summarize" }}
        </Button>
      </div>
    </template>
    <p
      v-else-if="!trust && !trustError"
      class="text-muted-foreground"
    >
      Checking whether this PR is trusted…
    </p>
    <TrustCard v-else />
  </section>
</template>
