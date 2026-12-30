import type { CiStatus } from "@/stores/inbox";

/** A PR's description, checks and timeline, as `pull_overview` reports it. Every string came from the forge. */
export type PullOverview = {
  title: string;
  author: string;
  /** Markdown, or `null` when the PR has no description. */
  body: string | null;
  /** The base branch's tip, as the forge has it for this PR. */
  base_sha: string;
  ci: CiStatus;
  checks: Check[];
  /** The latest commits, reviews and comments, oldest first. */
  timeline: TimelineItem[];
  /** There are earlier timeline items than Docent fetched. */
  timeline_truncated: boolean;
  /** Your latest submitted review, or `null` when you haven't reviewed it. Replies in threads don't count. */
  your_review: SubmittedReview | null;
};

export type CheckState = "passing" | "failing" | "pending" | "skipped";

export type Check = { name: string; state: CheckState };

export type ReviewVerdict = "approved" | "changes_requested" | "commented" | "dismissed";

/** A review as it was submitted. `at` is the forge's RFC 3339 timestamp. */
export type SubmittedReview = { verdict: ReviewVerdict; at: string };

/** A timeline event. `at` is the forge's RFC 3339 timestamp. */
export type TimelineItem =
  | { kind: "commit"; sha: string; headline: string; author: string; at: string }
  | { kind: "review"; author: string; verdict: ReviewVerdict; body: string | null; at: string }
  | { kind: "comment"; author: string; body: string; at: string };

/** How each review verdict is worded, after the author's login or "You". */
export const VERDICT_LABELS: Record<ReviewVerdict, string> = {
  approved: "approved",
  changes_requested: "requested changes",
  commented: "reviewed",
  dismissed: "had a review dismissed",
};

export const CHECK_LABELS: Record<CheckState, string> = {
  passing: "Passed",
  failing: "Failed",
  pending: "Pending",
  skipped: "Skipped",
};

export type FileStatus = "added" | "modified" | "deleted" | "renamed";

/** A file a PR changes, as `changed_files` reports it. Paths came from the PR, so they're shown as text only. */
export type ChangedFile = {
  path: string;
  /** Where a renamed file was before. */
  old_path: string | null;
  status: FileStatus;
  /** `null` for a binary file. */
  lines: { added: number; deleted: number } | null;
  /** The contents before and after, as object IDs; `null` on a side the file doesn't exist on. */
  old_blob: string | null;
  new_blob: string | null;
};

/** A hunk as git's `@@ -old_start,old_lines +new_start,new_lines @@` header gives it. */
export type Hunk = { old_start: number; old_lines: number; new_start: number; new_lines: number };

/** One file's diff, as `file_diff` reports it. Contents came from the PR, so they're shown as text only. */
export type FileDiff =
  | { kind: "text"; old: string; new: string; hunks: Hunk[] }
  | { kind: "binary" }
  | { kind: "too_large"; bytes: number };

/** One end of a moved block: the changed file, by its `path` in `changed_files`, and its lines on the side the block left or arrived on. */
export type MoveEnd = { path: string; start: number; lines: number };

/** A block moved within or between a PR's files, as `moved_blocks` reports it. */
export type MovedBlock = { old: MoveEnd; new: MoveEnd; kind: "exact" | "with_changes" };

/** A line of a file on one side of the diff, counted from 1. */
export type LineAt = { side: MoveSide; line: number };

/** An answer from an earlier Explain, as `kept_answers` lists it: about line `line`, or the whole hunk. The agent wrote `answer`, so it's as untrusted as forge content. */
export type KeptAnswer = { path: string; hunk: Hunk; line: LineAt | null; question: string; answer: string };

/** The side of the diff one end of a moved block is on: where it left, or where it arrived. */
export type MoveSide = "old" | "new";

/** How the file tree marks each status. */
export const FILE_STATUSES: Record<FileStatus, { label: string; letter: string; tone: string }> = {
  added: { label: "Added", letter: "A", tone: "text-emerald-600 dark:text-emerald-400" },
  modified: { label: "Modified", letter: "M", tone: "text-amber-600 dark:text-amber-400" },
  deleted: { label: "Deleted", letter: "D", tone: "text-destructive" },
  renamed: { label: "Renamed", letter: "R", tone: "text-sky-600 dark:text-sky-400" },
};

