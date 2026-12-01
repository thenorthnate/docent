import { describe, expect, it } from "vitest";
import { createMemoryHistory } from "vue-router";
import { createAppRouter } from "./router";

async function resolve(path: string | { name: string }) {
  const router = createAppRouter(createMemoryHistory());
  await router.push(path);
  return router.currentRoute.value;
}

describe("settings routes", () => {
  it("opens Accounts from /settings", async () => {
    const route = await resolve("/settings");

    expect(route.path).toBe("/settings/accounts");
    expect(route.meta.area).toBe("settings");
  });

  it("opens Accounts from the Settings area's name", async () => {
    const route = await resolve({ name: "settings" });

    expect(route.path).toBe("/settings/accounts");
  });

  it.each(["/settings/accounts", "/settings/appearance", "/settings/data"])(
    "%s can be linked to and belongs to Settings",
    async (path) => {
      const route = await resolve(path);

      expect(route.path).toBe(path);
      expect(route.meta.area).toBe("settings");
    },
  );
});
