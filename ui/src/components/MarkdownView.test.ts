import { afterEach, describe, expect, it, vi } from "vitest";
import { enableAutoUnmount, flushPromises, mount } from "@vue/test-utils";
import { languageForFence } from "@/lib/highlight";
import MarkdownView from "./MarkdownView.vue";

enableAutoUnmount(afterEach);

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
});
