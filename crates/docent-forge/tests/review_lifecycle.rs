//! The review lifecycle: PRs you reviewed wait on their author, and come
//! back to Review requested when the author acts; PRs moved to Waiting on
//! author by hand do the same. Against a mock GitHub search and GraphQL API.
#![cfg(unix)]

mod common;

use common::{FakeGh, accounts_against, github_for};
use docent_forge::{
    Accounts, ConnectError, Forge, HostFailure, ManualMove, PullRef, Section, SectionPulls,
};
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, body_string_contains, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "gho_secret_a";
const REQUESTED: &str = "is:pr is:open archived:false review-requested:@me";
const REVIEWED: &str = "is:pr is:open archived:false reviewed-by:@me -author:@me";

/// A search result for PR `number` in octocat/Hello-World by mona.
fn item(number: u64) -> Value {
    json!({
        "repository_url": "https://api.github.com/repos/octocat/Hello-World",
        "number": number,
        "title": format!("PR {number}"),
        "user": { "login": "mona" },
        "created_at": format!("2026-11-{:02}T09:00:00Z", number % 28 + 1),
        "node_id": format!("PR_{number}"),
    })
}

async fn search_answers(server: &MockServer, query: &str, numbers: &[u64]) {
    let items: Vec<Value> = numbers.iter().copied().map(item).collect();
    let body = json!({ "total_count": items.len(), "items": items });
    Mock::given(method("GET"))
        .and(path("/search/issues"))
        .and(query_param("q", query))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .mount(server)
        .await;
}

fn review(login: &str, state: &str, commit: &str, at: &str) -> Value {
    json!({ "author": { "login": login }, "state": state, "submittedAt": at, "commit": { "oid": commit } })
}

fn comment(login: &str, at: &str) -> Value {
    json!({ "author": { "login": login }, "createdAt": at })
}

/// A PR node by mona with head `head`, `reviews` and `comments`. Like
/// GitHub, it answers `mine` with octocat's latest review.
fn node(number: u64, head: &str, reviews: Vec<Value>, comments: Vec<Value>) -> Value {
    let mine: Vec<Value> = reviews
        .iter()
        .rev()
        .find(|review| review["author"]["login"] == "octocat")
        .cloned()
        .into_iter()
        .collect();
    json!({
        "id": format!("PR_{number}"),
        "headRefOid": head,
        "author": { "login": "mona" },
        "mine": { "nodes": mine },
        "reviews": { "nodes": reviews },
        "comments": { "nodes": comments },
    })
}

/// The lifecycle query for `ids` answers with `nodes`.
async fn activity_answers(server: &MockServer, ids: &[&str], nodes: Vec<Value>) {
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("mine:"))
        .and(body_partial_json(
            json!({ "variables": { "ids": ids, "login": "octocat" } }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "nodes": nodes }
        })))
        .mount(server)
        .await;
}

async fn connected(server: &MockServer) -> Accounts {
    let gh = FakeGh::with_tokens(&[("github.com", TOKEN)]);
    let accounts = accounts_against(vec![("github.com", server)]);
    accounts.connect("github.com", &gh.cli()).await.unwrap();
    accounts
}

/// Each PR's number and whether it shows "updated since your review".
fn rows(found: &SectionPulls) -> Vec<(u64, bool)> {
    let mut rows: Vec<(u64, bool)> = found
        .pulls
        .iter()
        .map(|p| (p.number, p.updated_since_review))
        .collect();
    rows.sort();
    rows
}

const BEFORE: &str = "2026-11-10T08:00:00Z";
const REVIEWED_AT: &str = "2026-11-10T09:00:00Z";
const AFTER: &str = "2026-11-10T10:00:00Z";

