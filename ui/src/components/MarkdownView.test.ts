import { afterEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { languageForFence } from "@/lib/highlight";
import MarkdownView from "./MarkdownView.vue";

enableAutoUnmount(afterEach);
afterEach(clearMocks);

/** A fake Rust core that records the links it is asked to open, refusing them with `error` if given. */
function mockCore(error?: { kind: string; message: string }) {
  const opened: unknown[] = [];
  mockIPC((cmd, args) => {
    if (cmd !== "open_link") throw new Error(`unexpected command: ${cmd}`);
    opened.push(args);
    if (error) throw error;
    return null;
  });
  return opened;
}

/** Clicks `el` as a user would, and returns the event to check what became of it. */
async function click(el: Element) {
  const event = new MouseEvent("click", { bubbles: true, cancelable: true });
  el.dispatchEvent(event);
  await flushPromises();
  return event;
}

describe("MarkdownView", () => {
  it("shows a code block plain at once, then highlighted when its grammar loads", async () => {
    const wrapper = mount(MarkdownView, { props: { source: "```go\nfunc main() {}\n```" } });

    expect(wrapper.find("pre code").text()).toBe("func main() {}");
    expect(wrapper.find("pre code span").exists()).toBe(false);

    await vi.waitFor(() => expect(wrapper.find("pre code .tok-keyword").exists()).toBe(true));
    expect(wrapper.find("pre code").text()).toBe("func main() {}");
  });

  it("shows the latest source when a grammar for an earlier one finishes loading", async () => {
    const wrapper = mount(MarkdownView, { props: { source: "```java\nclass A {}\n```" } });
    await wrapper.setProps({ source: "Plain **now**." });

    await vi.waitFor(() => expect(languageForFence("java")?.support).toBeDefined());
    await flushPromises();
    expect(wrapper.find("pre").exists()).toBe(false);
    expect(wrapper.find("strong").text()).toBe("now");
  });

  it("has the core open a clicked link, and keeps the app's window where it is", async () => {
    const opened = mockCore();
    const wrapper = mount(MarkdownView, { props: { source: "See [the **docs**](https://example.com/a?b=1#c)." } });

    const event = await click(wrapper.get("a strong").element);

    expect(opened).toEqual([{ link: "https://example.com/a?b=1#c" }]);
    expect(event.defaultPrevented).toBe(true);
    expect(wrapper.find("[role=alert]").exists()).toBe(false);
  });

  it("says why when the core refuses a link, until another one opens", async () => {
    mockCore({ kind: "link_refused", message: "Docent only opens web links." });
    const wrapper = mount(MarkdownView, { props: { source: "[a](docs/PLAN.md) [b](https://example.com)" } });

    const event = await click(wrapper.findAll("a")[0].element);

    expect(event.defaultPrevented).toBe(true);
    expect(wrapper.get("[role=alert]").text()).toBe("Docent only opens web links.");

    mockCore();
    await click(wrapper.findAll("a")[1].element);
    expect(wrapper.find("[role=alert]").exists()).toBe(false);
  });

  it("drops a refusal when the text changes", async () => {
    mockCore({ kind: "link_refused", message: "Docent only opens web links." });
    const wrapper = mount(MarkdownView, { props: { source: "[a](docs/PLAN.md)" } });
    await click(wrapper.get("a").element);

    await wrapper.setProps({ source: "Another PR" });

    expect(wrapper.find("[role=alert]").exists()).toBe(false);
  });

  it("opens nothing for a click outside a link", async () => {
    const opened = mockCore();
    const wrapper = mount(MarkdownView, { props: { source: "Plain [link](https://example.com)" } });

    const event = await click(wrapper.get("p").element);

    expect(opened).toEqual([]);
    expect(event.defaultPrevented).toBe(false);
  });
});
