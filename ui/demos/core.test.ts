import { afterEach, describe, expect, it } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { demoCore } from "./core";

afterEach(() => clearMocks());

describe("demoCore", () => {
  it("answers a mocked command, giving the mock its arguments", async () => {
    const unmocked: string[] = [];
    mockIPC(demoCore({ greet: ({ name }) => `Hello, ${name}` }, (cmd) => unmocked.push(cmd)));

    expect(await invoke("greet", { name: "mona" })).toBe("Hello, mona");
    expect(unmocked).toEqual([]);
  });

  it("rejects a command the demo doesn't mock, and reports it even if the UI catches the error", async () => {
    const unmocked: string[] = [];
    mockIPC(demoCore({}, (cmd) => unmocked.push(cmd)));

    await expect(invoke("trust_repo")).rejects.toThrow("trust_repo");
    expect(unmocked).toEqual(["trust_repo"]);
  });

  it("reports a command named like an object's built-in method", async () => {
    const unmocked: string[] = [];
    mockIPC(demoCore({}, (cmd) => unmocked.push(cmd)));

    await expect(invoke("toString")).rejects.toThrow("toString");
    expect(unmocked).toEqual(["toString"]);
  });
});
