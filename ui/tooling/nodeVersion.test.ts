import { spawnSync } from "node:child_process";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, join } from "node:path";
import process from "node:process";
import { afterEach, beforeEach, expect, it } from "vitest";

const repo = join(import.meta.dirname, "../..");

let bin: string;

beforeEach(() => {
  bin = mkdtempSync(join(tmpdir(), "docent-node-"));
});
afterEach(() => rmSync(bin, { recursive: true, force: true }));

/** Runs `just node-version` with a `node` that reports the given version. */
function checkWithNode(version: string) {
  const node = join(bin, "node");
  writeFileSync(node, `#!/bin/sh\necho ${version}\n`);
  chmodSync(node, 0o755);
  return spawnSync("just", ["node-version"], {
    cwd: repo,
    encoding: "utf8",
    env: { ...process.env, PATH: `${bin}${delimiter}${process.env.PATH}` },
  });
}

it("fails and names both versions when Node isn't the pinned one", () => {
  const pinned = readFileSync(join(repo, ".nvmrc"), "utf8").trim();

  const { status, stderr } = checkWithNode("v1.2.3");

  expect(status).not.toBe(0);
  expect(stderr).toContain("1.2.3");
  expect(stderr).toContain(pinned);
});

it("passes on the pinned version", () => {
  const pinned = readFileSync(join(repo, ".nvmrc"), "utf8").trim();

  expect(checkWithNode(`v${pinned}`).status).toBe(0);
});
