import { defineStore } from "pinia";
import { computed, ref, shallowRef } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";

type PullRef = { host: string; owner: string; repo: string; number: number };

/** Where a PR stands, as `pull_trust` reports it. The core decides; the UI only shows it. */
export type PullTrust = {
  trusted: boolean;
  /** Which repo the PR's branch is in: `unknown` when it was deleted or the forge didn't say. */
  head_repo: "same" | "fork" | "unknown";
};

/** Whether the open PR may be given to agents (PLAN §5.6). */
export const useTrustStore = defineStore("trust", () => {
  const pr = shallowRef<PullRef | null>(null);
  /** `null` until the core has answered. Not trusted until it says so. */
  const trust = shallowRef<PullTrust | null>(null);
  /** Why the core could not answer. */
  const error = ref<string | null>(null);

  /** Trusting the repo would cover the PR, and it isn't trusted yet. */
  const offersRepo = computed(() => trust.value !== null && !trust.value.trusted && trust.value.head_repo === "same");
  /** The trust dialog is open. */
  const asking = ref(false);

  /** Opens the trust dialog, if there is trust to grant. */
  function ask() {
    asking.value = offersRepo.value;
  }

  /** Asks about the open PR again. The last answer shows meanwhile. */
  async function load() {
    const at = pr.value;
    if (!at) return;
    try {
      const found = await invoke<PullTrust>("pull_trust", { pr: at });
      if (pr.value !== at) return;
      trust.value = found;
      error.value = null;
    } catch (err) {
      if (pr.value !== at) return;
      trust.value = null;
      error.value = messageOf(err);
    }
  }

  /** Switches to `next`, or to nothing, forgetting the last PR's answer. */
  async function show(next: PullRef | null) {
    pr.value = next;
    // A dialog left open must not become one for the next PR's repo.
    asking.value = false;
    trust.value = null;
    error.value = null;
    await load();
  }

  /** **Trust repo and all future branches**, for the open PR's repo. Rejects if it can't be saved. */
  async function trustRepo() {
    const at = pr.value;
    if (!at) return;
    await invoke("trust_repo", { pr: at });
    await load();
  }

  return { pr, trust, error, offersRepo, asking, ask, load, show, trustRepo };
});
