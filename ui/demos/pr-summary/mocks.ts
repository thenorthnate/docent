import type { Channel } from "@tauri-apps/api/core";
import type { PullOverview } from "@/lib/review";
import type { SummaryOnOpen } from "@/stores/summary";
import type { PullTrust } from "@/stores/trust";
import type { Mocks } from "../core";
import { mocks as opened } from "../inbox-to-diff/mocks";

const SUMMARY = [
  `Delivery estimates now include loading time, because they were **15 minutes short per stop**.
`,
  `
- \`estimateMinutes\` adds 15 minutes at every stop except the last, in \`src/delivery/estimate.ts\`.
- \`formatEstimate\` leaves out the hours when there are none, so customers see \`45 min\`.
- New tests cover both, in \`src/delivery/estimate.test.ts\`.
`,
];

/** A PR over the size limit. */
const LARGE = 119;

/** Waits for the script to say the agent goes on, so each state holds still for its screenshot. */
const goOn = () => new Promise((resolve) => addEventListener("demo:go-on", resolve, { once: true }));

let trusted = false;
let asked = 0;
let auto = true;

// Everything here is made up, as in the demo it builds on.
export const mocks: Mocks = {
  ...opened,
  pull_overview: ({ number }: { number: number }): PullOverview => {
    const overview = opened.pull_overview({}) as PullOverview;
    return number === LARGE ? { ...overview, title: "Drop the old label printer driver", body: "Nobody has printed labels with it since spring." } : overview;
  },
  pull_trust: (): PullTrust => ({ trusted, head_repo: "same" }),
  trust_repo: () => {
    trusted = true;
    return null;
  },
  summary_on_open: ({ range }: { range: { number: number } }): SummaryOnOpen =>
    range.number === LARGE ? { summary: null, held_back: { kind: "too_large", lines: 2310, files: 9 } } : { summary: null, held_back: null },
  cancel_summary: () => null,
  cancel_explain: () => null,
  summarize_pull: async ({ onText }: { onText: Channel<string> }) => {
    asked++;
    await goOn();
    if (asked === 2) throw { kind: "agent_exited", message: "The agent stopped before it answered (exit status: 1). It printed: credit balance is too low" };
    onText.onmessage(SUMMARY[0]);
    await goOn();
    onText.onmessage(SUMMARY[1]);
    return "finished";
  },

  // Settings
  app_version: () => "0.1.0",
  list_accounts: () => [],
  list_account_profiles: () => [],
  list_agent_profiles: () => [{ id: 4, name: "Claude Code", command: "claude-agent-acp", args: [], env: [], agent: "claude_code" }],
  detect_agents: () => [],
  auto_summary: () => auto,
  set_auto_summary: ({ on }: { on: boolean }) => {
    auto = on;
    return null;
  },
};
