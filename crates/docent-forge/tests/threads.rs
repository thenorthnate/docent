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
            threads: vec![
                ReviewThread {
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
