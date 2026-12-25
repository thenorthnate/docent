import { mkdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "playwright-core";
import { type Capture, galleryHtml, type Theme } from "./gallery.ts";

/** What a demo's `script.ts` exports by default. */
export type Demo = {
  title: string;
  /** The themes to run it in: light, then dark, unless named. */
  themes?: readonly Theme[];
  /** Also records video of the page, for changes such as dragging that stills don't show. */
  video?: boolean;
  /**
   * Uses the app as the PR intends, calling `shot` with a caption at each
   * state worth seeing. It starts at the inbox, once per theme. Wait for what
   * a screenshot should show before taking it: a wait that fails, fails the demo.
   */
  run(stage: { page: Page; shot: (caption: string) => Promise<void> }): Promise<void>;
};

/** The app open in one theme. */
export type Session = {
  page: Page;
  /** What went wrong in the page so far, such as a command the demo doesn't mock. Grows as it's used. */
  problems: readonly string[];
  /** Closes the page, first saving its recording to `saveVideoTo` if given. */
  close(saveVideoTo?: string): Promise<void>;
};

/**
 * Runs `demo` once per theme, saving its numbered screenshots and a page
 * showing them all to `outDir`, which is emptied first. Rejects if a step
 * fails or the page had a problem, without writing that page.
 */
export async function recordDemo(demo: Demo, open: (theme: Theme) => Promise<Session>, outDir: string): Promise<Capture[]> {
  rmSync(outDir, { recursive: true, force: true });
  mkdirSync(outDir, { recursive: true });
  const captures: Capture[] = [];
  const add = (caption: string, theme: Theme, extension: string) => {
    const file = `${String(captures.length + 1).padStart(2, "0")}-${theme}.${extension}`;
    captures.push({ file, caption, theme });
    return join(outDir, file);
  };

  for (const theme of demo.themes ?? (["light", "dark"] as const)) {
    const session = await open(theme);
    const { page, problems } = session;
    let videoPath: string | undefined;
    try {
      const shot = async (caption: string) => {
        await page.screenshot({ path: add(caption, theme, "png"), animations: "disabled" });
      };
      await demo.run({ page, shot }).catch((err: unknown) => {
        // The page's problem is usually why the step failed.
        throw new Error([`A step failed in the ${theme} theme: ${String(err)}`, ...problems].join("\n"));
      });
      if (problems.length) throw new Error(problems.join("\n"));
      if (demo.video) videoPath = add("Recording", theme, "webm");
    } finally {
      await session.close(videoPath);
    }
  }

  if (!captures.length) throw new Error("The demo took no screenshots");
  writeFileSync(join(outDir, "index.html"), galleryHtml(demo.title, captures));
  return captures;
}
