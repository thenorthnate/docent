import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import AutoSummarySection from "./AutoSummarySection.vue";

enableAutoUnmount(afterEach);
afterEach(() => clearMocks());

/** The section over a fake core that has the switch `on`, and whose save runs `save`. */
async function mountSection(on: boolean, save: () => unknown = () => null) {
  const saved: unknown[] = [];
  mockIPC((cmd, args) => {
    if (cmd === "auto_summary") return on;
    if (cmd !== "set_auto_summary") throw new Error(`unexpected command: ${cmd}`);
    saved.push(args);
    return save();
  });
  const wrapper = mount(AutoSummarySection);
  await flushPromises();
  return { wrapper, box: wrapper.get<HTMLInputElement>("input[type=checkbox]"), saved };
}

describe("AutoSummarySection", () => {
  it("shows the saved choice and saves a new one", async () => {
    const { box, saved } = await mountSection(true);
    expect(box.element.checked).toBe(true);

    await box.setValue(false);
    await flushPromises();

    expect(saved).toEqual([{ on: false }]);
    expect(box.element.checked).toBe(false);
  });

  it("goes back to the saved choice and says why when it can't be saved", async () => {
    const { wrapper, box } = await mountSection(false, () => {
      throw { kind: "database", message: "The disk is full." };
    });
    expect(box.element.checked).toBe(false);

    await box.setValue(true);
    await flushPromises();

    expect(box.element.checked).toBe(false);
    expect(wrapper.get("[role=alert]").text()).toBe("The disk is full.");
  });
});