#[tokio::test]
async fn reviewed_prs_are_placed_by_what_the_author_did_since() {
    let api = github_for(TOKEN, "octocat").await;
    // #1 is requested again, as well as reviewed.
    search_answers(&api, REQUESTED, &[1]).await;
    search_answers(&api, REVIEWED, &[1, 10, 11, 12, 13, 14]).await;
    let mine = |commit: &str| review("octocat", "CHANGES_REQUESTED", commit, REVIEWED_AT);
    activity_answers(
        &api,
        &["PR_10", "PR_11", "PR_12", "PR_13", "PR_14"],
        vec![
            // The author spoke only before your review; another reviewer
            // commented after it.
            node(
                10,
                "c10",
                vec![mine("c10")],
                vec![comment("mona", BEFORE), comment("hubot", AFTER)],
            ),
            // New commits since your review.
            node(11, "c11b", vec![mine("c11a")], vec![]),
            // The author commented after your review.
            node(12, "c12", vec![mine("c12")], vec![comment("mona", AFTER)]),
            // The author replied in a review thread after your review.
            node(
                13,
                "c13",
                vec![mine("c13"), review("mona", "COMMENTED", "c13", AFTER)],
                vec![],
            ),
            // You approved; another reviewer approved after.
            node(
                14,
                "c14",
                vec![
                    review("octocat", "APPROVED", "c14", REVIEWED_AT),
                    review("hubot", "APPROVED", "c14", AFTER),
                ],
                vec![],
            ),
        ],
    )
    .await;
    let accounts = connected(&api).await;

    let requested = accounts.search(Section::ReviewRequested, &[]).await;
    let waiting = accounts.search(Section::WaitingOnAuthor, &[]).await;

    assert_eq!(requested.failures, vec![]);
    assert_eq!(requested.incomplete, Vec::<String>::new());
    assert_eq!(
        rows(&requested),
        vec![(1, false), (11, true), (12, true), (13, true)],
        "a live request has no marker; the author acting brings a PR back with one"
    );
    assert_eq!(waiting.failures, vec![]);
    assert_eq!(waiting.incomplete, Vec::<String>::new());
    assert_eq!(rows(&waiting), vec![(10, false), (14, false)]);
}

#[tokio::test]
async fn reviewed_prs_whose_activity_is_unknown_are_flagged_not_placed() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[1]).await;
    search_answers(&api, REVIEWED, &[10]).await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("headRefOid"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&api)
        .await;
    let accounts = connected(&api).await;

    let requested = accounts.search(Section::ReviewRequested, &[]).await;
    let waiting = accounts.search(Section::WaitingOnAuthor, &[]).await;

    assert_eq!(rows(&requested), vec![(1, false)]);
    assert_eq!(requested.incomplete, vec!["github.com".to_string()]);
    assert_eq!(rows(&waiting), vec![]);
    assert_eq!(waiting.incomplete, vec!["github.com".to_string()]);
}

#[tokio::test]
async fn a_failing_reviewed_search_leaves_requests_showing_and_fails_waiting() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[1]).await;
    Mock::given(method("GET"))
        .and(path("/search/issues"))
        .and(query_param("q", REVIEWED))
        .respond_with(ResponseTemplate::new(503))
        .mount(&api)
        .await;
    let accounts = connected(&api).await;

    let requested = accounts.search(Section::ReviewRequested, &[]).await;
    let waiting = accounts.search(Section::WaitingOnAuthor, &[]).await;

    assert_eq!(rows(&requested), vec![(1, false)]);
    assert_eq!(requested.failures, vec![]);
    assert_eq!(requested.incomplete, vec!["github.com".to_string()]);
    assert_eq!(waiting.pulls, vec![]);
    assert_eq!(
        waiting.failures,
        vec![HostFailure {
            host: "github.com".to_string(),
            error: ConnectError::HttpStatus {
                host: "github.com".to_string(),
                status: 503,
            },
        }]
    );
}

#[tokio::test]
async fn the_reviewed_search_follows_its_next_page() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[]).await;
    let next = format!(
        "<{}/search/issues?q=is%3Apr+is%3Aopen+archived%3Afalse+reviewed-by%3A%40me+-author%3A%40me\
         &sort=updated&order=desc&per_page=100&page=2>; rel=\"next\"",
        api.uri()
    );
    Mock::given(method("GET"))
        .and(path("/search/issues"))
        .and(query_param("q", REVIEWED))
        .and(query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": [item(11)] })))
        .mount(&api)
        .await;
    Mock::given(method("GET"))
        .and(path("/search/issues"))
        .and(query_param("q", REVIEWED))
        .and(wiremock::matchers::query_param_is_missing("page"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "items": [item(10)] }))
                .insert_header("link", next.as_str()),
        )
        .mount(&api)
        .await;
    let mine = |commit: &str| review("octocat", "COMMENTED", commit, REVIEWED_AT);
    activity_answers(
        &api,
        &["PR_10", "PR_11"],
        vec![
            node(10, "c10", vec![mine("c10")], vec![]),
            node(11, "c11", vec![mine("c11")], vec![]),
        ],
    )
    .await;
    let accounts = connected(&api).await;

    let waiting = accounts.search(Section::WaitingOnAuthor, &[]).await;

    assert_eq!(rows(&waiting), vec![(10, false), (11, false)]);
}

