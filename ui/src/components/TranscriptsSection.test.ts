import { afterEach, describe, expect, it } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import TranscriptsSection from "./TranscriptsSection.vue";

enableAutoUnmount(afterEach);
afterEach(() => clearMocks());

/** The section over a fake core that keeps transcripts 30 days, unless `answers` has another answer to a command. */
async function mountSection(answers: Record<string, () => unknown> = {}) {
  const core: Record<string, () => unknown> = {
    transcript_days: () => 30,
    set_transcript_days: () => null,
    clear_transcripts: () => null,
    ...answers,
  };
  const sent: { cmd: string; args: unknown }[] = [];
  mockIPC((cmd, args) => {
    if (!core[cmd]) throw new Error(`unexpected command: ${cmd}`);
    if (cmd !== "transcript_days") sent.push({ cmd, args });
    return core[cmd]();
  });
  const wrapper = mount(TranscriptsSection);
  await flushPromises();
  const button = (name: string) => {
    const found = wrapper.findAll("button").find((button) => button.text() === name);
    if (!found) throw new Error(`no button named ${name}`);
    return found;
  };
  const press = async (name: string) => {
    await button(name).trigger("click");
    await flushPromises();
  };
  const save = async (days: string) => {
    await wrapper.get("input").setValue(days);
    await wrapper.get("form").trigger("submit");
    await flushPromises();
  };
  return { wrapper, sent, button, press, save, days: wrapper.get<HTMLInputElement>("input") };
}

describe("TranscriptsSection", () => {
  it("shows the saved number of days and saves a new one", async () => {
    const { wrapper, sent, button, save, days } = await mountSection();
    expect(days.element.value).toBe("30");
    expect(button("Save").attributes("disabled")).toBeDefined();

    await save("7");

    expect(sent).toEqual([{ cmd: "set_transcript_days", args: { days: 7 } }]);
    expect(wrapper.get("[role=status]").text()).toContain("next time Docent starts");
    expect(button("Save").attributes("disabled")).toBeDefined();
  });

  it.each(["", "0", "1.5", "3651"])("doesn't send %j as a number of days", async (typed) => {
    const { sent, button, save } = await mountSection();

    await save(typed);

    expect(button("Save").attributes("disabled")).toBeDefined();
    expect(sent).toEqual([]);
  });

  it("says why a number of days wasn't saved, and lets you try again", async () => {
    const { wrapper, button, save, days } = await mountSection({
      set_transcript_days: () => {
        throw { kind: "database", message: "The disk is full." };
      },
    });

    await save("7");

    expect(wrapper.get("[role=alert]").text()).toBe("The disk is full.");
    expect(wrapper.find("[role=status]").exists()).toBe(false);
    expect(days.element.value).toBe("7");
    expect(button("Save").attributes("disabled")).toBeUndefined();
  });

  it("lets you replace a saved number that can't be read", async () => {
    const { wrapper, sent, save } = await mountSection({
      transcript_days: () => {
        throw { kind: "database", message: "That can't be used." };
      },
    });
    expect(wrapper.get("[role=alert]").text()).toBe("That can't be used.");

    await save("30");

    expect(sent).toEqual([{ cmd: "set_transcript_days", args: { days: 30 } }]);
    expect(wrapper.find("[role=alert]").exists()).toBe(false);
  });

  it("asks before clearing, and keeps every transcript if you say no", async () => {
    const { wrapper, sent, press, save } = await mountSection();
    await save("7");
    sent.length = 0;

    await press("Clear all");
    expect(wrapper.get("[data-testid=clear-warning]").text()).toContain("can't be undone");
    expect(wrapper.find("[role=status]").exists()).toBe(false);
    expect(sent).toEqual([]);
    await press("Keep them");

    expect(wrapper.find("[data-testid=clear-warning]").exists()).toBe(false);
    expect(sent).toEqual([]);
  });

  it("clears once you confirm", async () => {
    const { wrapper, sent, press } = await mountSection();

    await press("Clear all");
    await press("Delete all transcripts");

    expect(sent).toEqual([{ cmd: "clear_transcripts", args: {} }]);
    expect(wrapper.find("[data-testid=clear-warning]").exists()).toBe(false);
    expect(wrapper.get("[role=status]").text()).toContain("Transcripts deleted");
  });

  it("says what couldn't be cleared", async () => {
    const { wrapper, press } = await mountSection({
      clear_transcripts: () => {
        throw { kind: "transcripts_not_deleted", message: "Docent couldn't delete every transcript: pr-7" };
      },
    });

    await press("Clear all");
    await press("Delete all transcripts");

    expect(wrapper.get("[role=alert]").text()).toBe("Docent couldn't delete every transcript: pr-7");
    expect(wrapper.find("[role=status]").exists()).toBe(false);
  });
});
