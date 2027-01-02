# AGENTS.md

Docent is a desktop app for AI-guided code review and exploration: Tauri 2, a Rust core split into `docent-*` crates, and a Vue 3 + TypeScript UI. It drives the user's own coding agent over ACP.

- **Design:** [`docs/PLAN.md`](docs/PLAN.md). Read the sections a slice touches before planning it.
- **Decisions and unknowns:** [`docs/OPEN-QUESTIONS.md`](docs/OPEN-QUESTIONS.md).
- **Process rules** (slices, PR size, branches, commits, review, dependencies): [`CONTRIBUTING.md`](CONTRIBUTING.md). This file covers how an agent works within them.

Status: scaffold only. `just setup` installs dependencies, `just check` runs every gate CI runs, and `just dev` opens the app. The app shell is in `src-tauri/` and the Vue app in `ui/` (the pnpm package `docent-ui`). The `docent-*` crates are added under `crates/` by the first slice that needs each one.

## Working a slice

A **slice** is one GitHub issue, delivered as one PR scoped to the [size target](CONTRIBUTING.md#pr-size). Work it in this order, without stopping for maintainer input after the plan unless step 2 says to:

1. **Read** the slice issue, its milestone tracking issue, and the `PLAN.md` sections they cite.
2. **Plan.** Post the plan as a comment on the slice issue: files to touch, tests to write, open questions. If the plan departs from the issue or raises open questions, stop and ask the maintainer. Size alone is not a reason to stop: plan to the 400-line target, and if the slice won't fit, build it anyway and handle it at step 6.
3. **Build test-first** on a `<type>/<short-desc>` branch. Write the test, watch it go **red**, make it green, then refactor. Commit at each logical step (`test: …`, `feat: …`, `refactor: …`) so the PR reads commit by commit.
4. **Check.** Run `just check` until it passes. Keep its final summary lines for the PR's "How it was tested" section.
5. **Review.** Run `/code-review` (or your harness's equivalent) on the branch. Fix each finding, or note how you answered it for the PR's "Review notes".
6. **Size.** Count the changed lines as [CONTRIBUTING.md](CONTRIBUTING.md#pr-size) does. Over the 400-line target, ship it whole and say why it grew. Over about 1500 lines, split it into two PRs that each pass `just check` and work alone, stacking the second on the first if needed, without asking. If splitting would be a bad idea, ship one PR and explain why.
7. **Demo.** Gather the evidence for the template's Demo section, as [CONTRIBUTING.md](CONTRIBUTING.md#demos) describes: for a UI change, screenshots from `just demo <name>` (never commit the demo itself), checked by you and published as a private artifact, linked with a text description; for a change that depends on the Rust core, real IPC or WKWebView, output from running `just dev`, plus anything the maintainer should try by hand; for a backend-only change, "No UI changes" plus logs, store queries or other output showing it working; for a docs-only change, "Docs only, nothing to run".
8. **Open the PR** ready for review, not as a draft, using the [PR template](.github/pull_request_template.md) with every section complete. Merging is the maintainer's call.

Stay inside the slice. When you notice work outside it, don't fix it here, and don't leave it in the PR description. Track it as [CONTRIBUTING.md](CONTRIBUTING.md#follow-up-work) describes: add it to the open issue it belongs to; if it belongs in the current milestone but no slice covers it, draft a new issue for the milestone's tracking issue and ask the maintainer before filing it; otherwise add it to `PLAN.md` in this PR. Push only to the slice branch (or branches, if it was split). Once the maintainer has started reviewing, add new commits on top so they can see what changed since their review.

## Tests

- Every behaviour change ships with tests in the same PR.
- A bug fix starts with a regression test that goes **red** on the bug.
- Test-first is required in the pure-logic code: `docent-git`, `docent-store`, agent output parsing, and trust and permission policy.
- Every **security-sensitive path** needs a test that proves the *denial*, alongside the allowed case.
- Prefer the test doubles in [`PLAN.md` §8](docs/PLAN.md#8-testing-strategy) to real network, real agents or real forges: temp git repos, `wiremock` fixtures, the fake `Forge`, the mock ACP agent and hostile-repo fixtures.

## Security-sensitive paths

Docent treats PR content as **hostile** until the user trusts the repo, branch or PR ([`PLAN.md` §5.6](docs/PLAN.md#56-trust-and-agent-safety-m2)). Code in these areas guards that boundary:

- trust gating: deciding whether agents, linters or repo config may run
- agent permission and tool policy, including MCP allowlists and answers to ACP permission requests
- forge token handling: acquiring, storing, and stripping tokens from child process environments, including reconnecting remembered hosts at startup and anything that writes account rows to the store
- spawning agent, git and `gh` processes, and reading the login shell's `PATH`
- checking an agent profile's command: a relative path would resolve inside a PR's worktree
- building an agent's prompt: text from the PR goes in marked as untrusted content
- reading a review lens's reply: the agent makes up its paths and lines, so they are looked up in git by commit, never on disk
- each agent's lockdown: the session options, mode, added and refused arguments, and Docent's own Kiro agent file, that keep a repo from changing what the agent may do
- cloning: the folder a clone goes in, whose name the forge supplies, and deleting that folder after a failed clone
- verification: running commands and managing the verify worktree
- removing PR worktrees and deleting folders in Docent's worktrees folder, where a path that escapes the folder would delete the user's files
- opening or revealing paths in the OS file manager or browser: only paths the core supplies, through Rust commands that take no path from the webview, with no `opener` permission granted to it. The one exception is `open_link`, which takes a link from rendered Markdown and refuses any URL that isn't `http:` or `https:`

A PR touching any of these ticks the template's security box, includes a denial test, and contains nothing else. Add to this list when new code of this kind appears.

## Conventions

These are already decided. Add a convention here in the PR that first settles it.

- Rust library crates define typed errors with `thiserror`. Use `unwrap`/`expect` only in tests and in startup code where failure should abort, and give `expect` a message saying why.
- All `git` invocations go through `docent-git`. All agent processes go through `docent-agents`. All `gh` invocations go through `docent-forge`'s `gh` module. One module owns each kind of child process, so environment scrubbing and logging live in one place.
- Start a child process by its full path, found in the absolute folders of the `PATH` it is given. A bare name with a `PATH` of its own makes Rust fork instead of using `posix_spawn`, and macOS sometimes kills the forked child before it starts.
- Treat agent output as untrusted input: validate it against its schema and check every reported line against the real file.
- UI tests use Vitest and Vue Test Utils on happy-dom, next to the code as `*.test.ts`. Mock Tauri commands with `mockIPC` from `@tauri-apps/api/mocks`, never a hand-rolled `invoke` stub.
- Tests for `justfile` recipes and other repo tooling go in `ui/tooling/`, so Vitest and `just check` run them.
- Prefer the standard library and existing dependencies. A new dependency needs the justification described in [CONTRIBUTING.md](CONTRIBUTING.md#dependencies).

## When the design changes

If building a slice shows that `PLAN.md` is wrong, update `PLAN.md` in the same PR, add the decision to `OPEN-QUESTIONS.md`, and tick the template's "Plan changes" box.