#[tokio::test]
async fn a_latest_review_on_a_commit_that_is_gone_counts_as_new_commits() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[]).await;
    search_answers(&api, REVIEWED, &[10]).await;
    // Your latest review's commit was force-pushed away; an older review was
    // on the commit that is head again now.
    let gone = json!({
        "author": { "login": "octocat" }, "state": "COMMENTED",
        "submittedAt": REVIEWED_AT, "commit": null,
    });
    activity_answers(
        &api,
        &["PR_10"],
        vec![node(
            10,
            "c1",
            vec![review("octocat", "COMMENTED", "c1", BEFORE), gone],
            vec![],
        )],
    )
    .await;
    let accounts = connected(&api).await;

    let requested = accounts.search(Section::ReviewRequested, &[]).await;

    assert_eq!(rows(&requested), vec![(10, true)]);
}

#[tokio::test]
async fn your_review_is_found_even_behind_a_hundred_others() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[]).await;
    search_answers(&api, REVIEWED, &[10]).await;
    // The last 100 reviews are all someone else's.
    let others: Vec<Value> = (0..100)
        .map(|_| review("hubot", "COMMENTED", "c10", AFTER))
        .collect();
    let mut pr = node(10, "c10", others, vec![]);
    pr["mine"] = json!({ "nodes": [review("octocat", "APPROVED", "c10", REVIEWED_AT)] });
    activity_answers(&api, &["PR_10"], vec![pr]).await;
    let accounts = connected(&api).await;

    let waiting = accounts.search(Section::WaitingOnAuthor, &[]).await;

    assert_eq!(rows(&waiting), vec![(10, false)]);
}

/// One inbox load asks for every lifecycle group together; the searches and
/// the activity query each go out once per host, not once per group.
#[tokio::test]
async fn the_lifecycle_groups_share_one_fetch() {
    let api = github_for(TOKEN, "octocat").await;
    for (query, numbers) in [(REQUESTED, vec![1]), (REVIEWED, vec![1, 10, 11])] {
        let items: Vec<Value> = numbers.into_iter().map(item).collect();
        Mock::given(method("GET"))
            .and(path("/search/issues"))
            .and(query_param("q", query))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": items })))
            .expect(1)
            .mount(&api)
            .await;
    }
    let mine = |commit: &str| review("octocat", "COMMENTED", commit, REVIEWED_AT);
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("mine:"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "nodes": [
                node(10, "c10", vec![mine("c10")], vec![]),
                node(11, "c11b", vec![mine("c11a")], vec![]),
            ] }
        })))
        .expect(1)
        .mount(&api)
        .await;
    let accounts = connected(&api).await;

    let found = accounts
        .search_sections(&[Section::ReviewRequested, Section::WaitingOnAuthor], &[])
        .await;

    let [requested, waiting] = found.as_slice() else {
        panic!("one answer per group, got {}", found.len());
    };
    assert_eq!(rows(requested), vec![(1, false), (11, true)]);
    assert_eq!(rows(waiting), vec![(10, false)]);
    assert_eq!(requested.failures, vec![]);
    assert_eq!(waiting.failures, vec![]);
}

#[tokio::test]
async fn a_shared_fetch_fails_and_flags_the_groups_as_separate_fetches_did() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[1]).await;
    Mock::given(method("GET"))
        .and(path("/search/issues"))
        .and(query_param("q", REVIEWED))
        .respond_with(ResponseTemplate::new(422))
        .expect(1)
        .mount(&api)
        .await;
    let accounts = connected(&api).await;

    let found = accounts
        .search_sections(&[Section::ReviewRequested, Section::WaitingOnAuthor], &[])
        .await;

    let [requested, waiting] = found.as_slice() else {
        panic!("one answer per group, got {}", found.len());
    };
    assert_eq!(rows(requested), vec![(1, false)]);
    assert_eq!(requested.failures, vec![]);
    assert_eq!(requested.incomplete, vec!["github.com".to_string()]);
    assert_eq!(waiting.pulls, vec![]);
    assert_eq!(
        waiting.failures,
        vec![HostFailure {
            host: "github.com".to_string(),
            error: ConnectError::HttpStatus {
                host: "github.com".to_string(),
                status: 422,
            },
        }]
    );
}

