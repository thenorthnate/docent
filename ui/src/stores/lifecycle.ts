import { defineStore } from "pinia";
import { reactive, shallowRef } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";
import { caselessKey, type PullRef, pullKey } from "@/lib/pull";
import { isRecent } from "@/lib/reuse";
import { useInboxStore } from "@/stores/inbox";

/** Where a PR in Open reviews stands, as `review_lifecycle` reports it. */
export type PullLifecycle = {
  host: string;
  owner: string;
  repo: string;
  number: number;
  /** `moved` is waiting only because you moved it by hand, so that can be undone. */
  stage: "open" | "updated" | "waiting" | "moved";
  /** You opened it, so there is no other author to wait on. */
  yours: boolean;
  /** The head commit, which a move by hand records. */
  head_sha: string;
};

/** Where the review of each PR in Open reviews stands, and moving one to Waiting on author by hand. */
export const useLifecycleStore = defineStore("lifecycle", () => {
  /** By `caselessKey`. A PR whose host couldn't be asked isn't in it. */
  const answers = shallowRef<ReadonlyMap<string, PullLifecycle>>(new Map());
  /** Why PRs couldn't be moved, or moved back, by `pullKey`. */
  const moveErrors = reactive(new Map<string, string>());

  /** Counts loads, so only the latest one started may write its answer. */
  let latest = 0;
  /** When the last load started, as `Date.now()`; `null` before the first, or once it is out of date. */
  let startedAt: number | null = null;
  let loading = false;
  /** The PRs that were in Open reviews for the last load, by `caselessKey`. */
  let covered: ReadonlySet<string> = new Set();

  /** Asks where every PR in Open reviews stands. The last answer shows until this one comes, and a failure clears it. */
  async function load() {
    const id = ++latest;
    startedAt = Date.now();
    loading = true;
    let found: PullLifecycle[] = [];
    try {
      found = await invoke<PullLifecycle[]>("review_lifecycle");
    } catch (err) {
      console.warn("Could not read where reviews stand:", messageOf(err));
    }
    if (id !== latest) return;
    answers.value = new Map(found.map((pr) => [caselessKey(pr), pr]));
    loading = false;
  }

  /** Loads for `reviews`, the PRs in Open reviews, unless the last load covered them and is recent or still running. */
  async function loadIfStale(reviews: PullRef[]) {
    const keys = reviews.map(caselessKey);
    if (!keys.length) return;
    if (startedAt !== null && (loading || isRecent(startedAt)) && keys.every((key) => covered.has(key))) return;
    covered = new Set(keys);
    await load();
  }

  /** Says something changed where a PR stands, so opening Review or a PR next loads again. */
  function markStale() {
    startedAt = null;
  }

  /** Loads again now, if Open reviews has shown any PRs. */
  async function refresh() {
    markStale();
    if (covered.size) await load();
  }

  /** Where `pr` stands, or `undefined` while that isn't known. */
  function lifecycleOf(pr: PullRef): PullLifecycle | undefined {
    return answers.value.get(caselessKey(pr));
  }

  /** Runs a move of `pr`, shows it at `stage` straight away, then loads again. */
  async function move(pr: PullRef, cmd: string, args: Record<string, unknown>, stage: PullLifecycle["stage"]) {
    moveErrors.delete(pullKey(pr));
    const { host, owner, repo, number } = pr;
    try {
      await invoke(cmd, { pr: { host, owner, repo, number }, ...args });
    } catch (err) {
      moveErrors.set(pullKey(pr), messageOf(err));
      return;
    }
    const known = lifecycleOf(pr);
    if (known) answers.value = new Map(answers.value).set(caselessKey(pr), { ...known, stage });
    // Its sections place moved PRs too.
    useInboxStore().markStale();
    await refresh();
  }

  /** Moves `pr` to Waiting on author by hand, at its head commit `head`. The record stays on this machine. */
  function waitOnAuthor(pr: PullRef, head: string) {
    return move(pr, "wait_on_author", { head }, "moved");
  }

  /** Undoes a move to Waiting on author by hand. */
  function undoWaitOnAuthor(pr: PullRef) {
    return move(pr, "undo_wait_on_author", {}, "open");
  }

  return { moveErrors, loadIfStale, markStale, refresh, lifecycleOf, waitOnAuthor, undoWaitOnAuthor };
});
