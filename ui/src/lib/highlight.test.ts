import { describe, expect, it } from "vitest";
import { languageFor } from "@/lib/highlight";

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
