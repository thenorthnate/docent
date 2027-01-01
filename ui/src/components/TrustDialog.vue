<script setup lang="ts">
import { ref, watch } from "vue";
import { storeToRefs } from "pinia";
import { DialogClose, DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from "reka-ui";
import { Button } from "@/components/ui/button";
import { messageOf } from "@/lib/ipc";
import { useTrustStore } from "@/stores/trust";

/** Asks whether to trust the open PR's repo, its branch, or only the PR (PLAN §5.6). The trust card and the `?` open it, through the store. */
const store = useTrustStore();
const { pr, trust, asking, offersRepo, offeredHead } = storeToRefs(store);

const saving = ref(false);
/** Why the answer could not be saved. */
const saveError = ref<string | null>(null);
/** What had the keyboard when the dialog opened. It gets it back, as there is no `DialogTrigger` to. */
let opener: Element | null = null;
watch(asking, (opening) => {
  saveError.value = null;
  if (opening) opener = document.activeElement;
});

function returnFocus(event: Event) {
  event.preventDefault();
  const focused = document.activeElement;
  // Trusting may already have put the cursor in Explain's question box.
  if (focused !== document.body && !(event.target as Element).contains(focused)) return;
  if (opener instanceof HTMLElement) opener.focus();
}
// The store closes the dialog when another PR opens.
watch(pr, () => (saving.value = false));

/** Saves the user's answer with `grant`, then closes. */
async function save(grant: () => Promise<void>) {
  if (saving.value) return;
  const at = pr.value;
  saving.value = true;
  saveError.value = null;
  try {
    await grant();
    if (pr.value === at) asking.value = false;
  } catch (err) {
    if (pr.value === at) saveError.value = messageOf(err);
  } finally {
    if (pr.value === at) saving.value = false;
  }
}
</script>

<template>
  <DialogRoot
    v-if="pr"
    v-model:open="asking"
  >
    <DialogPortal>
      <DialogOverlay class="fixed inset-0 z-50 bg-black/50" />
      <DialogContent
        class="fixed left-1/2 top-1/2 z-50 w-full max-w-xl -translate-x-1/2 -translate-y-1/2 space-y-4 rounded-lg border bg-background p-5 text-sm shadow-lg"
        @close-auto-focus="returnFocus"
      >
        <DialogTitle class="text-base font-semibold">
          {{ offersRepo ? "Trust this repo or branch?" : "Trust this PR?" }}
        </DialogTitle>
        <DialogDescription as-child>
          <div class="space-y-2">
            <p class="break-words font-medium">
              {{ pr.owner }}/{{ pr.repo }}{{ offersRepo ? "" : `#${pr.number}` }} on {{ pr.host }}
            </p>
            <p v-if="offersRepo">
              Trusting the repo lets your agents work on this PR, and on every PR from the repo's own branches, now and
              after new commits. PRs from forks stay untrusted.
            </p>
            <p
              v-if="offeredHead"
              class="break-words"
            >
              <template v-if="offersRepo">
                Trusting only the branch covers
                <code class="font-mono">{{ trust?.branch }}</code> at
              </template>
              <template v-else>
                This lets your agents work on this PR at
              </template>
              <code
                class="font-mono"
                :title="offeredHead"
              >{{ offeredHead.slice(0, 7) }}</code>. New commits reset it, so you're asked again after each push.
            </p>
            <p>
              Docent tells agents to only read, but that is best-effort, not guaranteed. Code or comments in a PR
              could trick an agent into changing files or running commands on your machine.
              <template v-if="offersRepo">
                Only trust a repo if you trust everyone who can push to it.
              </template>
              <template v-else>
                Look at its changes before you trust it.
              </template>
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
        <div class="flex flex-wrap justify-end gap-2">
          <DialogClose as-child>
            <Button variant="ghost">
              Cancel
            </Button>
          </DialogClose>
          <Button
            v-if="offeredHead"
            :variant="offersRepo ? 'outline' : 'default'"
            :disabled="saving"
            @click="save(() => store.trustHead(offeredHead!))"
          >
            {{ offersRepo ? "Trust this branch only" : "Trust this PR" }}
          </Button>
          <Button
            v-if="offersRepo"
            :disabled="saving"
            @click="save(store.trustRepo)"
          >
            Trust repo and all future branches
          </Button>
        </div>
      </DialogContent>
    </DialogPortal>
  </DialogRoot>
</template>
