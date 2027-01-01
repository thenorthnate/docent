import type { PullTrust } from "@/stores/trust";
import type { Mocks } from "../core";
import { mocks as opened } from "../inbox-to-diff/mocks";

// Everything here is made up, as in the demo it builds on.
type Ref = { number: number };
const PR = { host: "github.com", owner: "parcel-demo", repo: "dispatch" };
const FORK = 131;

/** The commit in each PR's worktree. The script pushes another. */
const heads: Record<number, string> = { 128: "4f1c9ae".padEnd(40, "0"), [FORK]: "b82d017".padEnd(40, "0") };
const PUSHED = "93ea5c4".padEnd(40, "0");
/** The commit each was last trusted at. */
const trusted: Record<number, string> = {};
addEventListener("demo:push", () => (heads[128] = PUSHED));

export const mocks: Mocks = {
  ...opened,
  list_open_reviews: () => [
    { ...PR, number: 128, title: "Count loading time in delivery estimates" },
    { ...PR, number: FORK, title: "Add a Welsh translation of the labels" },
  ],
  pull_overview: ({ number }: Ref) => {
    const overview = opened.pull_overview({}) as object;
    return number === FORK ? { ...overview, title: "Add a Welsh translation of the labels", author: "guest-demo", body: "Translates every label a driver prints.", timeline: [] } : overview;
  },
  open_pr_worktree: ({ number }: Ref) => ({ ...(opened.open_pr_worktree({}) as object), head_sha: heads[number] }),
  pull_trust: ({ pr }: { pr: Ref }): PullTrust => ({
    trusted: trusted[pr.number] === heads[pr.number],
    head_repo: pr.number === FORK ? "fork" : "same",
    branch: pr.number === FORK ? "main" : "loading-time",
    head_sha: heads[pr.number],
    reset: pr.number in trusted && trusted[pr.number] !== heads[pr.number],
  }),
  trust_head: ({ pr, headSha }: { pr: Ref; headSha: string }) => {
    trusted[pr.number] = headSha;
    return null;
  },
};
