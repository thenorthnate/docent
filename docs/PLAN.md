# Docent — Project Plan (Draft 3)

> **Docent**: a guide who explains what you're looking at. A desktop app for AI-guided code review **and** code exploration, which drives whatever coding agent you already use.

**Status:** Agreed design, not yet built. Formerly named GAIT. Decisions and remaining unknowns are logged in [`OPEN-QUESTIONS.md`](./OPEN-QUESTIONS.md), and the evidence behind them is in [`RESEARCH.md`](./RESEARCH.md).

**First target:** one user at work: Apple silicon Mac, GitHub Enterprise Cloud with SSO, Kiro, and Jira through Kiro's MCP server. Public release comes after that works.

---

## 1. Goals

1. Review GitHub PRs from a desktop app without opening the browser (GitLab follows in 0.2).
2. Know immediately what changed since **you** last reviewed a PR: new commits, comments, review state.
3. Click the `?` on any line and ask a question about it, or get an explanation of *why* it is there and what it relates to, grounded in the **whole repository** (local clone), not just the diff.
4. Have a small team of agents (explain, bugs, style consistency, architecture) do the legwork automatically in repos you trust. Add your own lenses, remove or pause the ones you don't want, and steer them with rules learned from your own review comments.
5. Write comments and submit reviews from the app.
6. Explore any branch or commit with the same line-level experience, even with no PR.
7. Trace a call path or data flow in one view, including across related repos (for example a service and its infrastructure repo).
8. **Agent-agnostic**: Kiro at work, Claude Code at home, Codex/Copilot/Gemini/anything ACP-capable.
9. Show moved code as **moved**, within and across files, not as a deletion plus an addition.
10. In repos you opt in, let agents **verify** their findings: build, run tests and linters, and write and run their own tests.

### Non-goals (v1)

- Not a code editor or IDE. Docent never edits your working tree. (Suggested fixes become review comments or suggestions.) Agent-written tests live only in a Docent-owned verify worktree and are reset before each run.
- No hosted backend or Docent server. Everything runs locally; Docent talks only to your forge, locally spawned agents, and GitHub Releases for updates.
- No model API keys inside Docent. Billing and auth stay with each agent.
- No Jira credentials inside Docent. Jira access goes through the agent's own MCP server.

---

## 2. Decisions

| Area | Decision |
|---|---|
| App framework | Tauri 2 (Rust backend, system webview) |
| Frontend | Vue 3 + TypeScript + Vite, Tailwind CSS v4, shadcn-vue |
| Diff/code viewer | CodeMirror 6 (`@codemirror/merge`), fed git's own hunks. Chosen by the M0 spike ([write-up](spikes/viewer-choice.md)) |
| Agent integration | ACP client behind an `AgentBackend` interface, so the way Docent talks to agents can change |
| Forges | GitHub first (`Forge` interface); GitLab in 0.2 |
| Forge auth | Token from `gh auth token --hostname <host>`, held in memory. PAT in the keychain as fallback and device flow, both at M8 |
| Issue tracking | `IssueTracker` interface, separate from `Forge`. Jira first, through the agent's MCP server |
| Local repos | Your existing clones, or a normal full clone made by Docent using your own git credentials; one git worktree per PR |
| Inbox scope | Watched repos only |
| Hostile content | PR content is hostile until you trust the repo, branch or PR |
| Agent permissions | Best-effort read-only, with an explicit MCP tool allowlist per profile. Per profile: **Docent-managed** (default) or **Inherit harness settings** (user level only) |
| Agent profiles | Per forge account with per-repo overrides; no global fallback |
| Lenses | Global library plus per-repo lens sets; custom lenses; defaults can be deleted (tombstoned); toggles per repo, per PR and global pause |
| Steering | Rules drawn from your submitted comments, **staged** for your approval, per repo or global |
| Verification | Opt-in per trusted repo; separate verify worktree; allowlisted commands; never installs toolchains; never on fork PRs |
| Moved code | Detected in `docent-git`, within and across files |
| Auto-run | Trusted, open, non-draft PRs, when their worktree is created, up to a size limit |
| Findings | Private. No auto-post in v1 |
| Audience | Open source (MIT), no telemetry by default |
| Identifiers | `com.thenorthnate.docent`, crates `docent-*`, repo config in `.docent/` |

---

## 3. Architecture overview

```
┌──────────────────────────── Tauri 2 app ─────────────────────────────┐
│  Vue 3 UI (webview)                                                   │
│   Inbox · PR view · Diff viewer · Explore view · Agent side panel     │
│        ▲ invoke() commands / events (tauri::ipc)                      │
│  ──────┼────────────────────────────────────────────────────────────  │
│  Rust core                                                            │
│   ┌──────────────┐ ┌─────────────┐ ┌──────────────┐ ┌──────────────┐  │
│   │ docent-forge │ │ docent-git  │ │ docent-agents│ │ docent-store │  │
│   │ GitHub API   │ │ worktrees,  │ │ AgentBackend,│ │ SQLite: state│  │
│   │ + poller     │ │ diffs, blame│ │ ACP, lenses  │ │ trust, cache │  │
│   └─────┬────────┘ └─────┬───────┘ └─────┬────────┘ └──────────────┘  │
└─────────┼────────────────┼───────────────┼────────────────────────────┘
          │HTTPS           │local          │stdio JSON-RPC (ACP)
     GitHub            your clones     kiro-cli acp · claude-agent-acp ·
                       + worktrees     codex-acp · copilot --acp · …
                                            │ agent's own MCP servers
                                            ▼
                                          Jira
```

### 3.1 Repository layout (Cargo workspace + pnpm)

```
docent/
├─ src-tauri/            # Tauri app shell: commands, events, window setup, plugins
├─ crates/
│  ├─ docent-core/       # shared domain types (Repo, PullRequest, Finding, Lens…)
│  ├─ docent-forge/      # Forge trait + github/ impl + test fake, poller
│  ├─ docent-git/        # worktree mgmt, diff/interdiff, blame, file reads
│  ├─ docent-agents/     # AgentBackend trait, ACP impl, profiles, lens runner, output parsing
│  └─ docent-store/      # SQLite schema + migrations + queries
├─ ui/                   # Vue 3 + TS + Vite + Tailwind
│  ├─ src/views/         # Inbox, PullRequest, Explore, Settings
│  ├─ src/components/    # DiffViewer, FileTree, AgentPanel, FindingCard, CommentBox…
│  ├─ src/stores/        # Pinia stores
│  └─ demos/             # runner for PR demos; the demos themselves aren't committed
├─ lenses/               # built-in agent definitions (markdown + frontmatter)
├─ docs/
└─ .github/workflows/    # CI + release builds (tauri-action)
```

Splitting the Rust side into small crates keeps the forge, git and agent logic testable without Tauri, and lets a future CLI reuse them.

### 3.2 Interfaces that keep options open

- **`AgentBackend`**: start session (with one or more roots and a tool policy), stream a prompt, cancel. ACP is the only implementation for now. If Kiro can't run over ACP at work, only this module changes.
- **`Forge`**: GitHub now, GitLab in 0.2. A test fake keeps it from being shaped only around GitHub.
- **`IssueTracker`**: read and write tickets. The first implementation goes through an agent's MCP tools; direct Jira REST can be added later.

### 3.3 Off-the-shelf building blocks

| Need | Choice | Why |
|---|---|---|
| Scaffold | `create-tauri-app` (Vue + TS template) | Official, zero custom glue |
| UI state / routing | Pinia, Vue Router | Vue standard |
| Components | shadcn-vue on Reka UI | Tailwind-native, copy-in components, accessible |
| Diff & code view | CodeMirror 6 (`@codemirror/merge`) | Accepts an external diff (`diffConfig.override`), so it shows git's hunks; light and fast on large files. Chosen in M0 |
| Markdown in panels | `markdown-it`, code blocks highlighted with `@lezer/highlight` | Agent output is markdown; the same grammars and colours as the diff |
| Syntax highlighting | Lezer grammars via `@codemirror/language-data` | Loaded lazily per language; one engine for the diff and Markdown, so one theme |
| GitHub API | `octocrab` (REST + GraphQL) | Mature Rust client |
| Git operations | System `git` CLI via `tokio::process` | Worktrees, range-diff and blame are first-class in git |
| ACP | `agent-client-protocol` crate | Official Rust SDK |
| Persistence | SQLite via `sqlx` (migrations) | Local, zero-config |
| Secrets | `keyring` crate | Never store tokens in plaintext |
| OS notifications | `tauri-plugin-notification` | Official plugin |
| Auto-update | `tauri-plugin-updater` | Official plugin, has its own signing key |
| Settings files | `tauri-plugin-store` or TOML in app config dir | Simple |
| Logging | `tracing` + `tauri-plugin-log` | Debuggable agent sessions |

