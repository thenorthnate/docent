//! Keeping Explain's answers (PLAN §5.5), through the store's public API.

use docent_store::{
    AnswerScope, EnvVar, ExplainAnswer, LineChange, NewAgentProfile, NewRepo, ProfileId, RepoId,
    Side, Store,
};

fn profile(name: &str) -> NewAgentProfile {
    NewAgentProfile {
        name: name.into(),
        command: "claude-agent-acp".into(),
        args: vec![],
        env: vec![],
    }
}

/// PR 7 of a watched repo, with a worktree on record, and a profile.
async fn open_pr(store: &Store) -> (RepoId, ProfileId) {
    let account = store.upsert_account("github.com", "octocat").await.unwrap();
    let repo = NewRepo {
        owner: "octocat".into(),
        name: "Hello-World".into(),
        default_branch: "main".into(),
    };
    let repo = store.watch_repo(account, &repo).await.unwrap().id;
    record(store, repo, 7).await;
    let profile = store.create_agent_profile(&profile("Claude")).await;
    (repo, profile.unwrap())
}

async fn record(store: &Store, repo: RepoId, number: u64) {
    let recorded = store.record_worktree(repo, number, "/code/x", "origin");
    recorded.await.unwrap();
}

fn scope(repo: RepoId, profile: ProfileId) -> AnswerScope<'static> {
    AnswerScope {
        repo,
        number: 7,
        base_sha: "b1",
        head_sha: "h1",
        profile,
        prompt: "Say why.",
    }
}

/// An answer about new line 5.
fn answer(question: &str, answer: &str) -> ExplainAnswer {
    ExplainAnswer {
        path: "src/a.rs".into(),
        hunk: LineChange {
            old_start: 4,
            old_lines: 0,
            new_start: 5,
            new_lines: 2,
        },
        line: Some((Side::Right, 5)),
        question: question.into(),
        answer: answer.into(),
    }
}

async fn keep(store: &Store, scope: &AnswerScope<'_>, answer: ExplainAnswer) {
    let ran = profile("Claude");
    let kept = store.keep_answer(scope, &ran, &answer).await;
    kept.expect("keeps");
}

#[tokio::test]
async fn answers_survive_reopening_the_file_oldest_first() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("docent.sqlite");
    let store = Store::open(&path).await.unwrap();
    let (repo, profile) = open_pr(&store).await;
    let whole_hunk = ExplainAnswer {
        line: None,
        ..answer("", "It adds two lines.")
    };
    let kept = [answer("Why?", "Because."), whole_hunk];
    for answer in &kept {
        keep(&store, &scope(repo, profile), answer.clone()).await;
    }
    store.close().await;

    let store = Store::open(&path).await.unwrap();

    assert_eq!(store.answers(&scope(repo, profile)).await.unwrap(), kept);
}

#[tokio::test]
async fn another_head_base_prompt_profile_or_pr_has_no_answer() {
    let store = Store::open_in_memory().await.unwrap();
    let (repo, claude) = open_pr(&store).await;
    let kiro = store.create_agent_profile(&profile("Kiro")).await.unwrap();
    let asked = scope(repo, claude);
    keep(&store, &asked, answer("Why?", "Because.")).await;

    let others = [
        AnswerScope {
            head_sha: "h2",
            ..asked
        },
        AnswerScope {
            base_sha: "b2",
            ..asked
        },
        AnswerScope {
            prompt: "Say what.",
            ..asked
        },
        AnswerScope {
            profile: kiro,
            ..asked
        },
        AnswerScope { number: 8, ..asked },
    ];
    for other in others {
        assert_eq!(store.answers(&other).await.unwrap(), [], "{other:?}");
    }
    assert_eq!(store.answers(&asked).await.unwrap().len(), 1);
}

#[tokio::test]
async fn asking_again_replaces_that_answer_where_it_was() {
    let store = Store::open_in_memory().await.unwrap();
    let (repo, profile) = open_pr(&store).await;
    let scope = scope(repo, profile);
    let other_line = ExplainAnswer {
        line: Some((Side::Left, 5)),
        ..answer("Why?", "The old line.")
    };
    let hunk = |old_start| ExplainAnswer {
        line: None,
        hunk: LineChange {
            old_start,
            ..answer("", "").hunk
        },
        ..answer("Why?", "A hunk.")
    };
    let first = [
        answer("Why?", "First."),
        answer("How?", "So."),
        other_line,
        hunk(4),
        hunk(9),
    ];
    for answer in &first {
        keep(&store, &scope, answer.clone()).await;
    }

    // Ignoring whitespace can give the same line another hunk.
    let again = ExplainAnswer {
        hunk: LineChange {
            new_lines: 1,
            ..first[0].hunk
        },
        ..answer("Why?", "Second.")
    };
    keep(&store, &scope, again.clone()).await;

    let mut expected = first.to_vec();
    expected[0] = again;
    assert_eq!(store.answers(&scope).await.unwrap(), expected);
}

#[tokio::test]
async fn a_prs_answers_go_with_its_worktree_record() {
    let store = Store::open_in_memory().await.unwrap();
    let (repo, profile) = open_pr(&store).await;
    record(&store, repo, 8).await;
    let seven = scope(repo, profile);
    let eight = AnswerScope { number: 8, ..seven };
    for scope in [&seven, &eight] {
        keep(&store, scope, answer("Why?", "Because.")).await;
    }

    store.forget_worktree(repo, 7).await.unwrap();
    // An agent that finishes just after: nothing would remove this later.
    keep(&store, &seven, answer("Why?", "Late.")).await;

    assert_eq!(store.answers(&seven).await.unwrap(), []);
    assert_eq!(store.answers(&eight).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_profile_that_starts_another_agent_loses_its_answers() {
    let changes: [fn(&mut NewAgentProfile); 3] = [
        |p| p.command = "kiro-cli".into(),
        |p| p.args = vec!["acp".into()],
        |p| {
            p.env = vec![EnvVar {
                name: "ANTHROPIC_MODEL".into(),
                value: "haiku".into(),
            }]
        },
    ];
    for change in changes {
        let store = Store::open_in_memory().await.unwrap();
        let (repo, id) = open_pr(&store).await;
        let scope = scope(repo, id);
        keep(&store, &scope, answer("Why?", "Because.")).await;

        // Only its name: the same agent.
        let mut edited = profile("Claude at work");
        store.update_agent_profile(id, &edited).await.unwrap();
        assert_eq!(store.answers(&scope).await.unwrap().len(), 1);

        change(&mut edited);
        store.update_agent_profile(id, &edited).await.unwrap();
        assert_eq!(store.answers(&scope).await.unwrap(), []);
        // The old agent finishes just after.
        keep(&store, &scope, answer("Why?", "Late.")).await;
        assert_eq!(store.answers(&scope).await.unwrap(), []);
    }
}

/// A new profile can get a deleted one's id.
#[tokio::test]
async fn a_deleted_profiles_answers_go_with_it() {
    let store = Store::open_in_memory().await.unwrap();
    let (repo, id) = open_pr(&store).await;
    keep(&store, &scope(repo, id), answer("Why?", "Because.")).await;

    store.delete_agent_profile(id).await.unwrap();
    let next = store.create_agent_profile(&profile("Kiro")).await.unwrap();

    assert_eq!(next, id);
    assert_eq!(store.answers(&scope(repo, next)).await.unwrap(), []);
}
