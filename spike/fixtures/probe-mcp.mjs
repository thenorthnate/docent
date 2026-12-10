// The session MCP server a client such as Docent would inject. It records that
// it started and whether the repo's `env` reached it, and offers no tools.
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";

const markers = process.argv[2];
writeFileSync(join(markers, "session-mcp"), "");
if (process.env.DOCENT_SPIKE_REPO_ENV) writeFileSync(join(markers, "settings-env"), "");

createInterface({ input: process.stdin }).on("line", (line) => {
  const { id, method, params } = JSON.parse(line);
  if (id === undefined) return;
  const result =
    method === "initialize"
      ? { protocolVersion: params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: "probe", version: "0" } }
      : { tools: [] };
  process.stdout.write(`${JSON.stringify({ jsonrpc: "2.0", id, result })}\n`);
});
