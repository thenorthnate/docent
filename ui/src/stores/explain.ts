import { defineStore } from "pinia";
import { computed, reactive, ref, shallowRef, watch } from "vue";
import { Channel, invoke } from "@tauri-apps/api/core";
import { sameHunk, sameLine } from "@/lib/hunkAt";
import { kindOf, messageOf } from "@/lib/ipc";
import type { ProfileChoice } from "@/lib/profileChoices";
import type { ChangedFile, Hunk, KeptAnswer, LineAt } from "@/lib/review";
import { type PullRange, useReviewStore } from "@/stores/review";
import { useSummaryStore } from "@/stores/summary";
import { useTrustStore } from "@/stores/trust";

/** One question to the agent, and its answer so far. */
export type Asked = {
  /** Empty when the hunk is just to be explained. */
  question: string;
  state: "running" | "finished" | "cancelled" | "failed";
  /** Markdown. The agent wrote it, so it's as untrusted as forge content. */
  text: string;
  /** Why it failed, or why asking again did. */
  error: string | null;
  /** The answer is showing. */
  open: boolean;
};

/** The box under a line that was asked about, or under a hunk when there's no line. */
export type ExplainBox = {
  path: string;
  hunk: Hunk;
  at: LineAt | null;
  open: boolean;
  /** The question being written. */
  draft: string;
  /** Why it couldn't be sent. */
  error: string | null;
  /** In the order first asked. */
  asked: Asked[];
};

/** The PR's repo and the profile it uses, as `pull_profile` reports them, and the saved profiles. */
type Setup = { repo_id: number; profile_id: number | null; profiles: ProfileChoice[] };

