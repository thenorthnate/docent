import { defineStore } from "pinia";
import { computed, ref } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { messageOf } from "@/lib/ipc";
import { pullKey } from "@/lib/pull";
import { SECTION_FETCHES, SECTIONS, type Section } from "@/lib/sections";

export type { Section };

/** An open PR in an inbox section, as the Rust core reports it. */
export type PullSummary = {
  host: string;
  owner: string;
  repo: string;
  number: number;
  title: string;
  author: string;
  /** When the PR was opened, as the forge's RFC 3339 timestamp. */
  created_at: string;
  /** The description as the author wrote it, or `null` when there is none. */
  body: string | null;
  /** CI status, review state and size, or `null` when the forge couldn't say. */
  details: PullDetails | null;
  /** In Review requested because you reviewed it and the author has acted since, not because of a request. */
  updated_since_review: boolean;
  /** In Waiting on author only because you moved it there by hand, so Back to inbox can undo it. */
  moved_by_hand: boolean;
};

/** The combined state of the checks on a PR's head commit. */
export type CiStatus = "passing" | "failing" | "pending" | "no_checks";

/**
 * Where a PR stands with its reviewers. `reviewed` and `no_reviews` are for
 * repos that don't require reviews, so GitHub gives no decision.
 */
export type ReviewState = "approved" | "changes_requested" | "review_required" | "reviewed" | "no_reviews";

/** What an inbox row shows beyond the search result. */
export type PullDetails = {
  ci: CiStatus;
  review: ReviewState;
  additions: number;
  deletions: number;
  changed_files: number;
  /** The head commit, which a move to Waiting on author records. */
  head_sha: string;
};

/** A host that couldn't be asked, with the core's `{ kind, message }`. */
export type HostFailure = { host: string; error: { kind: string; message: string } };

/**
 * One section's last answer. `incomplete` names the hosts that answered but
 * had more results than Docent fetches. `loaded` is false until a load has
 * answered for it, and `error` is set when the whole section couldn't be read.
 * `asOf` is when that load started, as `Date.now()`.
 */
export type SectionState = {
  pulls: PullSummary[];
  failures: HostFailure[];
  incomplete: string[];
  error: string | null;
  loaded: boolean;
  asOf: number | null;
};

/** A PR by where it lives. */
type PullRef = Pick<PullSummary, "host" | "owner" | "repo" | "number">;

type SectionPulls = { pulls: PullSummary[]; failures: HostFailure[]; incomplete: string[] };

function sectionState(answer: Partial<SectionState> = {}): SectionState {
  return { pulls: [], failures: [], incomplete: [], error: null, loaded: false, asOf: null, ...answer };
}

/** How long a load's answers are reused when the inbox is opened again. */
const REUSE_FOR_MS = 60_000;

/** How long GitHub's search may go on listing a PR as it was before your review. */
const SEARCH_LAG_MS = 120_000;

/** `pr`'s key without case: forge names ignore it, and a worktree's record may differ from the forge's answer. */
const caselessKey = (pr: PullRef) => pullKey(pr).toLowerCase();

