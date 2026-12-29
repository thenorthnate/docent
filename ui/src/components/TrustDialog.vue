<script setup lang="ts">
import { ref, watch } from "vue";
import { storeToRefs } from "pinia";
import { DialogClose, DialogContent, DialogDescription, DialogOverlay, DialogPortal, DialogRoot, DialogTitle } from "reka-ui";
import { Button } from "@/components/ui/button";
import { messageOf } from "@/lib/ipc";
import { useTrustStore } from "@/stores/trust";

/** Asks whether to trust the open PR's repo (PLAN §5.6). The trust card and the `?` open it, through the store. */
const store = useTrustStore();
const { pr, asking } = storeToRefs(store);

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

async function trustRepo() {
  if (saving.value) return;
  const at = pr.value;
  saving.value = true;
  saveError.value = null;
  try {
    await store.trustRepo();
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
        class="fixed left-1/2 top-1/2 z-50 w-full max-w-md -translate-x-1/2 -translate-y-1/2 space-y-4 rounded-lg border bg-background p-5 text-sm shadow-lg"
        @close-auto-focus="returnFocus"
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
</template>
