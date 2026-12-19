import { afterEach, describe, expect, it } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import AgentProfilesSection from "./AgentProfilesSection.vue";

type Profile = { name: string; command: string; args: string[]; env: { name: string; value: string }[] };
type Saved = Profile & { id: number; agent: string | null };

afterEach(() => {
  clearMocks();
});

const claudeReady: Profile = { name: "Claude Code", command: "claude-agent-acp", args: [], env: [] };
const kiroReady: Profile = { name: "Kiro", command: "kiro-cli", args: ["acp"], env: [] };
const INSTALL_KIRO = "https://kiro.dev/docs/getting-started/installation/";

type Failures = Record<string, { kind: string; message: string }>;

/** A fake Rust core with Claude Code on the `PATH` and Kiro not. `launched` answers a test launch. */
function mockCore(saved: Saved[] = [], failures: Failures = {}, launched: () => unknown = () => null) {
  /** What uses each profile. */
  const uses: Record<number, { accounts: string[]; repos: string[] }> = {};
  const calls: Array<{ cmd: string; args: unknown }> = [];
  mockIPC((cmd, args) => {
    calls.push({ cmd, args });
    if (failures[cmd]) throw failures[cmd];
    switch (cmd) {
      case "list_agent_profiles":
        return [...saved];
      case "detect_agents":
        return [
          { agent: "claude_code", foundAt: "/opt/homebrew/bin/claude-agent-acp", install: "npm", profile: claudeReady },
          { agent: "kiro", foundAt: null, install: INSTALL_KIRO, profile: kiroReady },
        ];
      case "create_agent_profile": {
        const { profile } = args as { profile: Profile };
        const agent = profile.command === "claude-agent-acp" ? "claude_code" : null;
        saved.push({ ...profile, id: saved.length + 1, agent });
        return null;
      }
      case "update_agent_profile": {
        const { id, profile } = args as { id: number; profile: Profile };
        const at = saved.findIndex((p) => p.id === id);
        saved[at] = { ...saved[at], ...profile };
        return null;
      }
      case "test_agent_profile":
        return launched();
      case "agent_profile_uses":
        return uses[(args as { id: number }).id] ?? { accounts: [], repos: [] };
      case "delete_agent_profile":
        saved.splice(saved.findIndex((p) => p.id === (args as { id: number }).id), 1);
        return null;
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  return { calls, uses };
}

async function mountSection() {
  const wrapper = mount(AgentProfilesSection);
  await flushPromises();
  return wrapper;
}

type Wrapper = Awaited<ReturnType<typeof mountSection>>;

function texts(wrapper: Wrapper, testid: string) {
  return wrapper.findAll(`[data-testid=${testid}]`).map((row) => row.text());
}

async function click(wrapper: Wrapper, label: string) {
  const found = wrapper.findAll("button").find((b) => (b.attributes("aria-label") ?? b.text()) === label);
  if (!found) throw new Error(`no button named ${label}`);
  await found.trigger("click");
  await flushPromises();
}

async function fill(wrapper: Wrapper, fields: Record<string, string>) {
  for (const [name, value] of Object.entries(fields)) {
    await wrapper.get(`[name=${name}]`).setValue(value);
  }
  await wrapper.get("form").trigger("submit");
  await flushPromises();
}

const gemini: Saved = {
  id: 1,
  name: "Gemini",
  command: "gemini",
  args: ["--experimental-acp", "--note=two words"],
  env: [{ name: "GEMINI_HOME", value: "/tmp/a=b" }],
  agent: null,
};

describe("AgentProfilesSection", () => {
  it("offers a ready-made profile for a found agent, and stops once it is added", async () => {
    const { calls } = mockCore();
    const wrapper = await mountSection();
    expect(texts(wrapper, "found-agent")).toEqual([
      expect.stringMatching(/Claude Code.*\/opt\/homebrew\/bin\/claude-agent-acp/),
    ]);

    await click(wrapper, "Add Claude Code");

    expect(calls).toContainEqual({ cmd: "create_agent_profile", args: { profile: claudeReady } });
    expect(texts(wrapper, "profile")).toEqual([expect.stringContaining("Claude Code")]);
    expect(texts(wrapper, "found-agent")).toEqual([]);
  });

  it("shows how to install an agent that wasn't found", async () => {
    mockCore();

    const wrapper = await mountSection();

    expect(texts(wrapper, "missing-agent")).toEqual([expect.stringMatching(/Kiro/)]);
    expect(wrapper.get("[data-testid=missing-agent]").text()).toContain(INSTALL_KIRO);
  });

  it("marks only a profile for an unsupported agent as not able to run yet", async () => {
    mockCore([gemini, { ...claudeReady, id: 2, agent: "claude_code" }]);

    const wrapper = await mountSection();

    const [other, claude] = texts(wrapper, "profile");
    expect(other).toContain("can't run this agent yet");
    expect(claude).not.toContain("can't run");
  });

  it("adds a profile typed by hand, one argument and one variable per line", async () => {
    const { calls } = mockCore();
    const wrapper = await mountSection();

    await click(wrapper, "Add profile");
    await fill(wrapper, {
      name: "Gemini",
      command: "gemini",
      args: "--experimental-acp\n\n--note=two words\n",
      env: "GEMINI_HOME=/tmp/a=b\n\n  DEBUG=\n",
    });

    const profile = {
      name: "Gemini",
      command: "gemini",
      args: ["--experimental-acp", "--note=two words"],
      env: [
        { name: "GEMINI_HOME", value: "/tmp/a=b" },
        { name: "DEBUG", value: "" },
      ],
    };
    expect(calls).toContainEqual({ cmd: "create_agent_profile", args: { profile } });
    expect(texts(wrapper, "profile")).toEqual([expect.stringContaining("gemini --experimental-acp")]);
    expect(wrapper.find("form").exists()).toBe(false);
  });

  it("edits a profile from its saved values", async () => {
    const { calls } = mockCore([{ ...gemini }]);
    const wrapper = await mountSection();

    await click(wrapper, "Edit Gemini");
    await fill(wrapper, { name: "Gemini 2" });

    const { command, args, env } = gemini;
    expect(calls).toContainEqual({
      cmd: "update_agent_profile",
      args: { id: 1, profile: { name: "Gemini 2", command, args, env } },
    });
    expect(texts(wrapper, "profile")).toEqual([expect.stringContaining("Gemini 2")]);
  });

  it("deletes a profile, closing its form", async () => {
    const { calls } = mockCore([{ ...gemini }]);
    const wrapper = await mountSection();

    await click(wrapper, "Edit Gemini");
    await click(wrapper, "Delete Gemini");

    expect(calls).toContainEqual({ cmd: "delete_agent_profile", args: { id: 1 } });
    expect(texts(wrapper, "profile")).toEqual([]);
    expect(wrapper.find("form").exists()).toBe(false);
  });

  it("names what uses a profile before deleting it", async () => {
    const { calls, uses } = mockCore([{ ...gemini }]);
    uses[1] = { accounts: ["github.com"], repos: ["ghe.corp.test:octocat/tool"] };
    const wrapper = await mountSection();
    const deletions = () => calls.filter((c) => c.cmd === "delete_agent_profile");

    await click(wrapper, "Delete Gemini");

    const warning = wrapper.get("[data-testid=delete-warning]").text();
    expect(warning).toContain("github.com (account)");
    expect(warning).toContain("ghe.corp.test:octocat/tool");
    expect(deletions()).toEqual([]);

    await click(wrapper, "Delete anyway");

    expect(deletions()).toEqual([{ cmd: "delete_agent_profile", args: { id: 1 } }]);
    expect(texts(wrapper, "profile")).toEqual([]);
  });

  it("keeps a profile in use when its deletion is called off", async () => {
    const { calls, uses } = mockCore([{ ...gemini }]);
    uses[1] = { accounts: ["github.com"], repos: [] };
    const wrapper = await mountSection();

    await click(wrapper, "Delete Gemini");
    await click(wrapper, "Keep it");

    expect(wrapper.find("[data-testid=delete-warning]").exists()).toBe(false);
    expect(calls.map((c) => c.cmd)).not.toContain("delete_agent_profile");
  });

  it("doesn't delete a profile when it can't tell what uses it", async () => {
    const { calls } = mockCore([{ ...gemini }], { agent_profile_uses: { kind: "database", message: "locked" } });
    const wrapper = await mountSection();

    await click(wrapper, "Delete Gemini");

    expect(wrapper.get("[role=alert]").text()).toBe("locked");
    expect(calls.map((c) => c.cmd)).not.toContain("delete_agent_profile");
  });

  it("warns in the form that environment values are stored unencrypted", async () => {
    mockCore();
    const wrapper = await mountSection();

    await click(wrapper, "Add profile");

    const env = wrapper.get("[name=env]");
    const hint = wrapper.get(`#${env.attributes("aria-describedby")}`).text();
    expect(hint).toContain("unencrypted");
    expect(hint).toContain("secrets");
  });

  it("refuses a variable line with no value, saving nothing", async () => {
    const { calls } = mockCore();
    const wrapper = await mountSection();

    await click(wrapper, "Add profile");
    await fill(wrapper, { name: "Gemini", command: "gemini", env: "DEBUG" });

    expect(wrapper.get("[role=alert]").text()).toContain("NAME=value");
    expect(calls.map((c) => c.cmd)).not.toContain("create_agent_profile");
  });

  it("keeps what was typed when the core refuses the profile", async () => {
    const message = "./gemini is a relative path. Give the command's name or its full path.";
    mockCore([], { create_agent_profile: { kind: "invalid_profile", message } });
    const wrapper = await mountSection();

    await click(wrapper, "Add profile");
    await fill(wrapper, { name: "Gemini", command: "./gemini" });

    expect(wrapper.get("[role=alert]").text()).toBe(message);
    expect((wrapper.get("[name=command]").element as HTMLInputElement).value).toBe("./gemini");
  });

  it("lists the saved profiles even when detection fails", async () => {
    mockCore([{ ...gemini }], { detect_agents: { kind: "x", message: "no shell" } });

    const wrapper = await mountSection();

    expect(texts(wrapper, "profile")).toHaveLength(1);
    expect(wrapper.get("[role=alert]").text()).toBe("no shell");
  });

  it("opens the form to change a found agent's profile when its name is taken", async () => {
    const message = "Another agent profile is called Claude Code. Choose a different name.";
    mockCore([], { create_agent_profile: { kind: "profile_name_taken", message } });
    const wrapper = await mountSection();

    await click(wrapper, "Add Claude Code");

    expect(wrapper.get("[role=alert]").text()).toBe(message);
    expect((wrapper.get("[name=command]").element as HTMLInputElement).value).toBe("claude-agent-acp");
  });

  it("can't switch to another profile while one is being edited, which would lose what was typed", async () => {
    mockCore([{ ...gemini }, { ...gemini, id: 2, name: "Codex" }]);
    const wrapper = await mountSection();
    const edit = () => wrapper.get("button[aria-label='Edit Codex']").attributes("disabled");
    expect(edit()).toBeUndefined();

    await click(wrapper, "Edit Gemini");

    expect(edit()).toBeDefined();
  });

  it("closes the form on a save that worked, even if the list can't be read again", async () => {
    const failures: Record<string, { kind: string; message: string }> = {};
    mockCore([], failures);
    const wrapper = await mountSection();
    await click(wrapper, "Add profile");
    failures.list_agent_profiles = { kind: "database", message: "locked" };

    await fill(wrapper, { name: "Gemini", command: "gemini" });

    expect(wrapper.find("form").exists()).toBe(false);
    expect(wrapper.get("[role=alert]").text()).toBe("locked");
  });

  it("gives no install hint for an agent that a profile starts by its full path", async () => {
    mockCore([{ ...kiroReady, id: 1, command: "/opt/kiro/kiro-cli", agent: "kiro" }]);

    const wrapper = await mountSection();

    expect(texts(wrapper, "missing-agent")).toEqual([]);
  });

  const kiro: Saved = { ...kiroReady, id: 7, agent: "kiro" };

  it("test launches a profile by its id and shows who answered", async () => {
    const { calls } = mockCore([kiro], {}, () => ({ name: "Kiro CLI", version: "1.2.3" }));
    const wrapper = await mountSection();

    await click(wrapper, "Test launch Kiro");

    expect(calls[calls.length - 1]).toEqual({ cmd: "test_agent_profile", args: { id: 7 } });
    expect(wrapper.get("[data-testid=launch-result]").text()).toBe("It works: Kiro CLI 1.2.3");
  });

  it("says an agent that doesn't name itself works", async () => {
    mockCore([kiro]);
    const wrapper = await mountSection();

    await click(wrapper, "Test launch Kiro");

    expect(wrapper.get("[data-testid=launch-result]").text()).toBe("It works. The agent didn't give its name.");
  });

  it("shows why a test launch failed, on its own profile", async () => {
    mockCore([kiro, gemini], { test_agent_profile: { kind: "agent_exited", message: "The agent stopped." } });
    const wrapper = await mountSection();

    await click(wrapper, "Test launch Kiro");

    expect(texts(wrapper, "profile")[0]).toContain("The agent stopped.");
    expect(wrapper.findAll("[data-testid=launch-result]")).toHaveLength(1);
  });

  it("offers no test launch for an agent Docent can't run", async () => {
    mockCore([gemini]);
    const wrapper = await mountSection();

    expect(wrapper.find("[aria-label='Test launch Gemini']").exists()).toBe(false);
  });

  it("keeps a profile as it is while it's being tested", async () => {
    let finish = () => {};
    mockCore([kiro], {}, () => new Promise((resolve) => (finish = () => resolve(null))));
    const wrapper = await mountSection();
    await click(wrapper, "Test launch Kiro");

    const disabled = () =>
      ["Test launch", "Edit", "Delete"].map((b) => wrapper.get(`[aria-label='${b} Kiro']`).attributes("disabled"));
    expect(disabled()).toEqual(["", "", ""]);

    finish();
    await flushPromises();
    expect(disabled()).toEqual([undefined, undefined, undefined]);
  });

  it("drops a result once the profile it was for has changed", async () => {
    mockCore([kiro]);
    const wrapper = await mountSection();
    await click(wrapper, "Test launch Kiro");

    await click(wrapper, "Edit Kiro");
    await fill(wrapper, { command: "/opt/kiro/kiro-cli" });

    expect(wrapper.find("[data-testid=launch-result]").exists()).toBe(false);
  });
});