UI-only, per-machine preferences, such as Appearance (System, Light or Dark), live in the webview's `localStorage` instead of the settings files or the store. `localStorage` can be read synchronously before Vue mounts, so the app paints with the right theme from the start; settings read over IPC arrive asynchronously and would need a cache to avoid a flash.

Apps launched from Finder don't inherit your shell's `PATH`, so Docent reads `PATH` from the login shell to find `gh`, `git` and `kiro-cli`. The probe uses POSIX syntax, so a fish login shell falls back to the app's `PATH` plus Homebrew's directories until M8. Git and `gh` are looked for, and look for their own helpers, only in that `PATH`'s absolute folders: git runs in PR worktrees, where a relative folder would be the PR's, and `gh` supplies the forge token.

---

## 4. Core concepts

- **Watched repo**: a forge repo you've told Docent to pay attention to. Everything else stays out of the inbox and notifications.
- **Repo binding**: a watched repo mapped to a local clone. **Bind** points at an existing clone; **Clone** makes a normal full clone into a folder you pick, using your existing git credentials (for example `gh auth setup-git`). The URL is https; git's `insteadOf` config can redirect it, for example to ssh. The clone goes in a new folder named after the repo, deleted again if the clone fails. Docent never hands a forge token to git. Diffs always come from local git.
- **Worktree**: a git worktree Docent creates under its own data dir, in detached HEAD at the PR's head SHA. Agents run with `cwd` set to it, so they see the full repo at the reviewed commit. Your working tree is untouched, though your clone's `.git` gains `refs/docent/*` refs and worktree metadata.
- **Trust**: your local decision that a repo, branch or PR may be given to agents and linters (see 5.6).
- **Agent profile**: how to launch an ACP agent (command, args, env), plus its MCP tool allowlist. Assigned per forge account, with optional per-repo overrides. If nothing matches, no agent runs and Docent asks you to choose. Managed in Settings → Agent profiles, which offers a ready-made profile for each supported agent on the login shell's `PATH` (`claude-agent-acp`, `kiro-cli`) and says how to install the others; Docent never installs an agent. Accounts and repos are given theirs in Settings → Accounts and Settings → Repositories. Deleting a profile clears it from whatever used it, after a warning that names them. A profile for any other agent can be saved, but can't run until that agent has a lockdown of its own. The command is a bare name or a full path, never a relative one, which a PR's worktree could supply. Environment values are stored unencrypted, and the form says so. **Test launch** starts a supported agent in a new empty folder, shows its name and version or what went wrong, and stops it.
- **Lens**: a reusable review job: a prompt template, and when it runs. Review lenses all reply in one schema, which Docent adds to the prompt (see 5.5). Lenses are markdown files with frontmatter (`key: value` lines between `---` lines). They come from the **global library** (defaults and your own) or are **repo-only** (see 5.12).
- **Lens set**: which lenses are on for a repo, with per-PR overrides.
- **Steering rule**: a short, general instruction attached to one lens (or to **General**, which applies to all review lenses), usually drawn from one of your review comments (see 5.13).
- **Verify worktree**: a second, disposable Docent-owned worktree per PR where agents may build, test and write files (see 5.15).
- **Finding**: structured lens output pinned to `repo:file:line(s)` with severity, category, rationale, optional suggested replacement, and evidence. Private until you promote it to a comment.
- **Review state**: per-PR record of the last head SHA you reviewed, which files you marked viewed, and which comments/events you've seen.
- **Project**: a named set of bound repos, each at its own ref, explored together (see 5.9).

---

## 5. Features in detail

### 5.1 Accounts and connection

- **MVP**: when you connect a host in Settings → Accounts, Docent runs `gh auth token --hostname <host>` and holds the token in memory. Docent remembers each connected host's name and login (never the token) and, at startup, reads the token from `gh` again in the background. A host that fails to reconnect stays listed in Settings → Accounts with its error and a **Reconnect** button. If `gh` already reaches your SSO org, no OAuth app registration or org approval is needed. API calls are made directly from Rust.
- **M8, fallback**: a personal access token stored in the OS keychain, for machines without `gh`. Moved out of M1, since the first target has `gh`.
- **M8**: OAuth device flow for github.com users who don't have `gh`. Each GitHub Enterprise Server instance would need its own registered app, so GHES uses `gh`, a PAT, or a user-supplied client ID.
- Multiple accounts at once, e.g. work and personal.

### 5.2 Inbox (M1)

The inbox shows every open PR in your watched repos and says which ones you've opened. Where each review stands belongs to Review (see 5.4). This design replaces the first one, whose sections followed the review lifecycle. It is built in [#217](https://github.com/thenorthnate/docent/issues/217) (the fetch), [#218](https://github.com/thenorthnate/docent/issues/218) (the sections and rows) and [#26](https://github.com/thenorthnate/docent/issues/26) (the filters); until #218 lands, the app has the earlier sections.

- Layout: mail split. Filters in the drawer (see 5.4), the PR list in the middle, and a preview of the selected PR on the right: what changed since your last review, the AI summary, lens results, and trust. **Open review** or a double-click opens it ([UI mockups](spikes/ui-mockups.md)).
- Two sections in one list, each with a count, collapsible and sorted by newest created. Every open PR in a watched repo is in exactly one, including drafts and your own:
  - **New**: you've never opened it in Docent.
  - **Opened**: you have. It stays here until it closes, even if its worktree is evicted or removed, since its pending comments and Viewed ticks are kept. A PR whose worktree never became ready is still New.
- Opening a PR moves it to Opened straight away. There's no way to dismiss a PR from New; filters are the way to narrow it.
- Watched repos are managed in **Settings → Repositories** (M1.5): watch and unwatch, and **Bind** and **Clone** for a repo with no local clone. With no watched repos, the inbox shows an empty state linking there.
- The preview renders the PR description as Markdown (M1.5), as the Overview tab does.
- Per row: title, repo, author, CI status, review state, size and age, laid out as in the mockup. The first line has a CI icon, then the repo, the author and the age. The title is on the second line. The third line holds chips: **Draft**, **Review requested** (you or one of your teams), **You reviewed** (here or on the forge), the review state, and the size as a bucket with its changed lines (`M · 305 lines`). Buckets, by lines added plus deleted: **XS** under 10, **S** under 100, **M** under 500, **L** 500 and over. The CI icon and the size chip explain themselves in tooltips (the size tooltip gives `+added −deleted · N files`).
- Filters, in the drawer, apply to both sections and run locally, with no request to the forge: title text, repo, author, **Review requested from me** and **Hide drafts**. A PR shows if it matches all of them; Repo and Author take several choices. None are set at first. They're remembered across restarts, and while any is set the counts read "4 of 31" and **Clear filters** shows.
- Keyboard navigation (j/k, enter) runs through both sections, skipping a collapsed one.

#### Fetching open PRs (M1)

- One GraphQL query per watched repo for each 100 open PRs, most recently updated first. It brings the details a row shows, so there's no second fetch for them. Docent stops at 1,000 PRs per repo and names any repo with more.
- One search per host, `is:pr is:open archived:false review-requested:@me`, to mark review requests. The forge works out your teams there, so Docent doesn't need permission to read them.
- A repo or host that fails doesn't hide the others. If the search fails, the PRs still show, with a note that review requests are unknown.
- The list is kept in memory only, and reused as 5.3 describes.

### 5.3 Change tracking

**In the MVP (M1–M4), refreshed when you open a PR, and when you open the inbox unless its last load is recent:**

- **The inbox reuses its last load for 60 seconds**, counted from when the load started, so going to a PR and back doesn't fetch every PR again. GitHub allows 30 searches a minute, shared with `gh` and anything else on the account, and limits GraphQL by the hour. **Refresh** always loads. So does watching or unwatching a repo. After submitting a review, replying to a thread or connecting a host, the next visit to the inbox loads. Until #216, moving a PR by hand also loads, and opening Review, or a PR in it, loads the inbox if the last load isn't recent.

