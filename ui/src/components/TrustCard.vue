<script setup lang="ts">
import { computed, useId } from "vue";
import { storeToRefs } from "pinia";
import { ShieldAlert } from "@lucide/vue";
import { Button } from "@/components/ui/button";
import { type PullTrust, useTrustStore } from "@/stores/trust";

/**
 * The trust card (PLAN §5.6), shown while the open PR is untrusted or its
 * trust can't be checked. Its button opens `TrustDialog`.
 */
const store = useTrustStore();
const { pr, trust, error, offersRepo, offers } = storeToRefs(store);
/** The card is in more than one of the panel's tabs. */
const headingId = useId();

/** Why trusting the repo wouldn't cover this PR. */
const NOT_COVERED: Partial<Record<PullTrust["head_repo"], string>> = {
  fork: "It comes from a fork, so trusting the repo doesn't cover it.",
  unknown: "Docent can't tell which repo its branch is in, so trusting the repo doesn't cover it.",
};
const notCovered = computed(() => (trust.value ? NOT_COVERED[trust.value.head_repo] : undefined));
/** What trust at one commit covers. */
const scope = computed(() => (offersRepo.value ? "branch" : "PR"));
</script>

<template>
  <section
    v-if="pr && (error || (trust && !trust.trusted))"
    data-testid="trust-card"
    :aria-labelledby="headingId"
    class="space-y-2 rounded-md border border-amber-600/40 bg-amber-500/10 p-3"
  >
    <h2
      :id="headingId"
      class="flex items-center gap-2 font-medium text-amber-600 dark:text-amber-400"
    >
      <ShieldAlert
        class="size-4 shrink-0"
        aria-hidden="true"
      />
      Agents are off for this PR
    </h2>
    <template v-if="error">
      <p
        role="alert"
        class="break-words text-destructive"
      >
        Docent couldn't check whether it's trusted. {{ error }}
      </p>
      <Button
        variant="outline"
        size="sm"
        @click="store.load()"
      >
        Retry
      </Button>
    </template>
    <template v-else>
      <p v-if="trust?.reset">
        New commits reset your trust in this {{ scope }}. Look at them before you trust it again.
      </p>
      <p v-if="notCovered">
        {{ notCovered }}
        <template v-if="!offers">
          You can trust just this PR once its worktree is ready.
        </template>
      </p>
      <Button
        v-if="offers"
        size="sm"
        aria-haspopup="dialog"
        @click="store.ask()"
      >
        {{ offersRepo ? "Trust…" : "Trust this PR…" }}
      </Button>
    </template>
  </section>
</template>
