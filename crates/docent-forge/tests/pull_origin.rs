//! Whether a PR's branch is in the repo itself or in a fork, fetched with one
//! GraphQL query against a mock GitHub API. Trust rests on it (PLAN §5.6), so
//! anything short of a clear answer must not read as the repo itself.
#![cfg(unix)]

mod common;

use common::{FakeGh, accounts_against, github_for};
use docent_forge::github::RepoName;
use docent_forge::{Forge, HeadRepo, PullOrigin, RepoError};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, body_string_contains, header, method, path};
use wiremock::{Mock, ResponseTemplate};

const TOKEN: &str = "gho_secret_a";
const ORIGIN_JSON: &str = include_str!("fixtures/github-graphql-pull-origin.json");

/// What Docent makes of octocat/Hello-World#1347 when GitHub answers `response`.
async fn origin(response: ResponseTemplate) -> Result<PullOrigin, RepoError> {
    let api = github_for(TOKEN, "octocat").await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(body_partial_json(json!({
            "variables": { "owner": "octocat", "name": "Hello-World", "number": 1347 }
        })))
        // Without these in the query, GitHub wouldn't send them.
        .and(body_string_contains("isCrossRepository"))
        .and(body_string_contains("baseRepository"))
        .and(body_string_contains("headRepository"))
        .and(body_string_contains("headRefName"))
        .respond_with(response)
        .mount(&api)
        .await;
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", &api)]);
    accounts.connect("github.com", &gh.cli()).await.unwrap();
    let repo = RepoName::parse("octocat/Hello-World").unwrap();
    accounts.pull_origin("github.com", &repo, 1347).await
}

/// GitHub's ID for octocat/Hello-World, as in the fixture.
const REPO_ID: &str = "MDEwOlJlcG9zaXRvcnkxMjk2MjY5";

fn from(head_repo: HeadRepo) -> Result<PullOrigin, RepoError> {
    Ok(PullOrigin {
        repo_id: REPO_ID.to_string(),
        head_repo,
        branch: "fix-typo".to_string(),
    })
}

/// GitHub's answer with `pull` as the PR, in octocat/Hello-World and from
/// branch `fix-typo` unless it says otherwise.
fn answer(pull: &Value) -> ResponseTemplate {
    let mut pull = pull.clone();
    if let Some(fields) = pull.as_object_mut() {
        fields
            .entry("baseRepository")
            .or_insert(json!({ "id": REPO_ID }));
        fields.entry("headRefName").or_insert(json!("fix-typo"));
    }
    let body = json!({ "data": { "repository": { "pullRequest": pull } } });
    ResponseTemplate::new(200).set_body_json(body)
}

#[tokio::test]
async fn a_branch_in_the_repo_itself_is_the_same_repo() {
    let body = ResponseTemplate::new(200).set_body_raw(ORIGIN_JSON, "application/json");

    assert_eq!(origin(body).await, from(HeadRepo::Same));
}

#[tokio::test]
async fn a_branch_in_another_repo_is_a_fork() {
    let pull = json!({ "isCrossRepository": true, "headRepository": { "id": "R_fork" } });

    assert_eq!(origin(answer(&pull)).await, from(HeadRepo::Fork));
}

/// Denial: never read as the repo itself.
#[tokio::test]
async fn a_head_repo_that_is_deleted_or_unclear_is_unknown() {
    let head = json!({ "id": REPO_ID });
    for pull in [
        json!({ "isCrossRepository": true, "headRepository": null }),
        json!({ "isCrossRepository": false, "headRepository": null }),
        json!({ "isCrossRepository": false }),
        json!({ "isCrossRepository": null, "headRepository": head }),
        json!({ "headRepository": head }),
        json!({}),
        // It claims to be the repo itself, but the IDs differ.
        json!({ "isCrossRepository": false, "headRepository": { "id": "R_other" } }),
    ] {
        assert_eq!(
            origin(answer(&pull)).await,
            from(HeadRepo::Unknown),
            "{pull}"
        );
    }
}

#[tokio::test]
async fn a_pr_github_does_not_show_is_not_found() {
    let err = origin(answer(&Value::Null)).await.unwrap_err();

    assert_eq!(err.kind(), "pull_not_found");
}

/// Denial: without the repo's ID, trust can't be matched to it.
#[tokio::test]
async fn an_answer_without_the_repos_id_is_an_error() {
    let pull = json!({
        "baseRepository": null, "isCrossRepository": false, "headRepository": { "id": REPO_ID }
    });

    assert!(origin(answer(&pull)).await.is_err());
}

/// Denial: without the branch's name, trust in a branch can't be matched to it.
#[tokio::test]
async fn an_answer_without_the_branchs_name_is_an_error() {
    let head = json!({ "id": REPO_ID });
    let pull = json!({ "isCrossRepository": false, "headRepository": head, "headRefName": null });

    assert!(origin(answer(&pull)).await.is_err());
}
