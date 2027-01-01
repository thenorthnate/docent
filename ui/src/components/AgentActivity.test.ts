import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import AgentActivity from "./AgentActivity.vue";
import type { AgentRun, TranscriptEntry } from "@/lib/activity";

const PR = { host: "github.com", owner: "octocat", repo: "Hello-World", number: 1347 };
const NOW = Date.parse("2026-12-01T12:00:00Z");

function run(overrides: Partial<AgentRun> = {}): AgentRun {
  return { id: NOW - 5 * 60_000, title: "Explain a.rs", agent: "Claude Code", state: "finished", refused: 0, ...overrides };
}

const STARTED: TranscriptEntry = { kind: "started", title: "Explain a.rs", agent: "Claude Code", prompt: "Why a digit?" };

/** The bar for PR 1347, over a fake core that answers from `core`, which a test can change. */
function mountBar(core: { runs: AgentRun[]; transcripts?: Record<number, TranscriptEntry[]>; error?: string }) {
  const sent: { cmd: string; args: unknown }[] = [];
  mockIPC((cmd, args) => {
    sent.push({ cmd, args });
    if (core.error) throw { kind: "transcript_unreadable", message: core.error };
    if (cmd === "agent_activity") return core.runs;
    if (cmd === "agent_transcript") return core.transcripts?.[(args as { run: number }).run] ?? [STARTED];
    throw new Error(`unexpected command: ${cmd}`);
  });
  const wrapper = mount(AgentActivity, { props: { pr: PR }, attachTo: document.body });
  const toggle = async () => {
    await wrapper.get("button[aria-expanded]").trigger("click");
    await vi.advanceTimersByTimeAsync(0);
  };
  const count = (cmd: string) => sent.filter((one) => one.cmd === cmd).length;
  const transcript = () => wrapper.get("[data-testid=transcript]");
  const rows = () => wrapper.findAll("[data-testid=agent-run]");
  return { wrapper, sent, count, toggle, transcript, rows };
}

beforeEach(() => vi.useFakeTimers({ now: NOW }));
afterEach(() => {
  clearMocks();
  vi.useRealTimers();
});
enableAutoUnmount(afterEach);