#[tokio::test]
async fn a_failing_requested_search_fails_both_groups_from_one_try() {
    let api = github_for(TOKEN, "octocat").await;
    Mock::given(method("GET"))
        .and(path("/search/issues"))
        .and(query_param("q", REQUESTED))
        .respond_with(ResponseTemplate::new(422))
        .expect(1)
        .mount(&api)
        .await;
    let accounts = connected(&api).await;

    let found = accounts
        .search_sections(&[Section::ReviewRequested, Section::WaitingOnAuthor], &[])
        .await;

    let failure = HostFailure {
        host: "github.com".to_string(),
        error: ConnectError::HttpStatus {
            host: "github.com".to_string(),
            status: 422,
        },
    };
    for group in &found {
        assert_eq!(group.pulls, vec![]);
        assert_eq!(group.failures, vec![failure.clone()]);
    }
    assert_eq!(found.len(), 2);
}

#[tokio::test]
async fn a_failing_shared_activity_fetch_flags_both_groups_from_one_try() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[1]).await;
    search_answers(&api, REVIEWED, &[10]).await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("mine:"))
        .respond_with(ResponseTemplate::new(422))
        .expect(1)
        .mount(&api)
        .await;
    let accounts = connected(&api).await;

    let found = accounts
        .search_sections(&[Section::ReviewRequested, Section::WaitingOnAuthor], &[])
        .await;

    let [requested, waiting] = found.as_slice() else {
        panic!("one answer per group, got {}", found.len());
    };
    assert_eq!(rows(requested), vec![(1, false)]);
    assert_eq!(requested.incomplete, vec!["github.com".to_string()]);
    assert_eq!(rows(waiting), vec![]);
    assert_eq!(waiting.incomplete, vec!["github.com".to_string()]);
}

const MOVED_AT: &str = "2026-11-10T09:00:00Z";

/// PR `number` in octocat/Hello-World, moved by hand at `MOVED_AT` on `head`.
fn moved(number: u64, head: &str) -> ManualMove {
    ManualMove {
        pull: PullRef {
            host: "github.com".to_string(),
            owner: "octocat".to_string(),
            repo: "Hello-World".to_string(),
            number,
        },
        moved_at: MOVED_AT.to_string(),
        head_sha: head.to_string(),
    }
}

/// A review request to octocat at `at`.
fn requested_you(at: &str) -> Value {
    json!({ "createdAt": at, "requestedReviewer": { "__typename": "User", "login": "octocat" } })
}

/// A review request at `at` to a team whose members matching octocat's
/// login are `members`.
fn requested_team(at: &str, members: &[&str]) -> Value {
    let members: Vec<Value> = members
        .iter()
        .map(|login| json!({ "login": login }))
        .collect();
    json!({ "createdAt": at, "requestedReviewer": { "__typename": "Team", "members": { "nodes": members } } })
}

/// A moved PR node by mona with head `head`, `comments` and review
/// `requests`.
fn moved_node(number: u64, head: &str, comments: Vec<Value>, requests: Vec<Value>) -> Value {
    json!({
        "id": format!("PR_{number}"),
        "headRefOid": head,
        "author": { "login": "mona" },
        "reviews": { "nodes": [] },
        "comments": { "nodes": comments },
        "timelineItems": { "nodes": requests },
    })
}

/// The moved PRs' query for `ids` answers with `nodes`.
async fn moved_answers(server: &MockServer, ids: &[&str], nodes: Vec<Value>) {
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("ReviewRequestedEvent"))
        .and(body_partial_json(
            json!({ "variables": { "ids": ids, "login": "octocat" } }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": { "nodes": nodes }
        })))
        .mount(server)
        .await;
}

/// Each PR's number and whether it was moved here by hand.
fn by_hand(found: &SectionPulls) -> Vec<(u64, bool)> {
    let mut rows: Vec<(u64, bool)> = found
        .pulls
        .iter()
        .map(|p| (p.number, p.moved_by_hand))
        .collect();
    rows.sort();
    rows
}

