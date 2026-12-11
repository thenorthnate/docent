//! Replying to a review thread: one REST call against a mock GitHub API,
//! which posts the reply right away rather than into a pending review.
#![cfg(unix)]

mod common;

use common::{FakeGh, accounts_against, github_for};
use docent_forge::github::RepoName;
use docent_forge::{Accounts, Forge, RepoError, ThreadComment};
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "gho_secret_a";
const REPLIES_PATH: &str = "/repos/octocat/Hello-World/pulls/1347/comments/2500000001/replies";

fn hello_world() -> RepoName {
    RepoName::parse("octocat/Hello-World").unwrap()
}

async fn connected(server: &MockServer) -> Accounts {
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", server)]);
    accounts.connect("github.com", &gh.cli()).await.unwrap();
    accounts
}

/// `POST` of `{ "body": "Done." }` to the replies of comment 2500000001 on
/// octocat/Hello-World#1347, with the token, answers with `response`.
async fn reply_answer(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(REPLIES_PATH))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(body_json(serde_json::json!({ "body": "Done." })))
        .respond_with(response)
        .mount(server)
        .await;
}

async fn reply(server: &MockServer) -> Result<ThreadComment, RepoError> {
    connected(server)
        .await
        .reply_to_thread("github.com", &hello_world(), 1347, 2_500_000_001, "Done.")
        .await
}

#[tokio::test]
async fn a_reply_is_posted_and_comes_back_as_a_comment() {
    let api = github_for(TOKEN, "octocat").await;
    let posted = serde_json::json!({
        "id": 2_500_000_002_u64, "user": { "login": "octocat" }, "body": "Done.",
        "created_at": "2026-12-08T09:00:00Z",
    });
    reply_answer(&api, ResponseTemplate::new(201).set_body_json(posted)).await;

    let comment = reply(&api).await.unwrap();

    assert_eq!(
        comment,
        ThreadComment {
            author: "octocat".to_string(),
            body: "Done.".to_string(),
            at: "2026-12-08T09:00:00Z".to_string(),
        }
    );
}

#[tokio::test]
async fn a_comment_github_does_not_show_on_this_pr_is_not_found() {
    let api = github_for(TOKEN, "octocat").await;
    reply_answer(&api, ResponseTemplate::new(404)).await;

    let err = reply(&api).await.unwrap_err();

    assert_eq!(err.kind(), "pull_not_found");
}

#[tokio::test]
async fn a_refused_reply_is_an_error_without_githubs_message() {
    let api = github_for(TOKEN, "octocat").await;
    let refusal = serde_json::json!({ "message": "<script>alert(1)</script>" });
    reply_answer(&api, ResponseTemplate::new(422).set_body_json(refusal)).await;

    let err = reply(&api).await.unwrap_err();

    assert_eq!(err.kind(), "http_status");
    assert!(!err.to_string().contains("script"), "{err}");
}

#[tokio::test]
async fn a_host_that_is_not_connected_is_not_asked() {
    let api = github_for(TOKEN, "octocat").await;
    reply_answer(&api, ResponseTemplate::new(201)).await;
    let accounts = accounts_against(vec![("github.com", &api)]);

    let err = accounts
        .reply_to_thread("github.com", &hello_world(), 1347, 2_500_000_001, "Done.")
        .await
        .unwrap_err();

    assert_eq!(err, RepoError::NotConnected("github.com".to_string()));
    let requests = api.received_requests().await.unwrap_or_default();
    assert!(!requests.iter().any(|r| r.url.path() == REPLIES_PATH));
}
