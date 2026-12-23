use std::time::Duration;

use chrono::DateTime;
use pr_reviewer_core::adapter::github::GitHub;
use pr_reviewer_core::platform::port::code_host::{
    CodeHost, CodeHostError, CommentKind, DiffSide, NewComment, NewReview, RepoName, TokenCheck,
};
use secrecy::SecretString;
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

const TOKEN: &str = "github_pat_supersecret";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const WHEN: &str = "2026-01-02T03:04:05Z";

fn token() -> SecretString {
    SecretString::from(TOKEN)
}

fn repo() -> RepoName {
    RepoName {
        owner: "acme".to_owned(),
        name: "widgets".to_owned(),
    }
}

async fn stub() -> (MockServer, GitHub) {
    let server = MockServer::start().await;
    let github = GitHub::with_base_url(&server.uri()).unwrap();
    (server, github)
}

async fn respond(server: &MockServer, at: &str, response: ResponseTemplate) {
    Mock::given(path(at))
        .respond_with(response)
        .mount(server)
        .await;
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn two_pages(server: &MockServer, at: &str, first: Value, second: Value) {
    let next = format!("<{}{at}?per_page=100&page=2>; rel=\"next\"", server.uri());
    Mock::given(method("GET"))
        .and(path(at))
        .and(query_param("per_page", "100"))
        .and(query_param_is_missing("page"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(ok(json!([first])).insert_header("link", next.as_str()))
        .expect(1)
        .mount(server)
        .await;
    Mock::given(method("GET"))
        .and(path(at))
        .and(query_param("page", "2"))
        .respond_with(ok(json!([second])))
        .expect(1)
        .mount(server)
        .await;
}

fn pull(number: u64, head_repo: Value) -> Value {
    json!({
        "number": number,
        "title": "Add widgets",
        "body": null,
        "user": {"id": 7, "login": "dev"},
        "head": {"ref": "task/1", "sha": HEAD, "repo": head_repo},
        "base": {"ref": "main", "sha": "base", "repo": {"id": 1}},
        "draft": false,
        "state": "open",
        "merged_at": null,
        "labels": []
    })
}

fn closed_pull(number: u64, merged_at: Value, labels: Value) -> Value {
    let mut body = pull(number, json!({"id": 1}));
    body["state"] = json!("closed");
    body["merged_at"] = merged_at;
    body["labels"] = labels;
    body
}

fn comment(id: u64) -> Value {
    json!({
        "id": id,
        "pull_request_review_id": 50,
        "in_reply_to_id": 3,
        "user": {"id": 7, "login": "dev"},
        "body": "why?",
        "path": "src/a.rs",
        "line": null,
        "reactions": {"total_count": 2},
        "created_at": WHEN,
        "updated_at": WHEN
    })
}

fn new_review() -> NewReview {
    NewReview {
        commit_id: HEAD.to_owned(),
        summary: "One problem.".to_owned(),
        comments: vec![
            NewComment {
                path: "src/a.rs".to_owned(),
                side: DiffSide::New,
                line: 12,
                start_line: Some(10),
                body: "Off by one.".to_owned(),
            },
            NewComment {
                path: "src/b.rs".to_owned(),
                side: DiffSide::Old,
                line: 4,
                start_line: Some(4),
                body: "Why remove this?".to_owned(),
            },
        ],
    }
}

#[tokio::test]
async fn every_open_pull_request_page_is_read_and_forks_are_told_apart() {
    let (server, github) = stub().await;
    two_pages(
        &server,
        "/repos/acme/widgets/pulls",
        pull(1, json!({"id": 1})),
        pull(2, json!({"id": 99})),
    )
    .await;

    let pulls = github.open_pull_requests(&token(), &repo()).await.unwrap();

    let seen: Vec<_> = pulls
        .iter()
        .map(|p| (p.number, p.head_in_repository))
        .collect();
    assert_eq!(seen, [(1, true), (2, false)]);
    let first = &server.received_requests().await.unwrap()[0];
    assert!(first.url.query().unwrap().contains("state=open"));
}

#[tokio::test]
async fn a_pull_request_whose_fork_was_deleted_is_not_in_the_repository() {
    let (server, github) = stub().await;
    respond(
        &server,
        "/repos/acme/widgets/pulls/5",
        ok(pull(5, Value::Null)),
    )
    .await;

    let found = github.pull_request(&token(), &repo(), 5).await.unwrap();

    assert!(!found.head_in_repository);
    assert_eq!(found.head_sha, HEAD);
}

#[tokio::test]
async fn one_page_of_closed_pull_requests_is_listed_most_recently_updated_first() {
    let (server, github) = stub().await;
    let at = "/repos/acme/widgets/pulls";
    let next = format!("<{}{at}?per_page=100&page=2>; rel=\"next\"", server.uri());
    Mock::given(method("GET"))
        .and(path(at))
        .and(query_param("state", "closed"))
        .and(query_param("sort", "updated"))
        .and(query_param("direction", "desc"))
        .and(query_param("per_page", "100"))
        .and(header("authorization", format!("Bearer {TOKEN}")))
        .respond_with(
            ok(json!([
                closed_pull(
                    2,
                    json!(WHEN),
                    json!([{"name": "bug"}, {"name": "type/bug"}])
                ),
                closed_pull(1, Value::Null, json!([]))
            ]))
            .insert_header("link", next.as_str()),
        )
        .expect(1)
        .mount(&server)
        .await;

    let pulls = github
        .closed_pull_requests(&token(), &repo())
        .await
        .unwrap();

    let seen: Vec<_> = pulls
        .iter()
        .map(|p| (p.number, p.closed, p.merged_at, p.labels.clone()))
        .collect();
    let merged = DateTime::parse_from_rfc3339(WHEN).unwrap().to_utc();
    assert_eq!(
        seen,
        [
            (
                2,
                true,
                Some(merged),
                vec!["bug".to_owned(), "type/bug".to_owned()]
            ),
            (1, true, None, Vec::new())
        ]
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_single_pull_request_reports_whether_it_is_open_merged_or_closed_unmerged() {
    let (server, github) = stub().await;
    let replies = [
        (5, pull(5, json!({"id": 1}))),
        (6, closed_pull(6, json!(WHEN), json!([{"name": "bug"}]))),
        (7, closed_pull(7, Value::Null, json!([]))),
    ];
    for (number, body) in replies {
        respond(
            &server,
            &format!("/repos/acme/widgets/pulls/{number}"),
            ok(body),
        )
        .await;
    }

    let mut seen = Vec::new();
    for number in [5, 6, 7] {
        let found = github
            .pull_request(&token(), &repo(), number)
            .await
            .unwrap();
        seen.push((found.closed, found.merged_at.is_some(), found.labels));
    }

    assert_eq!(
        seen,
        [
            (false, false, Vec::new()),
            (true, true, vec!["bug".to_owned()]),
            (true, false, Vec::new())
        ]
    );
}

#[tokio::test]
async fn every_page_of_the_diff_discussion_and_commits_is_read() {
    let (server, github) = stub().await;
    let base = "/repos/acme/widgets";
    let file = |name: &str| json!({"filename": name, "status": "modified"});
    let remark = |id: u64| json!({"id": id, "user": null, "body": "hm", "created_at": WHEN, "updated_at": WHEN});
    let review = |id: u64| json!({"id": id, "user": null, "body": "", "state": "COMMENTED", "commit_id": HEAD});
    let commit = |sha: &str| json!({"sha": sha, "author": null, "commit": {"message": "fix", "committer": {"date": WHEN}}});
    two_pages(
        &server,
        &format!("{base}/pulls/5/files"),
        file("a"),
        file("b"),
    )
    .await;
    two_pages(
        &server,
        &format!("{base}/pulls/5/comments"),
        comment(1),
        comment(2),
    )
    .await;
    two_pages(
        &server,
        &format!("{base}/issues/5/comments"),
        remark(1),
        remark(2),
    )
    .await;
    two_pages(
        &server,
        &format!("{base}/pulls/5/reviews"),
        review(1),
        review(2),
    )
    .await;
    two_pages(
        &server,
        &format!("{base}/pulls/5/commits"),
        commit("a"),
        commit("b"),
    )
    .await;

    let (token, repo) = (token(), repo());
    let files = github.changed_files(&token, &repo, 5).await.unwrap();
    let line_comments = github.review_comments(&token, &repo, 5).await.unwrap();
    let thread = github.issue_comments(&token, &repo, 5).await.unwrap();
    let reviews = github.reviews(&token, &repo, 5).await.unwrap();
    let commits = github.commits(&token, &repo, 5).await.unwrap();

    assert_eq!((files.len(), files[0].patch.clone()), (2, None));
    assert_eq!(line_comments.len(), 2);
    assert_eq!(line_comments[0].review_id, Some(50));
    assert_eq!(line_comments[0].in_reply_to, Some(3));
    assert_eq!(line_comments[0].reaction_count, 2);
    assert_eq!(thread.len(), 2);
    assert_eq!(reviews.len(), 2);
    assert_eq!(commits.len(), 2);
    assert!(commits[0].committed_at.is_some());
}

#[tokio::test]
async fn reactions_are_read_from_the_matching_comment_kind_on_every_page() {
    let (server, github) = stub().await;
    let emoji = |content: &str| json!({"user": {"id": 7, "login": "dev"}, "content": content, "created_at": WHEN});
    two_pages(
        &server,
        "/repos/acme/widgets/pulls/comments/9/reactions",
        emoji("+1"),
        emoji("-1"),
    )
    .await;
    two_pages(
        &server,
        "/repos/acme/widgets/issues/comments/9/reactions",
        emoji("eyes"),
        emoji("heart"),
    )
    .await;

    let on_line = github
        .reactions(&token(), &repo(), CommentKind::Review, 9)
        .await
        .unwrap();
    let on_thread = github
        .reactions(&token(), &repo(), CommentKind::Issue, 9)
        .await
        .unwrap();

    assert_eq!(on_line[1].content, "-1");
    assert_eq!(on_thread[0].content, "eyes");
}

#[tokio::test]
async fn a_next_page_on_another_host_is_refused_and_gets_no_token() {
    let (server, github) = stub().await;
    let elsewhere = MockServer::start().await;
    let next = format!("<{}/steal>; rel=\"next\"", elsewhere.uri());
    respond(
        &server,
        "/repos/acme/widgets/pulls",
        ok(json!([])).insert_header("link", next.as_str()),
    )
    .await;

    let result = github.open_pull_requests(&token(), &repo()).await;

    assert!(matches!(result, Err(CodeHostError::UnexpectedResponse(_))));
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_redirect_to_another_host_is_not_followed() {
    let (server, github) = stub().await;
    let elsewhere = MockServer::start().await;
    let target = format!("{}/user", elsewhere.uri());
    respond(
        &server,
        "/user",
        ResponseTemplate::new(302).insert_header("location", target.as_str()),
    )
    .await;

    let result = github.check_token(&token()).await;

    assert!(matches!(result, Err(CodeHostError::UnexpectedResponse(_))));
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_review_is_sent_as_a_comment_for_the_given_commit_and_says_an_ai_wrote_it() {
    let (server, github) = stub().await;
    Mock::given(method("POST"))
        .and(path("/repos/acme/widgets/pulls/5/reviews"))
        .respond_with(ok(json!({"id": 77})))
        .expect(1)
        .mount(&server)
        .await;

    let id = github
        .create_review(&token(), &repo(), 5, &new_review())
        .await
        .unwrap();

    assert_eq!(id, 77);
    let sent: Value = server.received_requests().await.unwrap()[0]
        .body_json()
        .unwrap();
    assert_eq!(sent["event"], "COMMENT");
    assert_eq!(sent["commit_id"], HEAD);
    assert_eq!(
        sent["body"],
        format!(
            "One problem.\n\n<!-- pr-reviewer head={HEAD} -->\n_This review was written by an AI._"
        )
    );
    assert_eq!(
        sent["comments"],
        json!([
            {"path": "src/a.rs", "body": "Off by one.", "side": "RIGHT", "line": 12, "start_line": 10, "start_side": "RIGHT"},
            {"path": "src/b.rs", "body": "Why remove this?", "side": "LEFT", "line": 4}
        ])
    );
}

#[tokio::test]
async fn a_listed_review_reports_the_head_it_was_posted_for() {
    let (server, github) = stub().await;
    let body =
        format!("x\r\n\r\n<!-- pr-reviewer head={HEAD} -->\r\n_This review was written by an AI._");
    respond(
        &server,
        "/repos/acme/widgets/pulls/5/reviews",
        ok(json!([{"id": 1, "user": {"id": 7, "login": "dev"}, "body": body, "state": "COMMENTED"}])),
    )
    .await;

    let reviews = github.reviews(&token(), &repo(), 5).await.unwrap();

    assert_eq!(reviews[0].marked_head.as_deref(), Some(HEAD));
    assert_eq!(reviews[0].author.as_ref().unwrap().id, 7);
}

#[tokio::test]
async fn a_review_without_a_full_commit_id_is_never_sent() {
    let (server, github) = stub().await;
    for commit_id in ["", "main", "0123abc"] {
        let review = NewReview {
            commit_id: commit_id.to_owned(),
            ..new_review()
        };

        let result = github.create_review(&token(), &repo(), 5, &review).await;

        assert!(matches!(result, Err(CodeHostError::InvalidRequest(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn only_write_and_admin_permission_count_as_write_access() {
    for (permission, expected) in [
        ("admin", true),
        ("write", true),
        ("read", false),
        ("none", false),
    ] {
        let (server, github) = stub().await;
        respond(
            &server,
            "/repos/acme/widgets/collaborators/dev/permission",
            ok(json!({"permission": permission})),
        )
        .await;

        let granted = github.has_write_access(&token(), &repo(), "dev").await;

        assert_eq!(granted, Ok(expected), "{permission}");
    }
}

#[tokio::test]
async fn a_relative_name_cannot_redirect_a_request_to_another_path() {
    let (server, github) = stub().await;
    for login in ["..", "."] {
        let result = github.has_write_access(&token(), &repo(), login).await;

        assert!(matches!(result, Err(CodeHostError::InvalidRequest(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_token_is_reported_accepted_with_its_account_or_rejected() {
    let (server, github) = stub().await;
    respond(&server, "/user", ok(json!({"id": 7, "login": "dev"}))).await;
    let accepted = github.check_token(&token()).await.unwrap();
    assert!(matches!(accepted, TokenCheck::Accepted(account) if account.id == 7));

    for status in [401, 403] {
        let (server, github) = stub().await;
        respond(&server, "/user", ResponseTemplate::new(status)).await;

        let checked = github.check_token(&token()).await.unwrap();

        assert!(matches!(checked, TokenCheck::Rejected(_)), "{status}");
    }
}

#[tokio::test]
async fn a_token_check_that_could_not_be_made_is_an_error_not_a_rejection() {
    let (server, github) = stub().await;
    respond(&server, "/user", ResponseTemplate::new(503)).await;

    let result = github.check_token(&token()).await;

    assert_eq!(result, Err(CodeHostError::Unavailable(503)));
}

#[tokio::test]
async fn a_token_that_cannot_be_a_header_is_rejected() {
    let (_server, github) = stub().await;

    let checked = github
        .check_token(&SecretString::from("line\nbreak"))
        .await
        .unwrap();

    assert!(matches!(checked, TokenCheck::Rejected(reason) if !reason.contains("break")));
}

async fn failure_of(response: ResponseTemplate) -> CodeHostError {
    let (server, github) = stub().await;
    respond(&server, "/repos/acme/widgets/pulls/5/reviews", response).await;
    github
        .create_review(&token(), &repo(), 5, &new_review())
        .await
        .unwrap_err()
}

fn refusal(status: u16, message: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({"message": message}))
}

#[tokio::test]
async fn refusals_map_to_distinct_errors_that_never_hold_the_token() {
    let echoed = format!("bad {TOKEN}");
    let errors = [
        failure_of(refusal(401, &echoed)).await,
        failure_of(refusal(403, &echoed)).await,
        failure_of(refusal(404, &echoed)).await,
        failure_of(refusal(422, &echoed)).await,
        failure_of(refusal(429, &echoed)).await,
    ];

    assert!(matches!(errors[0], CodeHostError::Unauthorized));
    assert!(matches!(errors[1], CodeHostError::Forbidden(_)));
    assert!(matches!(errors[2], CodeHostError::NotFound(_)));
    assert!(matches!(errors[3], CodeHostError::Unprocessable(_)));
    assert!(matches!(errors[4], CodeHostError::RateLimited { .. }));
    for error in errors {
        assert!(!format!("{error} {error:?}").contains(TOKEN));
    }
}

#[tokio::test]
async fn an_unreadable_reply_and_a_server_fault_do_not_echo_the_token() {
    let unreadable = failure_of(ok(json!({"id": TOKEN}))).await;
    let fault = failure_of(refusal(502, TOKEN)).await;

    assert!(matches!(unreadable, CodeHostError::UnexpectedResponse(_)));
    assert!(!format!("{unreadable:?}").contains(TOKEN));
    assert_eq!(fault, CodeHostError::Unavailable(502));
}

#[tokio::test]
async fn both_kinds_of_rate_limit_are_told_apart_from_a_denial() {
    let primary = failure_of(
        refusal(403, "no")
            .insert_header("x-ratelimit-remaining", "0")
            .insert_header("x-ratelimit-reset", "1700000000"),
    )
    .await;
    let waiting = failure_of(refusal(403, "no").insert_header("retry-after", "60")).await;
    let secondary = failure_of(refusal(403, "You have exceeded a secondary rate limit")).await;
    let denied = failure_of(refusal(403, "no").insert_header("x-ratelimit-remaining", "12")).await;

    assert!(matches!(
        primary,
        CodeHostError::RateLimited { reset_at: Some(at), .. } if at.timestamp() == 1_700_000_000
    ));
    assert!(matches!(
        waiting,
        CodeHostError::RateLimited { retry_after: Some(wait), .. } if wait == Duration::from_secs(60)
    ));
    assert!(matches!(secondary, CodeHostError::RateLimited { .. }));
    assert!(matches!(denied, CodeHostError::Forbidden(_)));
}

#[tokio::test]
async fn an_unreachable_host_is_a_network_error() {
    let github = GitHub::with_base_url("http://127.0.0.1:1").unwrap();

    let result = github.pull_request(&token(), &repo(), 5).await;

    assert!(matches!(result, Err(CodeHostError::Network(_))));
}

#[tokio::test]
async fn the_head_commit_is_the_newest_commit_of_the_default_branch() {
    let (server, github) = stub().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/widgets/commits"))
        .and(query_param("per_page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"sha": HEAD, "author": null, "commit": {"message": "fix", "committer": {"date": WHEN}}}
        ])))
        .expect(1)
        .mount(&server)
        .await;

    let head = github.head_commit(&token(), &repo()).await.unwrap();

    assert_eq!(head, HEAD);
}

#[tokio::test]
async fn an_account_that_is_not_a_collaborator_is_reported_as_not_found() {
    let (server, github) = stub().await;
    Mock::given(method("GET"))
        .and(path("/repos/acme/widgets/collaborators/ghost/permission"))
        .respond_with(ResponseTemplate::new(404).set_body_json(json!({"message": "Not Found"})))
        .mount(&server)
        .await;

    let granted = github.has_write_access(&token(), &repo(), "ghost").await;

    assert!(matches!(granted, Err(CodeHostError::NotFound(_))));
}
