//! Posting one comment on its own: one REST call against a mock GitHub API,
//! whose answer is the thread it starts.
#![cfg(unix)]

mod common;

use common::{FakeGh, accounts_against, github_for};
use docent_forge::github::RepoName;
use docent_forge::{
    Accounts, CommentPlace, DiffSide, Forge, NewReviewComment, RepoError, ReviewThread,
    ThreadComment, ThreadSubject,
};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "gho_secret_a";
const HEAD: &str = "6dcb09b5b57875f334f61aebed695e2e4193db5e";
const COMMENTS_PATH: &str = "/repos/octocat/Hello-World/pulls/1347/comments";

fn hello_world() -> RepoName {
    RepoName::parse("octocat/Hello-World").unwrap()
}

async fn connected(server: &MockServer) -> Accounts {
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", server)]);
    accounts.connect("github.com", &gh.cli()).await.unwrap();
    accounts
}

/// Posting a comment on octocat/Hello-World#1347 with the token answers with `response`.
async fn comment_answer(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(COMMENTS_PATH))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(response)
        .mount(server)
        .await;
}

/// GitHub's answer for a posted comment, with `place` saying where it is.
fn posted(place: Value) -> ResponseTemplate {
    let mut comment = json!({
        "id": 2_500_000_001_u64, "user": { "login": "octocat" }, "body": "Rename this.",
        "created_at": "2026-12-08T09:00:00Z", "path": "src/greet.rs",
        "diff_hunk": "@@ -4 +4 @@\n-old\n+new",
    });
    let fields = comment.as_object_mut().unwrap();
    fields.extend(place.as_object().unwrap().clone());
    ResponseTemplate::new(201).set_body_json(comment)
}

fn lines(side: DiffSide, start: u64, end: u64) -> CommentPlace {
    CommentPlace::Lines { side, start, end }
}

async fn post(server: &MockServer, place: CommentPlace) -> Result<ReviewThread, RepoError> {
    let comment = NewReviewComment {
        path: "src/greet.rs".to_string(),
        body: "Rename this.".to_string(),
        place,
    };
    connected(server)
        .await
        .post_comment("github.com", &hello_world(), 1347, HEAD, &comment)
        .await
}

