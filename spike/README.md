# Claude Code lockdown over ACP (spike)

Throwaway code for [thenorthnate/docent#132](https://github.com/thenorthnate/docent/issues/132). It lives on `spike/claude-lockdown` and is **never merged**. Only the write-up (`docs/spikes/claude-lockdown.md`) lands on `main`.

| Path | What it is |
|---|---|
| `fixtures/hostile-claude.mjs` | Builds a repo whose Claude Code config leaves one marker file per vector that takes effect |
| `fixtures/probe-mcp.mjs` | The session MCP server a client would inject; records whether the repo's `env` reached it |
| `acp.mjs` | ACP client: logs every raw message, passes only a minimal environment, denies every permission request |
| `run.mjs` | One config per run; writes `runs/<label>.json` and a raw `.jsonl` transcript (not committed) |

```bash
npm ci --ignore-scripts
node run.mjs none --startup-only      # session/new only: no login or model needed
node run.mjs lockdown-none            # full run: needs `claude auth login`
```

Full runs use the user's own Claude login and the `haiku` model. Transcripts stay local.
