<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted } from "vue";
import { storeToRefs } from "pinia";
import { useRouter } from "vue-router";
import InboxPreview from "@/components/InboxPreview.vue";
import InboxList from "@/components/InboxList.vue";
import { pullKey } from "@/lib/pull";
import { useInboxStore, type PullSummary } from "@/stores/inbox";

const router = useRouter();
const { selectedSection, selectedPullKey } = storeToRefs(useInboxStore());
/** The rows of the section the list shows. */
const pulls = computed(() => selectedSection.value.pulls);
const selectedIndex = computed(() => pulls.value.findIndex((pr) => pullKey(pr) === selectedPullKey.value));
/** The selected PR, or `null` once a reload no longer lists it. */
const selected = computed(() => pulls.value[selectedIndex.value] ?? null);

/** Moves the selection by `step` rows, from the top when nothing is selected, stopping at the ends. */
function move(step: number) {
  if (!pulls.value.length) return;
  const at = selectedIndex.value;
  const next = at === -1 ? 0 : Math.min(Math.max(at + step, 0), pulls.value.length - 1);
  selectedPullKey.value = pullKey(pulls.value[next]);
}

function open(pr: PullSummary) {
  void router.push({
    name: "review-pr",
    params: { host: pr.host, owner: pr.owner, repo: pr.repo, number: String(pr.number) },
  });
}

/** Whether a key press belongs to something the user is typing into. */
function isTyping(target: EventTarget | null) {
  return target instanceof HTMLElement && (target.isContentEditable || target.closest("input, textarea, select") !== null);
}

function onKeydown(event: KeyboardEvent) {
  if (event.defaultPrevented || event.altKey || event.ctrlKey || event.metaKey || isTyping(event.target)) return;
  if (event.key === "Enter") {
    // A focused button or link handles its own Enter.
    if (!selected.value || (event.target instanceof Element && event.target.closest("a, button"))) return;
    event.preventDefault();
    open(selected.value);
    return;
  }
  const step = { j: 1, ArrowDown: 1, k: -1, ArrowUp: -1 }[event.key];
  if (step === undefined) return;
  event.preventDefault();
  move(step);
}

onMounted(() => document.addEventListener("keydown", onKeydown));
onBeforeUnmount(() => document.removeEventListener("keydown", onKeydown));
</script>

<template>
  <div class="flex h-full">
    <!-- `relative`, so it clips the rows' `sr-only` labels, as `<main>` does in App.vue. -->
    <div class="relative min-w-0 flex-1 space-y-4 overflow-y-auto p-6">
      <h1 class="text-lg font-semibold">
        Inbox
      </h1>
      <InboxList
        v-model:selected-pull="selectedPullKey"
        @open="open"
      />
    </div>
    <aside class="w-96 shrink-0 overflow-y-auto border-l p-6">
      <InboxPreview
        :pull="selected"
        @open="open"
      />
    </aside>
  </div>
</template>
