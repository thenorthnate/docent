//! Submitting a PR's pending comments as one review, against a mock GitHub
//! API: a query for the PR's ID, then one `addPullRequestReview` mutation.
#![cfg(unix)]

mod common;

use common::{FakeGh, accounts_against, github_for};
use docent_forge::github::RepoName;
use docent_forge::{
    Accounts, CommentPlace, DiffSide, Forge, NewReview, NewReviewComment, RepoError, ReviewEvent,
};
use wiremock::matchers::{body_partial_json, body_string_contains, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "gho_secret_a";
const HEAD: &str = "6dcb09b5b57875f334f61aebed695e2e4193db5e";
const PR_ID: &str = "PR_kwDOAJy2Ks5Rx9y_";

fn ok(body: serde_json::Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body.to_string(), "application/json")
}

/// The PR's ID query for octocat/Hello-World#1347 answers with `response`.
async fn pull_answers(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(body_partial_json(serde_json::json!({
            "variables": { "owner": "octocat", "name": "Hello-World", "number": 1347 }
        })))
        .and(body_string_contains("pullRequest(number"))
        .respond_with(response)
        .mount(server)
        .await;
}

/// The PR exists and you have `pending` reviews on it already.
fn pull(pending: u64) -> ResponseTemplate {
    ok(
        serde_json::json!({ "data": { "repository": { "pullRequest": {
        "id": PR_ID, "reviews": { "totalCount": pending },
    } } } }),
    )
}

/// The mutation answers with `response`, whatever its input.
async fn mutation_answers(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .and(body_string_contains("addPullRequestReview"))
        .respond_with(response)
        .mount(server)
        .await;
}

fn accepted() -> ResponseTemplate {
    ok(serde_json::json!({ "data": { "addPullRequestReview": {
        "pullRequestReview": { "id": "PRR_1" },
    } } }))
}

async fn connected(server: &MockServer) -> Accounts {
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", server)]);
    accounts.connect("github.com", &gh.cli()).await.unwrap();
    accounts
}

fn comment(path: &str, body: &str, place: CommentPlace) -> NewReviewComment {
    NewReviewComment {
        path: path.to_string(),
        body: body.to_string(),
        place,
    }
}

fn review(event: ReviewEvent, body: Option<&str>, comments: Vec<NewReviewComment>) -> NewReview {
    NewReview {
        commit_sha: HEAD.to_string(),
        event,
        body: body.map(str::to_string),
        comments,
    }
}

async fn submit(server: &MockServer, review: &NewReview) -> Result<(), RepoError> {
    let hello_world = RepoName::parse("octocat/Hello-World").unwrap();
    connected(server)
        .await
        .submit_review("github.com", &hello_world, 1347, review)
        .await
}

/// The `input` of every mutation the server received.
async fn mutations_sent(server: &MockServer) -> Vec<serde_json::Value> {
    server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == "/graphql")
        .map(|request| serde_json::from_slice::<serde_json::Value>(&request.body).unwrap())
        .filter(|body| {
            body["query"]
                .as_str()
                .unwrap()
                .contains("addPullRequestReview")
        })
        .map(|body| body["variables"]["input"].clone())
        .collect()
}

#[tokio::test]
async fn every_comment_goes_out_in_one_review() {
    let api = github_for(TOKEN, "octocat").await;
    pull_answers(&api, pull(0)).await;
    mutation_answers(&api, accepted()).await;
    let comments = vec![
        comment(
            "src/greet.rs",
            "Rename this.",
            CommentPlace::Lines {
                side: DiffSide::Right,
                start: 4,
                end: 4,
            },
        ),
        comment(
            "src/old.rs",
            "Why remove these?",
            CommentPlace::Lines {
                side: DiffSide::Left,
                start: 2,
                end: 5,
            },
        ),
        comment("README.md", "Whole file looks good.", CommentPlace::File),
    ];

    submit(
        &api,
        &review(ReviewEvent::RequestChanges, Some("A few things."), comments),
    )
    .await
    .expect("submits");

    assert_eq!(
        mutations_sent(&api).await,
        vec![serde_json::json!({
            "pullRequestId": PR_ID,
            "commitOID": HEAD,
            "event": "REQUEST_CHANGES",
            "body": "A few things.",
            "threads": [
                { "path": "src/greet.rs", "body": "Rename this.", "side": "RIGHT", "line": 4 },
                { "path": "src/old.rs", "body": "Why remove these?", "side": "LEFT", "line": 5,
                  "startSide": "LEFT", "startLine": 2 },
                { "path": "README.md", "body": "Whole file looks good.", "subjectType": "FILE" },
            ],
        })]
    );
}

