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
  /** The PR's branch, in whichever repo it is. */
  branch: string;
  /** The commit in the PR's worktree: the only one that trust in its branch or in the PR covers. `null` while it isn't open. */
  head_sha: string | null;
  /** The branch or PR was trusted at another commit, so a push reset it. */
  reset: boolean;
};

/** Whether the open PR may be given to agents (PLAN §5.6). */
export const useTrustStore = defineStore("trust", () => {
  const pr = shallowRef<PullRef | null>(null);
  /** `null` until the core has answered. Not trusted until it says so. */
  const trust = shallowRef<PullTrust | null>(null);
  /** Why the core could not answer. */
  const error = ref<string | null>(null);

  const untrusted = computed(() => (trust.value && !trust.value.trusted ? trust.value : null));
  /** Trusting the repo would cover the PR, and it isn't trusted yet. */
  const offersRepo = computed(() => untrusted.value?.head_repo === "same");
  /** The commit at which the PR's branch, or a fork's PR, can be trusted; `null` if it can't be. */
  const offeredHead = computed(() => untrusted.value?.head_sha ?? null);
  /** There is trust to grant. */
  const offers = computed(() => offersRepo.value || offeredHead.value !== null);
  /** The trust dialog is open. */
  const asking = ref(false);

  /** Opens the trust dialog, if there is trust to grant. */
  function ask() {
    asking.value = offers.value;
  }

  /** Counts loads. An older one's answer may be about a commit the worktree has left. */
  let latest = 0;

  /** Asks about the open PR again. The last answer shows meanwhile. */
  async function load() {
    const id = ++latest;
    const at = pr.value;
    if (!at) return;
    try {
      const found = await invoke<PullTrust>("pull_trust", { pr: at });
      if (id !== latest) return;
      // The open dialog asks about a commit that is no longer the PR's.
      if (trust.value?.head_sha && trust.value.head_sha !== found.head_sha) asking.value = false;
      trust.value = found;
      error.value = null;
    } catch (err) {
      if (id !== latest) return;
      trust.value = null;
      error.value = messageOf(err);
    }
    if (!offers.value) asking.value = false;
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

  /**
   * **Trust this branch only**, or **Trust this PR** for a fork's: the core
   * decides which. Only at `headSha`, the commit the user was asked about.
   * Rejects if it can't be saved.
   */
  async function trustHead(headSha: string) {
    const at = pr.value;
    if (!at) return;
    await invoke("trust_head", { pr: at, headSha });
    await load();
  }

  return { pr, trust, error, offersRepo, offeredHead, offers, asking, ask, load, show, trustRepo, trustHead };
});
