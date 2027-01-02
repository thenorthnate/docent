//! A PR's summary (PLAN §5.5): whether one starts by itself when the PR is
//! opened, asking the repo's agent for it, and keeping it.

use docent_agents::{AgentBackend, CancellationToken, Lens, RunEnd, profiles};
use docent_forge::Forge;
use docent_git::ChangedFile;
use docent_store::SummaryScope;

use crate::agent_answer::{Answered, Turn, ask};
use crate::agent_run::RunRequest;
use crate::changed_files::{PullRange, pr_worktree};
use crate::command_error::CommandError;
use crate::pull_profile::pull_profile;
use crate::review;
use crate::summary_prompt::{MAX_DIFF_BYTES, Subject, SummaryFile, summary_prompt};
use crate::trust;
use crate::worktrees::Worktrees;

/// The largest PR summarized without being asked, not counting lockfiles and
/// generated files.
const MAX_AUTO_LINES: u64 = 1500;
const MAX_AUTO_FILES: usize = 50;

/// A file with more changed lines than this has its diff left out.
const MAX_FILE_LINES: u64 = 5000;

/// Why a PR's summary doesn't start by itself.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HeldBack {
    Untrusted,
    /// The repo has no agent profile to ask.
    NoProfile,
    SwitchedOff,
    /// Or merged.
    Closed,
    Draft,
    TooLarge {
        lines: u64,
        files: usize,
    },
}

/// What a PR that was just opened shows for its summary.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct OnOpen {
    /// The one kept from before: Markdown from the agent, so untrusted.
    summary: Option<String>,
    /// Why none starts by itself. `None` along with `summary` if one should.
    held_back: Option<HeldBack>,
}

/// The summary kept for the changes `range` compares, or whether to start
/// one now. Starts no agent itself.
pub async fn on_open(
    forge: &impl Forge,
    worktrees: &Worktrees,
    range: &PullRange,
) -> Result<OnOpen, CommandError> {
    let store = &worktrees.store;
    let used = pull_profile(store, &range.pr()).await?;
    if let Some(profile) = used.profile_id {
        let lens = Lens::summary()?;
        let scope = SummaryScope {
            repo: used.repo_id,
            number: range.number,
            merge_base_sha: &merge_base(worktrees, range).await?,
            head_sha: &range.head_sha,
            profile,
            prompt: &lens.prompt,
        };
        let summary = store.summary(&scope).await?;
        if summary.is_some() {
            return Ok(OnOpen {
                summary,
                held_back: None,
            });
        }
    }
    let held_back = held_back(forge, worktrees, range, used.profile_id.is_some()).await?;
    Ok(OnOpen {
        summary: None,
        held_back,
    })
}

/// The first reason not to start, asking what is quickest to answer first.
async fn held_back(
    forge: &impl Forge,
    worktrees: &Worktrees,
    range: &PullRange,
    has_profile: bool,
) -> Result<Option<HeldBack>, CommandError> {
    let store = &worktrees.store;
    let trust = trust::pull_trust(forge, worktrees, &range.pr()).await?;
    if !trust.is_trusted() {
        return Ok(Some(HeldBack::Untrusted));
    }
    if !has_profile {
        return Ok(Some(HeldBack::NoProfile));
    }
    if !store.auto_summary().await? {
        return Ok(Some(HeldBack::SwitchedOff));
    }
    let (host, owner, repo) = (&*range.host, &*range.owner, &*range.repo);
    let overview = review::pull_overview(forge, store, host, owner, repo, range.number).await?;
    if !overview.is_open {
        return Ok(Some(HeldBack::Closed));
    }
    if overview.is_draft {
        return Ok(Some(HeldBack::Draft));
    }
    let changed = files(worktrees, range).await?;
    let by_hand = changed.iter().filter(|file| !file.generated);
    let (lines, files) = by_hand.fold((0, 0), |(lines, files), SummaryFile { file, .. }| {
        (lines + changed_lines(file), files + 1)
    });
    let too_large = lines > MAX_AUTO_LINES || files > MAX_AUTO_FILES;
    Ok(too_large.then_some(HeldBack::TooLarge { lines, files }))
}

/// Git doesn't count a binary file's.
fn changed_lines(file: &ChangedFile) -> u64 {
    file.lines.map_or(0, |lines| lines.added + lines.deleted)
}

