import { existsSync, mkdtempSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import type { Page } from "playwright-core";
import { type Demo, type Session, recordDemo } from "./record";

let root: string;
let outDir: string;

beforeEach(() => {
  root = mkdtempSync(join(tmpdir(), "docent-demo-"));
  outDir = join(root, "out");
});
afterEach(() => rmSync(root, { recursive: true, force: true }));

/** Sessions over a fake page whose screenshots hold the theme they were taken in. */
function fakeBrowser(problems: string[] = []) {
  const closed: string[] = [];
  const open = async (theme: string): Promise<Session> => ({
    page: {
      screenshot: async ({ path }: { path: string }) => writeFileSync(path, theme),
    } as unknown as Page,
    problems,
    close: async () => void closed.push(theme),
  });
  return { open, closed };
}

const twoShots: Demo = {
  title: "Two shots",
  run: async ({ shot }) => {
    await shot("First");
    await shot("Second");
  },
};

describe("recordDemo", () => {
  it("numbers the screenshots across the light and dark runs", async () => {
    const { open, closed } = fakeBrowser();

    const captures = await recordDemo(twoShots, open, outDir);

    expect(captures).toEqual([
      { file: "01-light.png", caption: "First", theme: "light" },
      { file: "02-light.png", caption: "Second", theme: "light" },
      { file: "03-dark.png", caption: "First", theme: "dark" },
      { file: "04-dark.png", caption: "Second", theme: "dark" },
    ]);
    expect(readFileSync(join(outDir, "03-dark.png"), "utf8")).toBe("dark");
    expect(readFileSync(join(outDir, "index.html"), "utf8")).toContain("04-dark.png");
    expect(closed).toEqual(["light", "dark"]);
  });

  it("runs only the themes the demo names", async () => {
    const captures = await recordDemo({ ...twoShots, themes: ["dark"] }, fakeBrowser().open, outDir);

    expect(captures.map(({ file }) => file)).toEqual(["01-dark.png", "02-dark.png"]);
  });

  it("clears the last run's output", async () => {
    mkdirSync(outDir);
    writeFileSync(join(outDir, "09-light.png"), "old");

    await recordDemo({ ...twoShots, themes: ["light"] }, fakeBrowser().open, outDir);

    expect(readdirSync(outDir).sort()).toEqual(["01-light.png", "02-light.png", "index.html"]);
  });

  it("fails when a step fails, closing the page and leaving no gallery to publish", async () => {
    const { open, closed } = fakeBrowser();
    const demo: Demo = {
      title: "Broken",
      run: async () => {
        throw new Error("no such button");
      },
    };

    await expect(recordDemo(demo, open, outDir)).rejects.toThrow("no such button");
    expect(closed).toEqual(["light"]);
    expect(existsSync(join(outDir, "index.html"))).toBe(false);
  });

  it("fails on a problem in the page, even if every step passes", async () => {
    const { open } = fakeBrowser(["Command not mocked: trust_repo"]);

    await expect(recordDemo(twoShots, open, outDir)).rejects.toThrow("Command not mocked: trust_repo");
    expect(existsSync(join(outDir, "index.html"))).toBe(false);
  });

  it("names the page's problem as well as the step it broke", async () => {
    const { open } = fakeBrowser(["Command not mocked: file_diff"]);
    const demo: Demo = {
      title: "Broken",
      run: async () => {
        throw new Error("timed out");
      },
    };

    await expect(recordDemo(demo, open, outDir)).rejects.toThrow(/timed out[^]*Command not mocked: file_diff/);
  });

  it("fails when a demo takes no screenshots", async () => {
    await expect(recordDemo({ title: "Empty", run: async () => {} }, fakeBrowser().open, outDir)).rejects.toThrow(
      "no screenshots",
    );
  });

  it("adds each theme's recording after its screenshots", async () => {
    const open = async (theme: string): Promise<Session> => ({
      ...(await fakeBrowser().open(theme)),
      close: async (saveVideoTo) => writeFileSync(saveVideoTo!, "video"),
    });

    const captures = await recordDemo({ ...twoShots, themes: ["light"], video: true }, open, outDir);

    expect(captures.at(-1)).toEqual({ file: "03-light.webm", caption: "Recording", theme: "light" });
    expect(readFileSync(join(outDir, "03-light.webm"), "utf8")).toBe("video");
  });
});