- **"Reviewed" means** you submitted a review or clicked **Mark reviewed**. Opening a PR never counts.
- On first sight of a PR, `last_reviewed_sha` comes from the commit of your latest submitted review on GitHub, so existing PRs and other machines start correctly.
- **"Since last review" diff**: an interdiff (`git diff <lastReviewed>..<newHead>`). If history was rewritten, it falls back to `git range-diff`.
- New and unseen comments are highlighted. "Mark all seen" is available.

**In M5:**

- **Poller**: polls REST `/notifications` with conditional requests, obeying `X-Poll-Interval`, as the cheap change signal. GraphQL then runs only for PRs that changed. GraphQL has no ETag support, so it can't be the polling path. CI changes may not appear in notifications, so a slower GraphQL check covers your open PRs.
- **Tray**: closing the window leaves Docent in the tray, with a setting to quit instead.
- **OS notifications** with per-event toggles: new review requests, new commits on PRs you've reviewed, comments mentioning or replying to you, CI failed on your PR, your PR approved or changes requested. Clicking one opens the PR.
- Sync the local **Viewed** checkboxes (M1.5, see 5.4) with GitHub's (GraphQL `markFileAsViewed`).

### 5.4 PR review view (M1–M4)

The app shell is an **activity bar** down the far left: Inbox, Review, Explore, Projects, Bookmarks, Steering suggestions, and Settings at the bottom. Each icon opens a **drawer** beside it with options for that area; clicking the active icon closes it. Dragging the drawer's edge resizes it (M1), up to half the window. Bookmarks and Steering open over any page. Chosen in the [UI mockups spike](spikes/ui-mockups.md).

Settings' drawer lists its sections as tabs, each with its own route: **Accounts**, **Repositories**, **Appearance**, **Data & storage** (M1.5).

```
┌─┬ Drawer ───────────────┬ Diff ────────────────────────┬ Agent panel ───────────────┐
│▣│ Open reviews           │  gutter: ● findings          │ [Findings] [Chat]          │
│▣│ Files changed          │          💬 comments          │ Your review (pending)      │
│▣│  (viewed ✓, finding    │  click line number → comment │ ▾ Bugs · 2 rules   4  [on] │
│▣│   and comment counts)  │  hover line → ? at far right │ ▾ Style · 4 rules  1  [on] │
│⚙│                        │                              │ ▸ Secrets          off     │
└─┴────────────────────────┴──────────────────────────────┴────────────────────────────┘
 Top bar: Inbox › repo › PR title · CI · "3 new commits" · [Explore this branch] · [Submit review ▾]
 Bottom: Agent activity drawer · Verify
```

- Drawer (M1.5): **Open reviews** lists every PR worktree on disk that has opened at least once, most recently opened first, with repo, number and title; clicking one opens it. Its heading shows how many there are and collapses the whole list, leaving more room for the changed files; it starts expanded, the choice is remembered across restarts, and an error loading the list shows either way. PRs waiting on their author (see the review lifecycle below) go in a muted **Waiting on author** group at the bottom, which collapses with the list and is in its count; one whose author has acted is back in the main list, marked "Updated since your review". While the lifecycle is loading, or for a host that can't be read, PRs stay in the main list. Each entry has a `⋯` menu, shown on hover or keyboard focus, with **Remove worktree**. It works like eviction (see 5.7): pending comments, Viewed ticks, Explain answers and the PR's refs stay for when it is opened again. It works for a PR that can't be opened, such as one whose repo is no longer watched. Removing the PR in view goes to the empty Review page. It stops the PR's review lenses, and is refused while another agent is running in the worktree, with the reason under the entry. The changed-files tree sits below it.
- Header (M1.5): your latest submitted review and its age, such as "You approved 5m ago", beside the CI status. Replies in threads, which GitHub files as reviews, don't count. After you submit, the header and Timeline are read again in place; the diff keeps the base it was opened on, so your file and place stay.
- **Worktree line** (M1): at the top of the review page, the commit the worktree is at, the disk space it uses, and when the PR was last opened before this visit. Disk use is measured on its own, so the diff doesn't wait for it, and is left out if that fails.
- Overview tab: an AI summary at the top (M2, see 5.5), then description, checks and timeline. On an untrusted PR the trust card takes the summary's place.
- Diff modes: unified or split, full PR or since-last-review, ignore-whitespace, and **collapse unchanged** or full file (M1.5). Collapsed is the default: each unchanged stretch keeps 3 lines of context beside a change, and the rest folds into a clickable "⋯ N unchanged lines" bar if that hides 4 lines or more. Moved code shows as moved (see 5.14).
- **Wrap lines** (M1.5): a checkbox, off by default, that continues long lines on the next row instead of scrolling them sideways, in both layouts. Toggling it keeps your place in the file.
- **Split view keeps matching lines level** (M1.5): when a line wraps or has a card under it, such as a review thread, the shorter of the two gets a spacer.
- Syntax highlighting (M1.5) with Lezer grammars, picked by file name or extension and loaded lazily, on both sides. Colours follow the light/dark theme. If either side is over 1 MiB or 20,000 lines, the file shows plain with a note. CodeMirror has no Makefile grammar, so Makefiles show plain. In unified view a deleted chunk over 3,000 characters shows plain, as `@codemirror/merge` ignores its option to raise that. Cmd+click navigation waits for Explore (M6).
- **Viewed** (M1.5): a local checkbox per file, in the diff header and the file tree (`v` toggles it). It is stored per PR, path and head-side blob ID, so a file that changes after you view it shows **changed since viewed** and is unticked. Ticking it moves to the next unviewed file. The tree shows "4 / 12 files viewed · 200 / 2,000 lines viewed", counting added + deleted lines; binary files count 0. Syncing with GitHub is M5.
- The viewer shows git's hunks exactly. CodeMirror's `makePresentable` pass can slide a hunk by a line, and its chunking merges changes one short or blank line apart, whatever `diffConfig.override` returns (2 of 133 files in M0). So Docent replaces `Chunk.build` for its own documents and builds the chunks from git's `-U0` hunks; only highlights inside a hunk are CodeMirror's. Upstreaming an option to skip those passes would retire the shim.
- Each side of a file is named by its blob ID, not its path, so a name that isn't UTF-8 still finds its diff. Hunks come from `git diff` of the two blobs, with every setting that shapes them fixed on the command line; blobs have no path, so a PR's `.gitattributes` can't mark a text file binary or pick a diff command. Binary means a NUL in the first 8,000 bytes (git's own rule), and a side over 4 MiB shows a placeholder.
- Findings on deleted lines in unified view: CodeMirror can't mark individual deleted lines there, because it owns their DOM (M0). M3 decides between markers in split view only and a marker on the nearest new-side line.
- **Agent activity** (M2): a bar under the diff that opens a drawer with the PR's agent runs, newest first, and what happened in the chosen one (see 5.6).
- Show/hide findings by lens and severity.
- Your pending comments show in the diff under their last line, marked **Pending** (see 5.8). They have their own gutter marker, and the file tree counts them beside agent findings.
- Findings appear only in the agent panel (plus gutter dots and tree counts), **grouped by lens**. Each group shows its steering count (`Style · 4 rules`), its finding count, and an on/off switch for this PR (a switched-off lens offers **Run anyway** and "apply to repo"). Groups start expanded and can be collapsed; a collapsed group shows how many findings it hides. Switching a lens off also hides its gutter dots.
- **Your review**, above the lens groups, lists every pending comment with its place, first line and stale flag. Clicking one goes to it in the diff. On an untrusted PR the list stays visible, and the trust card takes the place of the lens groups.
- Explain's questions and answers are in the diff itself, in an orange box under the line they're about (see 5.5).
- You can click and move the cursor anywhere freely. Agents are only triggered by the `?` and the box it opens. From the keyboard, the `?` is one tab stop in the diff, and the up and down arrows move it between hunks.

#### Review lifecycle (M1, M1.5)

GitHub's `review-requested:@me` drops a PR as soon as you submit any review, and only brings it back on an explicit **Re-request review**. So Docent works out for itself when a PR you reviewed needs you again. This covers the PRs in Open reviews. One you reviewed only on the forge, and never opened in Docent, doesn't come back when its author replies.

- **Waiting on author**: you reviewed it (approve, request changes, or comment), the author hasn't acted since, and your review isn't currently requested, **or** you moved it here by hand and the author hasn't acted since.
- **The main list**: every other PR. One you reviewed whose author has acted since is marked **"Updated since your review"**. In M4 the marker gains counts (`+3 commits · 5 comments`), from the review state in 5.3.

