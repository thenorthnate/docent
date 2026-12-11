<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { storeToRefs } from "pinia";
import { ShieldAlert } from "@lucide/vue";
import {
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogOverlay,
  DialogPortal,
  DialogRoot,
  DialogTitle,
  DialogTrigger,
} from "reka-ui";
import { Button } from "@/components/ui/button";
import { messageOf } from "@/lib/ipc";
import { type PullTrust, useTrustStore } from "@/stores/trust";

/**
 * The trust card and its dialog (PLAN §5.6), shown while the open PR is
 * untrusted or its trust can't be checked.
 */
const store = useTrustStore();
const { pr, trust, error } = storeToRefs(store);

/** Why trusting the repo wouldn't cover this PR. */
const NOT_COVERED: Partial<Record<PullTrust["head_repo"], string>> = {
  fork: "It comes from a fork, so trusting the repo doesn't cover it.",
  unknown: "Docent can't tell which repo its branch is in, so trusting the repo doesn't cover it.",
};
const notCovered = computed(() => (trust.value ? NOT_COVERED[trust.value.head_repo] : undefined));

const open = ref(false);
const saving = ref(false);
/** Why the answer could not be saved. */
const saveError = ref<string | null>(null);
watch(open, () => (saveError.value = null));
// A dialog left open must not become one for the next PR's repo.
watch(pr, () => {
  open.value = false;
  saving.value = false;
});

async function trustRepo() {
  if (saving.value) return;
  const at = pr.value;
  saving.value = true;
  saveError.value = null;
  try {
    await store.trustRepo();
    if (pr.value === at) open.value = false;
  } catch (err) {
    if (pr.value === at) saveError.value = messageOf(err);
  } finally {
    if (pr.value === at) saving.value = false;
  }
}
</script>

<template>
  <section
    v-if="pr && (error || (trust && !trust.trusted))"
    data-testid="trust-card"
    aria-labelledby="trust-card-heading"
    class="space-y-2 rounded-md border border-amber-600/40 bg-amber-500/10 p-3"
  >
    <h2
      id="trust-card-heading"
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
    <p v-else-if="notCovered">
      {{ notCovered }}
    </p>
    <DialogRoot
      v-else
      v-model:open="open"
    >
      <DialogTrigger as-child>
        <Button size="sm">
          Trust repo…
        </Button>
      </DialogTrigger>
      <DialogPortal>
        <DialogOverlay class="fixed inset-0 z-50 bg-black/50" />
        <DialogContent
          class="fixed left-1/2 top-1/2 z-50 w-full max-w-md -translate-x-1/2 -translate-y-1/2 space-y-4 rounded-lg border bg-background p-5 text-sm shadow-lg"
        >
          <DialogTitle class="text-base font-semibold">
            Trust this repo?
          </DialogTitle>
          <DialogDescription as-child>
            <div class="space-y-2">
              <p class="break-words font-medium">
                {{ pr.owner }}/{{ pr.repo }} on {{ pr.host }}
              </p>
              <p>
                This lets your agents work on this PR, and on every PR from the repo's own branches, now and after new
                commits. PRs from forks stay untrusted.
              </p>
              <p>
                Docent tells agents to only read, but that is best-effort, not guaranteed. Code or comments in a PR
                could trick an agent into changing files or running commands on your machine. Only trust a repo if you
                trust everyone who can push to it.
              </p>
            </div>
          </DialogDescription>
          <p
            v-if="saveError"
            role="alert"
            class="break-words text-destructive"
          >
            {{ saveError }}
          </p>
          <div class="flex justify-end gap-2">
            <DialogClose as-child>
              <Button variant="ghost">
                Cancel
              </Button>
            </DialogClose>
            <Button
              :disabled="saving"
              @click="trustRepo"
            >
              Trust repo and all future branches
            </Button>
          </div>
        </DialogContent>
      </DialogPortal>
    </DialogRoot>
  </section>
</template>