/** The inbox's sections, which one the list shows, and the row selected in it. */
export const useInboxStore = defineStore("inbox", () => {
  const sections = ref(Object.fromEntries(SECTIONS.map((s) => [s, sectionState()])) as Record<Section, SectionState>);
  const selected = ref<Section>("review_requested");
  /** The selected PR's key, from `pullKey`; `null` when none is. Kept here so it survives leaving the inbox. */
  const selectedPullKey = ref<string | null>(null);
  const loading = ref(false);
  /** Whether any repo is watched; `null` until the first load. */
  const hasWatchedRepos = ref<boolean | null>(null);

  /** Why the last move to Waiting on author, or back, failed; `null` if it didn't. */
  const moveError = ref<string | null>(null);

  const selectedSection = computed(() => sections.value[selected.value]);

  /** Counts loads, so only the latest one started may write its answer. */
  let latest = 0;
  /** When the last load started, as `Date.now()`; `null` before the first, or once it is out of date. */
  let startedAt: number | null = null;

  /** When you submitted a review on each PR from here, as `Date.now()`, by `caselessKey`. */
  const reviewedAt = ref<ReadonlyMap<string, number>>(new Map());

  /** The last load left closed PRs' worktrees in place. */
  let removalDue = false;

  /**
   * Clears out the worktrees of PRs that closed or merged, in the background:
   * the inbox never waits on it, and a failure only means it is tried again
   * next time.
   */
  function removeClosedWorktrees() {
    removalDue = false;
    invoke("remove_closed_worktrees").catch((err: unknown) => {
      console.warn("Could not remove closed PRs' worktrees:", messageOf(err));
    });
  }

  /**
   * Reads the watched repos, then, if there are any, every section at once,
   * so each count is current. Each section shows as soon as it answers, since
   * a slow host can take its whole timeout; the review lifecycle's groups
   * share one call, so they answer together. If another load starts meanwhile,
   * the older one's answers are dropped.
   *
   * It also has closed PRs' worktrees removed, unless `keepWorktrees`, for a
   * load from Review: one of them may be the PR being read.
   */
  async function load({ keepWorktrees = false } = {}) {
    const id = ++latest;
    const isLatest = () => id === latest;
    const asOf = Date.now();
    // Rows from an earlier load may no longer be right, so a failure clears them.
    const write = (section: Section, answer: Partial<SectionState>) => {
      if (isLatest()) sections.value[section] = sectionState({ ...answer, loaded: true, asOf });
    };
    startedAt = asOf;
    loading.value = true;
    if (keepWorktrees) removalDue = true;
    else removeClosedWorktrees();
    try {
      const watched = await invoke<unknown[]>("list_watched_repos");
      if (!isLatest()) return;
      hasWatchedRepos.value = watched.length > 0;
      if (!hasWatchedRepos.value) {
        SECTIONS.forEach((section) => write(section, {}));
        return;
      }
      await Promise.all(
        SECTION_FETCHES.map((sections) =>
          invoke<SectionPulls[]>("list_sections", { sections }).then(
            (found) => sections.forEach((section, i) => write(section, found[i] ?? { error: "Docent got no answer for this section." })),
            (err: unknown) => {
              const error = messageOf(err);
              sections.forEach((section) => write(section, { error }));
            },
          ),
        ),
      );
    } catch (err) {
      const error = messageOf(err);
      SECTIONS.forEach((section) => write(section, { error }));
    } finally {
      if (isLatest()) loading.value = false;
    }
  }

  /**
   * Loads unless the last load is recent or still running, so going to a PR
   * and back doesn't repeat every search: GitHub allows 30 a minute. A load
   * that failed counts too, since asking again straight away would only add to
   * a rate limit. Reusing a load from Review does the removal it left out.
   */
  async function loadIfStale(options?: { keepWorktrees: boolean }) {
    // `Math.abs`, so a clock set back doesn't keep a load for longer.
    const isRecent = (at: number) => Math.abs(Date.now() - at) < REUSE_FOR_MS;
    if (startedAt !== null && (loading.value || isRecent(startedAt))) {
      if (removalDue && !options?.keepWorktrees) removeClosedWorktrees();
      return;
    }
    await load(options);
  }

  /** Says something changed what the inbox lists, so opening it next loads again however recent the last load. */
  function markStale() {
    startedAt = null;
  }

  /** Records that you just submitted a review on `pr`, which GitHub's search may not know for a while. */
  function markReviewed(pr: PullRef) {
    reviewedAt.value = new Map(reviewedAt.value).set(caselessKey(pr), Date.now());
  }

  /**
   * Where the review lifecycle has `pr`: waiting on its author, or updated
   * since your review. `null` for anything else, including when the sections
   * are loading or couldn't be read. A review submitted from here counts
   * straight away, over sections read before it or too soon after it for the
   * search to have caught up. The author acting since isn't read from the
   * search, so that is believed at once.
   */
  function lifecycleOf(pr: PullRef): "waiting" | "updated" | null {
    const key = caselessKey(pr);
    const listed = (section: Section) => sections.value[section].pulls.find((pull) => caselessKey(pull) === key);
    const asOf = sections.value.review_requested.asOf ?? -Infinity;
    // Your own PR never waits on its author.
    const reviewed = listed("authored") ? undefined : reviewedAt.value.get(key);
    if (reviewed !== undefined && asOf <= reviewed) return "waiting";
    if (listed("review_requested")?.updated_since_review) return "updated";
    if (listed("waiting_on_author")) return "waiting";
    return reviewed !== undefined && asOf < reviewed + SEARCH_LAG_MS ? "waiting" : null;
  }

  function select(section: Section) {
    selected.value = section;
  }

  /** The PR as the core's commands name it. */
  const prRef = (pr: PullSummary) => ({ host: pr.host, owner: pr.owner, repo: pr.repo, number: pr.number });

  /** Runs a move, then reloads so the PR shows in its new place. */
  async function move(cmd: string, args: Record<string, unknown>) {
    moveError.value = null;
    try {
      await invoke(cmd, args);
    } catch (err) {
      moveError.value = messageOf(err);
      return;
    }
    await load();
  }

  /** Moves `pr` to Waiting on author by hand, at its head commit. The record stays on this machine. */
  function waitOnAuthor(pr: PullSummary, head: string) {
    return move("wait_on_author", { pr: prRef(pr), head });
  }

  /** Back to inbox: undoes a move to Waiting on author by hand. */
  function backToInbox(pr: PullSummary) {
    return move("back_to_inbox", { pr: prRef(pr) });
  }

  return {
    sections,
    selected,
    selectedSection,
    selectedPullKey,
    hasWatchedRepos,
    loading,
    moveError,
    load,
    loadIfStale,
    markStale,
    markReviewed,
    lifecycleOf,
    select,
    waitOnAuthor,
    backToInbox,
  };
});
