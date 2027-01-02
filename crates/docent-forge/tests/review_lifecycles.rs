//! Where the review of each PR opened in Docent stands, asked about by repo
//! and number, against a mock GitHub GraphQL API.
#![cfg(unix)]

mod common;

use common::{FakeGh, accounts_against, github_for};
use docent_forge::{Accounts, Forge, ManualMove, PullRef, ReviewLifecycles, ReviewStage};
use serde_json::{Map, Value, json};
use wiremock::matchers::{body_partial_json, body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use ReviewStage::{Moved, Open, Updated, Waiting};

const TOKEN: &str = "gho_secret_a";
const BEFORE: &str = "2026-11-10T08:00:00Z";
const ACTED_AT: &str = "2026-11-10T09:00:00Z";
const AFTER: &str = "2026-11-10T10:00:00Z";

fn pull(number: u64) -> PullRef {
    PullRef {
        host: "github.com".to_string(),
        owner: "octocat".to_string(),
        repo: "Hello-World".to_string(),
        number,
    }
}

/// A PR by mona at head `head` that nobody has touched, with `changes` on top.
fn node(head: &str, changes: Value) -> Value {
    let mut node = json!({
        "id": "PR_x",
        "headRefOid": head,
        "author": { "login": "mona" },
        "mine": { "nodes": [] },
        "reviews": { "nodes": [] },
        "comments": { "nodes": [] },
        "reviewRequests": { "nodes": [] },
    });
    let changes = changes.as_object().expect("an object").clone();
    node.as_object_mut().unwrap().extend(changes);
    node
}

/// Your review, on commit `commit`.
fn mine(commit: &str) -> Value {
    json!({ "nodes": [{ "submittedAt": ACTED_AT, "commit": { "oid": commit } }] })
}

fn comment(login: &str, at: &str) -> Value {
    json!({ "nodes": [{ "author": { "login": login }, "createdAt": at }] })
}

fn user(login: &str) -> Value {
    json!({ "__typename": "User", "login": login })
}

fn team(members: Value) -> Value {
    json!({ "__typename": "Team", "members": members })
}

fn requested(reviewer: Value) -> Value {
    json!({ "nodes": [{ "requestedReviewer": reviewer }] })
}

fn request_event(reviewer: Value, at: &str) -> Value {
    json!({ "nodes": [{ "createdAt": at, "requestedReviewer": reviewer }] })
}

/// GitHub answers about octocat/Hello-World with `nodes`, by PR number.
async fn answers(server: &MockServer, nodes: Vec<(u64, Value)>) {
    let pulls: Map<String, Value> = nodes
        .into_iter()
        .map(|(number, node)| (format!("p{number}"), node))
        .collect();
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_partial_json(json!({
            "variables": { "login": "octocat", "o0": "octocat", "n0": "Hello-World" }
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": { "r0": pulls } })))
        .mount(server)
        .await;
}

async fn connected(server: &MockServer) -> Accounts {
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", server)]);
    accounts.connect("github.com", &gh.cli()).await.unwrap();
    accounts
}

fn stages(found: &ReviewLifecycles) -> Vec<(u64, ReviewStage)> {
    found
        .pulls
        .iter()
        .map(|p| (p.pull.number, p.stage))
        .collect()
}

/// Asks about `nodes`' PRs, in order, with `moved` moved by hand at head `c`.
async fn stages_of(nodes: Vec<Value>, moved: &[u64]) -> Vec<(u64, ReviewStage)> {
    let api = github_for(TOKEN, "octocat").await;
    let pulls: Vec<PullRef> = (1..=nodes.len() as u64).map(pull).collect();
    answers(&api, (1..).zip(nodes).collect()).await;
    let moved: Vec<ManualMove> = moved
        .iter()
        .map(|&number| ManualMove {
            pull: pull(number),
            moved_at: ACTED_AT.to_string(),
            head_sha: "c".to_string(),
        })
        .collect();

    let found = connected(&api)
        .await
        .review_lifecycles(&pulls, &moved)
        .await;

    assert_eq!(found.failures, vec![]);
    stages(&found)
}

#[tokio::test]
async fn a_reviewed_pr_waits_until_its_author_pushes_or_speaks() {
    let found = stages_of(
        vec![
            node("c", json!({})),
            node("c", json!({ "mine": mine("c"), "comments": comment("mona", BEFORE) })),
            node("c", json!({ "mine": mine("c"), "comments": comment("hubot", AFTER) })),
            node("d", json!({ "mine": mine("c") })),
            node("c", json!({ "mine": mine("c"), "comments": comment("mona", AFTER) })),
            node("c", json!({
                "mine": mine("c"),
                // A reply in a thread, which GitHub files as a review.
                "reviews": { "nodes": [{ "author": { "login": "mona" }, "submittedAt": AFTER }] },
            })),
        ],
        &[],
    )
    .await;

    assert_eq!(
        found,
        vec![
            (1, Open),
            (2, Waiting),
            (3, Waiting),
            (4, Updated),
            (5, Updated),
            (6, Updated)
        ]
    );
}

#[tokio::test]
async fn a_fresh_request_to_you_or_your_team_brings_a_reviewed_pr_back_unmarked() {
    let reviewed = |requests: Value| {
        node(
            "c",
            json!({ "mine": mine("c"), "reviewRequests": requests }),
        )
    };
    let found = stages_of(
        vec![
            reviewed(requested(user("OctoCat"))),
            reviewed(requested(team(
                json!({ "nodes": [{ "login": "octocat" }] }),
            ))),
            reviewed(requested(user("hubot"))),
            // `query` also matches names and longer logins.
            reviewed(requested(team(
                json!({ "nodes": [{ "login": "octocat-2" }] }),
            ))),
            // Members the token can't read, and a reviewer that is gone.
            reviewed(requested(team(Value::Null))),
            reviewed(requested(Value::Null)),
        ],
        &[],
    )
    .await;

    assert_eq!(
        found,
        vec![
            (1, Open),
            (2, Open),
            (3, Waiting),
            (4, Waiting),
            (5, Waiting),
            (6, Waiting)
        ]
    );
}

#[tokio::test]
async fn your_own_pr_never_waits_because_of_a_review_and_says_it_is_yours() {
    let api = github_for(TOKEN, "octocat").await;
    let yours = json!({ "author": { "login": "octocat" }, "mine": mine("c") });
    answers(&api, vec![(1, node("c", yours)), (2, node("d", json!({})))]).await;

    let found = connected(&api)
        .await
        .review_lifecycles(&[pull(1), pull(2)], &[])
        .await;

    assert_eq!(stages(&found), vec![(1, Open), (2, Open)]);
    let rest: Vec<(bool, &str)> = found
        .pulls
        .iter()
        .map(|p| (p.yours, p.head_sha.as_str()))
        .collect();
    assert_eq!(rest, vec![(true, "c"), (false, "d")]);
}

#[tokio::test]
async fn a_moved_pr_waits_until_its_author_acts_or_a_review_is_requested_again() {
    let events = |reviewer: Value, at: &str| {
        json!({
            // A request made before the move is what the move set aside.
            "reviewRequests": requested(reviewer.clone()),
            "timelineItems": request_event(reviewer, at),
        })
    };
    let found = stages_of(
        vec![
            node("c", events(user("octocat"), BEFORE)),
            node("c", events(user("octocat"), AFTER)),
            node(
                "c",
                events(team(json!({ "nodes": [{ "login": "octocat" }] })), AFTER),
            ),
            node("c", events(user("hubot"), AFTER)),
            node("d", json!({})),
            node("c", json!({ "comments": comment("mona", AFTER) })),
            // It waits because of your review, so there's no move to undo.
            node("c", json!({ "mine": mine("c") })),
        ],
        &[1, 2, 3, 4, 5, 6, 7],
    )
    .await;

    assert_eq!(
        found,
        vec![
            (1, Moved),
            (2, Updated),
            (3, Updated),
            (4, Moved),
            (5, Updated),
            (6, Updated),
            (7, Waiting)
        ]
    );
}

#[tokio::test]
async fn a_move_is_matched_to_its_pr_whatever_the_case_of_its_names() {
    let api = github_for(TOKEN, "octocat").await;
    answers(&api, vec![(1, node("c", json!({})))]).await;
    let moved = ManualMove {
        pull: PullRef {
            owner: "OctoCat".into(),
            repo: "hello-world".into(),
            ..pull(1)
        },
        moved_at: ACTED_AT.into(),
        head_sha: "c".into(),
    };

    let found = connected(&api)
        .await
        .review_lifecycles(&[pull(1)], &[moved])
        .await;

    assert_eq!(stages(&found), vec![(1, Moved)]);
}

#[tokio::test]
async fn nothing_is_searched_and_many_prs_go_in_batches() {
    let api = github_for(TOKEN, "octocat").await;
    for (first, rest) in [(1, 2..=40), (41, 42..=50)] {
        let nodes = std::iter::once(first)
            .chain(rest)
            .map(|n| (n, node("c", json!({}))));
        let pulls: Map<String, Value> = nodes.map(|(n, node)| (format!("p{n}"), node)).collect();
        Mock::given(method("POST"))
            .and(path("/graphql"))
            .and(body_string_contains(format!("p{first}: pullRequest")))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "data": { "r0": pulls } })),
            )
            .expect(1)
            .mount(&api)
            .await;
    }
    let pulls: Vec<PullRef> = (1..=50).map(pull).collect();

    let found = connected(&api).await.review_lifecycles(&pulls, &[]).await;

    assert_eq!(found.pulls.len(), 50);
    let asked = api.received_requests().await.unwrap();
    assert!(
        asked
            .iter()
            .all(|request| !request.url.path().contains("search"))
    );
}