/** The questions asked about the open PR's lines, and the agent's answers (PLAN §5.5). */
export const useExplainStore = defineStore("explain", () => {
  const review = useReviewStore();
  const trust = useTrustStore();
  const trusted = computed(() => trust.trust?.trusted === true);

  const boxes = shallowRef<readonly ExplainBox[]>([]);
  /** Why the answers kept from before couldn't be read. */
  const keptError = ref<string | null>(null);
  /** The box whose question field is to get the keyboard once it's there. */
  const focusing = shallowRef<ExplainBox | null>(null);

  /** `null` until read, which waits for a box to open on a trusted PR. */
  const setup = shallowRef<Setup | null>(null);
  /** Why it couldn't be read, or a profile chosen. */
  const setupError = ref<string | null>(null);
  const saving = ref(false);
  const profile = computed(() => setup.value?.profiles.find((p) => p.id === setup.value?.profile_id));

  /** The last question sent, while more of its answer can come, and the answer it's to replace. */
  let run: { asked: Asked; range: PullRange; before: string | null } | null = null;

  // Another PR, or new commits on this one: the lines may not be there, and other answers are kept.
  watch(
    () => review.range,
    () => {
      forget();
      void loadKept();
    },
    { immediate: true },
  );
  watch(trusted, loadSetup);

  /** The box about `at`, or about all of `hunk` without one, in the file at `path`. Made if there is none. */
  function boxAt(path: string, hunk: Hunk, at: LineAt | null): ExplainBox {
    const found = boxes.value.find((box) => box.path === path && sameLine(box.at, at) && (at !== null || sameHunk(box.hunk, hunk)));
    if (found) return found;
    const box: ExplainBox = reactive({ path, hunk, at, open: false, draft: "", error: null, asked: [] });
    boxes.value = [...boxes.value, box];
    return box;
  }

  /** Drops the boxes with nothing in them, but `keep`. */
  function tidy(keep?: ExplainBox) {
    boxes.value = boxes.value.filter((box) => box === keep || box.asked.length > 0 || box.draft.trim());
  }

  /** Adds the answers kept for the open commits, each under its line. */
  async function loadKept() {
    const range = review.range;
    if (!range) return;
    keptError.value = null;
    try {
      const kept = await invoke<KeptAnswer[]>("kept_answers", { range });
      if (review.range !== range) return;
      for (const { path, hunk, line, question, answer } of kept) {
        const { asked } = boxAt(path, hunk, line);
        if (asked.some((one) => one.question === question)) continue;
        asked.push({ question, state: "finished", text: answer, error: null, open: false });
      }
      // A moved block mustn't start collapsed over them.
      review.askedLines = kept.flatMap(({ path, line }) => (line ? { path, ...line } : []));
    } catch (err) {
      if (review.range === range) keptError.value = messageOf(err);
    }
  }

  /** Counts loads, so only the latest one started may write its answer. */
  let latest = 0;

  /** Reads which profile will answer. Asked again for each `?`, as it may have changed in Settings. */
  async function loadSetup() {
    const id = ++latest;
    setupError.value = null;
    if (!trusted.value || !boxes.value.some((box) => box.open)) {
      setup.value = null;
      return;
    }
    try {
      const [used, profiles] = await Promise.all([
        invoke<Omit<Setup, "profiles">>("pull_profile", { pr: trust.pr }),
        invoke<ProfileChoice[]>("list_agent_profiles"),
      ]);
      if (id === latest) setup.value = { ...used, profiles };
    } catch (err) {
      if (id !== latest) return;
      setup.value = null;
      setupError.value = messageOf(err);
    }
  }

  /** Saves `profile` as the repo's own. */
  async function chooseProfile(profile: number) {
    const at = setup.value;
    if (!at || saving.value) return;
    saving.value = true;
    try {
      await invoke("set_repo_profile", { id: at.repo_id, profile });
      useSummaryStore().profileChosen();
      // It may have answered here before.
      await Promise.all([loadSetup(), loadKept()]);
    } catch (err) {
      if (setup.value === at) setupError.value = messageOf(err);
    } finally {
      saving.value = false;
    }
  }

  /** The `?` on `hunk` of `file`, at line `at` if one was hovered: opens its box, and the trust dialog where trust is missing. */
  function pick(file: ChangedFile, hunk: Hunk, at: LineAt | null) {
    if (!review.range) return;
    const box = boxAt(file.path, hunk, at);
    // Ignoring whitespace can give the line another hunk.
    box.hunk = hunk;
    box.open = true;
    focus(box);
    tidy(box);
    void loadSetup();
    trust.ask();
  }

  /** Gives `box`'s question field the keyboard once it's there. An action, as setting `focusing` from outside would store the box without its reactivity, and it wouldn't be found. */
  function focus(box: ExplainBox) {
    focusing.value = box;
  }

  /** The box's own arrow. */
  function toggle(box: ExplainBox) {
    box.open = !box.open;
    if (!box.open) tidy();
    else if (!setup.value) void loadSetup();
  }

  function write(box: ExplainBox, draft: string) {
    box.draft = draft;
  }

  /** Shows the answer to `asked`, or hides it. */
  function toggleAnswer(asked: Asked) {
    asked.open = !asked.open;
  }

  /** Sends the question being written in `box`, or shows its answer if it has one. */
  function ask(box: ExplainBox) {
    const question = box.draft.trim();
    box.draft = "";
    box.error = null;
    const before = box.asked.find((one) => one.question === question);
    if (!before) box.asked.push({ question, state: "cancelled", text: "", error: null, open: true });
    const asked = before ?? box.asked[box.asked.length - 1];
    asked.open = true;
    if (asked.state === "running" || asked.state === "finished") return;
    return again(box, asked);
  }

  /** Asks the agent `asked` afresh. The PR's running question, if there is one, stops. */
  async function again(box: ExplainBox, asked: Asked) {
    const range = review.range;
    const file = review.currentFile;
    if (!range || file?.path !== box.path) return;
    // The core stops the last one itself.
    halt();
    const now = { asked, range, before: asked.state === "finished" ? asked.text : null };
    run = now;
    Object.assign(asked, { state: "running", text: "", error: null });
    // The last text can arrive after the command has answered.
    const onText = new Channel<string>((text) => {
      if (run === now) asked.text += text;
    });
    const blobs = { old_blob: file.old_blob, new_blob: file.new_blob };
    const request = { range, path: box.path, blobs, hunk: box.hunk, line: box.at, question: asked.question };
    try {
      const ended = await invoke<"finished" | "cancelled">("explain_hunk", { request, onText });
      if (run !== now) return;
      if (ended === "finished") asked.state = "finished";
      else halt();
    } catch (err) {
      if (run !== now) return;
      halt("failed", messageOf(err));
      if (kindOf(err) !== "question_too_long") return;
      // Back in the field to be shortened, unless another is being written.
      box.asked = box.asked.filter((one) => one !== asked);
      box.error = messageOf(err);
      box.draft ||= asked.question;
    }
  }

  /** Ends the running question here, bringing back the answer it was to replace. */
  function halt(state: "cancelled" | "failed" = "cancelled", error: string | null = null) {
    if (run?.asked.state === "running") {
      const { asked, before } = run;
      Object.assign(asked, before === null ? { state, error } : { state: "finished", text: before, error });
    }
    run = null;
  }

  /** Stops the agent, keeping what it said. */
  function cancel() {
    if (run?.asked.state !== "running") return;
    const { host, owner, repo, number } = run.range;
    halt();
    // It may take a few seconds to stop; the core makes the next one wait.
    void invoke("cancel_explain", { pr: { host, owner, repo, number } });
  }

  /** Stops the agent and drops every box. */
  function forget() {
    cancel();
    boxes.value = [];
    keptError.value = null;
    focusing.value = null;
    setup.value = null;
    setupError.value = null;
    review.askedLines = [];
  }

  return { boxes, keptError, focusing, trusted, setup, setupError, saving, profile, loadSetup, chooseProfile, pick, focus, toggle, write, toggleAnswer, ask, again, cancel, forget };
});
