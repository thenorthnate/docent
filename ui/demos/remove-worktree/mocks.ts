import type { OpenReview } from "@/lib/review";
import type { Mocks } from "../core";
import { mocks as inboxToDiff } from "../inbox-to-diff/mocks";

// Everything here is made up: the repos, the people and the code.
const DAY = 24 * 60 * 60 * 1000;
const open = (repo: string, number: number, title: string): OpenReview => ({ host: "github.com", owner: "parcel-demo", repo, number, title });

let reviews: OpenReview[] = [
  open("dispatch", 128, "Count loading time in delivery estimates"),
  open("labels", 41, "Print the depot code on every label"),
  open("tracking", 77, "Send one message per delivery, not per parcel"),
];

/** Set by the script while an agent is running in the worktree. */
let agentRunning = false;
addEventListener("demo:agent-starts", () => (agentRunning = true));
addEventListener("demo:agent-ends", () => (agentRunning = false));

/** The script lets the disk use be known once it has shown the page without it. */
const measured = new Promise<void>((resolve) => addEventListener("demo:measured", () => resolve()));

export const mocks: Mocks = {
  ...inboxToDiff,
  list_open_reviews: () => reviews,
  open_pr_worktree: ({ repo }: { repo: string }) => {
    if (repo === "tracking") {
      throw { kind: "not_watched", message: "github.com:parcel-demo/tracking isn't watched. Watch it in Settings → Repositories to review its PRs." };
    }
    return { ...(inboxToDiff.open_pr_worktree({}) as object), last_opened: Date.now() - 3 * DAY };
  },
  worktree_disk_use: async () => {
    await measured;
    return 1_234_000_000;
  },
  remove_pr_worktree: ({ pr }: { pr: OpenReview }) => {
    if (agentRunning) {
      throw {
        kind: "agent_running",
        message: "An agent is working on this PR. Cancel it, or wait for it to finish, before removing its worktree.",
      };
    }
    reviews = reviews.filter((review) => review.number !== pr.number);
    return null;
  },
};
