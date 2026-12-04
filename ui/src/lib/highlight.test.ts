import { describe, expect, it } from "vitest";
import { exceedsHighlightLimit, languageFor } from "@/lib/highlight";

describe("languageFor", () => {
  it.each([
    ["src/main.rs", "Rust"],
    ["ui/src/App.vue", "Vue"],
    ["lib/index.ts", "TypeScript"],
    ["docs/README.MD", "Markdown"],
    ["build/Dockerfile", "Dockerfile"],
  ])("picks %s's language by its name or extension", (path, name) => {
    expect(languageFor(path)?.name).toBe(name);
  });

  it.each(["notes.txt", "LICENSE", "Makefile", "archive.tar.zzz"])("leaves %s plain", (path) => {
    expect(languageFor(path)).toBeNull();
  });
});

describe("exceedsHighlightLimit", () => {
  const MIB = 1024 * 1024;

  it("allows up to 1 MiB, counted in UTF-8 bytes", () => {
    expect(exceedsHighlightLimit("a".repeat(MIB))).toBe(false);
    expect(exceedsHighlightLimit("a".repeat(MIB + 1))).toBe(true);
    // "é" is two bytes in UTF-8, one code unit in JavaScript.
    expect(exceedsHighlightLimit("é".repeat(MIB / 2))).toBe(false);
    expect(exceedsHighlightLimit("é".repeat(MIB / 2) + "a")).toBe(true);
  });

  it("allows up to 20,000 lines, with or without a final newline", () => {
    expect(exceedsHighlightLimit("x\n".repeat(20_000))).toBe(false);
    expect(exceedsHighlightLimit("x\n".repeat(19_999) + "x")).toBe(false);
    expect(exceedsHighlightLimit("x\n".repeat(20_000) + "x")).toBe(true);
  });
});
