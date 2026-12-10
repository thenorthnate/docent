// A small ACP client. It logs every raw message and denies every permission
// request, so anything that runs did so without the client's agreement.
import { spawn } from "node:child_process";
import { createWriteStream } from "node:fs";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const ADAPTER = fileURLToPath(
  new URL("node_modules/@agentclientprotocol/claude-agent-acp/dist/index.js", import.meta.url),
);

/** Only what an agent needs. Nothing from a surrounding Claude session, and no
 *  forge tokens, so the login that gets used is the user's own. */
function cleanEnv() {
  const keep = ["HOME", "PATH", "USER", "LOGNAME", "SHELL", "TMPDIR", "LANG"];
  return Object.fromEntries(keep.filter((k) => process.env[k]).map((k) => [k, process.env[k]]));
}

export function connect(cwd, transcript) {
  const child = spawn(process.execPath, [ADAPTER], { cwd, env: cleanEnv(), stdio: ["pipe", "pipe", "pipe"] });
  const log = createWriteStream(transcript);
  const pending = new Map();
  const updates = [];
  const permissions = [];
  const sdkMessages = [];
  let nextId = 1;

  const write = (message) => {
    log.write(`${JSON.stringify({ dir: "out", message })}\n`);
    child.stdin.write(`${JSON.stringify(message)}\n`);
  };
  child.stderr.on("data", (d) => log.write(`${JSON.stringify({ dir: "stderr", text: String(d) })}\n`));
  child.on("exit", (code) => {
    for (const { reject } of pending.values()) reject(new Error(`adapter exited: ${code}`));
  });

  createInterface({ input: child.stdout }).on("line", (line) => {
    const message = JSON.parse(line);
    log.write(`${JSON.stringify({ dir: "in", message })}\n`);
    if (message.method === "session/update") {
      updates.push(message.params.update);
    } else if (message.method === "_claude/sdkMessage") {
      sdkMessages.push(message.params.message ?? message.params);
    } else if (message.method === "session/request_permission") {
      const reject = message.params.options.find((o) => o.kind === "reject_once");
      permissions.push({ title: message.params.toolCall.title, meta: message.params.toolCall._meta });
      write({
        jsonrpc: "2.0",
        id: message.id,
        result: { outcome: reject ? { outcome: "selected", optionId: reject.optionId } : { outcome: "cancelled" } },
      });
    } else if (message.method && message.id !== undefined) {
      write({ jsonrpc: "2.0", id: message.id, error: { code: -32601, message: "not supported" } });
    } else if (message.id !== undefined) {
      const { resolve, reject } = pending.get(message.id);
      pending.delete(message.id);
      if (message.error) reject(new Error(JSON.stringify(message.error)));
      else resolve(message.result);
    }
  });

  const request = (method, params) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      pending.set(id, { resolve, reject });
      write({ jsonrpc: "2.0", id, method, params });
    });

  return { request, updates, permissions, sdkMessages, close: () => child.kill("SIGTERM") };
}
