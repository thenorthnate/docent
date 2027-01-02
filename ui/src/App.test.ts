import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { createMemoryHistory } from "vue-router";
import { createPinia } from "pinia";
import App from "./App.vue";
import { createAppRouter } from "./router";
import { DRAWER_WIDTH_KEY } from "./stores/shell";
import { themeSettingKey } from "./theme";
import { testThemeSetting } from "./theme.testing";

beforeEach(() => {
  mockIPC((cmd) => {
    if (cmd === "app_version") return "1.2.3";
    if (cmd === "list_accounts") return [];
    if (cmd === "list_watched_repos" || cmd === "list_open_reviews") return [];
    if (cmd === "list_account_profiles" || cmd === "list_agent_profiles") return [];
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

describe("Drawer width", () => {
  const windowWidth = window.innerWidth;
  afterEach(() => {
    resizeWindow(windowWidth);
    window.localStorage.removeItem(DRAWER_WIDTH_KEY);
  });

  function resizeWindow(width: number) {
    window.innerWidth = width;
    window.dispatchEvent(new Event("resize"));
  }

  type Wrapper = Awaited<ReturnType<typeof mountApp>>["wrapper"];

  function drawerWidth(wrapper: Wrapper) {
    return wrapper.get<HTMLElement>('[data-testid="drawer"]').element.style.width;
  }

  function edge(wrapper: Wrapper) {
    return wrapper.get('[role="separator"][aria-label="Resize drawer"]');
  }

  /** Presses the drawer's edge at x = 300, then moves the pointer through each of `xs` and lets go. */
  async function drag(wrapper: Wrapper, ...xs: number[]) {
    await edge(wrapper).trigger("pointerdown", { button: 0, pointerId: 1, clientX: 300 });
    for (const clientX of xs) await edge(wrapper).trigger("pointermove", { pointerId: 1, clientX });
    await edge(wrapper).trigger("pointerup", { pointerId: 1 });
  }

  it("follows the pointer when its edge is dragged, until the button is let go", async () => {
    const { wrapper } = await mountApp("/review");
    expect(drawerWidth(wrapper)).toBe("256px");

    await drag(wrapper, 350, 400);
    expect(drawerWidth(wrapper)).toBe("356px");
    await edge(wrapper).trigger("pointermove", { pointerId: 1, clientX: 450 });
    expect(drawerWidth(wrapper)).toBe("356px");

    await drag(wrapper, 250);
    expect(drawerWidth(wrapper)).toBe("306px");
  });

  it("can't be dragged shut, or past 640px", async () => {
    resizeWindow(2000);
    const { wrapper } = await mountApp("/review");

    await drag(wrapper, 0);
    expect(drawerWidth(wrapper)).toBe("200px");
    await drag(wrapper, 1900);
    expect(drawerWidth(wrapper)).toBe("640px");
  });

  it("takes at most half the window, and gets its width back when the window grows again", async () => {
    resizeWindow(1000);
    const { wrapper } = await mountApp("/review");
    await drag(wrapper, 900);
    expect(drawerWidth(wrapper)).toBe("500px");

    resizeWindow(700);
    await flushPromises();
    expect(drawerWidth(wrapper)).toBe("350px");

    // Pushing against the limit changes nothing, so it doesn't count as choosing 350px.
    await edge(wrapper).trigger("keydown", { key: "ArrowRight" });
    await drag(wrapper, 300, 320);
    expect(drawerWidth(wrapper)).toBe("350px");

    resizeWindow(1000);
    await flushPromises();
    expect(drawerWidth(wrapper)).toBe("500px");
  });

  it("keeps its width when the drawer is closed and reopened, and in every area", async () => {
    const { wrapper } = await mountApp("/review");
    await drag(wrapper, 350);

    await railButton(wrapper, "Review").trigger("click");
    expect(wrapper.find('[role="separator"]').exists()).toBe(false);
    await railButton(wrapper, "Review").trigger("click");
    expect(drawerWidth(wrapper)).toBe("306px");

    await railButton(wrapper, "Inbox").trigger("click");
    await flushPromises();
    expect(drawerWidth(wrapper)).toBe("306px");
  });

  it("keeps its width for the next launch", async () => {
    const first = await mountApp("/review");
    await drag(first.wrapper, 350);
    first.wrapper.unmount();

    const { wrapper } = await mountApp("/review");
    expect(drawerWidth(wrapper)).toBe("306px");
  });

  it.each(["", "wide", "NaN", "Infinity"])("opens at its usual width when the saved one is %j", async (saved) => {
    window.localStorage.setItem(DRAWER_WIDTH_KEY, saved);
    const { wrapper } = await mountApp("/review");
    expect(drawerWidth(wrapper)).toBe("256px");
  });

  it("moves with the arrow keys, and tells assistive tech its width and limits", async () => {
    resizeWindow(1000);
    const { wrapper } = await mountApp("/review");
    expect(edge(wrapper).attributes()).toMatchObject({
      tabindex: "0",
      "aria-valuenow": "256",
      "aria-valuemin": "200",
      "aria-valuemax": "500",
    });

    await edge(wrapper).trigger("keydown", { key: "ArrowRight" });
    expect(drawerWidth(wrapper)).toBe("272px");
    expect(edge(wrapper).attributes("aria-valuenow")).toBe("272");

    await edge(wrapper).trigger("keydown", { key: "ArrowLeft" });
    await edge(wrapper).trigger("keydown", { key: "ArrowLeft" });
    expect(drawerWidth(wrapper)).toBe("240px");
  });
});
