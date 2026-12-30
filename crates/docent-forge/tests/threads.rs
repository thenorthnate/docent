//! A PR's review threads, for showing them in the diff, fetched with one
//! GraphQL query against a mock GitHub API.
#![cfg(unix)]

mod common;

use common::{FakeGh, accounts_against, github_for};
use docent_forge::github::RepoName;
use docent_forge::{
    Accounts, DiffSide, Forge, PullThreads, RepoError, ReviewThread, ThreadComment, ThreadSubject,
};
use wiremock::matchers::{body_partial_json, body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "gho_secret_a";
const THREADS_JSON: &str = include_str!("fixtures/github-graphql-review-threads.json");

/// `POST graphql_path` for octocat/Hello-World#1347 answers with `response`.
async fn threads_answer(server: &MockServer, graphql_path: &str, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(graphql_path))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(body_partial_json(serde_json::json!({
            "variables": { "owner": "octocat", "name": "Hello-World", "number": 1347 }
        })))
        .and(body_string_contains("reviewThreads"))
        .respond_with(response)
        .mount(server)
        .await;
}

fn ok(body: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.to_string(), "application/json")
}

fn hello_world() -> RepoName {
    RepoName::parse("octocat/Hello-World").unwrap()
}

async fn connected(server: &MockServer) -> Accounts {
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", server)]);
    accounts.connect("github.com", &gh.cli()).await.unwrap();
    accounts
}

async fn threads(server: &MockServer) -> Result<PullThreads, RepoError> {
    connected(server)
        .await
        .review_threads("github.com", &hello_world(), 1347)
        .await
}

fn comment(author: &str, body: &str, at: &str) -> ThreadComment {
    ThreadComment {
        author: author.to_string(),
        body: body.to_string(),
        at: at.to_string(),
    }
}

#[tokio::test]
async fn threads_carry_their_place_state_and_comments() {
    let api = github_for(TOKEN, "octocat").await;
    threads_answer(&api, "/graphql", ok(THREADS_JSON)).await;

    let found = threads(&api).await.unwrap();

    let hunk = "@@ -8,3 +8,5 @@\n fn a() {}\n+fn b() {}\n+fn greet() {}";
    assert_eq!(
        found,
        PullThreads {
            // The commit GitHub counts the lines at.
            head_sha: "6dcb09b5b57875f334f61aebed695e2e4193db5e".to_string(),
            threads: vec![
                ReviewThread {
                    // Past `i32`, as github.com's comment IDs now are.
                    reply_to: Some(2_500_000_001),
                    path: "src/greet.rs".to_string(),
                    side: DiffSide::Right,
                    line: Some(12),
                    start_line: Some(10),
                    original_line: Some(11),
                    subject: ThreadSubject::Line,
                    resolved: false,
                    diff_hunk: hunk.to_string(),
                    comments: vec![
                        comment("octocat", "Should this be **pub**?", "2026-11-11T09:00:00Z"),
                        // A deleted account is `ghost`, as GitHub shows it.
                        comment("ghost", "Yes.", "2026-11-11T10:00:00Z"),
                    ],
                },
                // Outdated: GitHub no longer places it on a line.
                ReviewThread {
                    reply_to: Some(1001),
                    path: "src/old.rs".to_string(),
                    side: DiffSide::Left,
                    line: None,
                    start_line: None,
                    original_line: Some(4),
                    subject: ThreadSubject::Line,
                    resolved: true,
                    diff_hunk: "@@ -1,4 +1,3 @@\n a\n b\n-c\n d".to_string(),
                    comments: vec![comment("mona", "Gone now.", "2026-11-12T09:00:00Z")],
                },
                ReviewThread {
                    reply_to: Some(3_000_000_003),
                    path: "README.md".to_string(),
                    side: DiffSide::Right,
                    line: None,
                    start_line: None,
                    original_line: None,
                    subject: ThreadSubject::File,
                    resolved: false,
                    diff_hunk: String::new(),
                    comments: vec![comment(
                        "hubot",
                        "Whole file looks good.",
                        "2026-11-12T10:00:00Z"
                    )],
                },
            ],
            truncated: false,
        }
    );
}

