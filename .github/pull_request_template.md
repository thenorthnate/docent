<!-- Title: a conventional commit, e.g. `feat(inbox): show review-requested PRs`. It becomes the squash commit on main. -->

## What and why

<!-- What this PR changes and why. One concern only. -->

Closes #

## How to review

<!-- Required. Which files to read first, where the real decisions are, what to focus on, and what is mechanical and can be skimmed. -->

## How it was tested

<!-- New or changed tests, and the final lines of `just check`. For a bug fix, name the regression test that failed before the fix. -->

## Demo

<!-- Required. UI change: link the private artifact with the screenshots from `just demo <name>`, and describe what they show so the text makes sense without it. If the change depends on the Rust core, real IPC or WKWebView, add output from `just dev` and what to try by hand. Backend only: "No UI changes", plus what running the app showed (log lines, store query output, command output). Docs only: "Docs only, nothing to run". See CONTRIBUTING.md "Demos". -->

## Size

<!-- Approximate changed lines, not counting lockfiles, generated code, fixtures and generator scaffolding. The target is about 400: if over, say why it grew. Over about 1500, it should be split; link the other PR, or explain why splitting would be worse. -->

## Review notes

<!-- Findings from the agent code review, and how each was handled: fixed, answered, or deferred. Link where each deferred item is tracked (an issue, or the PLAN.md change in this PR); see CONTRIBUTING.md "Follow-up work". -->

## Checklist

- [ ] One concern; size explained above if over the 400-line target
- [ ] Tests cover the behaviour change; `just check` passes
- [ ] Demo above: screenshots from `just demo` for UI changes, or output from running the app
- [ ] Agent code review done; findings fixed or answered above
- [ ] **Security-sensitive:** touches a path listed in `AGENTS.md`; includes denial tests and nothing unrelated
- [ ] **Plan changes:** `docs/PLAN.md` and `docs/OPEN-QUESTIONS.md` updated to match
- [ ] **New dependencies:** each one justified above