/// Asks the PR's agent for a summary, and gives `on_text` the text a piece at
/// a time. Waits for the PR's last summary to stop first, but not for an
/// Explain. A finished one is kept for [`on_open`].
pub async fn summarize(
    forge: &impl Forge,
    worktrees: &Worktrees,
    backend: &impl AgentBackend,
    range: &PullRange,
    turn: Turn,
    on_text: impl Fn(String),
) -> Result<RunEnd, CommandError> {
    let Turn { cancel, running } = turn;
    let _running = running.lock().await;
    if cancel.is_cancelled() {
        return Ok(RunEnd::Cancelled);
    }
    let store = &worktrees.store;
    let pr = range.pr();
    let lens = Lens::summary()?;
    let used = pull_profile(store, &pr).await?;
    let profile = used.chosen(&pr)?;
    // Changed in Settings while the agent runs, it's no longer what answered.
    let ran = profiles::find(store, profile).await?;
    let (host, owner, repo) = (&*range.host, &*range.owner, &*range.repo);
    let overview = review::pull_overview(forge, store, host, owner, repo, range.number).await?;
    let merge_base = merge_base(worktrees, range).await?;
    let files = files(worktrees, range).await?;
    let diff = diff(worktrees, range, &merge_base, &files, &cancel).await?;
    let subject = Subject {
        title: &overview.title,
        body: overview.body.as_deref(),
        files: &files,
        diff: &diff,
    };
    let run = RunRequest {
        pr,
        profile,
        title: "PR summary".to_string(),
        prompt: summary_prompt(&lens, &subject),
    };
    match ask(forge, worktrees, backend, &run, cancel, on_text).await? {
        Answered::Cancelled => Ok(RunEnd::Cancelled),
        Answered::Finished(summary) => {
            let scope = SummaryScope {
                repo: used.repo_id,
                number: range.number,
                merge_base_sha: &merge_base,
                head_sha: &range.head_sha,
                profile,
                prompt: &lens.prompt,
            };
            // The user has the summary all the same.
            if let Err(err) = store.keep_summary(&scope, &ran, &summary).await {
                eprintln!("Could not keep a PR's summary: {err}");
            }
            Ok(RunEnd::Finished)
        }
    }
}

/// The commit the PR's changes start from.
async fn merge_base(worktrees: &Worktrees, range: &PullRange) -> Result<String, CommandError> {
    let Worktrees {
        store, git, root, ..
    } = worktrees;
    let read = async {
        let (clone, dest) = pr_worktree(store, git, root, &range.pr()).await?;
        let (base, head) = (&range.base_sha, &range.head_sha);
        let found = git.merge_base(&clone.path, &clone.remote, &dest, base, head);
        Ok(found.await?)
    };
    worktrees.reading(read).await
}

/// The files the PR changes, each marked if it's generated.
async fn files(worktrees: &Worktrees, range: &PullRange) -> Result<Vec<SummaryFile>, CommandError> {
    let Worktrees {
        store, git, root, ..
    } = worktrees;
    let read = async {
        let (clone, dest) = pr_worktree(store, git, root, &range.pr()).await?;
        let (base, head) = (&range.base_sha, &range.head_sha);
        let files = git
            .changed_files(&clone.path, &clone.remote, &dest, base, head)
            .await?;
        let generated = git.generated(&clone.path, &dest, &files).await?;
        let marked = files.into_iter().zip(generated);
        Ok(marked
            .map(|(file, generated)| SummaryFile { file, generated })
            .collect())
    };
    worktrees.reading(read).await
}