#[tokio::test]
async fn a_failing_host_is_named_and_does_not_hide_the_others() {
    let (good, bad) = (
        github_for(TOKEN, "octocat").await,
        github_for(TOKEN, "octocat").await,
    );
    answers(&good, vec![(1, node("c", json!({})))]).await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&bad)
        .await;
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN), ("ghe.corp.test", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", &good), ("ghe.corp.test", &bad)]);
    for host in ["github.com", "ghe.corp.test"] {
        accounts.connect(host, &gh.cli()).await.unwrap();
    }
    let elsewhere = PullRef {
        host: "ghe.corp.test".into(),
        ..pull(1)
    };

    let found = accounts.review_lifecycles(&[elsewhere, pull(1)], &[]).await;

    assert_eq!(found.pulls.len(), 1);
    assert_eq!(found.pulls[0].pull, pull(1));
    let failed: Vec<&str> = found.failures.iter().map(|f| f.host.as_str()).collect();
    assert_eq!(failed, vec!["ghe.corp.test"]);
}

#[tokio::test]
async fn a_pr_github_cannot_find_is_left_out() {
    let api = github_for(TOKEN, "octocat").await;
    answers(&api, vec![(1, Value::Null), (2, node("c", json!({})))]).await;

    let found = connected(&api)
        .await
        .review_lifecycles(&[pull(1), pull(2)], &[])
        .await;

    assert_eq!(stages(&found), vec![(2, Open)]);
}
