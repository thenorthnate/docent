import { afterEach, describe, expect, it } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createPinia } from "pinia";
import AccountsSection from "./AccountsSection.vue";

type Account = { host: string; login: string; error?: { kind: string; message: string } | null };

afterEach(() => {
  clearMocks();
});

/** A fake Rust core: `connect_host` answers from `logins`, or fails as given. */
function mockCore(logins: Record<string, string>, failure?: { kind: string; message: string }) {
  const connected: Account[] = [];
  const profiles: Array<{ id: number; name: string }> = [];
  /** Each host's agent profile. */
  const assigned = new Map<string, number>();
  const failures: Record<string, { kind: string; message: string }> = {};
  const calls: Array<{ cmd: string; args: unknown }> = [];
  mockIPC((cmd, args) => {
    calls.push({ cmd, args });
    if (failures[cmd]) throw failures[cmd];
    if (cmd === "list_agent_profiles") return [...profiles];
    if (cmd === "list_account_profiles") return [...assigned].map(([host, profile_id]) => ({ host, profile_id }));
    if (cmd === "set_account_profile") {
      const { host, profile } = args as { host: string; profile: number | null };
      if (profile === null) assigned.delete(host);
      else assigned.set(host, profile);
      return null;
    }
    if (cmd === "list_accounts") {
      return [...connected];
    }
    if (cmd === "connect_host") {
      const { host } = args as { host: string };
      if (failure) {
        throw failure;
      }
      const account = { host, login: logins[host], error: null };
      const existing = connected.findIndex((a) => a.host === host);
      if (existing >= 0) connected.splice(existing, 1);
      connected.push(account);
      return account;
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  return { calls, connected, profiles, assigned, failures };
}

async function mountSection() {
  const wrapper = mount(AccountsSection, { global: { plugins: [createPinia()] } });
  await flushPromises();
  return wrapper;
}

function rows(wrapper: Awaited<ReturnType<typeof mountSection>>) {
  return wrapper.findAll("[data-testid=account]").map((row) => row.text());
}

async function connect(wrapper: Awaited<ReturnType<typeof mountSection>>, host: string) {
  await wrapper.get("input[name=host]").setValue(host);
  await wrapper.get("form").trigger("submit");
  await flushPromises();
}

describe("AccountsSection", () => {
  it("says it remembers hosts but never the token", async () => {
    mockCore({});

    const wrapper = await mountSection();

    expect(wrapper.text()).toContain("never the token");
  });

  it("shows a host that failed to reconnect with its error, and reconnects it", async () => {
    const message =
      "`gh` is not logged in to ghe.corp.test. Run `gh auth login --hostname ghe.corp.test` in a terminal, then try again.";
    const core = mockCore({ "ghe.corp.test": "mona" });
    core.connected.push({ host: "ghe.corp.test", login: "mona", error: { kind: "not_logged_in", message } });
    const wrapper = await mountSection();
    expect(wrapper.get("[data-testid=account]").text()).toContain(message);

    await wrapper.get("button[aria-label='Reconnect ghe.corp.test']").trigger("click");
    await flushPromises();

    expect(core.calls).toContainEqual({ cmd: "connect_host", args: { host: "ghe.corp.test" } });
    expect(rows(wrapper)).toEqual([expect.not.stringContaining("not logged in")]);
    expect(wrapper.find("button[aria-label='Reconnect ghe.corp.test']").exists()).toBe(false);
  });

  it("refreshes the list even when connecting reports an error", async () => {
    // The core connected the host but couldn't save it, and says so.
    const core = mockCore({}, { kind: "database", message: "Docent's database failed: locked" });
    const wrapper = await mountSection();
    core.connected.push({ host: "github.com", login: "octocat", error: null });

    await connect(wrapper, "github.com");

    expect(wrapper.get("[role=alert]").text()).toContain("database failed");
    expect(rows(wrapper)).toEqual([expect.stringContaining("octocat")]);
  });

  it("says that only GitHub is supported for now", async () => {
    mockCore({});

    const wrapper = await mountSection();

    expect(wrapper.text()).toContain("Only GitHub (github.com and GitHub Enterprise Server) is supported for now.");
  });

  it("lists the hosts already connected", async () => {
    const core = mockCore({});
    core.connected.push({ host: "github.com", login: "octocat" });

    const wrapper = await mountSection();

    expect(wrapper.get("h2").text()).toBe("Accounts");
    expect(rows(wrapper)).toEqual([expect.stringContaining("github.com")]);
    expect(rows(wrapper)[0]).toContain("octocat");
  });

  it("offers github.com and shows the host and login once connected", async () => {
    const core = mockCore({ "github.com": "octocat" });
    const wrapper = await mountSection();
    expect((wrapper.get("input[name=host]").element as HTMLInputElement).value).toBe("github.com");

    await wrapper.get("form").trigger("submit");
    await flushPromises();

    expect(core.calls).toContainEqual({ cmd: "connect_host", args: { host: "github.com" } });
    expect(rows(wrapper)).toEqual([expect.stringMatching(/github\.com.*octocat/)]);
  });

  it("keeps two hosts connected together", async () => {
    mockCore({ "github.com": "octocat", "ghe.corp.test": "mona" });
    const wrapper = await mountSection();

    await connect(wrapper, "github.com");
    await connect(wrapper, "ghe.corp.test");

    expect(rows(wrapper)).toHaveLength(2);
    expect(rows(wrapper)[1]).toMatch(/ghe\.corp\.test.*mona/);
  });

  it("shows the core's actionable message when connecting fails", async () => {
    const message =
      "`gh` is not logged in to ghe.corp.test. Run `gh auth login --hostname ghe.corp.test` in a terminal, then try again.";
    mockCore({}, { kind: "not_logged_in", message });
    const wrapper = await mountSection();

    await connect(wrapper, "ghe.corp.test");

    expect(wrapper.get("[role=alert]").text()).toBe(message);
    expect(rows(wrapper)).toEqual([]);
  });

  /** A core with two accounts and two profiles, where github.com uses Kiro. */
  function coreWithProfiles() {
    const core = mockCore({});
    core.connected.push({ host: "ghe.corp.test", login: "mona" }, { host: "github.com", login: "octocat" });
    core.profiles.push({ id: 1, name: "Claude Code" }, { id: 2, name: "Kiro" });
    core.assigned.set("github.com", 2);
    return core;
  }

  function picker(wrapper: Awaited<ReturnType<typeof mountSection>>, host: string) {
    return wrapper.get<HTMLSelectElement>(`select[aria-label='Agent profile for ${host}']`);
  }

  function shown(select: ReturnType<typeof picker>) {
    return select.element.selectedOptions[0]?.text.trim();
  }

  it("shows each account's agent profile, or that it has none", async () => {
    coreWithProfiles();

    const wrapper = await mountSection();

    expect(shown(picker(wrapper, "github.com"))).toBe("Kiro");
    expect(shown(picker(wrapper, "ghe.corp.test"))).toBe("No profile");
  });

  it("gives an account a profile, and takes it away", async () => {
    const core = coreWithProfiles();
    const wrapper = await mountSection();

    await picker(wrapper, "ghe.corp.test").setValue("1");
    await flushPromises();
    expect(core.calls).toContainEqual({ cmd: "set_account_profile", args: { host: "ghe.corp.test", profile: 1 } });
    expect(shown(picker(wrapper, "ghe.corp.test"))).toBe("Claude Code");

    await picker(wrapper, "github.com").setValue("");
    await flushPromises();
    expect(core.calls).toContainEqual({ cmd: "set_account_profile", args: { host: "github.com", profile: null } });
    expect(shown(picker(wrapper, "github.com"))).toBe("No profile");
  });

  it("goes back to the saved profile when a choice can't be saved", async () => {
    const core = coreWithProfiles();
    core.failures.set_account_profile = { kind: "database", message: "locked" };
    const wrapper = await mountSection();

    await picker(wrapper, "github.com").setValue("1");
    await flushPromises();

    expect(wrapper.get("[role=alert]").text()).toBe("locked");
    expect(shown(picker(wrapper, "github.com"))).toBe("Kiro");
  });

  it("offers no choice until there is a profile to choose", async () => {
    const core = mockCore({});
    core.connected.push({ host: "github.com", login: "octocat" });

    const wrapper = await mountSection();

    expect(wrapper.find("select").exists()).toBe(false);
  });

  it("lists the accounts even when the profiles can't be read", async () => {
    const core = coreWithProfiles();
    core.failures.list_agent_profiles = { kind: "database", message: "locked" };

    const wrapper = await mountSection();

    expect(rows(wrapper)).toHaveLength(2);
    expect(wrapper.get("[role=alert]").text()).toBe("locked");
  });
});
