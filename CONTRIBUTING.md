# Contributing to Docent

Docent is built in small, reviewable steps, with quality and correctness ahead of speed. Every change should be something one person can review properly in one sitting. These rules apply to human and agent contributors alike. Agents also follow [`AGENTS.md`](AGENTS.md).

The design is in [`docs/PLAN.md`](docs/PLAN.md), and decisions and open unknowns are in [`docs/OPEN-QUESTIONS.md`](docs/OPEN-QUESTIONS.md). Read the relevant sections before changing anything they cover.

## From milestone to PR

1. **Milestones** come from [`PLAN.md` §7](docs/PLAN.md#7-milestones). When one starts, it gets a tracking issue.
2. **Slices.** The milestone is broken into slices, each a PR-sized piece of work, and each slice gets its own issue. The tracking issue lists them as a checklist. An agent may draft the breakdown, but the maintainer approves it before any issues are filed. Slices are planned when their milestone starts, not ahead of time.
3. **Vertical slices.** Each slice delivers something you can see or test end to end, even if it's thin, such as one inbox row or one diff rendered. Avoid horizontal layers like "the whole schema" followed by "the whole API".
4. **One slice, one PR**, unless it grows past the hard size limit and is split (see [PR size](#pr-size)).

### Spikes

M0.5 (work-laptop proof) and M0 (viewer spike) are experiments that answer questions. Their code lives on `spike/*` branches and is **never merged**. What lands on `main` is a short write-up in `docs/spikes/<name>.md` with the findings, plus updates to `OPEN-QUESTIONS.md`. Real code starts again from a clean scaffold.

## Branches and commits

- Branch off `main` as `<type>/<short-desc>`, for example `feat/inbox-list` or `fix/interdiff-force-push`.
- **Types** follow [Conventional Commits](https://www.conventionalcommits.org/): `feat`, `fix`, `refactor`, `test`, `docs`, `build`, `ci`, `chore`.
- PRs are **squash-merged**, and the PR title becomes the commit on `main`. Write the title as a conventional commit (`feat(inbox): show review-requested PRs`), because `release-please` builds the changelog from it.
- Commits inside a PR exist to help review. Make them small and logical, such as a failing test, then the implementation, then a refactor. Once review has started, push further changes as new commits instead of force-pushing, so the reviewer can see what changed.
- Stacked PRs are allowed when a slice is split for size (see [PR size](#pr-size)) and can't be split any other way.
- `main` is protected: CI must pass and the maintainer must approve.

## PR size

- **One concern per PR.** A feature, a refactor and a bug fix are three PRs. Track drive-by improvements as [follow-up work](#follow-up-work) instead of including them.
- **Target:** about **400 changed lines**. Lockfiles, generated code, test fixtures and scaffolding from official generators don't count. The target is for planning: slices are scoped to fit it.
- **Ship the whole slice.** A slice that runs over the target while it's being built still ships complete in one PR. Don't stop to ask; say in the PR's Size section why it grew.
- **Hard limit: about 1500 changed lines.** Past that, split the work into two PRs (more if needed) without waiting for the maintainer. Each PR must build, pass `just check` and work on its own: for example the core logic and its tests first, then the UI that uses it. Stack the second on the first's branch if it depends on it. The first PR says `Part of #<issue>`, the last says `Closes #<issue>`, and each links the other.
- **When a split would do more harm than good**, such as a change that only makes sense in one piece, ship one PR anyway and explain why in its Size section. The maintainer will rework it with you.

## Follow-up work

Work noticed during a PR but left out of it must be tracked somewhere it will be picked up. A list in a PR description is not tracking: it is forgotten once the PR merges. Before the PR is ready for review, put each item in the first of these places that fits:

- **An existing issue** it belongs to. Add the details to the issue body, and add acceptance criteria if the item changes what "done" means.
- **A new issue in the current milestone**, when the work belongs in a milestone that has a tracking issue but no slice covers it. Write it like the milestone's other slice issues, and add it to the tracking issue's checklist. An agent drafts the issue and asks the maintainer before filing it, as for any slice (see [From milestone to PR](#from-milestone-to-pr)).
- **`PLAN.md`**, in the milestone or section where it belongs, changed in the same PR. Use this for a milestone that hasn't been broken into slices yet.

If the item changes a design decision, also record it in `OPEN-QUESTIONS.md`.

## PR descriptions

Every PR uses [the template](.github/pull_request_template.md). The **How to review** section is required. It tells the reviewer which files to read first, where the real decisions are, and which parts are mechanical. A good description is also the context Docent's own lenses will read when Docent reviews its own PRs.

PRs are opened **ready for review**, not as drafts, once the work is complete: built, `just check` passing, agent-reviewed and demoed.

## Demos

The reviewer should be able to see what a PR does without running the app. The template's **Demo** section holds the evidence:

- **UI changes:** screenshots of the feature used as intended, from `just demo <name>` (see [below](#writing-a-demo)). Show the main path and any states the PR adds (empty, error, loading), in light and dark themes. Look at every screenshot yourself, then publish the output folder as one private Claude artifact, and put its link in the Demo section with a short text description of what it shows. Only the maintainer can open the artifact, so the text has to make sense without it. If your harness can't publish artifacts, say so in the Demo section and give the screenshots' local path.
- **Changes that need the real app:** a demo runs the real Vue UI, but not the Rust core, real IPC or macOS's WKWebView. If the PR depends on one of those, also run `just dev`, paste the relevant output, and list anything the maintainer should try by hand.
- **Backend-only changes:** write "No UI changes". Still run the app and show what you can of the change working: log lines, store query output (`sqlite3`), command output. Paste it as text in the section.
- **Documentation-only changes:** write "Docs only, nothing to run".

### Writing a demo

Run `just demo-setup` once to install the headless browser (a download of about 100 MB, kept outside the repo). Demos need no macOS permissions and can run beside `just dev`.

**Don't commit demos.** A demo only helps the maintainer review its PR, and isn't used after that. Each one is a folder in `ui/demos/`, which git ignores; only the runner beside those folders is in the repo. If the PR changes what the runner does, that change is committed as usual.

A demo has two files:

- `mocks.ts` answers each Tauri command the UI calls. **Make all of it up**: nothing from your own store, accounts or private repos.
- `script.ts` drives the page with [Playwright](https://playwright.dev/docs/api/class-page) and calls `shot` with a caption at each state worth seeing. Set `video: true` for changes such as dragging that stills don't show.

To start one, create these and build on them:

```ts
// ui/demos/<name>/mocks.ts
import type { Mocks } from "../core";

export const mocks: Mocks = {
  remove_closed_worktrees: () => null,
  list_watched_repos: () => [{ id: 1, host: "github.com", owner: "parcel-demo", name: "dispatch", default_branch: "main", local_path: "/demo/dispatch" }],
  list_sections: ({ sections }: { sections: string[] }) => sections.map(() => ({ pulls: [], failures: [], incomplete: [] })),
};
```

```ts
// ui/demos/<name>/script.ts
import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Empty inbox",
  async run({ page, shot }) {
    await page.getByText("No review requests in your watched repos.").waitFor();
    await shot("The inbox with no PRs waiting");
  },
};

export default demo;
```

`just demo <name>` saves the numbered screenshots to `target/demos/<name>/`, with an `index.html` that shows them with their captions, ready to publish. It fails if a step fails, the page throws, or the UI calls a command the demo doesn't mock.

## Tests

Correctness is shown by tests, not asserted:

- Every behaviour change ships with tests in the same PR.
- Bug fixes start with a failing regression test.
- Test-first (red, green, refactor) is required in the pure-logic crates (`docent-git`, `docent-store`, agent output parsing, trust and permission policy) and encouraged everywhere else.
- Security-sensitive code needs tests that prove the **denial**, not just the allowed case (see [Security-sensitive changes](#security-sensitive-changes)).
- There's no coverage percentage to hit. Reviewers judge whether the tests are enough.

The test approach for each layer (temp git repos, HTTP fixtures, the fake `Forge`, the mock ACP agent, hostile-repo fixtures) is in [`PLAN.md` §8](docs/PLAN.md#8-testing-strategy).

## Quality gates

One local command runs the same checks as CI:

```bash
just check
```

It checks the Node version, then runs `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`, and the UI's lint (ESLint, no warnings allowed), typecheck (`vue-tsc`) and tests (Vitest). It must pass before a PR is opened. CI runs it on macOS arm64, along with a release build and a Linux `cargo check`.

You need Rust (through [rustup](https://rustup.rs)), Node, pnpm and `just` (`brew install just`). CI and your machine use the same Rust, Node and pnpm versions. Each version is pinned in one place:

| Tool | Pinned in | On your machine |
|---|---|---|
| Rust | `rust-toolchain.toml` | rustup switches to it by itself in this folder |
| Node | `.nvmrc` | Run `nvm install`; `just check` fails if another version is running |
| pnpm | `packageManager` in `package.json` | pnpm switches to it by itself |
| `just` | `just-version` in `.github/workflows/ci.yml` | Not enforced; any recent version should work |
| CI runners | `runs-on` in `.github/workflows/ci.yml` | CI only |

To change a version, edit it there, in a PR of its own, and run `just check` with the new version first.

Run `just setup` once to install dependencies, and `just dev` to run the app. Demos also need `just demo-setup` once.

## Review

- **Agent review first.** Before a PR is opened, it goes through an AI code review (`/code-review` in Claude Code, or the equivalent in another harness). Each finding is fixed or answered under "Review notes" in the PR.
- **Then the maintainer** reviews and merges.
- **Dogfooding.** From M3 onward, Docent reviews its own PRs. The repo's lenses will live in `.docent/lenses/`, and this section will be updated in the PR that turns that on.

## After a PR merges

Once the maintainer says a PR is merged, the agent that worked on it cleans up. If a step fails, stop and tell the maintainer rather than forcing it:

1. **Confirm the merge.** `gh pr view <number> --json state` must say `MERGED`, and `git status` must be clean.
2. **Pull `main`:** `git switch main`, then `git pull --ff-only`.
3. **Delete the local branch.** PRs are squash-merged, so git doesn't see the branch as merged and `git branch -d` refuses. First check that nothing on it was left out of the merge: the branch tip (`git rev-parse <branch>`) must be the PR's last commit (`gh pr view <number> --json headRefOid`). If they match, run `git branch -D <branch>`, then `git fetch --prune`, and delete the PR's demo folder from `ui/demos/` if it's still there: git ignores it, so switching branches leaves it behind. If they don't, keep the branch. Leave other branches and worktrees alone.
4. **Tick tracking issues.** Check that each issue the PR closes is closed (if one is still open, ask the maintainer), and tick it on its milestone's tracking issue. If the PR was only part of an issue, leave that issue open and unticked.

## Dependencies

The planned building blocks are listed in [`PLAN.md` §3.3](docs/PLAN.md#33-off-the-shelf-building-blocks). Any other crate or npm package needs a short note in the PR saying what it's for, what the alternatives were (including the standard library or an existing dependency), and whether it's maintained and widely used.

## Security-sensitive changes

Docent runs coding agents near hostile PR content. The trust model is in [`PLAN.md` §5.6](docs/PLAN.md#56-trust-and-agent-safety-m2), and the list of security-sensitive paths is in [`AGENTS.md`](AGENTS.md#security-sensitive-paths). A PR touching one of them:

- says so in the template,
- includes tests proving the denial cases, and
- contains no unrelated changes.

## Changing the design

Building will show where the plan was wrong. When it does, the PR that departs from the plan also updates `PLAN.md` and records the decision in `OPEN-QUESTIONS.md`. The code and the design docs should never disagree on `main`.