/// The body of every comment the server was sent.
async fn sent(server: &MockServer) -> Vec<Value> {
    let requests = server.received_requests().await.unwrap_or_default();
    requests
        .iter()
        .filter(|request| request.url.path() == COMMENTS_PATH)
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

#[tokio::test]
async fn a_line_comment_is_posted_and_comes_back_as_a_thread() {
    let api = github_for(TOKEN, "octocat").await;
    let place = json!({ "side": "RIGHT", "line": 4, "start_line": null,
                        "original_line": 4, "subject_type": "line" });
    comment_answer(&api, posted(place)).await;

    let thread = post(&api, lines(DiffSide::Right, 4, 4)).await.unwrap();

    assert_eq!(
        sent(&api).await,
        vec![
            json!({ "path": "src/greet.rs", "body": "Rename this.", "commit_id": HEAD,
                     "side": "RIGHT", "line": 4 })
        ]
    );
    assert_eq!(
        thread,
        ReviewThread {
            reply_to: Some(2_500_000_001),
            path: "src/greet.rs".to_string(),
            side: DiffSide::Right,
            line: Some(4),
            start_line: None,
            original_line: Some(4),
            subject: ThreadSubject::Line,
            resolved: false,
            diff_hunk: "@@ -4 +4 @@\n-old\n+new".to_string(),
            comments: vec![ThreadComment {
                author: "octocat".to_string(),
                body: "Rename this.".to_string(),
                at: "2026-12-08T09:00:00Z".to_string(),
            }],
        }
    );
}

#[tokio::test]
async fn a_range_comment_names_both_ends() {
    let api = github_for(TOKEN, "octocat").await;
    let place = json!({ "side": "LEFT", "line": 5, "start_line": 2,
                        "original_line": 5, "subject_type": "line" });
    comment_answer(&api, posted(place)).await;

    let thread = post(&api, lines(DiffSide::Left, 2, 5)).await.unwrap();

    assert_eq!(
        sent(&api).await,
        vec![
            json!({ "path": "src/greet.rs", "body": "Rename this.", "commit_id": HEAD,
                     "side": "LEFT", "line": 5, "start_side": "LEFT", "start_line": 2 })
        ]
    );
    assert_eq!(thread.side, DiffSide::Left);
    assert_eq!((thread.start_line, thread.line), (Some(2), Some(5)));
}

#[tokio::test]
async fn a_file_comment_has_no_line() {
    let api = github_for(TOKEN, "octocat").await;
    let place = json!({ "side": "RIGHT", "line": 1, "original_line": 1, "subject_type": "file" });
    comment_answer(&api, posted(place)).await;

    let thread = post(&api, CommentPlace::File).await.unwrap();

    assert_eq!(
        sent(&api).await,
        vec![
            json!({ "path": "src/greet.rs", "body": "Rename this.", "commit_id": HEAD,
                     "subject_type": "file" })
        ]
    );
    assert_eq!(thread.subject, ThreadSubject::File);
    assert_eq!(thread.line, None);
}

#[tokio::test]
async fn a_pending_review_on_the_web_is_the_same_clear_error_as_for_a_review() {
    let message = "User can only have one pending review per pull request";
    for body in [
        json!({ "message": message }),
        json!({ "message": "Validation Failed", "errors": [message] }),
        json!({ "message": "Validation Failed", "errors": [{ "message": message }] }),
    ] {
        let api = github_for(TOKEN, "octocat").await;
        comment_answer(&api, ResponseTemplate::new(422).set_body_json(&body)).await;

        let err = post(&api, CommentPlace::File).await.unwrap_err();

        assert_eq!(err.kind(), "pending_review", "{body}");
    }
}

#[tokio::test]
async fn any_other_refusal_is_an_error_without_githubs_message() {
    let api = github_for(TOKEN, "octocat").await;
    let refusal = json!({ "message": "<script>alert(1)</script>" });
    comment_answer(&api, ResponseTemplate::new(422).set_body_json(refusal)).await;

    let err = post(&api, CommentPlace::File).await.unwrap_err();

    assert_eq!(err.kind(), "http_status");
    assert!(!err.to_string().contains("script"), "{err}");
}

#[tokio::test]
async fn a_pr_github_does_not_show_is_not_found() {
    let api = github_for(TOKEN, "octocat").await;
    comment_answer(&api, ResponseTemplate::new(404)).await;

    let err = post(&api, CommentPlace::File).await.unwrap_err();

    assert_eq!(err.kind(), "pull_not_found");
}

/// GitHub may have posted it before failing, so sending it again could post it twice.
#[tokio::test]
async fn a_server_error_is_not_retried() {
    let api = github_for(TOKEN, "octocat").await;
    comment_answer(&api, ResponseTemplate::new(502)).await;

    let err = post(&api, CommentPlace::File).await.unwrap_err();

    assert_eq!(err.kind(), "http_status");
    assert_eq!(sent(&api).await.len(), 1);
}

#[tokio::test]
async fn a_host_that_is_not_connected_is_not_asked() {
    let api = github_for(TOKEN, "octocat").await;
    let accounts = accounts_against(vec![("github.com", &api)]);
    let comment = NewReviewComment {
        path: "src/greet.rs".to_string(),
        body: "Rename this.".to_string(),
        place: CommentPlace::File,
    };

    let err = accounts
        .post_comment("github.com", &hello_world(), 1347, HEAD, &comment)
        .await
        .unwrap_err();

    assert_eq!(err, RepoError::NotConnected("github.com".to_string()));
    assert_eq!(sent(&api).await, Vec::<Value>::new());
}
