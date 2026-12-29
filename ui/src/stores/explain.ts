import { defineStore } from "pinia";
import { reactive, ref, shallowRef, watch } from "vue";
import { Channel, invoke } from "@tauri-apps/api/core";
import { sameLine } from "@/lib/hunkAt";
import { kindOf, messageOf } from "@/lib/ipc";
import type { ChangedFile, Hunk, LineAt } from "@/lib/review";
import { type PullRange, useReviewStore } from "@/stores/review";
import { useShellStore } from "@/stores/shell";
import { useTrustStore } from "@/stores/trust";

/** One question to the agent, and what it has answered so far. */
export type ExplainRun = {
  /** Empty when the hunk is just to be explained. */
  question: string;
  state: "running" | "finished" | "cancelled" | "failed";
  /** Markdown. The agent wrote it, so it's as untrusted as forge content. */
  text: string;
  /** Why it failed. */
  error: string | null;
  /** Sending the same question again could go better. */
  canRetry: boolean;
};

/** The hunk of the open PR that the Explain tab is about, the question, and the agent's answer (PLAN §5.5). */
export const useExplainStore = defineStore("explain", () => {
  const review = useReviewStore();
  const shell = useShellStore();
  const trust = useTrustStore();

  /** `null` until a `?` is clicked. */
  const subject = shallowRef<{ range: PullRange; file: ChangedFile; hunk: Hunk; at: LineAt | null } | null>(null);
  /** The question being written. */
  const draft = ref("");
  /** `null` until the agent is asked about the subject. */
  const run = shallowRef<ExplainRun | null>(null);
  // Another PR, or new commits on this one: the hunk may not be there.
  watch(
    () => review.range,
    forget,
  );

  /** The `?` on `hunk` of `file`, at line `at` if one was hovered: opens the Explain tab, and the trust dialog where trust is missing. */
  function pick(file: ChangedFile, hunk: Hunk, at: LineAt | null) {
    const range = review.range;
    if (!range) return;
    shell.showPanelTab("explain");
    const last = subject.value;
    // The answer about another line goes; a question being written stays.
    if (last?.file !== file || last.hunk !== hunk || !sameLine(last.at, at)) {
      cancel();
      run.value = null;
    }
    // New even for the same line, so the tab puts the cursor in the box again.
    subject.value = { range, file, hunk, at };
    trust.ask();
  }

  /** Sends the question being written, in place of the last one. */
  function ask() {
    const question = draft.value.trim();
    draft.value = "";
    return start(question);
  }

  /** Sends the last question again. */
  function again() {
    if (run.value) return start(run.value.question);
  }

  async function start(question: string) {
    if (!subject.value) return;
    const { range, file, hunk, at } = subject.value;
    const now = reactive<ExplainRun>({ question, state: "running", text: "", error: null, canRetry: true });
    run.value = now;
    // The last text can arrive after the command has answered.
    const onText = new Channel<string>((text) => {
      if (now.state !== "cancelled") now.text += text;
    });
    const blobs = { old_blob: file.old_blob, new_blob: file.new_blob };
    try {
      const ended = await invoke<"finished" | "cancelled">("explain_hunk", { request: { range, path: file.path, blobs, hunk, line: at, question }, onText });
      if (now.state === "running") now.state = ended;
    } catch (err) {
      if (now.state !== "running") return;
      now.state = "failed";
      now.error = messageOf(err);
      if (kindOf(err) !== "question_too_long") return;
      now.canRetry = false;
      // Back in the box to be shortened, unless another is being written.
      draft.value ||= question;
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

  /** Stops the agent and goes back to no hunk and no question. */
  function forget() {
    cancel();
    subject.value = null;
    run.value = null;
    draft.value = "";
  }

  return { subject, draft, run, pick, ask, again, cancel, forget };
});