#[tokio::test]
async fn each_event_is_sent_as_github_names_it_and_no_summary_is_left_out() {
    for (event, name) in [
        (ReviewEvent::Comment, "COMMENT"),
        (ReviewEvent::Approve, "APPROVE"),
        (ReviewEvent::RequestChanges, "REQUEST_CHANGES"),
    ] {
        let api = github_for(TOKEN, "octocat").await;
        pull_answers(&api, pull(0)).await;
        mutation_answers(&api, accepted()).await;

        submit(&api, &review(event, None, vec![])).await.unwrap();

        let sent = mutations_sent(&api).await;
        assert_eq!(sent[0]["event"], name);
        assert_eq!(sent[0].get("body"), None, "{name}");
    }
}

#[tokio::test]
async fn a_pending_review_on_the_web_is_refused_before_sending_anything() {
    let api = github_for(TOKEN, "octocat").await;
    pull_answers(&api, pull(1)).await;
    mutation_answers(&api, accepted()).await;

    let err = submit(&api, &review(ReviewEvent::Comment, Some("Hi."), vec![]))
        .await
        .unwrap_err();

    assert_eq!(err.kind(), "pending_review");
    assert!(
        err.to_string().contains("github.com"),
        "says where to finish it: {err}"
    );
    assert_eq!(mutations_sent(&api).await, Vec::<serde_json::Value>::new());
}

/// One started on the web between the check and the mutation.
#[tokio::test]
async fn githubs_pending_review_error_is_the_same_clear_error() {
    let api = github_for(TOKEN, "octocat").await;
    pull_answers(&api, pull(0)).await;
    mutation_answers(
        &api,
        ok(serde_json::json!({
            "data": { "addPullRequestReview": null },
            "errors": [{ "type": "UNPROCESSABLE",
                         "message": "User can only have one pending review per pull request" }],
        })),
    )
    .await;

    let err = submit(&api, &review(ReviewEvent::Comment, Some("Hi."), vec![]))
        .await
        .unwrap_err();

    assert_eq!(err.kind(), "pending_review");
}

#[tokio::test]
async fn any_other_rejection_is_an_error_without_githubs_message() {
    let api = github_for(TOKEN, "octocat").await;
    pull_answers(&api, pull(0)).await;
    mutation_answers(
        &api,
        ok(serde_json::json!({
            "data": { "addPullRequestReview": null },
            "errors": [{ "message": "<script>alert(1)</script>" }],
        })),
    )
    .await;

    let err = submit(&api, &review(ReviewEvent::Approve, None, vec![]))
        .await
        .unwrap_err();

    assert_eq!(err.kind(), "review_rejected");
    assert!(!err.to_string().contains("script"), "{err}");
}

#[tokio::test]
async fn a_pr_github_does_not_show_is_not_found() {
    let api = github_for(TOKEN, "octocat").await;
    pull_answers(
        &api,
        ok(serde_json::json!({ "data": { "repository": { "pullRequest": null } } })),
    )
    .await;

    let err = submit(&api, &review(ReviewEvent::Comment, Some("Hi."), vec![]))
        .await
        .unwrap_err();

    assert_eq!(err.kind(), "pull_not_found");
    assert_eq!(mutations_sent(&api).await, Vec::<serde_json::Value>::new());
}

#[tokio::test]
async fn a_rejected_token_says_so() {
    let api = github_for(TOKEN, "octocat").await;
    let accounts = connected(&api).await;
    api.reset().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&api)
        .await;
    let hello_world = RepoName::parse("octocat/Hello-World").unwrap();

    let err = accounts
        .submit_review(
            "github.com",
            &hello_world,
            1347,
            &review(ReviewEvent::Comment, Some("Hi."), vec![]),
        )
        .await
        .unwrap_err();

    assert_eq!(err.kind(), "token_rejected");
}

#[tokio::test]
async fn a_host_that_is_not_connected_is_not_asked() {
    let api = github_for(TOKEN, "octocat").await;
    pull_answers(&api, pull(0)).await;
    mutation_answers(&api, accepted()).await;
    let accounts = accounts_against(vec![("github.com", &api)]);
    let hello_world = RepoName::parse("octocat/Hello-World").unwrap();

    let err = accounts
        .submit_review(
            "github.com",
            &hello_world,
            1347,
            &review(ReviewEvent::Comment, Some("Hi."), vec![]),
        )
        .await
        .unwrap_err();

    assert_eq!(err, RepoError::NotConnected("github.com".to_string()));
    let requests = api.received_requests().await.unwrap_or_default();
    assert!(!requests.iter().any(|r| r.url.path() == "/graphql"));
}
