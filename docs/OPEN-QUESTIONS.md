# Docent — Open Questions and Decision Log

The design was stress-tested in November 2026. `PLAN.md` holds the result. This file records what's still unknown and how each earlier question was resolved.

## Still open

### Carried from the Kiro spike into M2

[Round 2](spikes/work-laptop-proof.md#round-2-kiro-lockdown) answered 3b, 3c, 3d, 4, 4a, 5, 7a and 7b (see Resolved), and raised this:

4b. How does Docent let Kiro sign in to a Jira MCP server under ACP? A sign-in made in `kiro-cli chat` isn't reused. Either Docent implements Kiro's secret-storage capability, or it runs the OAuth flow itself. Both put a Jira token in Docent's hands, which `PLAN.md` §1 rules out ("No Jira credentials inside Docent"). Decide before Jira reads are built for Kiro (#151), then check that the tool allowlist holds under ACP as it does in `kiro-cli chat`.

### To decide later

9. **OS sandbox** around the agent process: decide at M8, before public release. Windows is the weak spot.
10. **Trademark search** on Docent: before M8.
12. **Findings on deleted lines in unified view**: CodeMirror can't mark individual deleted lines there (M0). Decide in M3: markers in split view only, or a marker on the nearest new-side line.
13. **New comments on deleted lines in unified view**: M1.5 supports them in split view only, for the same reason as 12. Decide with 12 in M3 whether unified view gets its own click target.
14. **Code navigation** (Cmd+click to a definition): needs a language server or the agent. Decide how in Explore (M6).
11. **Parked ideas**, to revisit after 0.1:
    - E1: review checklist per PR
    - E2: risk heatmap in the file tree
    - E3: re-review on author reply
    - E5: Docent as an MCP server
    - E7: pre-submit agent check of manual comments (one run before sending, suggesting removals or rewrites). Parked: 5.8's "draft with agent" covers it for now
    - E8: free-form "report" lenses with no line anchors

## Resolved

### Original questions

| # | Question | Decision |
|---|---|---|
| Q1 | UI component library | shadcn-vue |
| Q2 | Diff/code viewer | CodeMirror 6, chosen by the M0 spike (see below) |
| Q3 | When review lenses run | Auto on opening a new head SHA, narrowed by the auto-run rules in `PLAN.md` 5.5 |
| Q4 | Agents running commands | ~~Agents never run commands by policy~~ **Superseded** by verification (see below): allowlisted commands in a verify worktree, in repos with Trust + allow verification. Docent never installs toolchains |
| Q5 | Findings private until promoted | Yes, always. No auto-post in v1 |
| Q6 | Explore findings | Save and copy in M6, Jira next, GitHub issues before public release. No fix branches |
| Q7 | Custom lenses | Editable defaults in your config folder; repo overrides for trusted repos, from the default branch only. Extended by lens management (see below) |
| Q8 | Agents to test | Kiro in M0.5; Claude Code at home. Assume Kiro over ACP is allowed, or a waiver is obtainable |
| Q9 | GitHub auth | Token from `gh`, PAT fallback, device flow at M8 |
| Q10 | Polling and notifications | Conditional REST `/notifications`, GraphQL on change, tray-resident. Added CI failed and PR approved/changes requested |
| Q11 | Packaging and signing | Unsigned early builds, paid signing at M8 |
| Q12 | Name and identifiers | Docent, `com.thenorthnate.docent` |
| E4 | Self-review | In M6 |
| E6 | Token/cost display | Where the agent reports it |

### Added during review

| Topic | Decision |
|---|---|
| First target | Work setup: Apple silicon Mac, GitHub Enterprise Cloud with SSO, Kiro, Jira |
| Early proof | M0.5 on the work laptop gates M1 |
| Agent coupling | `AgentBackend` interface, ACP as the only implementation for now |
| Threat model | PR content is hostile until trusted |
| Trust | Two states; `?` offers repo or branch trust; fork PRs per PR, reset on push; revocable |
| Read-only claim | Replaced with "best-effort read-only" |
| MCP tools | Denied unless allowlisted per profile; lens sessions get Jira read tools only |
| Jira | Keys from commits, titles and branches; lookups and writes through the agent's MCP server; writes in an approved, single-purpose session |
| "Reviewed" | Submitting a review or clicking Mark reviewed, never opening |
| MVP scope | Since-last-review moved into the MVP; poller and notifications stay in M5 |
| Repos | Watched repos only; Bind or full Clone; diffs always from local git |
| Worktrees | `refs/docent/*`, detached HEAD, removed on close, disk cap (default 10 GB) evicting the least recently opened, never the newest, or removed by the user from Open reviews (#61). Neither of those drops the PR's refs. The path isn't stored; the clone it came from is, so a rebound repo's worktrees can still be removed |
| Explain | Hover `?` only; ~~per hunk or symbol~~ **changed** in #144 (see below): a question about the line, with its hunk or symbol sent along; one at a time per PR |
| Finding continuity | Fingerprints, interdiff re-runs, wider cache key, line validation |
| Auto-run limits | Open, non-draft, review requested ~~or pinned~~ (pins were dropped in the inbox redesign, see below); 1,500 lines or 50 files |
| Why context | Docent looks up blamed PRs and puts them in the prompt; JSON output; no MCP server in the MVP |
| Trace | Agent-generated, validated steps, M6 |
| Bookmarks | Re-located by snippet, M6 |
| Projects | Multi-repo Explore in M6b; side-by-side worktrees; cross-repo steps marked inferred |
| Milestone order | M5, M6, M6b, Jira, M8, then GitLab in 0.2 |
| Early platforms | macOS arm64 plus a Linux `cargo check`; full matrix at M8 |
| Agent profiles | Per forge account with repo overrides; no global fallback |
| Transcripts | 30 days, configurable; findings kept; Clear all button |

### Added in the second review (lenses, steering, verification)

| Topic | Decision |
|---|---|
| Lens scope | Global library plus per-repo lens sets with repo-only lenses; a Project uses the union of its repos' sets |
| Lens storage | Local in Docent's config folder; `.docent/lenses/` stays optional for team sharing |
| Same-id lenses | A repo lens replaces the global one with the same `id`; different ids both show |
| Deleting defaults | Tombstoned, with Restore defaults; an edited default is your copy and stops updating |
| Explain and Chat | Editable, not deletable or disableable; PR summary has its own switch |
| Lens toggles | Per repo, per PR (with "apply to repo"), and global pause; hidden findings kept; one-click Run anyway |
| Custom lens schema | Fixed Finding schema, own categories allowed |
| Manual comments | Covered by 5.8; own gutter marker and file-tree counts |
| Pre-submit check | Dropped for now (parked as E7) |
| Steering source | Extracted after you submit, from new comments you wrote yourself; only rules that generalize |
| Steering approval | Staged as suggestions; nothing applies without your approval |
| Steering scope | Per repo by default; promote to global |
| Steering visibility | Rule counts on the agent panel's lens groups, Repo Settings → Lenses & steering, rule citations on findings |
| Steering and cache | Part of `lens_hash`; never re-runs existing results, shows "Re-run" |
| Duplicate steering | Merge with existing rule offered; token cost per lens shown |
| Moved code | Detected in `docent-git` within and across files; left out of lens prompts; M4 |
| Verification | Separate verify worktree, reset each run; agent-written tests become findings |
| Verification trust | Trust + per-repo allow verification; never on fork PRs |
| Verification commands | Detected per repo, editable, prefix allowlist shared with linters; dependencies may be pulled, toolchains never installed |
| Verification runs | On demand by default, optional auto-run per repo; 10 min per command, one run per repo |
| Permission modes | Per profile: Docent-managed (default; web search and fetch off) or Inherit harness settings (user level only) |
| Milestones | Lens management in M3; moved code and steering in M4; verification and permission modes in new M4b; MVP is M0.5–M4b |

### Added by the M0 viewer spike

See [`spikes/viewer-choice.md`](spikes/viewer-choice.md).

| Topic | Decision |
|---|---|
| Viewer | CodeMirror 6 (`@codemirror/merge`). Monaco can't take an external diff, and disagreed with git's hunks in 42 of 133 real files |
| Diff source in the viewer | Always git's hunks, passed through `diffConfig.override` |
| Moves across files (was 8a) | Yes: headers rendered as block widgets, with a click to jump to the other end |
| Collapsing moves | Exact moves collapsed by default with an expand arrow; moves with changes start expanded |

### Added by the M0.5 work-laptop proof

See [`spikes/work-laptop-proof.md`](spikes/work-laptop-proof.md).

| # | Question | Answer |
|---|---|---|
| 1 | `kiro-cli acp` as a subprocess | Allowed; no waiver needed |
| 2 | Explain useful on work code | Yes, even without Jira ticket text. Gate passed: **go** for M1 |
| 3 | Kiro workspace trust under ACP | **Not applied** on the default (v2) engine. `AGENTS.md` and steering injections ran commands; a workspace `kiro_default` agent replaced the default and its prompt, hooks and MCP server ran. Docent always names its agent and fails if it doesn't load (`PLAN.md` 5.6). Round 2 below found the engine and flag that do apply it |
| 6 | `gh` token under SSO | Every call Docent needs works, including `/notifications` with a 304 on a conditional repeat |
| 7 | Kiro usage reporting | No `usage_update`; usage comes in `_meta` and `_kiro.dev/metadata`. Per-agent usage adapter (`PLAN.md` 5.5). Shape is 7b |

### Added by the Kiro round-2 spike (#133)

See [round 2](spikes/work-laptop-proof.md#round-2-kiro-lockdown). Tested with kiro-cli 3.11.1.

| # | Question | Answer |
|---|---|---|
| 3b | Does Kiro ask before running a command a repo steered it into? | Only if the running agent's own policy doesn't allow it. Kiro honoured every denial, but a repo's agent can allow everything, and then nothing is asked |
| 3c | Does the v3 engine apply workspace trust under ACP? | **Yes, with `--workspace-trust untrusted`**: nothing from the hostile repo loaded or ran. Without the flag the workspace is trusted. v3 is now the default engine, but `--agent` and `--trust-*` switch to v2 |
| 3d | Can a repo shadow Docent's named agent? Does `KIRO_HOME` help? | Yes on v2 and on v3 trusted, without `agent/not_found`; `KIRO_HOME` doesn't help. Docent runs v3 untrusted, picks its agent with `session/set_mode` and checks that `_meta.kiro.source` is `"global"`, not `"workspace"` |
| 4 | Restricted agent with Jira reads, writes refused? | Yes in `kiro-cli chat`: tools outside `allowedTools` make Kiro ask. Not under ACP yet, because the server can't sign in |
| 4a | How does the Jira sign-in work under ACP? | The chat sign-in isn't reused: Kiro expects the client to store MCP tokens. `--auth-method client` is only for Kiro's own sign-in. Follow-up 4b |
| 5 | Session-injected MCP under a restricted agent? | Kiro starts the server even if the agent doesn't list it, and even in an untrusted workspace. Docent passes none |
| 7a | One allowlisted shell command, others refused? | Yes on v2 and v3 untrusted. Kiro only allows or asks, so Docent's answer does the refusing. v3 trusted runs read-only `git` commands without asking |
| 7b | Shape of Kiro's usage | Credits. v3: `session_info_update` with `_meta.kiro.kind` of `turn_completion`, `session_usage` or `context_usage`. v2: `_kiro.dev/metadata.meteringUsage` |

### Added by the Claude Code lockdown spike (#132)

See [`spikes/claude-lockdown.md`](spikes/claude-lockdown.md).

| # | Question | Answer |
|---|---|---|
| 8 | Does the combined Claude Code lockdown work? | **Yes**, with `settingSources: []` and with `["user"]`, and a claude.ai login works with both. Without it, opening a session runs the repo's hooks, MCP servers and `apiKeyHelper` |
| | Which controls are needed | All of them. `tools` can't be left to permission answers: read-only shell commands and some documentation sites never ask. The mode must be set before the first prompt, because sessions start in `auto` |
| | Claude Code's own transcripts | Off, with `persistSession: false`, so Docent's retention and Clear all cover everything |

### Added by the UI mockups spike

See [`spikes/ui-mockups.md`](spikes/ui-mockups.md).

| Topic | Decision |
|---|---|
| App shell | Activity bar with drawers (VS Code style), over browser-style tabs. Steering and Bookmarks on the rail |
| Drawer width | Set by dragging the drawer's edge (#172). One width for every area, so the drawer doesn't jump when switching, remembered across restarts |
| Inbox layout | Mail split: ~~sections in the drawer~~, PR list, preview pane. **Changed** by the inbox redesign (see below): filters in the drawer, sections in the list |
| PR view layout | Three panes: file tree in the drawer, diff, agent panel. Findings only in the agent panel |
| Findings in the agent panel | Grouped by lens, each with an on/off switch; expanded by default, collapsible |
| Comment kind | New: you pick General or a lens for each comment; steering files the candidate under it instead of guessing |
| Explore from a PR | Opens the PR's head branch with changed files and lines marked, not the default branch |
| Untrusted PR panel | Your own comments stay visible; the trust card replaces the lens groups |

### Added while planning M1

From the M1 breakdown ([#10](https://github.com/thenorthnate/docent/issues/10)) and the follow-ups of earlier PRs.

| Topic | Decision |
|---|---|
| PAT fallback | Moved from M1 to M8, alongside device flow. The first target has `gh` |
| "Updated since your last review" badge | Moved from M1 to M4, where review state arrives. Now in Open reviews, not the inbox (see the inbox redesign below) |
| Clone credentials | Clone uses your existing git credentials; Docent never hands a forge token to git |
| Hunk fidelity | The M1 viewer stops CodeMirror's `makePresentable` from sliding or merging git's hunks |
| Content Security Policy | A real CSP replaces `csp: null` with the first M1 slice that renders forge or agent content |
| Linux CI | Switches from `cargo check` to the full `just check` once platform-specific Rust lands |
| Playwright smoke flows | Set up once M1 has an inbox → PR → diff flow. #175 set up Playwright for demos; the flows are still to write |
| `release-please` and the app icon | At M8, before the first release |

### Added while connecting GitHub hosts (#12)

| Topic | Decision |
|---|---|
| When the `gh` token is read | When you connect a host, and again at startup for each remembered host (#13). Only the host name and login are stored, never the token. The startup reconnect runs in the background; commands that need accounts wait for it. It only reads the login shell's `PATH` when there is a host to reconnect. A host that fails stays listed with its error rather than being forgotten |
| Login shell environment | Only `PATH` is read from the login shell, and only its absolute entries. It is passed to child processes explicitly; Docent's own environment is not changed |
| Finding `git` and `gh` | Docent looks for them in the `PATH`'s absolute folders and starts them by their full path. A bare name makes Rust fork, and macOS sometimes kills the forked child before it becomes the program. A relative folder could be a PR's: git runs in PR worktrees, and whoever supplies `gh` supplies the token (#63) |

### Added while building inbox rows (#17)

| Topic | Decision |
|---|---|
| Row layout | Follows the mockup: a three-line card per PR, not one line of columns, which overflowed the middle pane |
| Review state on the row | Shown as a chip, though the mockup shows it only in the preview; #17 asks for it on the row |
| Size buckets | XS < 10, S < 100, M < 500, L ≥ 500 lines added plus deleted. Files changed are in the size tooltip |
| Tooltips | shadcn-vue Tooltip, for the row's CI icon and size and for the activity bar, which drops native `title` |

### Added while building the Overview tab (#21)

| Topic | Decision |
|---|---|
| Content Security Policy | `script-src 'self'` only: no inline script, eval or remote host. Tauri adds hashes for its own scripts. `style-src` allows `'unsafe-inline'` (Tauri's style nonces are switched off so it takes effect), since styles can't run code. `object-src`, `frame-src`, `base-uri` and `form-action` are `'none'`. A test in `src-tauri` fails if `script-src` loosens |
| Images in PR Markdown | Shown when served over https (`img-src 'self' data: https:`), as on GitHub. The trade-off: opening a PR fetches from hosts its author chose, which tells them when you looked |
| Links in PR Markdown | Don't navigate: a click would take the app window away from Docent. The URL shows on hover. ~~Opening links in the system browser is a follow-up~~ **Superseded** by #54 (see below): links open in the browser |
| Markdown rendering | `markdown-it` with `html: false`: raw HTML shows as text. It is the only path from forge content to `v-html` |
| Timeline and checks | The latest 100 timeline events (the newest reviews matter most) and the first 100 checks, from one GraphQL query. A longer timeline says it was cut short |

### Added while building the changed-files tree (#22)

| Topic | Decision |
|---|---|
| Base of a PR's diff | The merge base of the head and GitHub's `baseRefOid`, not the base branch's tip. The branch contains the head once the PR merges, and may be deleted |
| Listing changed files | `git diff-tree` plumbing with rename detection, so the user's `diff.*` settings don't change the list |

### Added while building Clone (#19)

| Topic | Decision |
|---|---|
| Clone URL | Always `https://<host>/<owner>/<name>.git`. Users of ssh redirect it with git's `insteadOf`, which clones and fetches both follow. A redirect to another host name, such as an ssh alias, is refused before cloning, since it couldn't be bound |
| Clone folder | `<picked folder>/<name>`, created by Docent. An existing folder is refused, even an empty one, so only a folder Docent made is ever deleted after a failure. Best effort: a crash mid-clone leaves the folder, and Docent says it already exists |
| Time limit | None overall. A clone that prints nothing for 10 minutes is stopped |
| Hooks | Off while cloning: a relative `core.hooksPath` in the user's config would run the cloned repo's files |

### Added while building the unified diff viewer (#23)

| Topic | Decision |
|---|---|
| Hunk fidelity | Wrapping the changes isn't enough: CodeMirror's chunking merges changes one blank line apart after `makePresentable`. Docent replaces `Chunk.build` for its own documents and builds chunks from git's hunks. Upstreaming an option is the long-term fix |
| Naming a file to diff | By its two blob IDs from the listing, not its path, so names that aren't UTF-8, or that read the same, each find their own diff |
| Binary and large files | Binary is a NUL in the first 8,000 bytes, ignoring the PR's attributes; a side over 4 MiB isn't read |

### Added while designing the review lifecycle

GitHub's `review-requested:@me` drops a PR once you review it, and team requests vanish when a teammate picks them up, so PRs disappeared from the inbox while still needing you. See the review lifecycle in `PLAN.md` 5.4. The inbox redesign (see below) moved it from the inbox to Open reviews: the rule for when the author has acted stands, but the inbox's groups don't.

| Topic | Decision |
|---|---|
| Reviewed PRs | ~~Tracked with a second search, `reviewed-by:@me -author:@me`. They wait in **Waiting on author** and come back to Review requested when the author acts, re-request or not~~ **Superseded** by the inbox redesign (see below): only PRs opened in Docent, asked about by number |
| "Author acted" | New commits since your latest review's commit, or an author comment or reply after it. Other reviewers' activity doesn't count |
| Your approval | Counts as a review: the PR waits, and comes back if the author acts afterward |
| Other people's approvals | Don't move a PR. They show as review state on the row |
| Team PRs nobody asked you for | ~~A quiet **Could review** group: every open, non-draft PR in a watched repo you didn't author and haven't reviewed. Reviewing one moves it to Waiting on author~~ **Superseded** by the inbox redesign (see below): they're in New, with every other open PR |
| Precedence | ~~Review requested, then Waiting on author, then Could review. Each PR in exactly one; other sections may repeat it~~ **Superseded** by the inbox redesign (see below) |
| Merged or closed | Leaves every group |
| Manual "Waiting on author" | Local only, never written to GitHub. Comes back on author commits, author comments, or a fresh review request after the move. ~~**Back to inbox** undoes it~~ **Changed** by the inbox redesign (see below): the button and its **Undo** are on the review page |
| Manual move record (#40) | Keyed by repo and number, like `viewed_files`, not a `pull_requests` row, which doesn't exist yet. Pruned at startup once the PR is closed or merged |
| Manual move time (#40) | Docent's own clock, compared with GitHub's timestamps. A skewed clock can shift what counts as "after the move" by that much; accepted rather than asking GitHub for the time |
| "Your team" for a fresh request (#40) | A team that has a member with your login, found with `members(query: <login>)`. Without `read:org` the team can't be seen, so only requests to you count |
| "Updated since your review" marker | In M1, without counts. The counted badge stays in M4 |
| Parked idea E3 (re-review on author reply) | Partly taken up: a reply brings the PR back to the inbox. Re-running lenses on a reply stays parked |

### Added while building the Appearance setting (#29)

| Topic | Decision |
|---|---|
| Where UI-only preferences live | The webview's `localStorage`, not the settings files or the store. It reads synchronously before Vue mounts, so the app paints with the chosen theme from the start |

### Added while planning M1.5

M1.5 ([#79](https://github.com/thenorthnate/docent/issues/79)) brings work forward from M3, M4 and later, so Docent is usable for manual reviews before agents arrive.

| Topic | Decision |
|---|---|
| Commenting before agents | Line, range and file comments, a pending review submitted as Comment, Approve or Request changes, single comments, replies, resolve and unresolve, and existing threads inline move from M4 to M1.5. Promote finding and comment kinds stay in M4; draft with agent stays in M2 |
| Where pending comments live | Local drafts in the store, sent as one GitHub review on submit, not GitHub's own pending review. They survive restarts and stay private. A pending review already started on github.com makes submit fail with a clear error, keeping the drafts |
| Drafts when the head moves | Each draft records its head SHA. Drafts whose lines are unchanged at the new head re-anchor; the rest are marked stale, and submit waits until each is fixed or dropped |
| How drafts are keyed and re-anchored | `pending_comments` is keyed by repo and PR number, like `worktrees`, until a `pull_requests` table exists. Re-anchoring reads git's `-U0` hunks between the draft's side of the file at its commits and at the new ones: lines no hunk touches move, anything else is stale. A stale draft keeps the lines and commits it was written on, and placing it again clears the flag. `from_finding_id` waits for M4's findings |
| When drafts re-anchor | On opening the PR. A draft's file is looked up by path in the PR's changed files, at the draft's merge base and head and at the current ones, so a file the PR no longer changes, or has since renamed, counts as gone: GitHub takes no comment on the old path. A file comment goes stale only if its file is gone or newly deleted. A draft whose old head is no longer in the clone goes stale. Stale drafts are checked again each time, since their lines may come back. Any other git failure is shown and changes no draft |
| What a draft records of the base | The merge base its diff was read from, which is the old side. Not the base's tip: that may be force-pushed away, while the merge base is in the clone as long as the draft's head is. Not the file's blob: the merge base also gives the PR's files as they were, which new-side and file comments are looked up in. A draft is checked again when its merge base is no longer the PR's, even if the head hasn't moved: the base took in some of the PR's commits, or the PR was retargeted. A draft saved before this was recorded is read against the base as it is when the PR is next opened, as before, and records that one when it is placed; marking them all stale would cost comments that are nearly always right |
| Comment box | In the diff, under the last line commented on, or at the top of the file for a file comment, with pending comments in the same places. It was first in the right-hand panel under **Your review**, away from the code it was about; that is now a list that goes to each comment. The diff's editor is remade when its options change, so unsaved text is kept in the review store, not in the box. Threads that arrive, or a comment just posted, don't remake it: a thread's card holds the reply being written in it. Existing threads show inline in the diff, and outdated ones are listed in the panel |
| Lines that take a comment | Only lines GitHub accepts: inside a hunk or its 3 context lines. Others offer a file comment. Deleted lines need split view |
| Comment kind | Stays in M4 with steering. `pending_comments.kind` is nullable from the start, so M4 needs no migration |
| Syntax highlighting | Lezer grammars (`@codemirror/language-data`) for both the diff and Markdown code blocks, replacing Shiki, so there's one engine and one theme. A side over 1 MiB or 20,000 lines shows plain |
| Moved code | Detection and display move from M4 to M1.5, using git's `--color-moved` threshold of 20 alphanumeric characters; a re-indented block counts as moved with changes. Leaving moved lines out of lens prompts moves to M3 |
| Moved code matching | Beyond git: a block runs on across up to 2 edited, added or dropped lines on either side (moved with changes; those lines don't count towards the 20), and lines removed and added in the same hunk are never a move, so an in-place re-indent or a final newline added isn't shown as moved from the line beside it. Indentation may change line by line, which git's `allow-indentation-change` doesn't allow |
| Moved code across files | Each file's default diff is read (whitespace counted, whatever the viewer's toggle), so moves are found once per base and head. A removed block moves to the first file and line it is found at, in the listing's order, and each end is named by its file's path in the listing (a renamed file's new path, with old-side lines on the old end) |
| Moved code's inner diff | Shown in the header where the block arrived, not where it left. It lists only edited, added and dropped lines, lined up as the core matches them, and a note says when whitespace changed: a re-indented block would otherwise list every line twice |
| Moved code with whitespace ignored | Moves are found with whitespace counted, so an end can sit on lines the shown diff counts as unchanged. That end gets no header, which would put the two sides out of line; a jump to it unfolds its lines and marks the first |
| Collapsed moves | An exact move with a review thread on its lines starts expanded, so the thread isn't hidden. Collapsing a move with changes keeps its inner diff in view. With whitespace ignored, only the lines the shown diff changes are hidden, to keep the two sides in line. What's expanded is remembered until the PR's files are read again |
| Moved code in unified view | Docent draws the deleted lines of a hunk a block left from, as CodeMirror would, so the header sits where the block was. Changed words in those lines are marked against the hunk's new lines, leaving the moved lines out. Moves found after the diff shows remake the unified view, because they change which lines CodeMirror draws |
| Viewed files | A local checkbox, stored per PR, path and head blob ID, so a changed file is unticked. Counters for files and lines viewed. Sync with GitHub stays in M5 |
| Collapse unchanged | A toggle in the diff toolbar, collapsed by default with 3 context lines, remembered across restarts |
| Settings layout | One drawer tab and route per section: Accounts, Repositories, Appearance, Data & storage |
| Watched repos | Managed in Settings → Repositories, not the inbox drawer. The inbox keeps an empty state ~~and the inline **Watch** on the unwatched line~~ (the line was dropped in the inbox redesign, see below) |
| Open reviews | The Review drawer lists every PR worktree on disk. ~~Read-only; removal stays in Settings → Data & storage~~ **Changed** in #61: each entry's `⋯` menu removes its worktree, so there's no second list in Settings, and a PR that can't be opened can still be removed. It's in a menu because a button of its own was too easy to click by accident. Disk use is on the review page, as measuring every worktree for the list would be slow. Its heading collapses the list, expanded by default and remembered across restarts (#203) |

### Added while building syntax highlighting (#86)

| Topic | Decision |
|---|---|
| Makefiles | Shown plain. Neither `@codemirror/language-data` nor `@codemirror/legacy-modes` has a make grammar, and mapping Makefiles to Shell colours targets and variables wrongly. A small make mode can come later if it's missed |
| A side over the limit | The whole file shows plain, with a note, so the unified view's deleted lines and the split view's two sides always match |
| Colours | `@lezer/highlight`'s `classHighlighter` emits `tok-*` classes, coloured in `style.css` through `--syntax-*` variables for each theme. Markdown code blocks (#87) reuse the same classes |
| Deleted lines in unified view | Highlighted by `@codemirror/merge`, which parses each deleted chunk on its own, so a chunk inside a comment or string can be coloured wrongly, and skips chunks over 3,000 characters. Its `syntaxHighlightDeletionsMaxLength` option is ignored (hard-coded in 6.12). Split view parses whole sides and has neither limit. Upstreaming a fix for the option is a follow-up |

### Added while building Viewed (#85)

| Topic | Decision |
|---|---|
| How a PR is keyed | `viewed_files` keys a PR by `(repo_id, number)`, as `worktrees` does, since there is no `pull_requests` table yet. A deleted file is stored with a `NULL` blob |
| When ticks are dropped | With the PR's worktree record, once the PR closes or merges |
| Moving on | Ticking the current file selects the next unviewed file below it in the tree, wrapping round to the top. Ticking another file leaves the selection alone |
| Look-alike names | Ticks are keyed by path, so two names that aren't UTF-8 and read the same share one tick. Ticking one shows the other as changed since viewed. Rare enough to leave |

### Added while reusing a recent inbox load (#118)

| Topic | Decision |
|---|---|
| How long a load is reused | 60 seconds from when it started, kept in memory only. This replaces "refreshed when you open the inbox", which hit GitHub's 30 searches a minute after opening and closing 4–5 PRs |
| Refresh | Always loads, with no minimum wait. The button is disabled while a load runs |
| A load that failed | Reused like any other, showing its error, since asking again at once would add to a rate limit. Refresh retries |
| What makes a load out of date early | Submitting a review, replying to a thread (which GitHub may count as a review) and connecting a host, even when they fail, since any of them may have taken effect: the next visit loads. Moving a PR by hand and watching or unwatching a repo load at once, as before |
| Closed PRs' worktrees | Checked with each load, so not when one is reused |

### Added while building repo trust (#134)

| Topic | Decision |
|---|---|
| Deleted or unknown head repo | Counts as a fork PR: trust in the repo doesn't cover it |
| Forge can't be asked | The PR is untrusted, and the card says why, with **Retry**. No earlier answer is reused |
| What trust is tied to | The forge's own ID for the repo, stored when trust is granted and compared each time. Another repo that takes the name of a renamed or deleted one isn't trusted; a plain rename keeps its trust |
| Unwatching a repo | Keeps its trust, like its binding, so watching it again doesn't ask twice. It covers nothing while unwatched. Revoking is Settings' job (#140) |
| The `trust` table | Only the columns repo trust needs. Branch and PR trust add theirs (#135) |

### Added while building agent profiles (#136)

| Topic | Decision |
|---|---|
| Which agent a profile starts | Decided in the core by the command's file name: `claude-agent-acp` or `kiro-cli`. Anything else, including a wrapper script or `npx`, is an agent Docent can't run yet |
| Command | A bare name, found on the login shell's `PATH` at launch, or an absolute path. Relative paths are refused: agents run in a PR's worktree, so the PR could supply the program. Offered profiles use the bare name, so they outlive an upgrade that moves the program |
| Arguments and environment | One per line in the form, passed as written: no shell, quoting or expansion |
| Profile names | Unique in any case, so a picker can tell them apart |
| Where profiles live in the code | `docent-agents`, moved there by #138 |

### Added while building test launch (#138)

| Topic | Decision |
|---|---|
| An agent's environment | An allowlist, as for git, not a list of tokens to strip, which would miss some. An API key exported in a shell doesn't reach the agent, even when Docent is started from that shell; it has to be the agent's own login or in the profile |
| Where a test runs | A new private folder in the system's temp folder, deleted afterwards. Quitting mid-test leaves it, empty unless the agent wrote to it, for the system to clear. Refused if any parent folder is a repo |
| What a test does | The ACP handshake only. No session is opened, which is when Claude Code loads hooks and MCP servers. Kiro loads them when it starts, so it may run the user's own, but never a repo's: the folder is empty. Docent's Kiro agent is chosen once a session is open, so a test doesn't check it (#142) |
| Which agents can be tested | Claude Code and Kiro. Others don't start at all until they have a lockdown |
| Output that isn't ACP | Fails the launch and is quoted, rather than being skipped until the time limit |
| ACP crate | `agent-client-protocol` for the protocol, without its `process` feature: that passes Docent's whole environment on and can't set the working folder |
| If Docent crashes or is killed by a signal | Agents aren't killed, but their input closes, which asks them to exit |
| A child that leaves the agent's process group | Not killed by Docent. The agent has two seconds to stop it after its input closes, except when Docent is quitting |

### Added while building the Claude Code lockdown (#141)

| Topic | Decision |
|---|---|
| A mode other than the one asked for | Fails the run, before or after the prompt. Claude Code can accept `session/set_mode` and be in another mode, which the adapter only reports in a `current_mode_update` |
| `claude-agent-acp --cli` | Not run on a PR: it starts plain `claude`, which gets none of the lockdown |
| What a repo can still affect | Possibly the model, when the profile sets `ANTHROPIC_MODEL`: the adapter reads `availableModels` and `modelOverrides` from the repo's settings itself, whatever `settingSources` says, and has no option to stop it. Found by reading adapter 0.117.1, not seen in a run. It doesn't change which tools the agent has |
| Modes the adapter doesn't report | It only logs a change to a mode the session doesn't offer, such as `dontAsk`, so Docent can't see it. The `tools` list still holds in every mode |
| Repeating the hostile-repo check | An ignored test against the real adapter, with a control that has no lockdown. Not in CI, which has no Claude login |

### Added while adding the Explain tab (#143)

| Topic | Decision |
|---|---|
| The `?` from the keyboard | One tab stop, moved between hunks with the up and down arrows. A button per hunk couldn't all be reached, as CodeMirror only draws what is near the screen |
| How the `?` is drawn | One button laid over the diff. A CodeMirror widget can't go on the unified view's deleted lines |
| `?` where repo trust wouldn't help (a fork PR, or trust that can't be checked) | No dialog: the Explain tab shows the trust card, which says why |
| Choosing a profile from Explain | Saves it as the repo's own, not its account's, so other repos don't change |

### Added while building Explain (#144)

| Topic | Decision |
|---|---|
| The lens file format | One `key: value` per line between `---` lines, then the prompt. Not YAML, so no parser to depend on; M3 can add one if lenses need lists. Unknown keys are skipped |
| What a lens file holds | Instructions only. Docent adds the PR's text and the hunk after them, so a lens can't leave them unmarked |
| Marking untrusted text | Each piece goes in a tag with a random key, new for every prompt, so PR text can't close it. This lowers the risk of prompt injection but can't rule it out; the read-only lockdown is what limits the harm |
| Limits | 32 KB each for the description and the hunk, and the prompt says when one was cut. An answer over 256 KB stops the run with an error. The ACP library queues what an agent writes without a limit, so Docent reads events at once and caps the total, rather than making the agent wait |
| Replacing a running Explain | The new one waits until the old agent has stopped, so two never run on a PR at once |
| Leaving the PR, or opening it again | Stops its Explain. Its worktree may move to another commit |

### Changed after trying Explain (#144)

| Topic | Decision |
|---|---|
| What `?` does | Opens a question box instead of running the agent. A general explanation rarely answered the question the reader had |
| An empty question | Explains the hunk, as before |
| What the agent is told | The question, the clicked line and its number, the hunk, and the PR's title and description. From the keyboard, `?` moves between hunks, so there is no line |
| Whose words the question is | The user's, so it isn't marked as untrusted. It's the only text the webview supplies; the core still reads the line and the hunk from the diff itself. Over 16 KB it's refused |
| Sending | Enter sends and Shift+Enter starts a new line, as questions are short. Comments keep their own keys |
| Picking another line | ~~Cancels and drops the last answer, but keeps a question still being written~~ **changed** in #145: leaves it running, under its own line |

### Added while keeping Explain answers (#145)

| Topic | Decision |
|---|---|
| Where answers show | In the diff, in an orange box under the line, as threads and moved-code headers are. It replaces the Explain tab, along with its trust and profile prompts |
| Which past answers show | All of the line's questions, each with its answer behind an arrow, so none has to be picked as current |
| Asking a question again | Shows its stored answer. Only **Re-run** starts the agent, and the old answer stays unless the new one finishes |
| When an answer is current | Same head, base, profile and lens prompt. The PR's title and description don't count, nor do changes to how Docent words the rest of the prompt: Re-run covers those |
| A profile whose command, arguments or environment change | Its answers are dropped, as it may be another agent or model |
| A run that finishes after its PR's records are removed | Its answer isn't stored, as nothing would remove it later |
| Answers kept for older commits | Stay stored, so going back to those commits shows them, until the PR closes |
| An exact move with an answered line in it | Starts expanded, as with a review thread |
| The box's state | In a store, not the component: CodeMirror removes a widget that scrolls far out of view |

### Added while assigning agent profiles (#137)

| Topic | Decision |
|---|---|
| Where profiles are assigned | On each account's and repo's own row in Settings. A repo's default names its account's profile, so what it will use is visible |
| Deleting a profile in use | The database clears its assignments with it, so a new profile that gets the same id inherits nothing. The warning also names unwatched repos, which lose theirs too |
| Unwatching a repo | Keeps its own profile, like its binding, but it uses none until it's watched again |
| Connecting an account again, even as another login | Keeps its profile: there is one account per host |

### Added while replacing screen recordings in PRs (#175)

| Topic | Decision |
|---|---|
| How a PR shows a UI change | Screenshots from a headless browser. Recording the screen needs a macOS permission and someone at the Mac, and `gh` can't attach a video to a PR |
| Where the screenshots go | A private Claude artifact, readable on a phone. Not the repo, which is public and would grow with every PR |
| Where the demo's code goes | Nowhere: git ignores it, and only the runner is in the repo. A demo is for reviewing one PR, and isn't used after that. Demos were committed at first |
| Demo data | Made up, in each demo's `mocks.ts`. A command without a mock fails the demo, even if the UI handles the error |
| What demos can't show | The Rust core, real IPC and WKWebView: demos run in Chromium. PRs that depend on those still run `just dev` |
| Installing the browser | `just demo-setup`, once. Not in `just setup`, which CI runs without needing a browser |

### Added while opening Markdown links (#54)

| Topic | Decision |
|---|---|
| Who opens a link | The core's `open_link` command, called from Rust like the data folder's reveal. The issue first asked for an `opener` capability limited to http(s), but with one a page could call the plugin directly and skip the core's check |
| Links that aren't `http:` or `https:` | Refused, with a message under the text. That includes `mailto:` and relative links, which GitHub would resolve against the repo |
| Where links open | Wherever forge Markdown is shown, not only the Overview tab: the inbox preview, review threads and comment previews share one component |

### Added while building the Kiro restricted agent (#142)

| Topic | Decision |
|---|---|
| The agent's tools | `read`, `grep` and `glob`, all allowed without asking. No shell or MCP servers, which the spike's agent had for its experiments. Jira reads are #151 |
| Permission requests from Kiro | All refused. The agent's own tools run without asking, so nothing it needs is lost, and this covers MCP tools without knowing how Kiro names them. #151 has to allow listed tools explicitly |
| Reads outside the worktree | Not stopped: `read` is allowed without asking, so Docent never hears about them. The agent has no tool that could send what it read anywhere. Whether Kiro can limit `read` to a folder, or asks in a way Docent can check, is untested |
| What still starts outside the agent | Probably the user's own MCP servers, in the PR's worktree: Kiro opens a session under the user's default agent, before Docent picks its own. A server started as `npx some-server` could then find a program the PR supplies. Not seen in a run. A `KIRO_HOME` of Docent's own might prevent it, if Kiro's sign-in survives that. To test on the work laptop |
| The engine | `--agent-engine v3` is passed although it is the default. If a setting or another version chose v2, the repo's config would load before Docent could tell |
| A workspace agent in the list | Fails the run even when Docent's own agent loaded: an untrusted workspace should offer none, so the trust flag didn't work |
| The agent file | Rewritten before every run, in one step. A file of the same name is replaced; no other agent is touched |
| Where Kiro keeps its files | `KIRO_HOME` only if the profile sets it, since Docent's own isn't passed on. A relative path is refused: it would resolve in the worktree, where the repo's agents would count as `global` |
| Repeating the hostile-repo check | An ignored test against the real Kiro, like Claude Code's, with a control that has no lockdown |

### Added while building line wrapping (#180)

| Topic | Decision |
|---|---|
| Lines that match in split view | Unchanged lines, and a hunk's old and new lines in order: the ones that are level without wrapping. `@codemirror/merge` lines up only the start of each unchanged stretch, so Docent adds its own spacers inside hunks |
| Lines CodeMirror hasn't drawn | Not levelled one by one: their heights are guesses, which change when a spacer goes beside them, so the sides would never settle. One spacer just above the drawn lines makes up the difference. After a jump into the middle of a very long hunk, the sides can be a few pixels out |
| A thread on one side of a hunk | Pushed the rest of that side's hunk down, wrapped or not. **Changed in #114:** see below |
| Keeping your place | The first line starting in view stays put. The page scrolls, not the editor, so CodeMirror doesn't correct for it |

### Added while building the PR summary (#152)

| Topic | Decision |
|---|---|
| Instructions | Its own built-in lens, `lenses/summary.md`. Explain's is about one hunk, and editing either mustn't drop the other's stored results |
| Who decides | The core: trust, profile, switch, open, draft, then size. The webview only asks, and trust is checked again when the agent starts |
| What the agent is given | The title, description, list of changed files, and the diff in the prompt, as a locked-down agent has no shell to run `git diff` |
| Generated files | Known names, plus the repo's `linguist-generated` attribute, which overrules them. Contents aren't read for marks such as `@generated`. A PR can mark its own files, so they are still named to the agent |
| Stored against | Head and **merge base**, not the base branch's tip: that moves with every merge, and would run the agent again on each open |
| How many are kept | One per PR, the latest. An older head's is of no use |
| Leaving the PR | Stops it, as with Explain, so no agent runs unseen |
| The limits | Fixed at 1,500 lines and 50 files; making them configurable comes with the lenses' auto-run rules (M3) |

### Added while showing submitted reviews (#202)

| Topic | Decision |
|---|---|
| Your latest review | Asked for by your login, apart from the timeline, whose 100 events a busy PR can push it out of. A thread reply, which GitHub files as a review of its own, is skipped, so replying after you approve still shows the approval |
| Waiting on author in Open reviews | **Changes** with #216 (see the inbox redesign below). Until then: read from the inbox's two lifecycle sections, not worked out again. A PR in neither stays in the main list, so nothing is hidden while they load or fail. The inbox keeps its own section, since Open reviews only has PRs with a worktree |
| GitHub's search lag | Until #216, which asks about each PR rather than searching: a PR you just submitted a review on counts as waiting until a load that started 2 minutes later, unless a load after it says the author acted. Kept in memory, and only in Open reviews: the inbox shows what GitHub's search says |
| Refreshing after a submit | Only the overview. The diff keeps the base it was opened on: a base branch that moved would reload the files and lose your place |
| Loading the inbox from Review | Until #216, after which Review doesn't load it: reuses a recent load, and doesn't remove closed PRs' worktrees, as the inbox page's loads do: the PR being read may be one of them. The inbox page does it on its next visit |
| A PR moved by hand, then reviewed | Submitting from Docent deletes the move. Left behind, it would mark the PR as updated by its author while the search lags |

### Added while redesigning the inbox

Decided after using the app. The review lifecycle is easier to follow in Review, so the inbox becomes a plain list of what's open. Built in [#216](https://github.com/thenorthnate/docent/issues/216), [#217](https://github.com/thenorthnate/docent/issues/217), [#218](https://github.com/thenorthnate/docent/issues/218) and [#26](https://github.com/thenorthnate/docent/issues/26); see `PLAN.md` 5.2 and 5.4.

| Topic | Decision |
|---|---|
| Sections | **New** (never opened in Docent) and **Opened**, in one list. They replace Review requested, Waiting on author, Could review, Assigned, Authored by me, Mentioned and Pinned |
| What counts as opened | Opened in Docent at least once, until the PR closes. Not "has a worktree now": an evicted PR still has its pending comments and Viewed ticks. Not "reviewed on the forge" either: that shows as a chip |
| What's listed | Every open PR in a watched repo, including drafts and your own. Nothing is hidden until you set a filter |
| Dismissing a PR from New | Not for now. Filters come first; add it if New is still noisy in use |
| Fetching | GraphQL, repo by repo, up to 1,000 PRs each, instead of five searches per host. One search stays, `review-requested:@me`, since the forge knows your teams without Docent needing `read:org` |
| Filters | Title, repo, author, review requested from me and hide drafts, run locally and remembered. Counts read "4 of 31" while any is set, so a forgotten filter can't quietly hide PRs. Saved views are dropped; CI, size and assignee can come later |
| Where the list is kept | In memory, with the 60-second reuse. Not on disk: a stale list at startup isn't worth it |
| Review lifecycle | In Open reviews, for PRs opened in Docent, asked about by number rather than searched for. A fresh review request still brings a PR back, even if the author did nothing else. The cost: a PR reviewed only on the forge no longer comes back when its author replies |
| Manual "Waiting on author" | On the review page's header, with **Undo**. Moves on PRs never opened in Docent are dropped, since nothing could undo them |
| Review requests in unwatched repos | No longer mentioned (#45, closed) |
| Auto-running lenses on a pinned PR | Goes with Pinned (#44, closed): lenses auto-run only on PRs that request your review, and on demand elsewhere. **Changed** when M3 was planned (#223, below): your review needn't be requested |

### Added while building the activity drawer (#155)

| Topic | Decision |
|---|---|
| Where transcripts are kept | A JSON-lines file per run, in a folder per PR, with no table or stored path: the path follows from the repo, PR and start time. Appending a line at a time is what makes a crash leave a readable file |
| A transcript that can't be created | The agent isn't started. A run no one could look at later would defeat the point |
| How much is kept | 4 MiB of text and tool calls per run. Permission requests and the ending are always kept, so an agent can't push a refusal out. What tools returned isn't kept |
| How it's shown | As plain text, not Markdown: the prompt and reply can both be hostile, and the raw text is what a transcript is for |
| Live updates | The open drawer asks every second, instead of the core sending events. It needs nothing kept in step, and costs nothing while closed |

### Added while keeping review threads on their line (#114)

| Topic | Decision |
|---|---|
| A thread in a collapsed stretch | Opens the whole stretch, rather than counting threads on its bar: the thread is seen without a click. `@codemirror/merge` can't open part of one |
| Threads with whitespace ignored | Placed by git's whitespace-sensitive hunks, which GitHub counts by, so the diff reads both. In unified view an old line that only changed in whitespace isn't drawn, so its threads and pending comments go to the top of the file. Split view draws it, so they stay under it |
| A worktree behind the forge's head | The threads stay where the forge's line numbers put them, with a note above the diff and a mark on each, as most are usually still right. The head comes in the same query as the threads, so the two always match |
| Cards in split view | Threads, comments and Explain boxes count as part of their line's row, wrapped or not, so the other side gets a spacer as high. A moved block's header still pushes its own side down |

### Decided while planning M3 (#223)

| Topic | Decision |
|---|---|
| Modernize & lint | **Changed.** An Architecture lens replaces it: the design of a change and how it fits the rest of the codebase |
| Linters | Move to M4b. They need the per-repo command list and a worktree they can write to, which both come with verification |
| Re-running on the interdiff only | Moves to M4, which builds the interdiff. Until then every run covers the whole diff |
| When lenses auto-run (Q3) | **Changed.** When the PR's worktree is created, rather than at each new head. Opening a PR to review it is the signal, so whether your review was requested no longer matters |
| Leaving the PR | A lens run carries on, unlike Explain: it can take minutes |

### Added while building the Bugs lens (#225)

| Topic | Decision |
|---|---|
| Where the reply's schema is | In Docent's code, beside what reads it, not in each lens file: it is the same for every lens, and editing a lens can't break it |
| Severities | High, medium and low. Any other is malformed. Categories are free text, as custom lenses may have their own |
| A finding's side | `LEFT` or `RIGHT`, as for pending comments, so it can become one. A renamed file goes by its new path on both |
| Where the JSON must be | In one block at the very end. Anywhere else, a block quoted from the PR could pass for the agent's own empty list |
| A PR too big for the prompt | Whole files go in until the 256 KiB are used, and the rest are named. The summary cuts the diff mid-file, which is fine for an overview, but a lens would take half a patch for all of it |
| More than 50 findings | The first 50 are kept, as the agent is told to put the most important first, and the rest are counted |
| Checking lines | Against the files in git, by commit, never on disk: a made-up path can't lead out of the repo. A finding in a file the PR doesn't change is anchored if its lines are there |
| Reopening a PR with an agent in it | Allowed at the same head, without touching the worktree. Docent fetches first, and only then decides, so a failed fetch stops nothing |
| A PR that moves while a prompt is being written | No agent starts: it would read other code than it was told about. This covers Explain and the summary too |