**The author has acted** means at least one of these happened after your latest review (or after you moved the PR by hand):

- the head commit is not the one your latest review was on (`commit_id` of the review), or new commits arrived after the manual move;
- the author commented or replied on the PR;
- for a manual move only: a review request to you or your team made after the move (GraphQL `ReviewRequestedEvent.createdAt`). After a submitted review, any current request is a new one, since GitHub cleared the old one, so it brings the PR back without the marker.

Other reviewers' comments and approvals don't count. Your own PRs never wait because of a review.

**Moving a PR by hand.** The review page's header has a **Waiting on author** button, for when the conversation happened offline or the author said "will do". Docent stores the time and head commit locally, per PR. It's never written to GitHub and doesn't sync between machines. While the PR waits because of the move, the header shows **Undo**, which deletes the record. Submitting a review from Docent deletes it too, as the review replaces it. A PR waiting because of a real review has no such button: only the author acting brings it back. Records for merged and closed PRs can be pruned.

**Asking GitHub.** Docent asks about the PRs in Open reviews by repo and number, with no search: your latest review's commit and time, the head commit, the author's latest comment time, whether you or one of your teams is currently requested and, for a manual move, when that was last asked for. Answers are reused for 60 seconds, as the inbox's are, and read again after you submit a review or move a PR by hand.

