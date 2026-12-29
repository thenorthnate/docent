import type { Channel } from "@tauri-apps/api/core";
import type { KeptAnswer } from "@/lib/review";
import type { PullTrust } from "@/stores/trust";
import type { Mocks } from "../core";
import { mocks as opened } from "../inbox-to-diff/mocks";

/** The answer to the first question, about the `isLast` line. */
const ANSWER = [
  `Yes. The loop only needs to know whether a stop comes after this one, so the test can go straight into the condition:
`,
  `
\`\`\`ts
if (i < stops.length - 1) total += LOADING_MINUTES;
\`\`\`

It would cost a little clarity: \`isLast\` says why the last stop is skipped, which the comment above \`estimateMinutes\` only hints at. Nothing else in \`src/delivery/estimate.ts\` uses it.
`,
];

/** The start of the answer to the second. */
const SHORT = `Customers see this text, and the pull request's description asks for \`45 min\` rather than \`0 h 45 min\`.
`;

/** Answers from an earlier visit, on a changed line and a deleted one. */
const KEPT: KeptAnswer[] = [
  {
    path: "src/delivery/estimate.ts",
    hunk: { old_start: 20, old_lines: 0, new_start: 23, new_lines: 1 },
    line: { side: "new", line: 23 },
    question: "Can minutes be negative here?",
    answer: "No. `estimateMinutes` only adds distances and loading times, and nothing else calls `formatEstimate`.",
  },
  {
    path: "src/delivery/estimate.ts",
    hunk: { old_start: 20, old_lines: 0, new_start: 23, new_lines: 1 },
    line: { side: "new", line: 23 },
    question: "Is this tested?",
    answer: "Yes, by *leaves out zero hours* in `src/delivery/estimate.test.ts`, which formats **45 minutes**.",
  },
  {
    path: "src/delivery/estimate.ts",
    hunk: { old_start: 8, old_lines: 1, new_start: 8, new_lines: 1 },
    line: { side: "old", line: 8 },
    question: "",
    answer: "Only the comment changes: it now says that loading time is counted.",
  },
];

/** Waits for the script to say the agent goes on, so each state holds still for its screenshot. */
const goOn = () => new Promise((resolve) => addEventListener("demo:go-on", resolve, { once: true }));

let asked = 0;

// Everything here is made up, as in the demo it builds on.
export const mocks: Mocks = {
  ...opened,
  pull_trust: (): PullTrust => ({ trusted: true, head_repo: "same" }),
  pull_profile: () => ({ repo_id: 1, profile_id: 4 }),
  list_agent_profiles: () => [{ id: 4, name: "Claude Code" }],
  kept_answers: () => KEPT,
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
