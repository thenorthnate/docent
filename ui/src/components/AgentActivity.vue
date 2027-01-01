<script setup lang="ts">
import { onBeforeUnmount, ref, shallowRef, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { ChevronDown, ChevronUp, ShieldX } from "@lucide/vue";
import { type AgentRun, RUN_LABELS, type TranscriptEntry } from "@/lib/activity";
import { formatAge } from "@/lib/age";
import { messageOf } from "@/lib/ipc";
import { type PullRef, pullKey } from "@/lib/pull";

/**
 * The bar under the diff that opens the Agent activity drawer (PLAN §5.6):
 * the agent runs on a PR, and what happened in one. The PR and the agent
 * wrote what it shows, so all of it is plain text, never Markdown.
 */
const props = defineProps<{ pr: PullRef }>();

/** How often the open drawer asks for what has happened since. */
const REFRESH_EVERY = 1000;

const open = ref(false);
/** `null` until they've loaded. */
const runs = shallowRef<AgentRun[] | null>(null);
/** The run whose transcript shows: the newest, unless another was chosen. */
const shown = ref<number | null>(null);
const entries = shallowRef<TranscriptEntry[]>([]);
const error = ref<string | null>(null);

/** The run the user chose, which a newer one doesn't replace. */
let chosen: number | null = null;
/** The run whose transcript has been read to its end. */
let complete: number | null = null;
let timer: ReturnType<typeof setTimeout> | undefined;
/** Counts refreshes, so only the latest one started may write its answer. */
let latest = 0;

/** Reads the runs, and the transcript if there can be more of it, then does so again in a while. */
async function refresh() {
  stop();
  const id = latest;
  const { host, owner, repo, number } = props.pr;
  const pr = { host, owner, repo, number };
  try {
    const found = await invoke<AgentRun[]>("agent_activity", { pr });
    if (id !== latest) return;
    runs.value = found;
    const run = found.find((run) => run.id === chosen) ?? found[0];
    if (run && run.id !== complete) {
      const read = await invoke<TranscriptEntry[]>("agent_transcript", { pr, run: run.id });
      if (id !== latest) return;
      entries.value = read;
      shown.value = run.id;
      // It had ended before it was read, so that was all of it.
      complete = run.state === "running" ? null : run.id;
    }
    error.value = null;
  } catch (err) {
    if (id !== latest) return;
    error.value = messageOf(err);
  }
  timer = setTimeout(refresh, REFRESH_EVERY);
}

/** Stops refreshing, and drops any answer still to come. */
function stop() {
  latest++;
  clearTimeout(timer);
}

function toggle() {
  open.value = !open.value;
  if (open.value) void refresh();
  else stop();
}

function choose(run: AgentRun) {
  chosen = run.id;
  void refresh();
}

watch(
  () => pullKey(props.pr),
  () => {
    stop();
    runs.value = null;
    shown.value = null;
    entries.value = [];
    error.value = null;
    chosen = null;
    complete = null;
    if (open.value) void refresh();
  },
);
onBeforeUnmount(stop);

const TOOL_STATUS = { pending: "", in_progress: "Running", completed: "Done", failed: "Failed" };

const startedAt = (run: AgentRun) => new Date(run.id).toISOString();
</script>

<template>
  <section
    aria-label="Agent activity"
    class="shrink-0 border-t text-sm"
  >
    <button
      type="button"
      aria-controls="agent-activity"
      :aria-expanded="open"
      class="flex w-full items-center gap-2 px-6 py-1.5 text-muted-foreground hover:bg-muted hover:text-foreground"
      @click="toggle"
    >
      <component
        :is="open ? ChevronDown : ChevronUp"
        class="size-4"
        aria-hidden="true"
      />
      Agent activity
    </button>
    <div
      v-if="open"
      id="agent-activity"
      class="flex h-[40vh] flex-col border-t"
    >
      <p
        v-if="error"
        role="alert"
        class="shrink-0 px-6 py-2 break-words text-destructive"
      >
        {{ error }}
      </p>
      <p
        v-if="runs?.length === 0"
        class="px-6 py-3 text-muted-foreground"
      >
        No agent has run on this PR yet.
      </p>
      <div
        v-else-if="runs"
        class="flex min-h-0 flex-1"
      >
        <ul
          aria-label="Agent runs"
          class="w-64 shrink-0 overflow-y-auto overscroll-contain border-r"
        >
          <li
            v-for="run in runs"
            :key="run.id"
          >
            <button
              type="button"
              data-testid="agent-run"
              :aria-current="run.id === shown"
              class="w-full space-y-0.5 border-b px-4 py-2 text-left hover:bg-muted aria-[current=true]:bg-muted"
              @click="choose(run)"
            >
              <span
                class="block truncate font-medium"
                :title="run.title"
              >{{ run.title }}</span>
              <span class="block truncate text-xs text-muted-foreground">{{ run.agent }} · {{ formatAge(startedAt(run)) }}</span>
              <span class="flex gap-2 text-xs">
                <span :class="run.state === 'failed' ? 'text-destructive' : 'text-muted-foreground'">{{ RUN_LABELS[run.state] }}</span>
                <span
                  v-if="run.refused"
                  data-testid="refused-count"
                  class="font-medium text-destructive"
                >{{ run.refused }} refused</span>
              </span>
            </button>
          </li>
        </ul>
        <ol
          data-testid="transcript"
          aria-label="Transcript"
          class="min-w-0 flex-1 space-y-2 overflow-y-auto overscroll-contain px-4 py-3"
        >
          <li
            v-for="(entry, i) in entries"
            :key="`${shown}-${i}`"
          >
            <details v-if="entry.kind === 'started'">
              <summary class="cursor-pointer font-medium">
                Prompt
              </summary>
              <pre class="mt-1 rounded-md border bg-muted/40 px-3 py-2 font-mono text-xs break-words whitespace-pre-wrap">{{ entry.prompt }}</pre>
            </details>
            <div v-else-if="entry.kind === 'text'">
              <p class="font-medium">
                Agent
              </p>
              <p class="break-words whitespace-pre-wrap">
                {{ entry.text }}
              </p>
            </div>
            <p
              v-else-if="entry.kind === 'tool'"
              class="break-words text-muted-foreground"
            >
              Tool: <span class="font-mono text-xs">{{ entry.title ?? "a tool" }}</span>
              <template v-if="entry.status && TOOL_STATUS[entry.status]">
                · {{ TOOL_STATUS[entry.status] }}
              </template>
            </p>
            <p
              v-else-if="entry.kind === 'permission' && entry.allowed"
              class="break-words text-muted-foreground"
            >
              Allowed: <span class="font-mono text-xs">{{ entry.tool }}</span>
            </p>
            <p
              v-else-if="entry.kind === 'permission'"
              data-testid="refused"
              class="flex items-start gap-2 rounded-md border border-destructive/50 bg-destructive/10 px-3 py-2 text-destructive"
            >
              <ShieldX
                class="mt-0.5 size-4 shrink-0"
                aria-hidden="true"
              />
              <span class="min-w-0 break-words"><span class="font-medium">Refused:</span> <span class="font-mono text-xs">{{ entry.tool }}</span></span>
            </p>
            <p
              v-else-if="entry.kind === 'truncated'"
              class="text-muted-foreground"
            >
              The agent sent too much to keep. Its later text and tool calls aren't here, but permission requests are.
            </p>
            <p
              v-else
              class="break-words"
              :class="entry.state === 'failed' ? 'text-destructive' : 'text-muted-foreground'"
            >
              {{ RUN_LABELS[entry.state] }}<template v-if="entry.error">
                : {{ entry.error }}
              </template>
            </p>
          </li>
        </ol>
      </div>
    </div>
  </section>
</template>
