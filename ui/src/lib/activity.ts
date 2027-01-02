/** How an agent run stands, or how it ended. `interrupted` is one Docent stopped in the middle of. */
export type RunState = "running" | "interrupted" | "finished" | "unfinished" | "cancelled" | "failed";

/** An agent run on a PR, as `agent_activity` lists it. */
export type AgentRun = {
  /** When it started, in milliseconds since 1970. */
  id: number;
  title: string;
  agent: string;
  state: RunState;
  /** How many of the agent's permission requests were refused. */
  refused: number;
};

/** One step of a run, as `agent_transcript` gives it. The PR and the agent wrote its text, so it's only ever shown as plain text. */
export type TranscriptEntry =
  | { kind: "started"; title: string; agent: string; prompt: string }
  | { kind: "text"; text: string }
  | { kind: "tool"; id: string; title: string | null; status: "pending" | "in_progress" | "completed" | "failed" | null }
  | { kind: "permission"; tool: string; allowed: boolean }
  | { kind: "truncated" }
  | { kind: "ended"; state: RunState; error: string | null };

export const RUN_LABELS: Record<RunState, string> = {
  running: "Running",
  interrupted: "Interrupted",
  finished: "Finished",
  unfinished: "Stopped early",
  cancelled: "Cancelled",
  failed: "Failed",
};
