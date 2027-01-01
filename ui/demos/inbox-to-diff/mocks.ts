import type { ChangedFile, FileDiff, OpenReview, PullOverview, PullThreads } from "@/lib/review";
import type { Section } from "@/lib/sections";
import type { PullSummary } from "@/stores/inbox";
import type { PullTrust } from "@/stores/trust";
import type { Mocks } from "../core";

// Everything here is made up: the repo, the people and the code.
const PR = { host: "github.com", owner: "parcel-demo", repo: "dispatch", number: 128 };
const TITLE = "Count loading time in delivery estimates";
const BASE_SHA = "b".repeat(40);
const HEAD_SHA = "4f1c9ae".padEnd(40, "0");

function pull(number: number, title: string, author: string, created_at: string, overrides: Partial<PullSummary> = {}): PullSummary {
  return {
    ...PR,
    number,
    title,
    author,
    created_at,
    body: null,
    details: { ci: "passing", review: "review_required", additions: 24, deletions: 6, changed_files: 2, head_sha: HEAD_SHA },
    updated_since_review: false,
    moved_by_hand: false,
    ...overrides,
  };
}

const BODY = `Estimates only counted driving, so they were **15 minutes short per stop**.

- Adds loading time at every stop except the last
- Shows short estimates as \`45 min\` instead of \`0 h 45 min\``;

const SECTIONS: Partial<Record<Section, PullSummary[]>> = {
  review_requested: [
    pull(128, TITLE, "ada-demo", "2026-01-14T09:30:00Z", {
      body: BODY,
      details: { ci: "passing", review: "review_required", additions: 13, deletions: 1, changed_files: 2, head_sha: HEAD_SHA },
    }),
    pull(125, "Retry a depot lookup that times out", "lin-demo", "2026-01-12T15:00:00Z", { updated_since_review: true }),
    pull(119, "Drop the old label printer driver", "sam-demo", "2026-01-08T11:20:00Z", {
      details: { ci: "failing", review: "changes_requested", additions: 12, deletions: 640, changed_files: 9, head_sha: HEAD_SHA },
    }),
  ],
  authored: [pull(121, "Sort depots by distance", "you-demo", "2026-01-10T08:00:00Z")],
};

const OVERVIEW: PullOverview = {
  title: TITLE,
  author: "ada-demo",
  body: BODY,
  base_sha: BASE_SHA,
  ci: "passing",
  checks: [
    { name: "test", state: "passing" },
    { name: "lint", state: "passing" },
  ],
  timeline: [
    { kind: "commit", sha: HEAD_SHA, headline: TITLE, author: "ada-demo", at: "2026-01-14T09:25:00Z" },
    { kind: "comment", author: "lin-demo", body: "This matches what the drivers told us.", at: "2026-01-14T13:10:00Z" },
  ],
  timeline_truncated: false,
  your_review: null,
};

const FILES: ChangedFile[] = [
  {
    path: "src/delivery/estimate.ts",
    old_path: null,
    status: "modified",
    lines: { added: 4, deleted: 1 },
    old_blob: "1".repeat(40),
    new_blob: "2".repeat(40),
  },
  {
    path: "src/delivery/estimate.test.ts",
    old_path: null,
    status: "added",
    lines: { added: 9, deleted: 0 },
    old_blob: null,
    new_blob: "3".repeat(40),
  },
];

const OLD = `import { type Depot, distanceKm } from "./depots";

const VAN_SPEED_KMH = 40;
const LOADING_MINUTES = 15;

export type Stop = { depot: Depot; parcels: number };

/** Minutes until a van that leaves now reaches the last stop. */
export function estimateMinutes(stops: Stop[]): number {
  let total = 0;
  for (let i = 1; i < stops.length; i++) {
    const km = distanceKm(stops[i - 1].depot, stops[i].depot);
    total += (km / VAN_SPEED_KMH) * 60;
  }
  return Math.round(total);
}

/** The estimate as customers see it, like "2 h 5 min". */
export function formatEstimate(minutes: number): string {
  const hours = Math.floor(minutes / 60);
  return \`\${hours} h \${minutes % 60} min\`;
}
`;