#[tokio::test]
async fn many_threads_are_marked_truncated_and_unreadable_ones_skipped() {
    let api = github_for(TOKEN, "octocat").await;
    let comment = serde_json::json!({
        "author": { "login": "mona" }, "body": "Hm.", "createdAt": "2026-11-12T09:00:00Z",
        "diffHunk": "@@ -1 +1 @@\n-a\n+b",
    });
    let body = serde_json::json!({ "data": { "repository": { "pullRequest": { "headRefOid": "a1", "reviewThreads": {
        "pageInfo": { "hasNextPage": true },
        "nodes": [
            // A side and subject GitHub might add later read as the head and a line.
            { "path": "a.rs", "diffSide": "MIDDLE", "line": 1, "startLine": null,
              "originalLine": 1, "subjectType": "SYMBOL", "isResolved": false,
              "comments": { "nodes": [comment] } },
            // No comments left to show.
            // A comment ID that isn't a number, which can't be replied under.
            { "path": "c.rs", "diffSide": "RIGHT", "line": 1, "startLine": null,
              "originalLine": 1, "subjectType": "LINE", "isResolved": false,
              "comments": { "nodes": [{ "fullDatabaseId": "not-a-number", "author": null,
                "body": "Hm.", "createdAt": "2026-11-12T09:00:00Z", "diffHunk": "" }] } },
            { "path": "b.rs", "diffSide": "RIGHT", "line": 1, "startLine": null,
              "originalLine": 1, "subjectType": "LINE", "isResolved": false,
              "comments": { "nodes": [] } },
            {},
        ],
    } } } } });
    threads_answer(&api, "/graphql", ok(&body.to_string())).await;

    let found = threads(&api).await.unwrap();

    assert!(found.truncated);
    let read: Vec<_> = found
        .threads
        .iter()
        .map(|thread| (thread.path.as_str(), thread.side, thread.subject))
        .collect();
    assert_eq!(
        read,
        vec![
            ("a.rs", DiffSide::Right, ThreadSubject::Line),
            ("c.rs", DiffSide::Right, ThreadSubject::Line),
        ]
    );
    // No comment ID, or one that isn't a number: nothing to reply under.
    let reply_to: Vec<_> = found.threads.iter().map(|t| t.reply_to).collect();
    assert_eq!(reply_to, vec![None, None]);
}

#[tokio::test]
async fn a_pr_github_does_not_show_is_not_found() {
    let api = github_for(TOKEN, "octocat").await;
    let body = serde_json::json!({ "data": { "repository": { "pullRequest": null } } });
    threads_answer(&api, "/graphql", ok(&body.to_string())).await;

    let err = threads(&api).await.unwrap_err();

    assert_eq!(err.kind(), "pull_not_found");
}

#[tokio::test]
async fn a_failed_query_is_an_error_without_githubs_message() {
    let api = github_for(TOKEN, "octocat").await;
    let body = r#"{ "data": null, "errors": [{ "message": "<script>alert(1)</script>" }] }"#;
    threads_answer(&api, "/graphql", ok(body)).await;

    let err = threads(&api).await.unwrap_err();

    assert_eq!(err.kind(), "unreachable");
    assert!(!err.to_string().contains("script"), "{err}");
}

#[tokio::test]
async fn a_host_that_is_not_connected_is_not_asked() {
    let api = github_for(TOKEN, "octocat").await;
    threads_answer(&api, "/graphql", ok(THREADS_JSON)).await;
    let accounts = accounts_against(vec![("github.com", &api)]);

    let err = accounts
        .review_threads("github.com", &hello_world(), 1347)
        .await
        .unwrap_err();

    assert_eq!(err, RepoError::NotConnected("github.com".to_string()));
    let requests = api.received_requests().await.unwrap_or_default();
    assert!(!requests.iter().any(|r| r.url.path() == "/graphql"));
}