describe("AgentActivity", () => {
  it("asks for nothing until it's opened, and nothing more once closed", async () => {
    const { count, toggle } = mountBar({ runs: [run()] });
    await vi.advanceTimersByTimeAsync(5000);
    expect(count("agent_activity")).toBe(0);

    await toggle();
    expect(count("agent_activity")).toBe(1);

    await toggle();
    await vi.advanceTimersByTimeAsync(5000);
    expect(count("agent_activity")).toBe(1);
  });

  it("lists the runs and shows the newest one's transcript", async () => {
    const newest = run();
    const older = run({ id: NOW - 3 * 3_600_000, title: "PR summary", state: "failed" });
    const { sent, toggle, rows, transcript } = mountBar({
      runs: [newest, older],
      transcripts: {
        [newest.id]: [
          STARTED,
          { kind: "tool", id: "t1", title: "Read a.rs", status: "completed" },
          { kind: "permission", tool: "Read a.rs", allowed: true },
          { kind: "text", text: "It counts." },
          { kind: "ended", state: "finished", error: null },
        ],
        [older.id]: [STARTED, { kind: "ended", state: "failed", error: "It broke." }],
      },
    });

    await toggle();

    expect(rows().map((row) => row.text())).toEqual([
      expect.stringMatching(/Explain a\.rs.*Claude Code.*5m.*Finished/s),
      expect.stringMatching(/PR summary.*3h.*Failed/s),
    ]);
    expect(rows()[0].attributes("aria-current")).toBe("true");
    for (const part of ["Why a digit?", "Read a.rs", "Allowed", "It counts."]) expect(transcript().text()).toContain(part);
    expect(sent[1]).toEqual({ cmd: "agent_transcript", args: { pr: PR, run: newest.id } });

    await rows()[1].trigger("click");
    await vi.advanceTimersByTimeAsync(0);
    expect(transcript().text()).toContain("Failed: It broke.");
  });

  it("marks refused permission requests, in the list and the transcript", async () => {
    const { toggle, rows, transcript } = mountBar({
      runs: [run({ refused: 2 })],
      transcripts: { [run().id]: [STARTED, { kind: "permission", tool: "rm -rf /", allowed: false }] },
    });

    await toggle();

    expect(rows()[0].get("[data-testid=refused-count]").text()).toBe("2 refused");
    const refused = transcript().get("[data-testid=refused]");
    expect(refused.text()).toContain("rm -rf /");
    expect(refused.text()).toContain("Refused");
    expect(refused.classes().join(" ")).toContain("destructive");
  });

  it("follows a run in progress, then stops reading it again once it has ended", async () => {
    const id = run().id;
    const core = { runs: [run({ state: "running" })], transcripts: { [id]: [STARTED, { kind: "text", text: "It " }] as TranscriptEntry[] } };
    const { count, toggle, rows, transcript } = mountBar(core);
    await toggle();
    expect(rows()[0].text()).toContain("Running");

    core.transcripts[id] = [STARTED, { kind: "text", text: "It counts." }];
    await vi.advanceTimersByTimeAsync(1000);
    expect(transcript().text()).toContain("It counts.");

    core.runs = [run()];
    core.transcripts[id] = [STARTED, { kind: "text", text: "It counts. Done." }];
    await vi.advanceTimersByTimeAsync(1000);
    expect(transcript().text()).toContain("Done.");

    const reads = count("agent_transcript");
    await vi.advanceTimersByTimeAsync(3000);
    expect(count("agent_transcript")).toBe(reads);
  });

  it("goes on reading a run that was first listed as interrupted but is running", async () => {
    const id = run().id;
    const core = { runs: [run({ state: "interrupted" })], transcripts: { [id]: [STARTED] as TranscriptEntry[] } };
    const { toggle, transcript } = mountBar(core);
    await toggle();

    core.runs = [run({ state: "running" })];
    core.transcripts[id] = [STARTED, { kind: "text", text: "It counts." }];
    await vi.advanceTimersByTimeAsync(1000);

    expect(transcript().text()).toContain("It counts.");
  });

  it("moves to a new run, unless another was chosen", async () => {
    const [first, second, third] = [run({ id: 1 }), run({ id: 2 }), run({ id: 3 })];
    const core = { runs: [first] };
    const { toggle, rows } = mountBar(core);
    await toggle();
    const shown = () => rows().findIndex((row) => row.attributes("aria-current") === "true");

    core.runs = [second, first];
    await vi.advanceTimersByTimeAsync(1000);
    expect(shown()).toBe(0);

    await rows()[1].trigger("click");
    core.runs = [third, second, first];
    await vi.advanceTimersByTimeAsync(1000);
    expect(shown()).toBe(2);
  });

  it("shows hostile text as text", async () => {
    const hostile = '<img src=x onerror="alert(1)"> [click](https://evil.test) **bold**';
    const { toggle, rows, transcript } = mountBar({
      runs: [run({ title: hostile })],
      transcripts: {
        [run().id]: [
          { ...STARTED, prompt: hostile } as TranscriptEntry,
          { kind: "text", text: hostile },
          { kind: "tool", id: "t1", title: hostile, status: null },
          { kind: "permission", tool: hostile, allowed: false },
          { kind: "ended", state: "failed", error: hostile },
        ],
      },
    });

    await toggle();

    expect(rows()[0].text()).toContain(hostile);
    expect(transcript().text().split(hostile)).toHaveLength(6);
    expect(transcript().findAll("img, a, strong")).toHaveLength(0);
  });

  it("starts over when another PR is opened", async () => {
    const core = { runs: [run({ title: "Explain old.rs" })] };
    const { wrapper, toggle, sent } = mountBar(core);
    await toggle();

    core.runs = [];
    await wrapper.setProps({ pr: { ...PR, number: 7 } });
    await vi.advanceTimersByTimeAsync(0);

    expect(sent[sent.length - 1]).toEqual({ cmd: "agent_activity", args: { pr: { ...PR, number: 7 } } });
    expect(wrapper.text()).not.toContain("old.rs");
    expect(wrapper.text()).toContain("No agent has run on this PR yet.");
  });

  it("says why the runs can't be read, and tries again", async () => {
    const core: Parameters<typeof mountBar>[0] = { runs: [run()], error: "Disk trouble." };
    const { wrapper, toggle, rows } = mountBar(core);
    await toggle();
    expect(wrapper.get("[role=alert]").text()).toBe("Disk trouble.");

    core.error = undefined;
    await vi.advanceTimersByTimeAsync(1000);

    expect(wrapper.find("[role=alert]").exists()).toBe(false);
    expect(rows()).toHaveLength(1);
  });
});
