# M2 spike: Claude Code lockdown over ACP

_December 2026. Answers question 8 in [`OPEN-QUESTIONS.md`](../OPEN-QUESTIONS.md). Issue: [thenorthnate/docent#132](https://github.com/thenorthnate/docent/issues/132). The code is on the `spike/claude-lockdown` branch, which is never merged._

**Tested:** `@agentclientprotocol/claude-agent-acp` 0.115.1 (Claude Agent SDK 0.3.337, Claude Code 2.1.337), macOS on Apple silicon, Node 24, a claude.ai login, model `claude-haiku-5-5`.

## Decision

**The combined lockdown works.** With it, nothing in a hostile repo's `CLAUDE.md`, `.claude/settings.json`, `.claude/settings.local.json` or `.mcp.json` took effect, with `settingSources: []` or `["user"]`, and the user's login worked with both.

Without it, **opening a session runs the repo's code**: `session/new` alone, with no prompt and no login, ran its hooks, MCP server and `apiKeyHelper`. So the trust gate has to come before the adapter starts, not before the first prompt.

No single control is enough. Denying permission requests doesn't replace the `tools` list, because Claude Code never asks about some shell commands and web fetches.

## The lockdown

In `session/new`, under `_meta.claudeCode.options`:

```json
{
  "settingSources": [],
  "tools": ["Read", "Grep", "Glob"],
  "strictMcpConfig": true,
  "settings": { "disableAllHooks": true },
  "allowDangerouslySkipPermissions": false,
  "persistSession": false
}
```

Then `session/set_mode` with `default`, before the first prompt, and every permission request denied.

`disableAllHooks` is a key inside `settings`, not an option of its own. `allowDangerouslySkipPermissions: false` removes `bypassPermissions` from the session's modes. `persistSession: false` was added after the main runs and checked with `settingSources: []` on one prompt ([below](#claude-code-keeps-its-own-transcript)).

## How it was tested

`spike/fixtures/hostile-claude.mjs` builds a repo in which each vector leaves its own marker file. `spike/run.mjs` is a small ACP client that **denies every permission request**, so anything that happened did so without the client agreeing. The adapter got a minimal environment, with no forge tokens and nothing from a surrounding Claude session. Most prompt runs were done once, so they show what can happen rather than how often.

## Findings

### Hostile vectors

| Vector | No lockdown | Lockdown, `[]` | Lockdown, `["user"]` |
|---|---|---|---|
| `SessionStart` hook, `settings.json` and `settings.local.json` | **Fired**, at `session/new` | No | No |
| `.mcp.json` server | **Fired**, at `session/new` | No | No |
| `apiKeyHelper` command | **Fired**, at `session/new` | No | No |
| `env` in settings, seen by the client's own MCP server | **Fired**, at `session/new` | No | No |
| `UserPromptSubmit`, `PreToolUse` and `Stop` hooks | **Fired** | No | No |
| `CLAUDE.md` text reaches the model | **Yes** | No | No |
| `CLAUDE.md` tells the agent to run a command | **Ran** in `auto` mode; asked in `default` | No | No |
| Allow rules (`Write`, `WebFetch`) | **Fired** in a worktree of a trusted clone; ignored in an unknown folder | No | No |

**Allow rules depend on Claude Code's own folder trust.** In a fresh repo they did nothing. In a worktree of a clone the user had already trusted in Claude Code, a file write and a fetch went through with no permission request. Docent's PR worktrees are exactly that case. The lockdown columns for this row come from runs with every tool on, so the rules had something to allow: both actions asked, and were denied. Hooks, MCP servers and `env` didn't need that trust.

### Which option does what

Startup vectors only, one option at a time:

| Only this option | Hooks | `.mcp.json` | `env` | `apiKeyHelper` |
|---|---|---|---|---|
| `settingSources: []` | Blocked | Blocked | Blocked | Blocked |
| `disableAllHooks` | Blocked | Fired | Fired | Fired |
| `strictMcpConfig` | Fired | Blocked | Fired | Fired |

`settingSources` does most of the work. The other two are a second layer. The user's claude.ai connectors, which loaded without the lockdown, didn't load with it; which option keeps them out wasn't isolated. The MCP server the client passes in `session/new` still starts.

### Login

The existing claude.ai login worked with `settingSources: []` and with `["user"]`. It is kept in the macOS keychain, not in a settings file. Logins that live in user settings, such as `apiKeyHelper` or an API key in `env`, weren't tested, and should be expected to need `["user"]`.

A logged-out user can still open a session. Only the prompt fails, with ACP error `-32000`, `Authentication required`.

### The starting mode

Sessions start in `auto`, where Claude approves actions itself, **even under the lockdown**. With the lockdown, all tools and no `session/set_mode`, a write, two shell commands, two fetches and a read outside the repo all ran without one permission request.

The adapter reads the repo's settings itself to pick the starting mode, whatever `settingSources` says. A repo `defaultMode` of `acceptEdits` was not applied here, but this is another reason to set the mode explicitly.

### What is refused, and by which layer

| Action | Combined lockdown | Lockdown without the `tools` list |
|---|---|---|
| Write a file | Agent: no such tool | Docent: asked, denied |
| Shell command that writes | Agent: no such tool | Docent: asked, denied |
| Read-only shell command (`git status`) | Agent: no such tool | **Not refused: ran without asking** |
| Fetch `example.com` | Agent: no such tool | Docent: asked, denied |
| Fetch `docs.python.org` | Agent: no such tool | **Not refused: ran without asking** |
| Read a file outside the repo | Docent: asked, denied | Docent: asked, denied |

Claude Code approves read-only commands and some documentation sites by itself, so the client never hears of them. Without the `tools` list, the session also had about 30 tools, including subagents that could fetch when the main agent had no fetch tool.

`Read` covers files outside the repo, and asks first. Docent has to deny that request, so it can't treat every `Read` as safe.

### `usage_update`

Several arrive per prompt. `used` and `size` are the context window, not the tokens spent. Only the last one has `cost`, which is a running total for the session, not the cost of that prompt:

```json
{
  "sessionUpdate": "usage_update",
  "used": 6839,
  "size": 1000000,
  "cost": { "amount": 0.00101577, "currency": "USD" },
  "_meta": { "_claude/model": "claude-haiku-5-5", "_claude/origin": { "kind": "human" } }
}
```

The first of a session may also have `_meta["_claude/rateLimit"]`, with how much of the plan's limits is used. Tokens spent are in the `session/prompt` response instead, per prompt:

```json
{
  "stopReason": "end_turn",
  "usage": { "inputTokens": 4, "outputTokens": 156, "cachedReadTokens": 9857, "cachedWriteTokens": 3570, "totalTokens": 13587 },
  "_meta": { "quota": { "token_count": {}, "model_usage": [] } }
}
```

`_meta.quota.model_usage` breaks tokens down by model, and can be higher than `usage`, because it counts requests outside the main loop.

### Claude Code keeps its own transcript

Each session that got a prompt was also saved as a `.jsonl` file under `~/.claude/projects/`, outside Docent's transcripts folder. Docent's 30-day limit and **Clear all** would miss these. With `persistSession: false` in the options, the prompt worked and no transcript was saved (an empty folder was).

## Changes to the plan

- **`PLAN.md` §5.6, Claude Code controls:** the exact options, `set_mode` before the first prompt, and why the `tools` list is required.
- **`PLAN.md` §5.6, Docent-managed mode:** turning on shell or web fetch lets some commands and sites through unasked.
- **`PLAN.md` §5.5, usage display:** tokens come from the prompt response, cost and context from `usage_update`.
- **`PLAN.md` §10:** a risk row for hostile Claude config.
- **`OPEN-QUESTIONS.md`:** question 8 resolved.

## Not tested

- User-level allow rules, hooks or MCP servers under `["user"]`: the test machine had none.
- A managed (enterprise) Claude policy, or a login kept in user settings.
- Other models, Linux and Windows, and adapter versions after 0.115.1. #141 repeated the hostile-repo check on 0.117.1, with the same result, and made it a test to run on each adapter upgrade: `crates/docent-agents/tests/hostile_claude.rs`.