const NEW = `import { type Depot, distanceKm } from "./depots";

const VAN_SPEED_KMH = 40;
const LOADING_MINUTES = 15;

export type Stop = { depot: Depot; parcels: number };

/** Minutes until a van that leaves now reaches the last stop, loading at each one on the way. */
export function estimateMinutes(stops: Stop[]): number {
  let total = 0;
  for (let i = 1; i < stops.length; i++) {
    const km = distanceKm(stops[i - 1].depot, stops[i].depot);
    total += (km / VAN_SPEED_KMH) * 60;
    const isLast = i === stops.length - 1;
    if (!isLast) total += LOADING_MINUTES;
  }
  return Math.round(total);
}

/** The estimate as customers see it, like "2 h 5 min". */
export function formatEstimate(minutes: number): string {
  const hours = Math.floor(minutes / 60);
  if (hours === 0) return \`\${minutes} min\`;
  return \`\${hours} h \${minutes % 60} min\`;
}
`;

const TEST = `import { expect, it } from "vitest";
import { estimateMinutes, formatEstimate } from "./estimate";
import { north, south } from "./testing";

it("counts loading at stops on the way", () => {
  const stops = [north, south, north].map((depot) => ({ depot, parcels: 1 }));
  expect(estimateMinutes(stops)).toBe(75);
});
it("leaves out zero hours", () => expect(formatEstimate(45)).toBe("45 min"));
`;

/** Each file's diff, by its new blob. */
const DIFFS: Record<string, FileDiff> = {
  [FILES[0].new_blob!]: {
    kind: "text",
    old: OLD,
    new: NEW,
    hunks: [
      { old_start: 8, old_lines: 1, new_start: 8, new_lines: 1 },
      { old_start: 13, old_lines: 0, new_start: 14, new_lines: 2 },
      { old_start: 20, old_lines: 0, new_start: 23, new_lines: 1 },
    ],
  },
  [FILES[1].new_blob!]: {
    kind: "text",
    old: "",
    new: TEST,
    hunks: [{ old_start: 0, old_lines: 0, new_start: 1, new_lines: 9 }],
  },
};

const THREADS: PullThreads = {
  threads: [
    {
      reply_to: 1,
      path: FILES[0].path,
      side: "right",
      line: 15,
      start_line: null,
      original_line: 15,
      subject: "line",
      resolved: false,
      diff_hunk: "",
      comments: [{ author: "lin-demo", body: "Is unloading at the last stop counted anywhere?", at: "2026-01-14T13:12:00Z" }],
    },
  ],
  truncated: false,
};

export const mocks: Mocks = {
  // The inbox
  remove_closed_worktrees: () => null,
  list_watched_repos: () => [{ id: 1, host: PR.host, owner: PR.owner, name: PR.repo, default_branch: "main", local_path: "/demo/dispatch" }],
  list_sections: ({ sections }: { sections: Section[] }) =>
    sections.map((section) => ({ pulls: SECTIONS[section] ?? [], failures: [], incomplete: [] })),

  // The opened PR
  pull_overview: () => OVERVIEW,
  pull_trust: (): PullTrust => ({ trusted: false, head_repo: "same" }),
  open_pr_worktree: () => ({ status: "ready", path: "/demo/worktrees/pr-128", head_sha: HEAD_SHA, last_opened: null }),
  worktree_disk_use: () => 48_300_000,
  list_open_reviews: (): OpenReview[] => [{ ...PR, title: TITLE }],
  changed_files: () => FILES,
  viewed_files: () => [],
  moved_blocks: () => [],
  review_threads: () => THREADS,
  reanchor_drafts: () => [],
  kept_answers: () => [],
  summary_on_open: () => ({ summary: "Counts loading time at every stop but the last, and shows short estimates without hours.", held_back: null }),
  file_diff: ({ blobs }: { blobs: { new_blob: string } }) => DIFFS[blobs.new_blob],
};
