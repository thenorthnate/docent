import { afterEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createMemoryHistory } from "vue-router";
import { createPinia } from "pinia";
import App from "@/App.vue";
import { createAppRouter } from "@/router";
import { themeSettingKey } from "@/theme";
import { testThemeSetting } from "@/theme.testing";

enableAutoUnmount(afterEach);

afterEach(() => {
  clearMocks();
  vi.restoreAllMocks();
});

function fakeCore() {
  mockIPC((cmd) => {
    if (cmd === "app_version") return "1.2.3";
    if (cmd === "list_accounts") return [];
    if (cmd === "list_watched_repos") return [];
    if (cmd === "list_account_profiles" || cmd === "list_agent_profiles" || cmd === "detect_agents") return [];
    if (cmd === "data_and_storage") return { path: "/data", platform: "macos", webviewFolders: [] };
    if (cmd === "transcript_days") return 30;
    throw new Error(`unexpected command: ${cmd}`);
  });
}

async function mountSettings(path: string) {
  const router = createAppRouter(createMemoryHistory());
  await router.push(path);
  await router.isReady();
  const wrapper = mount(App, {
    global: { plugins: [router, createPinia()], provide: { [themeSettingKey]: testThemeSetting() } },
  });
  await flushPromises();
  return { wrapper, router };
}

type Wrapper = Awaited<ReturnType<typeof mountSettings>>["wrapper"];

function tabs(wrapper: Wrapper) {
  return wrapper.findAll('[data-testid="drawer"] nav[aria-label="Settings sections"] a');
}

function tab(wrapper: Wrapper, label: string) {
  const found = tabs(wrapper).find((link) => link.text() === label);
  if (!found) throw new Error(`no Settings tab named ${label}`);
  return found;
}

function sectionHeadings(wrapper: Wrapper) {
  return wrapper.findAll("main h2").map((heading) => heading.text());
}

describe("Settings", () => {
  it("lists each section as a drawer tab with its own link", async () => {
    fakeCore();
    const { wrapper } = await mountSettings("/settings");

    expect(tabs(wrapper).map((link) => [link.text(), link.attributes("href")])).toEqual([
      ["Accounts", "/settings/accounts"],
      ["Repositories", "/settings/repositories"],
      ["Agent profiles", "/settings/agents"],
      ["Appearance", "/settings/appearance"],
      ["Data & storage", "/settings/data"],
    ]);
  });

  it("opens on Accounts, showing only that section with its tab highlighted", async () => {
    fakeCore();
    const { wrapper } = await mountSettings("/settings");

    expect(sectionHeadings(wrapper)).toEqual(["Accounts"]);
    expect(tab(wrapper, "Accounts").attributes("aria-current")).toBe("page");
    expect(tab(wrapper, "Appearance").attributes("aria-current")).toBeUndefined();
  });

  it.each([
    ["/settings/repositories", "Repositories", ["Repositories"]],
    ["/settings/agents", "Agent profiles", ["Agent profiles", "PR summaries"]],
    ["/settings/appearance", "Appearance", ["Appearance"]],
    ["/settings/data", "Data & storage", ["Data and Storage", "Agent transcripts"]],
  ])("%s shows only its own sections", async (path, label, headings) => {
    fakeCore();
    const { wrapper } = await mountSettings(path);

    expect(sectionHeadings(wrapper)).toEqual(headings);
    expect(tab(wrapper, label).attributes("aria-current")).toBe("page");
  });

  it("clicking a tab shows only that section and moves the highlight", async () => {
    fakeCore();
    const { wrapper, router } = await mountSettings("/settings/accounts");

    await tab(wrapper, "Appearance").trigger("click");
    await flushPromises();

    expect(router.currentRoute.value.path).toBe("/settings/appearance");
    expect(sectionHeadings(wrapper)).toEqual(["Appearance"]);
    expect(tab(wrapper, "Appearance").attributes("aria-current")).toBe("page");
    expect(tab(wrapper, "Accounts").attributes("aria-current")).toBeUndefined();
  });

  it("shows the app version reported by the Rust core on every tab", async () => {
    fakeCore();
    const { wrapper } = await mountSettings("/settings/appearance");

    expect(wrapper.get("main h1").text()).toBe("Settings");
    expect(wrapper.get("main").text()).toContain("Docent v1.2.3");
  });

  it("still renders when the version can't be read", async () => {
    vi.spyOn(console, "error").mockImplementation(() => {});
    mockIPC(() => {
      throw new Error("IPC unavailable");
    });

    const { wrapper } = await mountSettings("/settings/appearance");

    expect(wrapper.get("main h1").text()).toBe("Settings");
    expect(sectionHeadings(wrapper)).toEqual(["Appearance"]);
    expect(wrapper.text()).toContain("version unknown");
  });
});
