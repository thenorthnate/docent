import { defineStore } from "pinia";
import { computed, ref, shallowRef, watch } from "vue";
import { Channel, invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";
import { type PullRange, useReviewStore } from "@/stores/review";
import { useTrustStore } from "@/stores/trust";

/** Why the core doesn't start a PR's summary by itself. */
export type HeldBack =
  | { kind: "untrusted" | "no_profile" | "switched_off" | "closed" | "draft" }
  | { kind: "too_large"; lines: number; files: number };

/** What `summary_on_open` reports: the summary kept from before, or why none starts. Neither when one should. */
export type SummaryOnOpen = { summary: string | null; held_back: HeldBack | null };

/** The open PR's summary (PLAN §5.5). The core decides whether it starts by itself. */
export const useSummaryStore = defineStore("summary", () => {
  const review = useReviewStore();
  const trust = useTrustStore();
  const trusted = computed(() => trust.trust?.trusted === true);

  /** `waiting` is for the PR's files and for trust, and `idle` for the user to ask. */
  const state = ref<"waiting" | "checking" | "idle" | "running" | "finished" | "cancelled" | "failed">("waiting");
  /** Markdown. The agent wrote it, so it's as untrusted as forge content. */
  const text = ref("");
  /** Why it failed, or why asking again did. */
  const error = ref<string | null>(null);
  const heldBack = shallowRef<HeldBack | null>(null);

  /** The last run, while more of its text can come, and the summary it's to replace. */
  let run: { range: PullRange; before: string | null } | null = null;

  // Another PR, new commits on this one, or trust given or taken back.
  watch([() => review.range, trusted], open, { immediate: true });

  /** Shows the summary kept for the open commits, or starts one if the core says to. */
  async function open() {
    forget();
    const range = review.range;
    if (!range || !trusted.value) return;
    state.value = "checking";
    /** Still about what's open, and not asked for meanwhile. */
    const current = () => review.range === range && state.value === "checking";
    try {
      const found = await invoke<SummaryOnOpen>("summary_on_open", { range });
      if (!current()) return;
      heldBack.value = found.held_back;
      if (found.summary !== null) {
        text.value = found.summary;
        state.value = "finished";
      } else if (found.held_back) {
        state.value = "idle";
      } else {
        await summarize();
      }
    } catch (err) {
      if (!current()) return;
      state.value = "failed";
      error.value = messageOf(err);
    }
  }

  /** Asks the agent for a fresh summary. */
  async function summarize() {
    const range = review.range;
    if (!range || state.value === "running") return;
    const now = { range, before: state.value === "finished" ? text.value : null };
    run = now;
    state.value = "running";
    text.value = "";
    error.value = null;
    heldBack.value = null;
    // The last text can arrive after the command has answered.
    const onText = new Channel<string>((more) => {
      if (run === now) text.value += more;
    });
    try {
      const ended = await invoke<"finished" | "cancelled">("summarize_pull", { range, onText });
      if (run !== now) return;
      if (ended === "finished") state.value = "finished";
      else halt();
    } catch (err) {
      if (run === now) halt("failed", messageOf(err));
    }
  }

  /** The repo was given an agent profile, which may be all the summary waited for. */
  function profileChosen() {
    if (heldBack.value?.kind === "no_profile") void open();
  }

  /** Ends the run here, bringing back the summary it was to replace. */
  function halt(as: "cancelled" | "failed" = "cancelled", why: string | null = null) {
    const before = run?.before ?? null;
    run = null;
    error.value = why;
    state.value = before === null ? as : "finished";
    if (before !== null) text.value = before;
  }

  /** Stops the agent, keeping what it said. */
  function cancel() {
    if (!run || state.value !== "running") return;
    const { host, owner, repo, number } = run.range;
    halt();
    // It may take a few seconds to stop; the core makes the next one wait.
    void invoke("cancel_summary", { pr: { host, owner, repo, number } });
  }

  /** Stops the agent and drops the summary. */
  function forget() {
    cancel();
    run = null;
    state.value = "waiting";
    text.value = "";
    error.value = null;
    heldBack.value = null;
  }

  return { trusted, state, text, error, heldBack, summarize, profileChosen, cancel, forget };
});