**Until [#216](https://github.com/thenorthnate/docent/issues/216) lands**, the two groups come from the inbox's Review requested and Waiting on author sections, and the manual move is on the inbox's rows. GitHub's search can lag behind a review you just submitted, so a PR you submitted a review on from Docent counts as waiting straight away, and goes on doing so until a load that started at least 2 minutes after it, or until a load after it says the author has acted.

### 5.5 Agents ("lenses") (M2–M3)

All lenses run through agent sessions with `cwd` set to the PR's worktree, so the agent can read anything in the repo using its own tools.

| Lens | Trigger | Input Docent provides | Output |
|---|---|---|---|
| **Explain** | The `?` on a line | Your question and the line it's about, PR title/body, the hunk, blame and log, the PR that introduced the code, Jira keys, related-change hints | Markdown: the answer to your question, or with none, *what* it does, *why* it's there, **related changes** as clickable links, callers/impact |
| **Bugs** | Auto-run rules below | Full diff + PR context | JSON findings: correctness, edge cases, security, concurrency, error handling |
| **Style** | Auto-run rules | Diff + repo conventions (`CONTRIBUTING.md`, `AGENTS.md`, `CLAUDE.md`, `.editorconfig`) | JSON findings citing the in-repo example |
| **Architecture** | Auto-run rules | Diff + PR context | JSON findings on the design of the change and how it fits the rest of the codebase |
| **Chat** | Manual | Current focus + prior panel content | Free-form follow-up in the same session |
| **Custom** | Auto-run rules or on demand (set per lens) | Diff + PR context, optional file globs | JSON findings (fixed Finding schema, own categories allowed) |

Each review lens also receives its steering rules and the General rules (see 5.13). Moved, unchanged lines are left out of lens prompts (see 5.14).

**Explain behaviour**: a `?` appears at the far right of the hovered line, and clicking it opens an orange box under the line, with a field for your question. If the PR isn't trusted, or its repo has no agent profile, it asks for that first. Docent sends the question with the line you clicked, its **hunk or enclosing symbol**, and the PR's text, so "why is this called X?" is enough. With the field left empty, the agent explains the hunk. Each question stands alone; follow-ups that build on an answer are Chat's job. One Explain runs at a time per PR, and sending another question cancels the older one.

**Explain answers**: a line that has been asked about keeps its box, collapsed to a count of its questions. The `?` or the box's own arrow expands it to list them, and each question has an arrow that shows its answer. Finished answers are stored, so they are there when the PR is opened again, and asking the same question about the same line shows its answer instead of running the agent. **Re-run** asks for a fresh one; if that fails, the old answer stays. An answer shows only with the head and base commits, the profile and the lens prompt it was asked with. Answers go with the PR's other local records once it closes or merges, and with their profile when it is deleted or its command, arguments or environment change. In unified view, a deleted line's box goes under its whole deleted chunk, as threads do. A hunk chosen from the keyboard has its box under its last line.

**PR summary**: opening a PR asks the repo's agent for a short summary, at the top of the Overview tab. It has its own built-in instructions (`lenses/summary.md`), not Explain's, which are about one hunk. It starts by itself if the PR is trusted, open, not a draft and within the size limit of the auto-run rules below, and its switch in Settings → Agent profiles is on. It doesn't need your review requested or the PR pinned. Otherwise the tab says why not, and a button asks for it. The core decides, and checks trust again when the agent starts. Lockfiles and generated files don't count towards the limit: known names such as `Cargo.lock` and `*.min.js`, and whatever the repo's `linguist-generated` attribute says. The agent has no shell to run `git diff`, so the prompt has the diff, up to 256 KiB, and the list of changed files, up to 32 KiB; binary files, lockfiles, generated files and files over 5,000 changed lines are only named. The latest finished summary is stored per PR. It shows while the head commit, the merge base, the profile and the instructions are the ones it was written from, so the base branch moving on doesn't run it again. It goes when Explain's answers do. It can be cancelled and re-run, and a failed re-run keeps the old one. Leaving the PR stops it. An Explain and a summary can run at once.

**"Why" context**: agents have no forge access, so Docent looks up the PR behind each blamed commit (with its linked issues) and includes it in the prompt, cached.

**Jira context**: Docent extracts keys like `ABC-123` from commit messages, PR titles and branch names, shows them as links, and passes them to the agent, which looks them up through its Jira MCP server. If there's no key, or the profile has no Jira tools, Explain carries on without it.

**Running a review lens** (M3): Docent adds the PR's title, description, list of changed files and diff after the lens's instructions, marked as untrusted, and then how to reply. Files go in the diff whole, in order, up to 256 KiB. One that doesn't fit is left out, as are binary files, lockfiles, generated files, files over 5,000 changed lines and files whose name isn't UTF-8. The result names them all, with why, and so does the prompt, up to 32 KiB of names. One run per lens and PR, beside any Explain or summary. Leaving the PR doesn't stop it, as it can take minutes. Opening the PR at a new head, removing its worktree or quitting does. Opening it at the same head leaves the worktree as it is. No agent starts in a worktree that isn't at the commit its prompt is about.

**Auto-run rules**: lenses run when a PR's worktree is created, after you open the PR to review it, if all of these hold:
- The repo, branch or PR is trusted.
- The PR is open and not a draft.
- It's within 1,500 changed lines and 50 files (configurable), not counting lockfiles and generated files.

Otherwise lenses are on demand. Opening a PR whose worktree already exists starts nothing by itself: after new commits, the panel offers **Run all**. Each lens uses one session per PR on the whole diff.

**New commits**: each finding has a fingerprint (lens, file, normalised code, category), so dismissals survive new commits. In M3 every run covers the whole diff. Re-running on the interdiff only, with findings on unchanged code carried forward, comes with the interdiff in M4.

**Related changes**: Docent pre-computes cheap structural hints (other hunks touching the same symbols via ripgrep and optional tree-sitter, co-changed files, test files). The agent confirms or expands them.

**Structured output**: a review lens's reply ends with one JSON block, `{"findings": [...]}`, in a schema that is the same for every lens. So Docent adds it to the prompt, rather than each lens file. A finding has a file, side (`LEFT` or `RIGHT`, as pending comments have), first and last line, severity (`high`, `medium` or `low`), category, title, explanation in Markdown and an optional suggested replacement. The block must come last, so a block the agent quotes from the PR can't pass for its findings. Docent reads up to 256 KiB of reply and the first 50 findings, and says how many more there were. A reply that doesn't match gets one retry with the validation error (#228), and otherwise its raw text is shown. An empty list means nothing was found. Every agent-reported line is checked against the real file, in the head commit for `RIGHT` and the merge base for `LEFT`, and a finding that fails is kept and marked **unanchored**.

**Caching and cost control**: a review lens's results are cached in SQLite keyed by `(lens, lens_hash, profile, repo, head_sha, base_sha, scope)`, so editing a lens or switching agents invalidates old results. `lens_hash` includes the lens's steering rules, but a steering change never re-runs existing results: it applies at the next new head SHA or on-demand run, and the PR view shows "steering changed since this run · Re-run". There's a concurrency limit per profile, a cancel button (`session/cancel`), and a per-PR "run agents" toggle.

**Customizing lenses**: see 5.12.

**Usage display**: per-lens usage is shown where the agent reports it, through a per-agent adapter: for claude-agent-acp, cost and context size from ACP `usage_update` and tokens from the `session/prompt` response ([shape](spikes/claude-lockdown.md#usage_update)), and for Kiro, which sends no `usage_update`, credits and context size from `_meta.kiro` on `session_info_update` ([shape](spikes/work-laptop-proof.md#usage-shapes-7b)).

### 5.6 Trust and agent safety (M2)

**Threat model**: PR content is attacker-controlled input. Code comments and `AGENTS.md` can carry prompt injection. Repo agent config (such as `.claude/settings.json` hooks) can run code when an agent starts. Linters such as `eslint` and `cargo clippy` execute repo code. The requirement: **opening an untrusted PR can't execute its code.**

**Two states:**

- **Untrusted** (default): code and diffs only. No agents, linters or repo config.
- **Trusted**: everything runs under the rules in this plan.

On top of trust, a repo can be marked **allow verification** (a separate checkbox in Trust settings), which lets agents run the PR's code (see 5.15). Fork PRs never get verification in v1.

**Granting trust**: an untrusted PR shows a trust card under **Your review** (5.4). The card, or clicking `?`, opens a dialog with two choices, and Docent remembers the answer:

- **Trust repo and all future branches**: covers all branches and future commits. Later PRs and branches auto-run under the rules in 5.5.
- **Trust this branch only**: resets on each new push.

Fork PRs always need **Trust this PR**, even in a trusted repo, and that resets on each push. A PR whose head repo is deleted or unknown counts as a fork PR. The core decides trust, asking the forge where the PR's branch is each time; if it can't find out, the PR is untrusted. Trust goes with the forge's own ID for the repo, not its name, so a repo that takes the name of a renamed or deleted one isn't trusted. Trust is stored locally and can be revoked in Settings.

**What trust means**: ACP permission requests are optional for agents, and not advertising `fs/write_text_file` doesn't stop an agent's built-in tools. So read-only is **best-effort**, not guaranteed, and the Trust dialog says so plainly. Controls:

- **Kiro**: the v3 engine with `--workspace-trust untrusted`, proven against a hostile repo in the [Kiro spike](spikes/work-laptop-proof.md#round-2-kiro-lockdown): no repo steering, agents, hooks or MCP servers load. Without the flag Kiro trusts the workspace, and a repo can replace an agent by name, which a separate `KIRO_HOME` doesn't prevent. Docent never passes `--agent` or `--trust-*`, which switch Kiro to the v2 engine, where workspace trust doesn't apply. It refuses to run a Kiro profile whose arguments include `--agent`, `--trust-*` (or `-a`), `--agent-engine` or `--workspace-trust`, and passes `--agent-engine v3` itself. Docent runs its own restricted agent, `docent-restricted`, which has only `read`, `grep` and `glob`. Before each run Docent writes it to Kiro's global agent directory (`agents/` under the profile's `KIRO_HOME`, else `~/.kiro/agents/`), and it is chosen with `session/set_mode` before the first prompt. A relative `KIRO_HOME` is refused, because Kiro would find it in the worktree. A run fails with an error, before any prompt is sent, if that agent isn't offered, can't be selected, or has a `_meta.kiro.source` other than `"global"`, including none, or if any agent from the workspace is offered. Docent passes no MCP servers in `session/new`, because Kiro starts them whatever the agent allows. In an untrusted workspace Kiro asks before every shell command, even one its agent allows, with the command in `_meta.kiro.command`. Docent's agent has no shell, and its tools run without asking, so Docent refuses every request Kiro makes, MCP tools included. It reads without asking, so Docent can't refuse a read outside the worktree as it does for Claude Code. The user's own MCP servers may still start in the worktree, before Docent's agent is chosen (`OPEN-QUESTIONS.md`, #142).
- **Claude Code**: options passed in `session/new` under `_meta.claudeCode.options`, proven together in the [lockdown spike](spikes/claude-lockdown.md): `settingSources: []` (or `["user"]` in Inherit mode, never `"project"` or `"local"`), `tools: ["Read", "Grep", "Glob"]`, `strictMcpConfig: true`, `settings: { disableAllHooks: true }`, `allowDangerouslySkipPermissions: false` and `persistSession: false` (otherwise Claude Code keeps its own transcript, which Clear all would miss). Then `session/set_mode` with `default` before the first prompt, because sessions start in `auto`, where Claude approves actions itself. The run fails if the mode is refused, or if Claude Code ever reports being in another one. A profile with the `--cli` argument, which skips the adapter and so the lockdown, doesn't run on a PR. Without the lockdown, `session/new` alone runs the repo's hooks, MCP servers and `apiKeyHelper`, so the trust gate comes before the adapter starts. The `tools` list is required: Claude Code runs read-only shell commands and fetches some documentation sites without asking, so denying permission requests doesn't stop them. `Read` also covers files outside the worktree; it asks first, and Docent denies.
- **All agents**: an agent starts from an empty environment plus a short allowlist (`HOME`, locale and the like), the login shell's `PATH` and its profile's own variables, so forge tokens in Docent's environment never reach it. Each agent leads its own process group, which is killed when its work ends and when Docent quits. A child that moves to a group of its own is the agent's to stop. Docent denies any permission request outside the policy.
- **MCP tools**: denied unless on the profile's allowlist, including any new tools a server adds later. Lens sessions get Jira **read** tools only (get, search), so injected content can't write to Jira. Under Kiro, a tool outside the agent's `allowedTools` becomes a permission request, which Docent denies. Jira's sign-in doesn't work yet for Kiro over ACP (`OPEN-QUESTIONS.md` 4b); until it does, Explain under Kiro carries on without tickets.
- A full OS sandbox around the agent process is decided at M8, before public release.
- **Content Security Policy**: forge content (PR bodies, comments) and agent output are hostile, so they're rendered as Markdown with raw HTML escaped, never as raw HTML, and the CSP lets only the app's own bundled scripts run. It replaced the generator's `csp: null` in the Overview tab slice (#21); `OPEN-QUESTIONS.md` has the directives.
- **Links in Markdown** open in your default browser, never in Docent's window. The core opens them, and only `http:` and `https:` URLs; the UI has no permission to open anything itself.

**Permission modes** (per agent profile):

- **Docent-managed** (default): Docent turns its capability toggles into agent-specific config (a Kiro agent tool allowlist, Claude `allowedTools`) and answers ACP permission requests against them. Toggles: file writes (verify worktree only), shell commands (the repo's verify allowlist, see 5.15), web search, web fetch. Web search and fetch are **off** by default, because prompt injection plus web access is a way to send code out. For Claude Code, turning on shell or web fetch also lets through the commands and sites it approves without asking ([spike](spikes/claude-lockdown.md)), which Docent's permission answers can't refuse.
- **Inherit harness settings**: Docent uses your **user-level** agent settings, never the repo's, and only denies requests that fall outside the verify worktree. The UI warns that anything your harness auto-allows never reaches Docent, so Docent can't limit it.

ACP gives Docent no way to read an agent's settings; Inherit mode works by not overriding them.

**Linters** (M4b, with verification): Docent detects and runs linters on changed files, in trusted repos only, using the same per-repo command list as verification (5.15). Without verification allowed, linters never install dependencies. A linter that can't run shows "skipped: dependencies missing", and the lenses continue without it.

**Transparency and retention**: every transcript (prompts, tool calls, permission decisions) is viewable in an "Agent activity" drawer. Every agent started on a PR has one, however it ends: a JSON-lines file, `transcripts/<repo id>/pr-<number>/<start time>.jsonl` in Docent's data folder, which only the user can read. It has no table, as its path follows from the repo and PR. Each line is written as it happens, so a crash loses at most the last one, and the run shows as interrupted. If the file can't be created, the agent isn't started. Text and tool calls are kept up to 4 MiB per run; permission requests and the ending always are, so an agent can't hide a refusal behind noise. What tools returned isn't kept. Docent never gives an agent its forge tokens, so it can't put them in a transcript. Nothing is redacted, though: a secret that is in the PR, or that Kiro reads outside the worktree and repeats, is kept as it was said. The PR and the agent wrote what a transcript says, so the drawer shows it as plain text, with refused requests marked. The open drawer asks for changes every second. Transcripts are kept for 30 days (configurable) or until their worktree is removed. Findings are kept. Settings has a **Clear all** button.

### 5.7 Worktree lifecycle (M1)

- Fetch PR heads, including `refs/pull/N/head` for forks, into `refs/docent/*` only. Old SHAs stay reachable for interdiffs after a force-push.
- A PR's diff runs from the merge base of its head and the base SHA the forge gives for it, not the base branch, whose tip contains the head once the PR merges. A base the clone lacks is fetched by SHA, also into `refs/docent/*`.
- Check out in detached HEAD, so your branches stay clean.
- Delete a worktree when its PR closes or merges, checked at startup and each time the inbox page loads (not when it reuses a recent load, see 5.3, nor, until #216, when Review loads it, since the PR being read may be one; the inbox page does it on its next visit) with one GraphQL query per host for up to 100 PRs, and enforce a disk cap (10 GB by default, configurable) with least-recently-used eviction. Each open, listing of a PR's files and file diff ends with a check in the background, and nothing is evicted during any of them; the worktree opened last is never evicted. Eviction keeps the PR's `refs/docent/*` refs, as does **Remove worktree** in Open reviews (see 5.4); they go when it closes or merges.

### 5.8 Commenting and submitting reviews (M1.5, M4)

**M1.5** (manual reviews, before agents):

- Existing review threads show inline in the diff under their lines, in cards as wide as the part of the diff on screen. A collapsed stretch with a thread in it starts open. With whitespace ignored, unified view doesn't draw the old side of a line that only changed in whitespace, so a thread on it is listed at the top of the file with its line, as is a pending comment. If the forge placed the threads on another head than the worktree's, a note above the diff says so and each line thread is marked. Threads whose lines aren't in the current diff are listed under **Outdated** in the right-hand panel, with their file, original line and code.
- Click a line number, or shift-click a second for a range → a comment box in the diff, under the last line (markdown, preview, GitHub `suggestion` blocks). **Comment on file** in the file tree opens the file with the box at its top. Unsaved text survives changing the diff's options and switching files. GitHub accepts line comments only inside a hunk or its 3 context lines; other lines offer a **file comment** instead. Comments on deleted lines need split view (whether unified view gets them is in `OPEN-QUESTIONS.md`).
- Pending comments show in the diff too, with Edit and Delete: line comments under their last line, or in unified view under the deleted chunk that holds it; file comments, and line comments whose line can't be shown, at the top of the file. Stale ones are edited and deleted in **Your review**, as their old line may now be unrelated code.
- Pending comments are local drafts in the store until you submit, so they survive restarts and stay private. Each records the head SHA it was written on and the merge base its diff was read from, since the base can take in some of the PR's commits, or the PR be retargeted, while the head stays. When either moves, opening the PR re-anchors drafts whose lines are unchanged and marks the rest **stale**, as it does a draft whose file left the PR or whose old head is gone; submit is blocked until each is fixed or dropped. If you already have a pending review on github.com, submitting fails with a clear error and the drafts are kept.
- Comments collect into a **pending review**, then go out together with **Comment / Approve / Request changes**.
- Reply to, resolve and unresolve existing threads.
- **Comment now**, beside **Add to review** in the box, posts that one comment right away and shows it as a thread in the box's place. The pending comments stay as they are. If it can't be posted, the box says why and keeps the text.

**Later**, once agents and steering exist:

- (M4) Each comment has a **kind**: General or one of the review lenses. Comments you write yourself can become steering suggestions after you submit, filed under their kind (see 5.13). M1.5 comments are General.
- (M4) **Promote a finding** to a comment in one click. Docent pre-fills the text and you edit it before posting.
- (M2, with the explainer) Optional: "draft with agent". You write the gist and the explainer lens polishes it. The draft appears under your text to use or ignore, and never posts automatically.

### 5.9 Explore mode (M6, M6b)

**M6:**

- Pick any bound repo, then a branch, tag or commit. Docent creates or refreshes a worktree at that ref. From the rail, Explore starts on the default branch.
- **Explore this branch** on a PR opens Explore at the PR's head, with the files and lines the PR changed marked in the tree and the gutter, so you can read the change inside the rest of the code.
- Full file tree and read-only code viewer with the same `?` agent panel. Explain uses blame and log ("introduced in #1234 to fix …").
- Bugs, Style and Architecture run on demand for the current file or selection.
- If the selected branch has an open PR, Docent offers to jump into Review mode.
- **Findings**: save, or copy as markdown.
- **Self-review**: run all lenses on your own branch before opening a PR.
- **Trace lens**: pick a line and a direction, either "how do we get here" or "where does this data come from". It returns validated JSON steps, shown as a vertical path of code snippets. Each step links to its source, and any step whose location doesn't check out is flagged. LSP or tree-sitter accuracy can be added later.
- **Bookmarks**: a sidebar panel of saved locations, stored locally. Each stores repo, file, line and a snippet of surrounding code, opens on the default branch by re-locating the snippet, and is flagged with a link to the original commit if the snippet can't be found.

**M6b, Projects:**

- A Project is a named set of bound repos, each at its own ref. The main use case is a service and the infrastructure repo that deploys it.
- Docent puts the worktrees side by side in one parent folder and uses that as `cwd`, which should work with any agent.
- Every repo in a Project must be trusted before agents run.
- Trace works across repos. Links between repos are usually matches on names (image tags, routes, env vars), so those steps are marked **inferred**.
- Explore only for now, not PR review.

Built from the start so this doesn't need a rework: `AgentBackend` takes multiple roots, and every finding and trace step stores its repo.

### 5.10 Jira (after M6b)

- **Create issue** and **comment on ticket** from a finding, through the agent's Jira MCP server.
- You edit and approve the exact text in Docent first. Docent then sends it in a new single-purpose session with an empty working folder, no repo content, and only the matching write tool plus search for duplicate checks.
- Docent shows the resulting ticket key and link.
- Profiles without Jira tools don't show the option.

### 5.11 GitLab (0.2)

- Implement `Forge` for GitLab: MR inbox, MR diffs and versions, discussions, draft notes, approvals.
- Self-managed GitLab via base URL. Personal access token first, OAuth (PKCE) later.

### 5.12 Lens management (M3)

**Layers:**

- **Global library**, in Docent's config folder: the defaults plus any lenses you want everywhere.
- **Per-repo lens set**: picks which library lenses are on and can add **repo-only** lenses, also stored locally.
- **`.docent/lenses/`** in a trusted repo (default branch only, never a PR head): optional, for sharing with a team. Shown as "from repo" and switchable like any other.
- A **Project** uses the union of its repos' lens sets.
- A repo lens with the same `id` as a global one **replaces** it, and the agent panel marks it "repo version". Lenses with different ids both show, even if they look alike; switch one off per PR or per repo.

**Defaults:**

- Editing a default makes it your copy, and Docent stops updating it. Settings shows "a newer default is available" with a diff.
- Deleting a default **tombstones** it, so updates can't bring it back unannounced. **Restore defaults** undoes this.
- **Explain** and **Chat** can be edited but not deleted or disabled. The automatic **PR summary** has its own on/off switch.

**Enable and disable:**

- Toggles per repo, per PR (from the agent panel, with "apply to repo"), and a global **pause this lens everywhere**.
- A disabled lens starts no new runs. Its cached findings are hidden but kept, and come back when you turn it on.
- A disabled lens has a one-click **Run anyway** on a PR.

**Custom lenses** use the fixed Finding schema so the gutter, counts, fingerprints and promote-to-comment work. A lens defines name, prompt, trigger (auto or on demand), optional file globs, default severity, and may add its own `category` values. A free-form report lens is a possible later addition.

### 5.13 Steering (M4)

**Staging:**

- After you submit a review in a trusted repo, one short background session reads the **new review comments you wrote yourself**. Replies to existing threads and unedited promoted findings don't count; comments deleted before submitting never count.
- Only comments that generalize into a rule become candidates (most will be style). One-off comments produce nothing.
- Each candidate is filed under its comment's **kind** (see 5.8): a lens, or **General** (all review lenses), then compared with existing rules. A near-duplicate is offered as **merge with existing rule X**, with the merged wording.
- Candidates go to a **Steering suggestions** list (the Steering icon on the activity bar, with a badge), never a pop-up. Each stays until you **accept**, **edit**, **reassign**, choose **repo** or **global** scope, or **dismiss**. Nothing applies without your approval.

**Scope**: accepted rules are per repo by default. **Promote to global** moves a rule into the global library, applying it wherever that lens is on, including Explore and self-review.

**Visibility:**

- Lens groups in the agent panel show a rule count. Clicking it lists the rules to edit, reassign or delete.
- Repo Settings → **Lenses & steering** lists every lens with its rules, marked "from comment on #123", "global" or "repo", plus a rough token cost per lens.
- A finding that a rule triggered cites it ("per your rule: prefer `errors.Is`") through an optional `steering_rule_id` field.

**Cost**: rules are part of `lens_hash`, but changing them never re-runs existing results (see 5.5).

### 5.14 Moved code (M1.5, M3)

- `docent-git` detects moved blocks itself (git-style block matching, as in `--color-moved`), **within and across files**, independent of the viewer (M1.5). A block needs at least 20 alphanumeric characters, as in git, and a re-indented block counts as **moved with changes**. So does a block that runs on across up to 2 edited, added or dropped lines on either side; those lines don't count towards the 20. Lines removed and added in the same hunk changed in place, so they aren't a move: re-indenting code where it stands shows as an ordinary edit. Detection runs in the background when a PR opens, cached by base and head. It reads each file's default diff (whitespace counted), and a block removed once moves to the first file and line it is found at.
- The diff shows a moved block as **moved from `file:line`** (click to jump) or **moved with changes**, with the small inner diff: the edited, added and dropped lines, and a note when whitespace changed.
- Moved, unchanged lines are left out of lens prompts to save tokens (M3, with the lenses).
- Moves that need no review stay out of the way: an exact move is **collapsed** behind its header by default, with an arrow to expand it. A move with changes starts expanded, as does an exact move with a review thread on its lines. Each end collapses on its own, and jumping to an end expands it.
- The M0 spike confirmed CodeMirror renders all of this in split view, with both sides aligned. In unified view CodeMirror draws all of a hunk's deleted lines as one widget, so a header can't go between them. For a hunk a block left from, Docent draws the deleted lines itself, in order around the header, and leaves out the block's lines while it's collapsed; CodeMirror keeps the hunk with no old text, so its colours, gutter and folds still work. A jump to that end lands on the header.

### 5.15 Verification (M4b)

**When**: on demand, through a **Verify** button on the PR or a "use verification" checkbox per lens run. A per-repo setting adds it to auto-runs. Verification is a capability any lens can use (Bugs especially), not a lens.

**Requirements**: the repo is trusted, **allow verification** is on, and the PR is not from a fork.

**Verify worktree**: a second Docent-owned worktree per PR, at the head SHA, reset with `git reset --hard && git clean -fdx` before each run. The review worktree stays clean, so line anchors and diffs stay valid. Tests the agent writes appear as findings with the test code attached, which you can promote to a comment.

**Commands:**

- Docent detects default commands per repo and you edit them in repo settings: for example `go build ./...`, `go test ./...`, `golangci-lint run` from `go.mod`; `cargo build`, `cargo test`, `cargo clippy` from `Cargo.toml`; scripts from `package.json`.
- The agent may run only commands that start with an allowed prefix, so `go test ./pkg/foo -run TestNewCase` works for a test it wrote. This list is the shell allowlist in Docent-managed mode, and the linter runner uses it too.
- Commands may pull dependencies (`go build`, `cargo build`) into your normal toolchain caches (`~/go/pkg/mod`, `~/.cargo`). Docent **never installs toolchains**: a missing tool shows "skipped: `go` not found".

**Limits**: 10 minutes per command, one verify run per repo at a time, cancellable. Forge tokens are still removed from the environment. Command output goes into the Agent activity drawer.

---

## 6. Data model (SQLite, initial)

```
accounts(id, forge, host, login, auth_source, keychain_ref NULL)   -- one login per host; never a token
repos(id, account_id, owner, name, default_branch, local_path NULL, watched BOOL, profile_id NULL)
worktrees(repo_id, number, clone_path, remote, last_opened, title NULL)   -- PR worktrees; the path follows from repo_id + number; title for Open reviews (5.4)
settings(key, value)                                          -- worktree_cap_bytes, auto_summary (on | off)
trust(id, repo_id, scope, forge_repo_id, granted_at)           -- scope: repo | branch | pr; forge_repo_id: see 5.6; the branch, PR number and head commit
                                                                -- are added with branch and PR trust (#135)
pull_requests(id, repo_id, number, title, author, state, is_draft, is_fork, head_sha, base_sha, updated_at, raw_json)
review_state(pr_id, last_reviewed_sha, last_seen_event_at)
viewed_files(repo_id, number, path, blob_id NULL, viewed_at)   -- local Viewed (5.4); viewed while blob_id matches the head; NULL = deleted
waiting_on_author(repo_id, number, moved_at, head_sha)        -- manual "Waiting on author" (5.4); local only
events(id, pr_id, kind, actor, created_at, seen BOOL)          -- commits, comments, reviews, CI
agent_profiles(id, name, command, args_json, env_json, mcp_allowlist_json,
               permission_mode, allow_writes BOOL, allow_shell BOOL, allow_web_search BOOL, allow_web_fetch BOOL)
                                                                -- permission_mode: docent | inherit; the allowlist column comes with the MCP
                                                                -- allowlist (#151), the permission columns in M4b
account_profiles(account_id, profile_id)                       -- no row = none; deleting a profile clears it here and in repos
lenses(id, lens_key, source, repo_id NULL, path, tombstoned BOOL, edited_from_default_hash NULL)
                                                                -- source: default | global | repo_local | repo_committed
lens_settings(id, lens_key, scope, repo_id NULL, pr_id NULL, enabled BOOL)   -- scope: global | repo | pr
steering_rules(id, lens_key NULL, scope, repo_id NULL, body_md, source_comment_url NULL, created_at)
                                                                -- lens_key NULL = General; scope: global | repo
steering_candidates(id, repo_id, pr_id, source_comment_url, lens_key NULL, body_md, merge_with_rule_id NULL,
                    status, created_at)                         -- status: staged | accepted | dismissed
verify_settings(repo_id, allowed BOOL, auto_run BOOL)
verify_commands(id, repo_id, command_prefix, detected BOOL)
lens_runs(id, lens, lens_hash, profile_id, pr_id NULL, project_id NULL, repo_id, head_sha, base_sha, scope, status,
          started_at, finished_at, transcript_id)              -- transcript_id: the run's number in its PR's transcripts folder (5.6)
explain_answers(id, repo_id, number, base_sha, head_sha, profile_id, prompt, path, old_start, old_lines, new_start, new_lines,
                side NULL, line NULL, question, answer_md)      -- finished answers (5.5); line NULL = the whole hunk; prompt is the lens's
                                                                -- own, whole; added only while the PR has a worktrees row
pull_summaries(repo_id, number, merge_base_sha, head_sha, profile_id, prompt, summary_md)   -- the latest finished PR summary (5.5), one per PR
findings(id, lens_run_id, repo_id, fingerprint, file, side, line_start, line_end, anchored BOOL, severity, category,
         title, body_md, suggestion, steering_rule_id NULL, test_code NULL, dismissed BOOL, saved BOOL)
pending_comments(id, repo_id, number, path, side NULL, line NULL, line_start NULL, body_md, head_sha,
                 merge_base_sha NULL, stale BOOL, kind NULL, from_finding_id NULL)
                                                                -- line NULL = file comment; kind NULL = General (M4);
                                                                -- from_finding_id added with findings (M4)
bookmarks(id, repo_id, file, line, snippet, origin_sha, label)
projects(id, name)
project_repos(project_id, repo_id, ref)
```

---

## 7. Milestones

Each milestone is a set of short-lived branches off `main`.

| # | Milestone | Outcome |
|---|---|---|
| **M0.5** | **Work-laptop proof** (gate) | A plain Tauri window, built from source on the work laptop: token from `gh`, one watched repo's PRs, worktree, plain diff, one Explain through `kiro-cli acp`. Also tests a malicious `.kiro/` folder, Jira tools under the restricted Kiro agent, MCP injection (for information only), and whether a restricted Kiro agent can run one allowlisted shell command. **Done: go** ([write-up](spikes/work-laptop-proof.md)). The restricted-agent questions moved to M2 and are answered in [round 2](spikes/work-laptop-proof.md#round-2-kiro-lockdown). |
| **M0** | **Viewer spike** | Monaco vs CodeMirror 6 on macOS: gutter decorations, hover `?` at the far right, large-file performance, rendering moved blocks (within and across files), plus a one-off WebKitGTK load test. Pick one. **Done: CodeMirror 6** ([write-up](spikes/viewer-choice.md)). |
| **UI** | **UI mockups** | Throwaway mockups of the shell, inbox, PR view, Explore, Projects and Settings, to fix the layout before M1. **Done: activity bar, mail-split inbox, three-pane review** ([write-up](spikes/ui-mockups.md)). |
| **M1** | GitHub inbox + read-only PR view | Auth via `gh`, watched repos, Bind/Clone, inbox of every open PR (New and Opened) with local filters, review lifecycle in Open reviews, PR overview, diff viewer, worktree lifecycle, CSP. Tracked in [#10](https://github.com/thenorthnate/docent/issues/10) |
| **M1.5** | Manual reviews and readable diffs | Brought forward from M3, M4 and later: commenting and submitting reviews without agents, existing threads, moved-code detection and display, syntax highlighting, local Viewed checkboxes, collapse unchanged; Settings tabs, watched repos in Settings, Open reviews in the Review drawer, Markdown in the inbox preview. Tracked in [#79](https://github.com/thenorthnate/docent/issues/79) |
| **M2** | Explain + trust + agent settings | Trust model, profiles and detection, tool policy, Explain, PR summary, Chat, activity drawer. Tracked in [#131](https://github.com/thenorthnate/docent/issues/131) |
| **M3** | Review lenses | Bugs, Style and Architecture; findings in gutter and file tree; fingerprints; caching; lens files; lens management (global library, repo lens sets, custom lenses, tombstones, toggles, Run anyway); moved lines left out of lens prompts. Tracked in [#223](https://github.com/thenorthnate/docent/issues/223) |
| **M4** | Since-last-review and steering | Promote finding, comment kinds, review state, "updated since your last review" counts in Open reviews, interdiff/range-diff, new-comment highlighting, lens re-runs on the interdiff only, steering (staging, scope, UI, citations). Basic commenting, reviews and moved code landed in M1.5 |
| **M4b** | Verification + permission modes | Docent-managed and Inherit modes, Trust + allow verification, verify worktree, command detection and allowlist, limits, linters |
| **M5** | Background tracking | Poller, tray, OS notifications, syncing the local Viewed checkboxes with GitHub |
| **M6** | Explore | Any-ref worktrees, file browser, code navigation (Cmd+click to a definition), on-demand lenses, saved findings, self-review, Trace, bookmarks |
| **M6b** | Projects | Multi-repo view and cross-repo Trace |
| **Jira** | Ticket writes | Create issue and comment via the agent's MCP server |
| **M8** | Release 0.1 | GitHub issues from findings, device-flow auth, PAT-in-keychain fallback, clearer `gh` failures (tell "not logged in" apart from other errors), login shells beyond bash and zsh (fish), custom app icon, `release-please`, full OS build matrix (Windows needs its own worktree deletion and disk measurement: `docent-git` uses Unix directory handles and block counts), paid signing (macOS notarized, Windows signed, Linux AppImage/deb/rpm), auto-update, OS sandbox decision, docs site, contributor guide |
| **0.2** | GitLab | Forge implementation |

**M0.5 gate:** M1 can't start until the Explain answer is useful on real work code and you decide it's worth continuing. If Kiro is blocked, swap the `AgentBackend` implementation or get the waiver first. If Explain isn't useful without ticket text, fix the Jira path before M1.

**MVP cut (personal use at work)**: M0.5–M4b. M1.5 makes Docent usable for manual reviews before that. **First public release**: through M8.

**Early builds** are unsigned with the workaround documented. Tauri's updater has its own signing key, so auto-update doesn't need paid certificates.

---

## 8. Testing strategy

- **Rust**: unit tests per crate. `docent-git` tests run against temp repos built in-test. `docent-forge` uses recorded HTTP fixtures (`wiremock`) and a fake `Forge`.
- **Mock ACP agent**: a tiny test binary that speaks ACP and replays scripted responses (including permission requests and malformed JSON), so the lens pipeline is tested without real agents or cost.
- **Hostile-repo fixtures**: repos with malicious `.kiro/`, `.claude/`, `.mcp.json`, `.docent/lenses/` and linter configs, proving nothing runs before trust, and no build or test runs without **allow verification** or on a fork PR.
- **Moved-code fixtures**: `docent-git` tests for moves within a file, across files, and moved-with-changes.
- **Mock agent** also scripts out-of-allowlist shell requests and write requests outside the verify worktree, which must be denied.
- **Frontend**: Vitest + Vue Test Utils for components and stores. Playwright for a few smoke flows against the Vite dev build with mocked `invoke`. The flows aren't written yet, but demos (below) set up what they need.
- **Demos**: `just demo <name>` drives the real UI in headless Chromium with Playwright, against the Vite dev server with Tauri commands mocked and made-up data, and saves captioned screenshots for the PR. They show a change to the reviewer; they aren't tests, CI doesn't run them, and only the runner is committed. They don't cover the Rust core, real IPC or WKWebView.
- **CI**: GitHub Actions on macOS arm64 (`just check` and `tauri build`), plus a cheap Linux `cargo check`. The Linux job switches to the full `just check` once platform-specific Rust lands (`docent-git`, process spawning). The full OS matrix arrives at M8.

## 9. Open-source hygiene

- MIT license (already present). Add `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, issue/PR templates, `SECURITY.md` (token handling, trust model, agent limits).
- `AGENTS.md` / `CLAUDE.md` describing repo conventions.
- Conventional commits + `release-please` for changelogs and versioning. `release-please` is set up before the first release (M8); until then, squash-merge titles are written as conventional commits so the history is ready for it.
- No telemetry by default.

## 10. Risks and mitigations

| Risk | Mitigation |
|---|---|
| Kiro can't be run over ACP at work | M0.5 gate, `AgentBackend` interface, waiver request |
| Agents ignore the read-only policy | Trust gate, restricted agent configs, stripped tokens, plain wording in the Trust dialog, OS sandbox decision at M8 |
| Kiro loads hostile workspace config under ACP (**confirmed in M0.5**: repo agents, hooks, steering and `AGENTS.md` all take effect) | Never start an agent before trust; the v3 engine with `--workspace-trust untrusted`, which loaded none of it; fail if Docent's own agent isn't the one selected (5.6); repeat the hostile-repo check when Kiro is upgraded |
| Claude Code runs a repo's hooks, MCP servers and `apiKeyHelper` when a session opens (**confirmed in the [lockdown spike](spikes/claude-lockdown.md)**) | Never start the adapter before trust; the full lockdown in 5.6 on every session; repeat the hostile-repo check (`crates/docent-agents/tests/hostile_claude.rs`) when the adapter is upgraded |
| Prompt injection writes to Jira | Read-only tool allowlist in lens sessions, separate approved session for writes |
| ACP agents differ in capabilities and output quality | Schema validation with retry, per-agent quirk flags in profiles, mock-agent tests |
| Agent cost and latency on big PRs | Auto-run limits, interdiff re-runs, cache, cancel |
| Viewer problems on Linux WebKitGTK surface late | One-off load test in M0 (passed under CI software rendering), full matrix at M8 |
| GitHub rate limits from polling | Conditional `/notifications` polling, GraphQL only on change, backoff |
| `/notifications` doesn't accept the `gh` token | Retired: it works under SSO, including 304s (M0.5). GraphQL poll stays the fallback |
| Force-pushes break "since last review" | `git range-diff` fallback; old SHAs kept in `refs/docent/*` |
| Verification runs hostile code from a PR | Separate opt-in on top of trust, never on fork PRs, allowlisted commands, verify worktree, stripped tokens, time limits, OS sandbox decision at M8 |
| Inherit mode lets the harness auto-allow things Docent can't see | Off by default; plain warning in the UI; user-level settings only, never the repo's |
| Steering rules pile up and cost tokens | Staged approval, merge suggestions, token cost per lens shown |
| Name overlaps with `TransluceAI/docent`, and npm/PyPI names are taken | Accepted; no package needs those names. Trademark search before M8 |
