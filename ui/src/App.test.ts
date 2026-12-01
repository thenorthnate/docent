import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createMemoryHistory } from "vue-router";
import { createPinia } from "pinia";
import App from "./App.vue";
import { createAppRouter } from "./router";
import { themeSettingKey } from "./theme";
import { testThemeSetting } from "./theme.testing";

beforeEach(() => {
  mockIPC((cmd) => {
    if (cmd === "app_version") return "1.2.3";
    if (cmd === "list_accounts") return [];
    if (cmd === "list_watched_repos") return [];
    return undefined;
  });
});

afterEach(() => {
  clearMocks();
});

async function mountApp(path = "/") {
  const router = createAppRouter(createMemoryHistory());
  await router.push(path);
  await router.isReady();
  const wrapper = mount(App, {
    global: { plugins: [router, createPinia()], provide: { [themeSettingKey]: testThemeSetting() } },
  });
  await flushPromises();
  return { wrapper, router };
}

function railButton(wrapper: Awaited<ReturnType<typeof mountApp>>["wrapper"], name: string) {
  return wrapper.get(`nav[aria-label="Activity bar"] button[aria-label="${name}"]`);
}

describe("App shell", () => {
  it("shows Inbox, Review and Settings on the rail and opens on the Inbox", async () => {
    const { wrapper, router } = await mountApp("/");

    for (const name of ["Inbox", "Review", "Settings"]) {
      expect(() => railButton(wrapper, name)).not.toThrow();
    }
    expect(router.currentRoute.value.path).toBe("/inbox");
    expect(railButton(wrapper, "Inbox").attributes("aria-current")).toBe("page");
    expect(wrapper.get('[data-testid="drawer"]').text()).toContain("Inbox");
    expect(wrapper.get('[data-testid="drawer"]').text()).toContain("Authored by me");
    expect(wrapper.get("main h1").text()).toBe("Inbox");
    expect(wrapper.get("main").text()).toContain("Review requested");
  });

  it("keeps watched repos out of the inbox drawer, which they moved from to Settings", async () => {
    mockIPC((cmd) => {
      if (cmd === "list_accounts") return [{ host: "github.com", login: "octocat", error: null }];
      if (cmd === "list_watched_repos") {
        return [{ id: 1, host: "github.com", owner: "octocat", name: "Hello-World", default_branch: "main", local_path: null }];
      }
      if (cmd === "list_section") return { pulls: [], failures: [], incomplete: [] };
      return undefined;
    });

    const { wrapper } = await mountApp("/inbox");

    const drawer = wrapper.get('[data-testid="drawer"]');
    expect(drawer.text()).toContain("Authored by me");
    expect(drawer.find("[data-testid=watched-repo]").exists()).toBe(false);
    expect(drawer.find("input[name=repo]").exists()).toBe(false);
  });

  it.each([
    ["Review", "/review"],
    ["Settings", "/settings/accounts"],
    ["Inbox", "/inbox"],
  ])("clicking %s routes to its page and drawer", async (name, path) => {
    const { wrapper, router } = await mountApp(name === "Inbox" ? "/review" : "/inbox");

    await railButton(wrapper, name).trigger("click");
    await flushPromises();

    expect(router.currentRoute.value.path).toBe(path);
    expect(railButton(wrapper, name).attributes("aria-current")).toBe("page");
    expect(wrapper.get('[data-testid="drawer"] h2').text()).toBe(name);
    expect(wrapper.get("main h1").text()).toBe(name);
  });

  it("names a rail button in a tooltip on focus, not a native title", async () => {
    const { wrapper } = await mountApp("/inbox");

    const review = railButton(wrapper, "Review");
    expect(review.attributes("title")).toBeUndefined();
    await review.trigger("focus");

    await vi.waitFor(() => expect(document.body.querySelector("[role=tooltip]")?.textContent).toBe("Review"));
    wrapper.unmount();
  });

  it("clicking the active icon closes its drawer and keeps the page", async () => {
    const { wrapper, router } = await mountApp("/review");
    expect(railButton(wrapper, "Review").attributes("aria-expanded")).toBe("true");

    await railButton(wrapper, "Review").trigger("click");
    await flushPromises();

    expect(wrapper.find('[data-testid="drawer"]').exists()).toBe(false);
    expect(railButton(wrapper, "Review").attributes("aria-expanded")).toBe("false");
    expect(router.currentRoute.value.path).toBe("/review");
    expect(wrapper.get("main h1").text()).toBe("Review");
  });

  it("clicking the active icon again reopens its drawer", async () => {
    const { wrapper } = await mountApp("/review");

    await railButton(wrapper, "Review").trigger("click");
    await railButton(wrapper, "Review").trigger("click");
    await flushPromises();

    expect(wrapper.get('[data-testid="drawer"] h2').text()).toBe("Review");
  });

  it("clicking another icon while the drawer is closed opens that area's drawer", async () => {
    const { wrapper, router } = await mountApp("/inbox");

    await railButton(wrapper, "Inbox").trigger("click");
    await flushPromises();
    await railButton(wrapper, "Settings").trigger("click");
    await flushPromises();

    expect(router.currentRoute.value.path).toBe("/settings/accounts");
    expect(wrapper.get('[data-testid="drawer"] h2').text()).toBe("Settings");
  });
});
