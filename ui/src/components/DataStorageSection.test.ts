import { afterEach, describe, expect, it } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import DataStorageSection from "./DataStorageSection.vue";

const macos = {
  path: "/Users/mona/Library/Application Support/com.thenorthnate.docent",
  platform: "macos",
  webviewFolders: [
    "/Users/mona/Library/WebKit/com.thenorthnate.docent",
    "/Users/mona/Library/Caches/com.thenorthnate.docent",
  ],
};

afterEach(() => {
  clearMocks();
});

/** A fake Rust core that reports `data`, and fails a reveal with `revealError` if given. */
function mockCore(data: unknown, revealError?: { kind: string; message: string }) {
  const calls: Array<{ cmd: string; args: unknown }> = [];
  mockIPC((cmd, args) => {
    calls.push({ cmd, args });
    if (cmd === "data_and_storage") {
      return data;
    }
    if (cmd === "reveal_data_folder") {
      if (revealError) {
        throw revealError;
      }
      return null;
    }
    throw new Error(`unexpected command: ${cmd}`);
  });
  return calls;
}

async function mountSection() {
  const wrapper = mount(DataStorageSection);
  await flushPromises();
  return wrapper;
}

describe("DataStorageSection", () => {
  it("shows the data folder's full path from the core, with Reveal in Finder on macOS", async () => {
    mockCore(macos);

    const wrapper = await mountSection();

    expect(wrapper.get("h2").text()).toBe("Data and Storage");
    expect(wrapper.get("[data-testid=data-folder]").text()).toBe(macos.path);
    expect(wrapper.get("button").text()).toBe("Reveal in Finder");
  });

  it("says to quit Docent first, and what deleting the folder removes and leaves behind", async () => {
    mockCore(macos);

    const wrapper = await mountSection();
    const removes = wrapper.get("[data-testid=removes]").text();
    const leaves = wrapper.findAll("[data-testid=leaves] > li").map((item) => item.text());

    expect(wrapper.text()).toContain("Quit Docent before deleting");
    expect(removes).toContain("watched repos");
    expect(removes).toContain("PR worktrees");
    expect(leaves).toEqual([
      expect.stringContaining(macos.webviewFolders[0]),
      expect.stringContaining(macos.webviewFolders[1]),
      expect.stringContaining("Clone"),
      expect.stringMatching(/refs\/docent\/\*.*git worktree prune/s),
    ]);
  });

  it("lists no webview folders where the webview keeps its data inside the data folder", async () => {
    mockCore({ ...macos, platform: "linux", webviewFolders: [] });

    const wrapper = await mountSection();
    const leaves = wrapper.findAll("[data-testid=leaves] > li").map((item) => item.text());

    expect(leaves).toEqual([expect.stringContaining("Clone"), expect.stringContaining("git worktree prune")]);
  });

  it.each([
    ["windows", "Show in Explorer"],
    ["linux", "Open folder"],
  ])("labels the button for %s as %s", async (platform, label) => {
    mockCore({ ...macos, platform });

    const wrapper = await mountSection();

    expect(wrapper.get("button").text()).toBe(label);
  });

  it("asks the core to reveal its own data folder, sending no path", async () => {
    const calls = mockCore(macos);
    const wrapper = await mountSection();

    await wrapper.get("button").trigger("click");
    await flushPromises();

    expect(calls.filter((call) => call.cmd === "reveal_data_folder")).toEqual([
      { cmd: "reveal_data_folder", args: {} },
    ]);
  });

  it("shows why a reveal failed", async () => {
    mockCore(macos, { kind: "reveal_failed", message: "Docent couldn't show the folder: gone" });
    const wrapper = await mountSection();

    await wrapper.get("button").trigger("click");
    await flushPromises();

    expect(wrapper.get("[role=alert]").text()).toBe("Docent couldn't show the folder: gone");
  });

  it("shows why the data folder couldn't be found", async () => {
    mockIPC(() => {
      throw { kind: "invalid_path", message: "Docent couldn't find its data folder: no home" };
    });

    const wrapper = await mountSection();

    expect(wrapper.get("[role=alert]").text()).toBe("Docent couldn't find its data folder: no home");
    expect(wrapper.find("button").exists()).toBe(false);
  });
});