#[tokio::test]
async fn moved_prs_wait_until_the_author_acts_after_the_move() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[1, 2, 3, 4, 5, 6, 7, 8]).await;
    search_answers(&api, REVIEWED, &[]).await;
    moved_answers(
        &api,
        &["PR_1", "PR_2", "PR_3", "PR_4", "PR_5", "PR_6", "PR_7"],
        vec![
            // Nothing from the author since; a teammate commented.
            moved_node(1, "c1", vec![comment("hubot", AFTER)], vec![]),
            // New commits since the move.
            moved_node(2, "c2b", vec![], vec![]),
            // The author commented after the move.
            moved_node(3, "c3", vec![comment("mona", AFTER)], vec![]),
            // Your review was requested again after the move.
            moved_node(4, "c4", vec![], vec![requested_you(AFTER)]),
            // A team you're in was requested after the move.
            moved_node(5, "c5", vec![], vec![requested_team(AFTER, &["octocat"])]),
            // The request was made before the move; another team, without
            // you, was requested after.
            moved_node(
                6,
                "c6",
                vec![comment("mona", BEFORE)],
                vec![requested_you(BEFORE), requested_team(AFTER, &["octocatty"])],
            ),
            // The author replied in a review thread after the move.
            {
                let mut pr = moved_node(7, "c7", vec![], vec![]);
                pr["reviews"] = json!({ "nodes": [
                    { "author": { "login": "mona" }, "submittedAt": AFTER },
                ] });
                pr
            },
        ],
    )
    .await;
    let accounts = connected(&api).await;
    let moves: Vec<ManualMove> = (1..=7).map(|n| moved(n, &format!("c{n}"))).collect();

    let requested = accounts.search(Section::ReviewRequested, &moves).await;
    let waiting = accounts.search(Section::WaitingOnAuthor, &moves).await;

    assert_eq!(requested.incomplete, Vec::<String>::new());
    assert_eq!(
        rows(&requested),
        vec![
            (2, true),
            (3, true),
            (4, true),
            (5, true),
            (7, true),
            (8, false)
        ],
        "a PR back from a move is marked; one never moved isn't"
    );
    assert_eq!(
        by_hand(&requested),
        vec![
            (2, false),
            (3, false),
            (4, false),
            (5, false),
            (7, false),
            (8, false)
        ]
    );
    assert_eq!(waiting.incomplete, Vec::<String>::new());
    assert_eq!(by_hand(&waiting), vec![(1, true), (6, true)]);
}

#[tokio::test]
async fn a_pr_waiting_because_of_your_review_is_not_marked_as_moved() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[]).await;
    search_answers(&api, REVIEWED, &[10]).await;
    let mine = review("octocat", "COMMENTED", "c10", REVIEWED_AT);
    activity_answers(&api, &["PR_10"], vec![node(10, "c10", vec![mine], vec![])]).await;
    let accounts = connected(&api).await;

    let waiting = accounts
        .search(Section::WaitingOnAuthor, &[moved(10, "c10")])
        .await;

    assert_eq!(by_hand(&waiting), vec![(10, false)]);
}

#[tokio::test]
async fn moves_of_other_prs_and_other_repos_change_nothing() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[1]).await;
    search_answers(&api, REVIEWED, &[]).await;
    let accounts = connected(&api).await;
    let mut elsewhere = moved(1, "c1");
    elsewhere.pull.repo = "Spoon-Knife".to_string();

    let requested = accounts
        .search(Section::ReviewRequested, &[moved(2, "c2"), elsewhere])
        .await;

    assert_eq!(rows(&requested), vec![(1, false)]);
    assert_eq!(requested.incomplete, Vec::<String>::new());
}

#[tokio::test]
async fn a_moved_pr_whose_activity_is_unknown_stays_in_review_requested_and_is_flagged() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[1]).await;
    search_answers(&api, REVIEWED, &[]).await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("ReviewRequestedEvent"))
        .respond_with(ResponseTemplate::new(502))
        .mount(&api)
        .await;
    let accounts = connected(&api).await;
    let moves = [moved(1, "c1")];

    let requested = accounts.search(Section::ReviewRequested, &moves).await;
    let waiting = accounts.search(Section::WaitingOnAuthor, &moves).await;

    assert_eq!(rows(&requested), vec![(1, false)]);
    assert_eq!(requested.incomplete, vec!["github.com".to_string()]);
    assert_eq!(rows(&waiting), vec![]);
    assert_eq!(waiting.incomplete, vec!["github.com".to_string()]);
}

#[tokio::test]
async fn a_team_whose_members_the_token_cannot_see_does_not_hide_other_activity() {
    let api = github_for(TOKEN, "octocat").await;
    search_answers(&api, REQUESTED, &[1]).await;
    search_answers(&api, REVIEWED, &[]).await;
    // Without `read:org`, GitHub nulls a team's members and says why in
    // `errors`; your own request after the move still counts.
    let unseen = json!({ "createdAt": AFTER, "requestedReviewer": { "__typename": "Team", "members": null } });
    moved_answers(
        &api,
        &["PR_1"],
        vec![moved_node(
            1,
            "c1",
            vec![],
            vec![unseen, requested_you(AFTER)],
        )],
    )
    .await;
    let accounts = connected(&api).await;

    let requested = accounts
        .search(Section::ReviewRequested, &[moved(1, "c1")])
        .await;

    assert_eq!(requested.incomplete, Vec::<String>::new());
    assert_eq!(rows(&requested), vec![(1, true)]);
}
