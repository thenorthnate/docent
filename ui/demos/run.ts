// `just demo <name>`: screenshots of the real UI in a headless browser, over made-up data.
// Node runs this file as it is, so imports name their `.ts` files.
import { existsSync, readdirSync } from "node:fs";
import { join, relative } from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { type Browser, chromium } from "playwright-core";
import { createServer } from "vite";
import type { Theme } from "./gallery.ts";
import { type Demo, recordDemo, type Session } from "./record.ts";

/** The app window's size in `tauri.conf.json`. */
const WINDOW = { width: 1200, height: 800 };
/** "Now" in every demo, so ages like "2d" don't change from run to run. */
const NOW = new Date("2026-01-15T12:00:00Z");
/** How long a step waits for what it needs. Mocks answer at once, so longer means it isn't coming. */
const STEP_TIMEOUT_MS = 10_000;

const demosDir = fileURLToPath(new URL(".", import.meta.url));
const uiDir = join(demosDir, "..");
const repoDir = join(uiDir, "..");

function demoNames(): string[] {
  return readdirSync(demosDir).filter((entry) => existsSync(join(demosDir, entry, "script.ts")));
}

async function launch(): Promise<Browser> {
  try {
    return await chromium.launch();
  } catch (err) {
    if (!String(err).includes("Executable doesn't exist")) throw err;
    throw new Error("The demo browser isn't installed. Run `just demo-setup` once.", { cause: err });
  }
}

/** Opens the app at `url` in `theme`, collecting what goes wrong in the page. */
async function openApp(browser: Browser, url: string, theme: Theme, video: boolean, videoDir: string): Promise<Session> {
  const context = await browser.newContext({
    viewport: WINDOW,
    deviceScaleFactor: 2,
    colorScheme: theme,
    timezoneId: "UTC",
    locale: "en-US",
    ...(video && { recordVideo: { dir: videoDir, size: WINDOW } }),
  });
  context.setDefaultTimeout(STEP_TIMEOUT_MS);
  const page = await context.newPage();
  const problems: string[] = [];
  page.on("pageerror", (err) => problems.push(`Uncaught error in the page: ${err.message}`));
  await page.exposeFunction("reportUnmocked", (cmd: string) => {
    problems.push(`The UI called ${cmd}, which the demo doesn't mock`);
  });
  await page.clock.setFixedTime(NOW);
  await page.goto(url);
  return {
    page,
    problems,
    async close(saveVideoTo) {
      await context.close();
      if (saveVideoTo) await page.video()?.saveAs(saveVideoTo);
      await page.video()?.delete();
    },
  };
}

async function main(name: string | undefined) {
  const names = demoNames();
  if (!name || !names.includes(name)) {
    throw new Error(`${name ? `No demo named ${name}` : "Name a demo"}. Demos: ${names.join(", ")}`);
  }
  const { default: demo } = (await import(`./${name}/script.ts`)) as { default: Demo };
  const outDir = join(repoDir, "target", "demos", name);

  const browser = await launch();
  try {
    const server = await createServer({
      root: uiDir,
      configFile: join(uiDir, "vite.config.ts"),
      // Its own cache and port, so it runs beside `just dev`. Vite takes the next free port if this one is in use.
      cacheDir: join(uiDir, "node_modules", ".vite-demo"),
      server: { port: 1430, strictPort: false },
      logLevel: "warn",
    });
    try {
      await server.listen();
      const origin = server.resolvedUrls?.local[0];
      if (!origin) throw new Error("Vite started without a local address");
      const url = new URL(`demos/index.html?demo=${name}`, origin).href;
      const videoDir = join(repoDir, "target", "demos", ".video");
      const captures = await recordDemo(demo, (theme) => openApp(browser, url, theme, demo.video ?? false, videoDir), outDir);
      for (const { file, caption } of captures) console.log(`${file}  ${caption}`);
      console.log(`Saved to ${relative(repoDir, outDir)}/ (index.html shows them all)`);
    } finally {
      await server.close();
    }
  } finally {
    await browser.close();
  }
}

try {
  await main(process.argv[2]);
} catch (err) {
  console.error(err instanceof Error ? err.message : err);
  process.exitCode = 1;
}
