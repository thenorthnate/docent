//! Whether a PR's branch is in the repo itself or in a fork, fetched with one
//! GraphQL query against a mock GitHub API. Trust rests on it (PLAN §5.6), so
//! anything short of a clear answer must not read as the repo itself.
#![cfg(unix)]

mod common;

use common::{FakeGh, accounts_against, github_for};
use docent_forge::github::RepoName;
use docent_forge::{Forge, HeadRepo, RepoError};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, body_string_contains, header, method, path};
use wiremock::{Mock, ResponseTemplate};

const TOKEN: &str = "gho_secret_a";
const HEAD_REPO_JSON: &str = include_str!("fixtures/github-graphql-head-repo.json");

/// What Docent makes of octocat/Hello-World#1347 when GitHub answers `response`.
async fn head_repo(response: ResponseTemplate) -> Result<HeadRepo, RepoError> {
    let api = github_for(TOKEN, "octocat").await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(body_partial_json(json!({
            "variables": { "owner": "octocat", "name": "Hello-World", "number": 1347 }
        })))
        // Without these in the query, GitHub wouldn't send them.
        .and(body_string_contains("isCrossRepository"))
        .and(body_string_contains("headRepository"))
        .respond_with(response)
        .mount(&api)
        .await;
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", &api)]);
    accounts.connect("github.com", &gh.cli()).await.unwrap();
    let repo = RepoName::parse("octocat/Hello-World").unwrap();
    accounts.head_repo("github.com", &repo, 1347).await
}

/// The fixture with `pull` in place of its PR.
fn answer(pull: &Value) -> ResponseTemplate {
    let mut body: Value = serde_json::from_str(HEAD_REPO_JSON).unwrap();
    body["data"]["repository"]["pullRequest"] = pull.clone();
    ResponseTemplate::new(200).set_body_json(body)
}

#[tokio::test]
async fn a_branch_in_the_repo_itself_is_the_same_repo() {
    let body = ResponseTemplate::new(200).set_body_raw(HEAD_REPO_JSON, "application/json");

    assert_eq!(head_repo(body).await, Ok(HeadRepo::Same));
}

#[tokio::test]
async fn a_branch_in_another_repo_is_a_fork() {
    let pull = json!({ "isCrossRepository": true, "headRepository": { "id": "R_fork" } });

    assert_eq!(head_repo(answer(&pull)).await, Ok(HeadRepo::Fork));
}

/// Denial: never read as the repo itself.
#[tokio::test]
async fn a_head_repo_that_is_deleted_or_unclear_is_unknown() {
    let head = json!({ "id": "R_head" });
    for pull in [
        json!({ "isCrossRepository": true, "headRepository": null }),
        json!({ "isCrossRepository": false, "headRepository": null }),
        json!({ "isCrossRepository": false }),
        json!({ "isCrossRepository": null, "headRepository": head }),
        json!({ "headRepository": head }),
        json!({}),
    ] {
        assert_eq!(
            head_repo(answer(&pull)).await,
            Ok(HeadRepo::Unknown),
            "{pull}"
        );
    }
}

#[tokio::test]
async fn a_pr_github_does_not_show_is_not_found() {
    let err = head_repo(answer(&Value::Null)).await.unwrap_err();

    assert_eq!(err.kind(), "pull_not_found");
}
