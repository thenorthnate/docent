import { describe, expect, it } from "vitest";
import { loadCodeLanguages, renderMarkdown } from "./markdown";

/** `html` parsed into a detached element, as the browser would build it. */
function parse(html: string): HTMLElement {
  const root = document.createElement("div");
  root.innerHTML = html;
  return root;
}

describe("renderMarkdown", () => {
  it("renders the Markdown a PR description uses", () => {
    const root = parse(renderMarkdown("## Why\n\nSay hello **properly**.\n\n- one\n- two\n\n`code`"));

    expect(root.querySelector("h2")?.textContent).toBe("Why");
    expect(root.querySelector("strong")?.textContent).toBe("properly");
    expect(root.querySelectorAll("li")).toHaveLength(2);
    expect(root.querySelector("code")?.textContent).toBe("code");
  });

  it("shows raw HTML as text, so a script never becomes an element", () => {
    const root = parse(
      renderMarkdown('<script>alert(1)</script>\n\n<img src=x onerror="alert(2)">\n\n<iframe src="https://x.test"></iframe>'),
    );

    expect(root.querySelector("script, img, iframe, [onerror]")).toBeNull();
    expect(root.textContent).toContain("<script>alert(1)</script>");
  });

  it("leaves out links that would run code", () => {
    const root = parse(renderMarkdown("[a](javascript:alert(1)) [b](vbscript:x) [c](data:text/html,<b>x</b>)"));

    expect(root.querySelector("a")).toBeNull();
  });

  it("keeps https links and images, and links bare URLs", () => {
    const root = parse(renderMarkdown("[docs](https://docs.test/a) ![logo](https://img.test/l.png) https://bare.test"));

    const hrefs = [...root.querySelectorAll("a")].map((a) => a.getAttribute("href"));
    expect(hrefs).toEqual(["https://docs.test/a", "https://bare.test"]);
    expect(root.querySelector("img")?.getAttribute("src")).toBe("https://img.test/l.png");
  });
});

/** The `tok-*` classes on a rendered code block's spans, in order. */
function tokenClasses(root: HTMLElement): string[] {
  return [...root.querySelectorAll("pre code span")].map((span) => span.className);
}

describe("code blocks", () => {
  it("highlights a fenced block in a known language once its grammar loads", async () => {
    const source = "```rust\nfn main() {}\n```";
    await loadCodeLanguages(source);

    const root = parse(renderMarkdown(source));

    expect(root.querySelector("pre code")?.textContent).toBe("fn main() {}\n");
    expect(tokenClasses(root)).toContain("tok-keyword");
    expect(tokenClasses(root)).toContain("tok-variableName tok-definition");
  });

  it.each([
    ["ts", "const x = 1;"],
    ["rs", "fn main() {}"],
    ["sh", "echo 'hi'"],
    ["Python title=\"x.py\"", "def f(): pass"],
  ])("finds the language for the info string %s", async (info, code) => {
    const source = `\`\`\`${info}\n${code}\n\`\`\``;
    await loadCodeLanguages(source);

    const root = parse(renderMarkdown(source));

    expect(tokenClasses(root).some((name) => name.startsWith("tok-"))).toBe(true);
    expect(root.querySelector("pre code")?.textContent).toBe(`${code}\n`);
  });

  it.each([
    ["an unknown language", "```nosuchlang\nfn main() {}\n```"],
    ["no language", "```\nfn main() {}\n```"],
    ["an indented block", "    fn main() {}"],
    ["the language text", "```text\nfn main() {}\n```"],
    ["the language plaintext", "```plaintext\nfn main() {}\n```"],
    ["a language that only contains a known name", "```notjava\nfn main() {}\n```"],
    ["a path for a language", "```a/b.rs\nfn main() {}\n```"],
  ])("shows a block with %s plain", async (_, source) => {
    expect(await loadCodeLanguages(source)).toBe(false);

    const root = parse(renderMarkdown(source));

    expect(root.querySelector("pre code")?.textContent).toBe("fn main() {}\n");
    expect(root.querySelector("pre code span")).toBeNull();
  });

  it("reports whether loading brought in a grammar", async () => {
    // Grammars stay loaded for the module's life, so CSS is used by no other test here.
    const source = "```css\na { color: red }\n```";
    expect(await loadCodeLanguages(source)).toBe(true);
    expect(await loadCodeLanguages(source)).toBe(false);
  });

  it("shows a block over the diff's size limit plain, without loading its grammar", async () => {
    const source = "```kotlin\n" + "fun main() {}\n".repeat(20_001) + "```";
    expect(await loadCodeLanguages(source)).toBe(false);

    const root = parse(renderMarkdown(source));

    expect(root.querySelector("pre code span")).toBeNull();
  });

  it.each(["html", "js", "markdown", "nosuchlang", ""])(
    "keeps hostile source in a %s block as text, never elements",
    async (info) => {
      const code = '<script>alert(1)</script>\n<img src=x onerror="alert(2)">\n"></span><iframe src="https://x.test">';
      const source = `\`\`\`${info}\n${code}\n\`\`\``;
      await loadCodeLanguages(source);

      const root = parse(renderMarkdown(source));

      expect(root.querySelector("script, img, iframe, [onerror]")).toBeNull();
      expect(root.querySelector("pre code")?.textContent).toBe(`${code}\n`);
    },
  );

  it("keeps a hostile info string out of the markup", async () => {
    const source = '```"><img src=x onerror=alert(1)>\nx\n```';
    await loadCodeLanguages(source);

    const root = parse(renderMarkdown(source));

    expect(root.querySelector("img, [onerror]")).toBeNull();
    expect(root.querySelector("pre code")?.textContent).toBe("x\n");
  });
});
