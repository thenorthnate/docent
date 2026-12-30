<script setup lang="ts">
import { onBeforeUnmount, ref, watch } from "vue";
import { useRouter } from "vue-router";
import { invoke } from "@tauri-apps/api/core";
import CloneButton from "@/components/CloneButton.vue";
import { Button } from "@/components/ui/button";
import { formatAge } from "@/lib/age";
import { formatBytes } from "@/lib/bytes";
import { messageOf } from "@/lib/ipc";
import { useClonesStore } from "@/stores/clones";
import { useReviewStore } from "@/stores/review";

const props = defineProps<{ host: string; owner: string; repo: string; number: number }>();
const emit = defineEmits<{ ready: [headSha: string] }>();

/** A watched repo, as the Rust core reports it. */
type WatchedRepo = { id: number; owner: string; name: string; local_path: string | null };
/**
 * What `open_pr_worktree` reports (PLAN §5.7). `last_opened` is when the PR was
 * opened before this, in milliseconds since the Unix epoch.
 */
type Opened =
  | { status: "ready"; path: string; head_sha: string; last_opened: number | null }
  | { status: "unbound"; repo: WatchedRepo };
type State = { status: "preparing" } | Opened | { status: "error"; message: string };

const state = ref<State>({ status: "preparing" });
const binding = ref(false);
const clones = useClonesStore();
const review = useReviewStore();
const router = useRouter();
/** The bytes the worktree takes up; `null` until measured, or if it can't be. */
const diskUse = ref<number | null>(null);
const removing = ref(false);
/** Why the worktree was not removed. */
const removeError = ref<string | null>(null);
/** Counts requests, so an answer for a PR we've navigated away from is dropped. */
let latest = 0;

async function open() {
  const request = ++latest;
  const clonesBefore = clones.finished;
  state.value = { status: "preparing" };
  diskUse.value = null;
  removing.value = false;
  removeError.value = null;
  try {
    const opened = await invoke<Opened>("open_pr_worktree", {
      host: props.host,
      owner: props.owner,
      repo: props.repo,
      number: props.number,
    });
    if (request !== latest) return;
    // A clone that finished meanwhile may be this repo's.
    if (opened.status === "unbound" && clones.finished !== clonesBefore) return await open();
    state.value = opened;
    if (opened.status === "ready") {
      emit("ready", opened.head_sha);
      void measure(request);
    }
  } catch (err) {
    if (request === latest) state.value = { status: "error", message: messageOf(err) };
  }
}

/** Measures the worktree on its own, as reading all of it can take a while. */
async function measure(request: number) {
  try {
    const used = await invoke<number>("worktree_disk_use", { pr: { ...props } });
    if (request === latest) diskUse.value = used;
  } catch {
    // The line does without it.
  }
}

/** Removes the worktree and leaves the PR, as staying on it would open it again. */
async function remove() {
  const request = latest;
  removing.value = true;
  removeError.value = null;
  try {
    await review.removeWorktree({ ...props });
    if (request === latest) await router.replace({ name: "review" });
  } catch (err) {
    if (request === latest) removeError.value = messageOf(err);
  } finally {
    if (request === latest) removing.value = false;
  }
}

/** Leaving the page drops what is still being asked for. */
onBeforeUnmount(() => latest++);

/** How long ago `time` was, like `3d ago`. */
function ago(time: number): string {
  const age = formatAge(new Date(time).toISOString());
  return age === "just now" ? age : `${age} ago`;
}

/** The core opens the folder picker and checks the clone; `null` means cancelled. */
async function bind(id: number) {
  binding.value = true;
  try {
    const bound = await invoke<WatchedRepo | null>("bind_repo", { id });
    if (bound) await open();
  } catch (err) {
    state.value = { status: "error", message: messageOf(err) };
  } finally {
    binding.value = false;
  }
}

watch(() => [props.host, props.owner, props.repo, props.number], open, { immediate: true });
// The clone may have been started elsewhere, such as Settings → Repositories.
watch(
  () => clones.finished,
  () => {
    if (state.value.status === "unbound") void open();
  },
);
</script>

<template>
  <div
    data-testid="worktree"
    class="text-sm"
  >
    <p
      v-if="state.status === 'preparing'"
      class="text-muted-foreground"
    >
      Preparing worktree…
    </p>
    <div
      v-else-if="state.status === 'ready'"
      class="flex flex-wrap items-center gap-x-4 gap-y-1 text-muted-foreground"
    >
      <p>
        Worktree ready at
        <code
          class="font-mono"
          :title="state.path"
        >{{ state.head_sha.slice(0, 7) }}</code>
      </p>
      <p
        v-if="diskUse !== null"
        class="tabular-nums"
        title="Disk space the worktree uses"
      >
        {{ formatBytes(diskUse) }}
      </p>
      <p
        v-if="state.last_opened"
        :title="new Date(state.last_opened).toLocaleString()"
      >
        Last opened {{ ago(state.last_opened) }}
      </p>
      <Button
        variant="outline"
        size="xs"
        title="Free the disk space. Your comments and Viewed ticks stay for when you open the PR again."
        :disabled="removing"
        @click="remove"
      >
        {{ removing ? "Removing…" : "Remove" }}
      </Button>
      <p
        v-if="removeError"
        role="alert"
        class="text-destructive"
      >
        {{ removeError }}
      </p>
    </div>
    <div
      v-else-if="state.status === 'unbound'"
      class="space-y-2"
    >
      <p class="text-muted-foreground">
        {{ state.repo.owner }}/{{ state.repo.name }} isn't bound to a local clone yet. Docent reads PRs from
        a clone on this machine.
      </p>
      <div class="flex flex-wrap gap-1">
        <Button
          variant="outline"
          size="xs"
          :disabled="binding || state.repo.id in clones.running"
          @click="bind(state.repo.id)"
        >
          Bind
        </Button>
        <CloneButton
          :id="state.repo.id"
          :disabled="binding"
        />
      </div>
    </div>
    <div
      v-else
      class="flex items-center gap-2"
    >
      <p
        role="alert"
        class="text-destructive"
      >
        {{ state.message }}
      </p>
      <Button
        variant="outline"
        size="xs"
        @click="open"
      >
        Retry
      </Button>
    </div>
  </div>
</template>
