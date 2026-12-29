<script setup lang="ts">
import { computed, nextTick, useTemplateRef, watch } from "vue";
import { RouterLink } from "vue-router";
import { storeToRefs } from "pinia";
import { ChevronDown, ChevronRight } from "@lucide/vue";
import MarkdownView from "@/components/MarkdownView.vue";
import TrustCard from "@/components/TrustCard.vue";
import { Button } from "@/components/ui/button";
import { placeIn } from "@/lib/hunkAt";
import { type Asked, type ExplainBox, useExplainStore } from "@/stores/explain";
import { useTrustStore } from "@/stores/trust";

/**
 * The orange box under a line that was asked about (PLAN §5.5). Collapsed, it
 * says how many questions there are. Expanded, it lists them, each with an
 * arrow for its answer, then a field for another. Before that field comes
 * what is still missing for an agent to be asked: trust in the PR, then a
 * profile for its repo.
 */
const { box } = defineProps<{ box: ExplainBox }>();

const explain = useExplainStore();
const { focusing, keptError, trusted, setup, setupError, saving, profile } = storeToRefs(explain);
const { pr, trust, error: trustError } = storeToRefs(useTrustStore());

const label = computed(() => {
  const place = placeIn(box.hunk, box.at);
  const { length } = box.asked;
  if (box.asked.some(({ state }) => state === "running")) return `Answering… · ${place}`;
  if (length > 0) return `${length} ${length === 1 ? "question" : "questions"} · ${place}`;
  return box.open ? `Ask about ${place}` : `Unsent question · ${place}`;
});

const field = useTemplateRef<HTMLTextAreaElement>("field");
watch(
  [field, focusing],
  async ([element, wanted]) => {
    if (!element || wanted !== box) return;
    focusing.value = null;
    // The box is made before CodeMirror puts it in the page.
    await nextTick();
    element.focus();
  },
  { immediate: true, flush: "post" },
);

/** How an answer is going. */
function statusOf({ state, text }: Asked): string {
  const name = profile.value?.name ?? "The agent";
  if (state === "finished") return profile.value ? `Answered by ${name}` : "Answered";
  if (state === "failed") return `${name} didn't finish`;
  if (state === "cancelled") return "Cancelled";
  return text ? `${name} is answering…` : `Asking ${name}…`;
}

const AGAIN = { finished: "Re-run", failed: "Retry", cancelled: "Ask again" };

/** Enter sends the question, and Shift+Enter starts a new line. */
function onEnter(event: KeyboardEvent) {
  // This one ends an input method's word. WebKit only says so in `keyCode`.
  if (event.shiftKey || event.isComposing || event.keyCode === 229) return;
  event.preventDefault();
  // A held key, such as the Enter that pressed the `?`.
  if (event.repeat) return;
  // Pressed once too often, which would ask for an explanation too. The button still does.
  if (box.asked.length > 0 && !box.draft.trim()) return;
  void explain.ask(box);
}

function choose(event: Event) {
  const select = event.target as HTMLSelectElement;
  const chosen = Number(select.value);
  // Shows what is saved until the choice is, in case that fails.
  select.value = "";
  void explain.chooseProfile(chosen);
}
</script>

<template>
  <section
    data-testid="explain-box"
    :aria-label="label"
    class="overflow-hidden rounded-md border border-orange-600/40 bg-background font-sans text-sm"
  >
    <button
      type="button"
      data-testid="explain-toggle"
      class="flex w-full cursor-pointer items-center gap-1 bg-orange-500/15 px-2 py-0.5 text-left text-xs font-medium text-orange-700 hover:bg-orange-500/25 dark:text-orange-300"
      :aria-expanded="box.open"
      @click="explain.toggle(box)"
    >
      <component
        :is="box.open ? ChevronDown : ChevronRight"
        class="size-3.5 shrink-0"
        aria-hidden="true"
      />
      {{ label }}
    </button>
    <div
      v-if="box.open"
      class="space-y-3 border-t border-orange-600/40 bg-orange-500/5 px-3 py-2"
    >
      <p
        v-if="keptError"
        role="alert"
        class="break-words text-destructive"
      >
        Couldn't read earlier answers. {{ keptError }}
      </p>
      <ol
        v-if="box.asked.length"
        class="space-y-2"
      >
        <li
          v-for="asked in box.asked"
          :key="asked.question"
          class="space-y-1.5"
        >
          <button
            type="button"
            data-testid="explain-question"
            class="flex w-full cursor-pointer items-start gap-1 rounded text-left font-medium hover:bg-orange-500/10"
            :aria-expanded="asked.open"
            @click="explain.toggleAnswer(asked)"
          >
            <component
              :is="asked.open ? ChevronDown : ChevronRight"
              class="mt-0.5 size-3.5 shrink-0"
              aria-hidden="true"
            />
            <span class="min-w-0 break-words whitespace-pre-wrap">{{ asked.question || "Explain this change" }}</span>
          </button>
          <div
            v-if="asked.open"
            class="space-y-1.5 pl-4.5"
          >
            <MarkdownView
              v-if="asked.text"
              data-testid="explain-answer"
              :source="asked.text"
            />
            <p
              v-if="asked.error"
              role="alert"
              class="break-words text-destructive"
            >
              {{ asked.error }}
            </p>
            <div class="flex items-center justify-between gap-2">
              <p
                role="status"
                class="min-w-0 truncate text-xs text-muted-foreground"
              >
                {{ statusOf(asked) }}
              </p>
              <Button
                v-if="asked.state === 'running'"
                variant="outline"
                size="xs"
                @click="explain.cancel"
              >
                Cancel
              </Button>
              <Button
                v-else-if="profile"
                variant="outline"
                size="xs"
                @click="explain.again(box, asked)"
              >
                {{ AGAIN[asked.state] }}
              </Button>
            </div>
          </div>
        </li>
      </ol>
      <TrustCard />
      <p
        v-if="!trust && !trustError"
        class="text-muted-foreground"
      >
        Checking whether this PR is trusted…
      </p>
      <template v-if="setupError">
        <p
          role="alert"
          class="break-words text-destructive"
        >
          {{ setupError }}
        </p>
        <Button
          v-if="!setup"
          variant="outline"
          size="xs"
          @click="explain.loadSetup"
        >
          Retry
        </Button>
      </template>
      <template v-if="trusted && setup">
        <form
          v-if="profile"
          class="space-y-1.5"
          @submit.prevent="explain.ask(box)"
        >
          <p
            v-if="box.error"
            role="alert"
            class="break-words text-destructive"
          >
            {{ box.error }}
          </p>
          <textarea
            ref="field"
            :value="box.draft"
            aria-label="Question"
            rows="2"
            class="w-full rounded-md border bg-background px-2 py-1 font-sans text-sm"
            placeholder="Ask a question, or leave empty to have this change explained"
            @input="explain.write(box, ($event.target as HTMLTextAreaElement).value)"
            @keydown.enter="onEnter"
          />
          <Button
            type="submit"
            size="xs"
            class="max-w-full"
          >
            <span class="truncate">Ask {{ profile.name }}</span>
          </Button>
        </form>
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
    </div>
  </section>
</template>