/** A PR worktree on disk, as `list_open_reviews` reports it. The title came from the forge, so it's shown as text only. */
export type OpenReview = {
  host: string;
  owner: string;
  repo: string;
  number: number;
  /** `null` for a worktree recorded before Docent kept titles. */
  title: string | null;
};

/** The side of a diff a thread's lines are on: the base or the head. */
export type DiffSide = "left" | "right";

/** One comment in a review thread. Everything came from the forge, so it's shown as text or escaped Markdown. */
export type ThreadComment = { author: string; body: string; at: string };

/** A review thread, as `review_threads` reports it. */
export type ReviewThread = {
  /** The first comment's ID, which a reply goes under; `null` when the forge gave none, so it can't be replied to. */
  reply_to: number | null;
  /** The file's path in the PR's head. */
  path: string;
  side: DiffSide;
  /** The line in the current diff, counted from 1; `null` when it's outdated or on the file. */
  line: number | null;
  /** The first line of a range comment. */
  start_line: number | null;
  /** The line it was written on, in the diff it was written against. */
  original_line: number | null;
  subject: "line" | "file";
  resolved: boolean;
  /** The first comment's diff hunk, ending at the line it was written on. */
  diff_hunk: string;
  comments: ThreadComment[];
};

/** A posted reply, or why it couldn't be posted. */
export type ReplyResult = { ok: true; comment: ThreadComment } | { ok: false; error: string };

/** Posts `body` as a reply to `thread` right away. */
export type ReplyToThread = (thread: ReviewThread, body: string) => Promise<ReplyResult>;

/** A PR's review threads, as `review_threads` reports them. */
export type PullThreads = {
  /** The PR's head when they were fetched, which their lines are counted at. */
  head_sha: string;
  threads: ReviewThread[];
  /** There are more threads than Docent fetched. */
  truncated: boolean;
};

/** The side of the diff a line comment is on, as GitHub and the store name it. */
export type CommentSide = "LEFT" | "RIGHT";

/** Where a pending comment sits: on the whole file, or on lines `start..=end` of one side. */
export type DraftAnchor = { kind: "file" } | { kind: "lines"; side: CommentSide; start: number; end: number };

/** "line 4", "old lines 2–5", or "this file" for a file comment. */
export function linesOfAnchor(anchor: DraftAnchor): string {
  if (anchor.kind === "file") return "this file";
  const side = anchor.side === "LEFT" ? "old " : "";
  return anchor.start === anchor.end ? `${side}line ${anchor.end}` : `${side}lines ${anchor.start}–${anchor.end}`;
}

/** "src/a.rs, line 4", or the path alone for a file comment. */
export function placeOfAnchor(path: string, anchor: DraftAnchor): string {
  return anchor.kind === "file" ? path : `${path}, ${linesOfAnchor(anchor)}`;
}

/** A pending comment, as `reanchor_drafts` and `list_drafts` report it. The body is the user's own. */
export type Draft = {
  id: number;
  path: string;
  anchor: DraftAnchor;
  body: string;
  /** The PR head its lines were read at. */
  head_sha: string;
  /** Its lines changed at a later head or base, so it must be fixed or dropped. */
  stale: boolean;
  /** General (`null`) or a review lens, from M4. */
  kind: string | null;
};

/** A review's verdict on the PR as a whole. */
export type ReviewEvent = "comment" | "approve" | "request_changes";

/** The verdicts **Submit review** offers, in order. */
export const REVIEW_EVENTS: { value: ReviewEvent; label: string; hint: string }[] = [
  { value: "comment", label: "Comment", hint: "Feedback without approving." },
  { value: "approve", label: "Approve", hint: "Approve these changes." },
  { value: "request_changes", label: "Request changes", hint: "Feedback that must be addressed before merging." },
];
