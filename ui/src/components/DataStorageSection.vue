<script setup lang="ts">
import { computed, onMounted, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { messageOf } from "@/lib/ipc";

/**
 * Docent's data folder as the Rust core reports it. The UI never builds
 * these paths itself. `platform` is Rust's `std::env::consts::OS`.
 */
type DataAndStorage = { path: string; platform: string; webviewFolders: string[] };

const data = ref<DataAndStorage | null>(null);
/** The last error to show, or null when there is none. */
const error = ref<string | null>(null);

/** What each platform calls showing a folder in its file manager. */
const revealLabel = computed(() => {
  switch (data.value?.platform) {
    case "macos":
      return "Reveal in Finder";
    case "windows":
      return "Show in Explorer";
    default:
      return "Open folder";
  }
});

/** The core reveals the folder it reported; the UI sends it no path. */
async function reveal() {
  error.value = null;
  try {
    await invoke("reveal_data_folder");
  } catch (err) {
    error.value = messageOf(err);
  }
}

onMounted(async () => {
  try {
    data.value = await invoke<DataAndStorage>("data_and_storage");
  } catch (err) {
    error.value = messageOf(err);
  }
});
</script>

<template>
  <section
    aria-labelledby="data-storage-heading"
    class="space-y-3"
  >
    <h2
      id="data-storage-heading"
      class="text-base font-semibold"
    >
      Data and Storage
    </h2>
    <template v-if="data">
      <code
        data-testid="data-folder"
        class="block break-all rounded-md bg-muted px-2 py-1 text-sm"
      >{{ data.path }}</code>
      <Button
        variant="outline"
        size="sm"
        @click="reveal"
      >
        {{ revealLabel }}
      </Button>
      <div class="space-y-2 text-sm text-muted-foreground">
        <p>
          Docent keeps its data in this folder, and removing the app doesn't delete it.
          Quit Docent before deleting the folder or anything in it.
        </p>
        <p data-testid="removes">
          Deleting the folder removes Docent's database (watched repos, the host names and logins of your accounts,
          worktree records and settings), its PR worktrees and its agent transcripts.
        </p>
        <p>It leaves behind:</p>
        <ul
          data-testid="leaves"
          class="list-disc space-y-1 pl-5"
        >
          <li
            v-for="folder in data.webviewFolders"
            :key="folder"
          >
            <code class="break-all">{{ folder }}</code>: the app window's own data and caches, including your theme choice.
          </li>
          <li>Clones you made with <strong>Clone</strong>.</li>
          <li>
            In each of your clones, the <code>refs/docent/*</code> refs and the records of Docent's worktrees.
            Run <code>git worktree prune</code> in a clone to clear records whose worktree folders are gone.
          </li>
        </ul>
      </div>
    </template>
    <p
      v-if="error"
      role="alert"
      class="text-sm text-destructive"
    >
      {{ error }}
    </p>
  </section>
</template>
