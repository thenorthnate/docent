import type { Section } from "@/lib/sections";
import type { CiStatus, PullSummary } from "@/stores/inbox";
import type { Mocks } from "../core";

// Everything here is made up: the repos, the people and the PRs.
const REPO = { host: "github.com", owner: "parcel-demo" };
const CI: CiStatus[] = ["passing", "failing", "pending", "no_checks"];
const WORK = ["Sort depots by distance", "Retry a lookup that times out", "Drop the old label printer driver", "Show the van's next stop", "Round weights to the gram"];
const AUTHORS = ["ada-demo", "lin-demo", "sam-demo"];

/** More PRs than fit in the window, each with the details that give it a CI label. */
const PULLS: PullSummary[] = Array.from({ length: 40 }, (_, i) => ({
  ...REPO,
  repo: "dispatch",
  number: 200 - i,
  title: `${WORK[i % WORK.length]} (part ${i + 1})`,
  author: AUTHORS[i % AUTHORS.length],
  created_at: new Date(Date.UTC(2026, 0, 14, 9) - i * 6 * 3_600_000).toISOString(),
  body: null,
  details: { ci: CI[i % CI.length], review: "review_required", additions: 12 + i, deletions: i, changed_files: 2, head_sha: "4f1c9ae".padEnd(40, "0") },
  updated_since_review: false,
  moved_by_hand: false,
}));

const REPOS = Array.from({ length: 40 }, (_, i) => ({
  id: i + 1,
  ...REPO,
  name: i ? `depot-${i}` : "dispatch",
  default_branch: "main",
  local_path: i ? `/demo/depot-${i}` : "/demo/dispatch",
  profile_id: null,
}));

export const mocks: Mocks = {
  remove_closed_worktrees: () => null,
  list_watched_repos: () => REPOS,
  list_sections: ({ sections }: { sections: Section[] }) =>
    sections.map((section) => ({ pulls: section === "review_requested" ? PULLS : [], failures: [], incomplete: [] })),

  // Settings
  app_version: () => "0.1.0",
  list_accounts: () => [{ host: REPO.host, login: "you-demo", error: null }],
  list_agent_profiles: () => [],
  list_account_profiles: () => [],
};