/// The patches of `files` that go in the prompt, one after another, until
/// there is more than fits or `cancel` says to stop. Lets go of the worktrees
/// between files, so an Explain that is starting needn't wait for them all.
async fn diff(
    worktrees: &Worktrees,
    range: &PullRange,
    merge_base: &str,
    files: &[SummaryFile],
    cancel: &CancellationToken,
) -> Result<String, CommandError> {
    let Worktrees {
        store,
        git,
        root,
        in_use,
        ..
    } = worktrees;
    let mut diff = String::new();
    for SummaryFile { file, generated } in files {
        if *generated || file.lines.is_none() || changed_lines(file) > MAX_FILE_LINES {
            continue;
        }
        if cancel.is_cancelled() || diff.len() > MAX_DIFF_BYTES {
            break;
        }
        let _reading = in_use.read().await;
        // Looked up each time, as it may have been removed since the last.
        let (clone, dest) = pr_worktree(store, git, root, &range.pr()).await?;
        let patch = git.file_patch(&clone.path, &dest, merge_base, &range.head_sha, file);
        diff.push_str(&patch.await?);
    }
    Ok(diff)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::agent_answer::Turns;
    use crate::pr_fixture::{Pr, end_turn, overview, pull_ref, same_repo, says, soon};
    use docent_agents::{AcpBackend, RunningAgents};
    use docent_forge::{FakeForge, HeadRepo, PullOrigin, PullOverview};
    use serde_json::{Value, json};
    use std::sync::Mutex;

    impl Pr {
        /// What the webview is told when the PR opens.
        async fn on_open(&self) -> Value {
            let range = self.f.range("main", &self.head);
            let found = on_open(&self.forge, &self.worktrees, &range).await;
            serde_json::to_value(found.expect("looks")).unwrap()
        }

        /// The PR's diff as it goes in the prompt.
        async fn diff(&self, cancel: &CancellationToken) -> String {
            let range = self.f.range("main", &self.head);
            let merge_base = merge_base(&self.worktrees, &range).await.unwrap();
            let files = files(&self.worktrees, &range).await.unwrap();
            let diff = diff(&self.worktrees, &range, &merge_base, &files, cancel);
            diff.await.unwrap()
        }

        async fn summarize(
            &self,
            turns: &Turns,
            on_text: impl Fn(String),
        ) -> Result<RunEnd, CommandError> {
            let agents = AcpBackend::new("/usr/bin:/bin".into(), RunningAgents::default());
            let turn = turns.start(&pull_ref());
            let range = self.f.range("main", &self.head);
            let (forge, worktrees) = (&self.forge, &self.worktrees);
            soon(summarize(forge, worktrees, &agents, &range, turn, on_text)).await
        }

        fn change_overview(&mut self, change: impl FnOnce(&mut PullOverview)) {
            let mut overview = overview(&self.f);
            change(&mut overview);
            self.forge = FakeForge::with_overview(overview).and_origin(same_repo());
        }
    }

    fn starts() -> Value {
        json!({ "summary": null, "held_back": null })
    }

    fn held_back(why: Value) -> Value {
        json!({ "summary": null, "held_back": why })
    }

    fn lines(count: usize) -> String {
        "line\n".repeat(count)
    }

    #[tokio::test]
    async fn a_trusted_open_small_pr_is_summarized_by_itself() {
        let pr = Pr::new([]).await;

        assert_eq!(pr.on_open().await, starts());
        assert!(!pr.agent_started(), "looking starts nothing");
    }

    /// The denial: the core says an untrusted PR doesn't start, and refuses
    /// it when asked all the same.
    #[tokio::test]
    async fn no_summary_starts_on_an_untrusted_pr() {
        let mut pr = Pr::new([says("Hi"), end_turn("end_turn")]).await;
        pr.forge = std::mem::take(&mut pr.forge).and_origin(PullOrigin {
            repo_id: "R_hello".into(),
            head_repo: HeadRepo::Fork,
            branch: "pr".into(),
        });

        assert_eq!(
            pr.on_open().await,
            held_back(json!({ "kind": "untrusted" }))
        );
        let asked = pr.summarize(&Turns::default(), |_| {}).await;

        assert_eq!(asked.unwrap_err().kind, "untrusted");
        assert!(!pr.agent_started());

        // Trusted at this commit it starts, but not after the next push.
        trust::trust_head(&pr.forge, &pr.worktrees, &pull_ref(), &pr.head)
            .await
            .unwrap();
        assert_ne!(
            pr.on_open().await,
            held_back(json!({ "kind": "untrusted" }))
        );
        pr.head = pr.f.push(&[("a.txt", "one\n2\n3\n")]).await;
        assert_eq!(
            pr.on_open().await,
            held_back(json!({ "kind": "untrusted" }))
        );
    }

    #[tokio::test]
    async fn a_draft_or_closed_pr_waits_to_be_asked() {
        let mut pr = Pr::new([]).await;

        pr.change_overview(|overview| overview.is_draft = true);
        assert_eq!(pr.on_open().await, held_back(json!({ "kind": "draft" })));
        pr.change_overview(|overview| overview.is_open = false);
        assert_eq!(pr.on_open().await, held_back(json!({ "kind": "closed" })));
    }

    #[tokio::test]
    async fn switched_off_or_with_no_profile_it_waits() {
        let pr = Pr::new([]).await;

        pr.f.store.set_auto_summary(false).await.unwrap();
        let off = held_back(json!({ "kind": "switched_off" }));
        assert_eq!(pr.on_open().await, off);
        pr.f.store.set_repo_profile(pr.f.repo, None).await.unwrap();
        let none = held_back(json!({ "kind": "no_profile" }));
        assert_eq!(pr.on_open().await, none);
    }

    /// `a.txt` has two changed lines of its own.
    #[tokio::test]
    async fn a_pr_over_1500_lines_waits_not_counting_generated_ones() {
        let lock = lines(5000);
        let most = lines(1498);
        let pr = Pr::changing(&[("b.txt", &most), ("Cargo.lock", &lock)], []).await;
        assert_eq!(pr.on_open().await, starts());

        let over = lines(1499);
        let pr = Pr::changing(&[("b.txt", &over), ("Cargo.lock", &lock)], []).await;
        let too_large = json!({ "kind": "too_large", "lines": 1501, "files": 2 });
        assert_eq!(pr.on_open().await, held_back(too_large));
    }

    #[tokio::test]
    async fn a_pr_over_50_files_waits_not_counting_generated_ones() {
        let names: Vec<_> = (0..50).map(|i| format!("f{i}.txt")).collect();
        let mut files: Vec<_> = names.iter().map(|name| (name.as_str(), "x\n")).collect();
        let pr = Pr::changing(&files, []).await;
        let too_large = json!({ "kind": "too_large", "lines": 52, "files": 51 });
        assert_eq!(pr.on_open().await, held_back(too_large));

        files[0].0 = "app.min.js";
        let pr = Pr::changing(&files, []).await;
        assert_eq!(pr.on_open().await, starts());
    }

    #[tokio::test]
    async fn the_agent_gets_the_diff_without_generated_files_and_its_summary_is_kept() {
        let changes = [("Cargo.lock", "checksum\n"), ("b.txt", "new file\n")];
        let script = [says("It **counts"), says("** up."), end_turn("end_turn")];
        let pr = Pr::changing(&changes, script).await;
        let said = Mutex::new(String::new());

        let ended = pr
            .summarize(&Turns::default(), |text| {
                said.lock().unwrap().push_str(&text)
            })
            .await;

        assert_eq!(ended, Ok(RunEnd::Finished));
        assert_eq!(said.into_inner().unwrap(), "It **counts** up.");
        let prompt = pr.prompt();
        assert!(prompt.starts_with(&Lens::summary().unwrap().prompt));
        for part in [
            ">\nUse digits\n</untrusted-",
            ">\nWords are slow to read.\n</untrusted-",
            "added Cargo.lock +1 -0 (generated)\n",
            "\n-two\n+2\n",
            "\n+new file\n",
        ] {
            assert!(prompt.contains(part), "no {part} in {prompt}");
        }
        assert!(!prompt.contains("checksum"), "{prompt}");
        let kept = json!({ "summary": "It **counts** up.", "held_back": null });
        assert_eq!(pr.on_open().await, kept);
    }

    #[tokio::test]
    async fn binary_and_very_large_files_are_left_out_of_the_diff() {
        let most = lines(5000);
        let over = lines(5001);
        let changes = [("most.txt", &*most), ("over.txt", &over), ("z.bin", "\0")];
        let pr = Pr::changing(&changes, []).await;

        let diff = pr.diff(&CancellationToken::new()).await;

        assert!(diff.contains("b/a.txt"));
        assert!(diff.contains("b/most.txt"));
        assert!(!diff.contains("over.txt"));
        assert!(!diff.contains("z.bin"));
    }

    #[tokio::test]
    async fn no_more_files_are_read_once_the_diff_is_full() {
        let long = "x".repeat(MAX_DIFF_BYTES);
        let pr = Pr::changing(&[("b.txt", &long), ("c.txt", "c\n")], []).await;

        let diff = pr.diff(&CancellationToken::new()).await;

        assert!(diff.contains("b/b.txt"));
        assert!(!diff.contains("c.txt"));
    }

    #[tokio::test]
    async fn a_cancel_stops_reading_the_diff() {
        let pr = Pr::new([]).await;
        let cancel = CancellationToken::new();
        cancel.cancel();

        assert_eq!(pr.diff(&cancel).await, "");
    }

    /// An Explain's agent needs the worktrees to itself for a moment as it
    /// starts, and everything that reads them queues behind it.
    #[tokio::test]
    async fn an_explain_need_not_wait_for_the_whole_diff() {
        let names: Vec<_> = (0..20).map(|i| format!("f{i}.txt")).collect();
        let files: Vec<_> = names.iter().map(|name| (name.as_str(), "x\n")).collect();
        let pr = Pr::changing(&files, []).await;
        let range = pr.f.range("main", &pr.head);
        let merge_base = merge_base(&pr.worktrees, &range).await.unwrap();
        let files = super::files(&pr.worktrees, &range).await.unwrap();
        let cancel = CancellationToken::new();

        tokio::select! {
            biased;
            _ = diff(&pr.worktrees, &range, &merge_base, &files, &cancel) => {
                panic!("read the whole diff first");
            }
            _ = pr.worktrees.in_use.write() => {}
        }
    }

    /// The base branch's tip moves often, and the PR's changes don't.
    #[tokio::test]
    async fn a_kept_summary_still_shows_when_only_the_base_branch_moved_on() {
        let pr = Pr::new([says("It counts."), end_turn("end_turn")]).await;
        let turns = Turns::default();
        pr.summarize(&turns, |_| {}).await.unwrap();

        pr.f.sh_git(&["checkout", "--quiet", "main"]);
        pr.f.commit(&[("other.txt", "x\n")]);

        assert_eq!(pr.on_open().await["summary"], "It counts.");
    }

    #[tokio::test]
    async fn a_summary_that_did_not_finish_is_not_kept() {
        let pr = Pr::new([says("It"), end_turn("max_tokens")]).await;
        let failed = pr.summarize(&Turns::default(), |_| {}).await;
        assert_eq!(failed.unwrap_err().kind, "answer_unfinished");
        assert_eq!(pr.on_open().await, starts());

        let pr = Pr::new([says("It"), json!("read"), end_turn("cancelled")]).await;
        let turns = Turns::default();
        let cancelled = pr.summarize(&turns, |_| turns.cancel(&pull_ref())).await;
        assert_eq!(cancelled, Ok(RunEnd::Cancelled));
        assert_eq!(pr.on_open().await, starts());
    }

    /// The agent finishes all the same, as a cancel can come too late for it.
    #[tokio::test]
    async fn a_summary_cancelled_as_it_finished_is_not_kept() {
        let pr = Pr::new([says("It counts."), end_turn("end_turn")]).await;
        let turns = Turns::default();

        let ended = pr.summarize(&turns, |_| turns.cancel(&pull_ref())).await;

        assert_eq!(ended, Ok(RunEnd::Cancelled));
        assert_eq!(pr.on_open().await, starts());
    }

    /// Both have spoken before either is cancelled, so they ran at once.
    #[tokio::test]
    async fn a_summary_and_an_explain_run_at_once_and_stop_apart() {
        let pr = Pr::new([says("Hi"), json!("read"), end_turn("cancelled")]).await;
        let summaries = Turns::default();
        let (say, mut heard) = tokio::sync::mpsc::unbounded_channel();

        let summary = async {
            let ended = pr.summarize(&summaries, |_| say.send("spoke").unwrap());
            let ended = ended.await;
            say.send("summary ended").unwrap();
            ended
        };
        let explain = async {
            let ended = pr.ask(pr.request(), |_| say.send("spoke").unwrap()).await;
            say.send("explain ended").unwrap();
            ended
        };
        let stopping = async {
            assert_eq!(soon(heard.recv()).await, Some("spoke"));
            assert_eq!(soon(heard.recv()).await, Some("spoke"));
            summaries.cancel(&pull_ref());
            assert_eq!(soon(heard.recv()).await, Some("summary ended"));
            pr.explains.cancel(&pull_ref());
        };
        let (summary, explain, ()) = tokio::join!(summary, explain, stopping);

        assert_eq!(summary, Ok(RunEnd::Cancelled));
        assert_eq!(explain, Ok(RunEnd::Cancelled));
    }
}
