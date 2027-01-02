//! Running a review lens on a PR (PLAN §5.5): asking the repo's agent for
//! findings on the whole diff, and checking what it says against the files.

use docent_agents::{AgentBackend, Finding, Lens};
use docent_forge::Forge;

use crate::agent_answer::Turn;
use crate::changed_files::PullRange;
use crate::command_error::CommandError;
use crate::pull_changes::LeftOutFile;
use crate::worktrees::Worktrees;

/// How a run that didn't fail ended. All of its text is from the agent or
/// the PR, so untrusted.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum LensRun {
    /// The agent finished. An empty list means it found nothing.
    Finished {
        findings: Vec<CheckedFinding>,
        /// How many more there were than Docent reads.
        dropped: usize,
        left_out: Vec<LeftOutFile>,
    },
    /// The agent finished, but its reply isn't findings.
    Malformed {
        /// The whole reply.
        reply: String,
        why: String,
        left_out: Vec<LeftOutFile>,
    },
    Cancelled,
}

#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub struct CheckedFinding {
    #[serde(flatten)]
    finding: Finding,
    /// Whether its file has its lines.
    anchored: bool,
}

/// Runs `lens` on the changes `range` compares.
pub async fn run_lens(
    _forge: &impl Forge,
    _worktrees: &Worktrees,
    _backend: &impl AgentBackend,
    _lens: &Lens,
    _range: &PullRange,
    _turn: Turn,
) -> Result<LensRun, CommandError> {
    todo!()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::agent_answer::Turns;
    use crate::pr_fixture::{Pr, end_turn, pull_ref, says, soon};
    use crate::pull_changes::MAX_DIFF_BYTES;
    use crate::worktree::OpenedPr;
    use docent_agents::{AcpBackend, MAX_FINDINGS, RunEnd, RunningAgents};
    use docent_forge::{HeadRepo, PullOrigin};
    use serde_json::{Value, json};

    impl Pr {
        async fn run_bugs(&self, turns: &Turns) -> Result<LensRun, CommandError> {
            let agents = AcpBackend::new("/usr/bin:/bin".into(), RunningAgents::default());
            let turn = turns.start(&pull_ref());
            let range = self.f.range("main", &self.head);
            let lens = Lens::bugs().unwrap();
            let (forge, worktrees) = (&self.forge, &self.worktrees);
            soon(run_lens(forge, worktrees, &agents, &lens, &range, turn)).await
        }

        /// What the webview gets from a run that no one stops.
        async fn bugs(&self) -> Value {
            let run = self.run_bugs(&Turns::default()).await.expect("runs");
            serde_json::to_value(run).unwrap()
        }

        /// Opens the PR as the webview does, with `bugs` maybe running.
        async fn reopen(&self, bugs: &Turns) -> Result<OpenedPr, CommandError> {
            let (host, owner, name) = ("github.com", "octocat", "Hello-World");
            let opening = self.worktrees.open(host, owner, name, 7, bugs);
            soon(opening).await.0
        }

        async fn agent_is_running(&self) {
            soon(async {
                while !self.agent_started() {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            })
            .await;
        }
    }

    fn finding(file: &str, side: &str, start: u64, end: u64) -> Value {
        json!({
            "file": file,
            "side": side,
            "start_line": start,
            "end_line": end,
            "severity": "medium",
            "category": "correctness",
            "title": "Wrong",
            "explanation": "It **breaks**.",
            "suggestion": null,
        })
    }

    /// An agent that replies with `findings`.
    fn reports(findings: &[Value]) -> [Value; 3] {
        let block = json!({ "findings": findings });
        let reply = format!("Two things.\n\n```json\n{block}\n```");
        let (start, end) = reply.split_at(reply.len() / 2);
        [says(start), says(end), end_turn("end_turn")]
    }

    /// An agent that works until it is cancelled.
    fn works_until_cancelled() -> [Value; 3] {
        [says("Hm."), json!("read"), end_turn("cancelled")]
    }

    fn anchored(run: &Value) -> Vec<bool> {
        let findings = run["findings"].as_array().expect("findings");
        let anchored = findings.iter().map(|f| f["anchored"].as_bool().unwrap());
        anchored.collect()
    }

    #[tokio::test]
    async fn findings_on_both_sides_come_back_checked() {
        let (old, new) = (
            finding("a.txt", "LEFT", 2, 2),
            finding("a.txt", "RIGHT", 1, 3),
        );
        let pr = Pr::new(reports(&[old.clone(), new.clone()])).await;

        let run = pr.bugs().await;

        let checked = |mut finding: Value| {
            finding["anchored"] = json!(true);
            finding
        };
        let expected = json!({
            "status": "finished",
            "findings": [checked(old), checked(new)],
            "dropped": 0,
            "left_out": [],
        });
        assert_eq!(run, expected);
    }

    #[tokio::test]
    async fn the_agent_gets_the_lens_the_pr_and_how_to_reply() {
        let changes = [("Cargo.lock", "checksum\n"), ("b.txt", "new file\n")];
        let pr = Pr::changing(&changes, reports(&[])).await;

        let run = pr.bugs().await;

        let prompt = pr.prompt();
        assert!(prompt.starts_with(&Lens::bugs().unwrap().prompt));
        for part in [
            ">\nUse digits\n</untrusted-",
            ">\nWords are slow to read.\n</untrusted-",
            "added Cargo.lock +1 -0 (generated)\n",
            "\n-two\n+2\n",
            "\n+new file\n",
            ">\nCargo.lock (generated)\n</untrusted-",
            "\"findings\"",
        ] {
            assert!(prompt.contains(part), "no {part} in {prompt}");
        }
        assert!(!prompt.contains("checksum"), "{prompt}");
        let left_out = json!([{ "path": "Cargo.lock", "why": "generated" }]);
        assert_eq!(run["left_out"], left_out);
    }

    /// The denial: nothing an agent says points the user at a place that
    /// isn't there.
    #[tokio::test]
    async fn a_finding_whose_lines_are_not_there_is_kept_unanchored() {
        let bad = [
            finding("a.txt", "RIGHT", 3, 4),
            finding("a.txt", "LEFT", 4, 4),
            finding("a.txt", "RIGHT", 0, 1),
            finding("a.txt", "RIGHT", 3, 2),
            finding("a.txt", "RIGHT", 1, u64::MAX),
            finding("new.txt", "LEFT", 1, 1),
            finding("missing.txt", "RIGHT", 1, 1),
            finding("../a.txt", "RIGHT", 1, 1),
            finding("/etc/passwd", "RIGHT", 1, 1),
            finding("new.txt", "RIGHT", 1, 1),
        ];
        let pr = Pr::changing(&[("new.txt", "x\n")], reports(&bad)).await;

        let run = pr.bugs().await;

        let mut expected = vec![false; bad.len()];
        *expected.last_mut().unwrap() = true;
        assert_eq!(anchored(&run), expected);
        assert_eq!(run["findings"][8]["file"], "/etc/passwd");
    }

    /// The diff lists a renamed file by its new path, on both sides.
    #[tokio::test]
    async fn a_renamed_files_old_lines_are_found_under_its_new_path() {
        let mut pr = Pr::new(reports(&[
            finding("b.txt", "LEFT", 3, 3),
            finding("a.txt", "LEFT", 3, 3),
            finding("b.txt", "RIGHT", 4, 4),
            finding("a.txt", "RIGHT", 1, 1),
        ]))
        .await;
        pr.f.sh_git(&["mv", "a.txt", "b.txt"]);
        pr.head = pr.f.push(&[("b.txt", "one\ntwo\nthree\nfour\n")]).await;

        let run = pr.bugs().await;

        assert_eq!(anchored(&run), [true, true, true, false]);
        assert_eq!(run["findings"][1]["file"], "b.txt");
    }

    #[tokio::test]
    async fn no_findings_and_a_malformed_reply_are_told_apart() {
        let pr = Pr::new(reports(&[])).await;
        let none = json!({ "status": "finished", "findings": [], "dropped": 0, "left_out": [] });
        assert_eq!(pr.bugs().await, none);

        let mut odd = finding("a.txt", "RIGHT", 1, 1);
        odd["severity"] = json!("critical");
        let odd = json!({ "findings": [odd] }).to_string();
        for reply in ["Looks good!", "```json\n{\"findings\": [\n```", &odd] {
            let pr = Pr::new([says(reply), end_turn("end_turn")]).await;
            let run = pr.bugs().await;
            assert_eq!(run["status"], "malformed", "{reply}");
            assert_eq!(run["reply"], reply);
            assert!(!run["why"].as_str().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn findings_past_the_limit_are_counted() {
        let many = vec![finding("a.txt", "RIGHT", 1, 1); MAX_FINDINGS + 2];
        let pr = Pr::new(reports(&many)).await;

        let run = pr.bugs().await;

        assert_eq!(anchored(&run).len(), MAX_FINDINGS);
        assert_eq!(run["dropped"], 2);
    }

    /// What it said so far would read as having found nothing.
    #[tokio::test]
    async fn an_unfinished_reply_is_an_error() {
        let nothing = "```json\n{\"findings\": []}\n```";
        let pr = Pr::new([says(nothing), end_turn("max_tokens")]).await;

        let err = pr.run_bugs(&Turns::default()).await.expect_err("fails");

        assert_eq!(err.kind, "answer_unfinished");
    }

    #[tokio::test]
    async fn a_run_can_be_cancelled() {
        let pr = Pr::new(works_until_cancelled()).await;
        let turns = Turns::default();
        let cancelling = async {
            pr.agent_is_running().await;
            turns.cancel(&pull_ref());
        };

        let (run, ()) = tokio::join!(pr.run_bugs(&turns), cancelling);

        assert_eq!(run, Ok(LensRun::Cancelled));
    }

    /// The denial: the run is refused, and no agent starts.
    #[tokio::test]
    async fn no_lens_runs_on_an_untrusted_pr() {
        let mut pr = Pr::new(reports(&[])).await;
        pr.forge = std::mem::take(&mut pr.forge).and_origin(PullOrigin {
            repo_id: "R_hello".into(),
            head_repo: HeadRepo::Fork,
        });

        let err = pr.run_bugs(&Turns::default()).await.expect_err("refused");

        assert_eq!(err.kind, "untrusted");
        assert!(!pr.agent_started());
    }

    /// A file that doesn't fit is left out whole, and a later one that does
    /// still goes in.
    #[tokio::test]
    async fn files_that_do_not_fit_are_left_out_and_named() {
        let wide = "x".repeat(MAX_DIFF_BYTES);
        let tall = "line\n".repeat(5001);
        let changes = [
            ("b.txt", &*wide),
            ("c.txt", "small\n"),
            ("d.txt", &tall),
            ("z.bin", "\0"),
        ];
        let pr = Pr::changing(&changes, reports(&[])).await;

        let run = pr.bugs().await;

        let left_out = json!([
            { "path": "b.txt", "why": "no_room" },
            { "path": "d.txt", "why": "too_large" },
            { "path": "z.bin", "why": "binary" },
        ]);
        assert_eq!(run["left_out"], left_out);
        let prompt = pr.prompt();
        assert!(prompt.contains("\n+small\n"));
        assert!(prompt.contains("b.txt (no room left)\n"));
        assert!(!prompt.contains("xxx"));
        assert!(!prompt.contains("cut this short"));
    }

    /// Both are working before either is stopped, so they ran at once.
    #[tokio::test]
    async fn a_lens_and_an_explain_run_at_once_and_stop_apart() {
        let pr = Pr::new(works_until_cancelled()).await;
        let bugs = Turns::default();
        let (say, mut heard) = tokio::sync::mpsc::unbounded_channel();

        let lens = async {
            let ended = pr.run_bugs(&bugs).await;
            say.send("lens ended").unwrap();
            ended
        };
        let explain = async {
            pr.agent_is_running().await;
            let ended = pr.ask(pr.request(), |_| say.send("spoke").unwrap()).await;
            say.send("explain ended").unwrap();
            ended
        };
        let stopping = async {
            assert_eq!(soon(heard.recv()).await, Some("spoke"));
            pr.explains.cancel(&pull_ref());
            assert_eq!(soon(heard.recv()).await, Some("explain ended"));
            bugs.cancel(&pull_ref());
        };
        let (lens, explain, ()) = tokio::join!(lens, explain, stopping);

        assert_eq!(lens, Ok(LensRun::Cancelled));
        assert_eq!(explain, Ok(RunEnd::Cancelled));
    }

    #[tokio::test]
    async fn opening_the_pr_stops_the_run_only_at_a_new_head() {
        let pr = Pr::new(works_until_cancelled()).await;
        let bugs = Turns::default();
        let opening = async {
            pr.agent_is_running().await;
            let same = pr.reopen(&bugs).await;
            // Had the open stopped it, its worktree would be free by now.
            let held = pr.worktrees.busy.lock().unwrap().len();
            bugs.cancel(&pull_ref());
            (same, held)
        };
        let (run, (same, held)) = tokio::join!(pr.run_bugs(&bugs), opening);
        same.expect("opens at the same head, with the agent in it");
        assert_eq!(held, 1, "the run went on");
        assert_eq!(run, Ok(LensRun::Cancelled));

        let pr = Pr::new(works_until_cancelled()).await;
        let bugs = Turns::default();
        let moving = async {
            pr.agent_is_running().await;
            pr.f.commit(&[("a.txt", "four\n")]);
            pr.f.sh_git(&["update-ref", "refs/pull/7/head", "pr"]);
            pr.reopen(&bugs).await
        };
        let (run, moved) = tokio::join!(pr.run_bugs(&bugs), moving);

        assert_eq!(run, Ok(LensRun::Cancelled));
        moved.expect("opens at the new head");
    }
}
