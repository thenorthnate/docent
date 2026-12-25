import type { Channel } from "@tauri-apps/api/core";
import type { PullTrust } from "@/stores/trust";
import type { Mocks } from "../core";
import { mocks as opened } from "../inbox-to-diff/mocks";

const ANSWER = [
  `**What it does.** \`estimateMinutes\` now adds \`LOADING_MINUTES\` (15) after every leg except the last, so a route with two stops on the way is estimated 30 minutes longer than before.
`,
  `
**Why it's there.** The description says estimates "only counted driving". The constant was already in the file but nothing used it:

\`\`\`ts
const LOADING_MINUTES = 15;
\`\`\`

**What it relates to.**

- \`formatEstimate\`, below, shows this number to customers
- \`src/delivery/estimate.test.ts\` covers a route with one stop on the way
`,
];

/** The start of the answer about the second hunk asked about. */
const SHORT = `**What it does.** \`formatEstimate\` returns early for estimates under an hour, so customers see "45 min" instead of "0 h 45 min".
`;

/** Waits for the script to say the agent goes on, so each state holds still for its screenshot. */
const goOn = () => new Promise((resolve) => addEventListener("demo:go-on", resolve, { once: true }));

let asked = 0;

// Everything here is made up, as in the demo it builds on.
export const mocks: Mocks = {
  ...opened,
  pull_trust: (): PullTrust => ({ trusted: true, head_repo: "same" }),
  pull_profile: () => ({ repo_id: 1, profile_id: 4 }),
  list_agent_profiles: () => [{ id: 4, name: "Claude Code" }],
  cancel_explain: () => null,
  explain_hunk: async ({ onText }: { onText: Channel<string> }) => {
    asked++;
    await goOn();
    onText.onmessage(asked === 1 ? ANSWER[0] : SHORT);
    await goOn();
    if (asked === 2) throw { kind: "agent_exited", message: "The agent stopped before it answered (exit status: 1). It printed: credit balance is too low" };
    onText.onmessage(ANSWER[1]);
    return "finished";
  },
};
