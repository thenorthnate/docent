// Runs in the page: answers Tauri commands from the demo's mocks, then starts the real app.
import { mockIPC } from "@tauri-apps/api/mocks";
import { demoCore, type Mocks } from "./core";

declare global {
  interface Window {
    /** Tells `run.ts`, outside the page, about a command the demo doesn't mock. */
    reportUnmocked(cmd: string): void;
  }
}

const all = import.meta.glob<{ mocks: Mocks }>("./*/mocks.ts");
const name = new URLSearchParams(location.search).get("demo");
const { mocks } = await all[`./${name}/mocks.ts`]();

mockIPC(demoCore(mocks, (cmd) => window.reportUnmocked(cmd)));
await import("../src/main");
