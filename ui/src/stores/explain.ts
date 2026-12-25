import { defineStore } from "pinia";
import { reactive, shallowRef, watch } from "vue";
import { Channel, invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";
import type { ChangedFile, Hunk } from "@/lib/review";
import { type PullRange, useReviewStore } from "@/stores/review";
import { useShellStore } from "@/stores/shell";
import { useTrustStore } from "@/stores/trust";

/** One question to the agent, and what it has answered so far. */
export type ExplainRun = {
  state: "running" | "finished" | "cancelled" | "failed";
  /** Markdown. The agent wrote it, so it's as untrusted as forge content. */
  text: string;
  /** Why it failed. */
  error: string | null;
};

/** The hunk of the open PR that the Explain tab is about, and the agent's answer (PLAN §5.5). */
export const useExplainStore = defineStore("explain", () => {
  const review = useReviewStore();
  const shell = useShellStore();
  const trust = useTrustStore();

  /** `null` until a `?` is clicked. */
  const subject = shallowRef<{ range: PullRange; file: ChangedFile; hunk: Hunk } | null>(null);
  /** `null` until the agent is asked about the subject. */
  const run = shallowRef<ExplainRun | null>(null);
  // Another PR, or new commits on this one: the hunk may not be there.
  watch(
    () => review.range,
    forget,
  );

  /** The `?` on `hunk` of `file`: opens the Explain tab, and the trust dialog where trust is missing. */
  function ask(file: ChangedFile, hunk: Hunk) {
    const range = review.range;
    if (!range) return;
    shell.showPanelTab("explain");
    const at = subject.value;
    // Already on it.
    if (run.value?.state === "running" && at?.file === file && at.hunk === hunk) return;
    forget();
    subject.value = { range, file, hunk };
    trust.ask();
  }

  /** Asks the agent about the subject, from the start. The tab calls it once the PR is trusted and has a profile. */
  async function start() {
    if (!subject.value) return;
    const { range, file, hunk } = subject.value;
    const now = reactive<ExplainRun>({ state: "running", text: "", error: null });
    run.value = now;
    // The last text can arrive after the command has answered.
    const onText = new Channel<string>((text) => {
      if (now.state !== "cancelled") now.text += text;
    });
    const blobs = { old_blob: file.old_blob, new_blob: file.new_blob };
    try {
      const ended = await invoke<"finished" | "cancelled">("explain_hunk", { request: { range, path: file.path, blobs, hunk }, onText });
      if (now.state === "running") now.state = ended;
    } catch (err) {
      if (now.state !== "running") return;
      now.state = "failed";
      now.error = messageOf(err);
    }
  }

  /** Stops the agent, keeping what it said. */
  function cancel() {
    if (!subject.value || run.value?.state !== "running") return;
    // It may take a few seconds to stop; the core makes the next one wait.
    run.value.state = "cancelled";
    const { host, owner, repo, number } = subject.value.range;
    void invoke("cancel_explain", { pr: { host, owner, repo, number } });
  }

  /** Stops the agent and goes back to no hunk. */
  function forget() {
    cancel();
    subject.value = null;
    run.value = null;
  }

  return { subject, run, ask, start, cancel, forget };
});
