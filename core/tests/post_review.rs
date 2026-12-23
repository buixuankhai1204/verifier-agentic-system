use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use pr_reviewer_core::adapter::github::GitHub;
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::finding::{
    DiffSide, Finding, Location, Placement, Severity, TrailRole, TrailStep, Verdict,
};
use pr_reviewer_core::domain::repository::Repository;
use pr_reviewer_core::domain::review::{
    Coverage, DraftContent, GithubIds, NewReview, Review, ReviewStatus, TokenUsage,
};
use pr_reviewer_core::platform::port::secret_store::{SecretError, SecretKind, SecretStore};
use pr_reviewer_core::platform::port::store::{Store, Transactor};
use pr_reviewer_core::usecase::post_review::{PostReview, PostReviewError};
use pr_reviewer_core::usecase::reviews::{EditComment, RemoveComment, ReviewsError};
use secrecy::SecretString;
use serde_json::{Value, json};
use tempfile::TempDir;
use uuid::Uuid;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
const NEWER_HEAD: &str = "89abcdef0123456789abcdef0123456789abcdef";
const AI_LINE: &str = "_This review was written by an AI._";
const ACCOUNT: u64 = 1;
const STRANGER: u64 = 99;

struct Secrets {
    saved: bool,
}

#[async_trait]
impl SecretStore for Secrets {
    async fn read(&self, _kind: SecretKind) -> Result<Option<SecretString>, SecretError> {
        Ok(self.saved.then(|| SecretString::from("host-token-value")))
    }

    async fn save(&self, _kind: SecretKind, _secret: &SecretString) -> Result<(), SecretError> {
        unreachable!("posting saves no token")
    }

    async fn delete(&self, _kind: SecretKind) -> Result<(), SecretError> {
        unreachable!("posting deletes no token")
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Fault {
    #[default]
    None,
    LosesTheResponse,
    Refuses,
    CannotListReviews,
    AnswersSlowly,
}

#[derive(Default)]
struct Pull {
    head: String,
    reviews: Vec<Value>,
    submitted: Vec<Value>,
    requests: usize,
    fault: Fault,
}

#[derive(Clone, Default)]
struct FakeGitHub(Arc<Mutex<Pull>>);

impl FakeGitHub {
    fn pull(&self) -> std::sync::MutexGuard<'_, Pull> {
        self.0.lock().unwrap()
    }

    fn has_review(&self, id: u64, author: u64, head: &str) {
        let body = format!("x\n\n<!-- pr-reviewer head={head} -->\n{AI_LINE}");
        self.pull().reviews.push(review_json(id, author, &body));
    }
}

fn review_json(id: u64, author: u64, body: &str) -> Value {
    json!({
        "id": id, "user": {"id": author, "login": "someone"}, "body": body,
        "state": "COMMENTED", "commit_id": HEAD, "submitted_at": null,
    })
}

impl Respond for FakeGitHub {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let mut pull = self.pull();
        pull.requests += 1;
        let ok = |body: Value| ResponseTemplate::new(200).set_body_json(body);
        match (request.method.as_str(), request.url.path()) {
            ("GET", "/user") => {
                let delay = match pull.fault {
                    Fault::AnswersSlowly => Duration::from_millis(500),
                    _ => Duration::ZERO,
                };
                ok(json!({"id": ACCOUNT, "login": "me"})).set_delay(delay)
            }
            ("GET", "/repos/acme/widgets/pulls/7") => ok(json!({
                "number": 7, "title": "Add widgets", "body": null, "user": null,
                "state": "open",
                "head": {"ref": "task/1", "sha": pull.head, "repo": null},
                "base": {"ref": "main", "sha": HEAD, "repo": null},
                "draft": false,
            })),
            ("GET", "/repos/acme/widgets/pulls/7/reviews") => {
                if pull.fault == Fault::CannotListReviews {
                    return ResponseTemplate::new(503);
                }
                ok(Value::Array(pull.reviews.clone()))
            }
            ("POST", "/repos/acme/widgets/pulls/7/reviews") => {
                if pull.fault == Fault::Refuses {
                    return ResponseTemplate::new(422)
                        .set_body_json(json!({"message": "Line could not be resolved"}));
                }
                let sent: Value = request.body_json().unwrap();
                let id = 500 + pull.submitted.len() as u64;
                pull.reviews
                    .push(review_json(id, ACCOUNT, sent["body"].as_str().unwrap()));
                pull.submitted.push(sent);
                if pull.fault == Fault::LosesTheResponse {
                    return ResponseTemplate::new(502);
                }
                ok(json!({"id": id}))
            }
            _ => ResponseTemplate::new(404),
        }
    }
}

struct App {
    _directory: TempDir,
    _server: MockServer,
    github: FakeGitHub,
    store: Arc<SqliteStore>,
    post: PostReview,
    review_id: Uuid,
}

impl App {
    async fn with_draft(findings: Vec<Finding>) -> Self {
        Self::build(findings, true).await
    }

    async fn build(findings: Vec<Finding>, token_saved: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = Arc::new(
            SqliteStore::open(&directory.path().join("reviewer.db"))
                .await
                .unwrap(),
        );
        let review_id = draft(&store, findings).await;
        let server = MockServer::start().await;
        let github = FakeGitHub::default();
        github.pull().head = HEAD.to_owned();
        Mock::given(any())
            .respond_with(github.clone())
            .mount(&server)
            .await;
        let post = PostReview {
            transactor: store.clone(),
            store: store.clone(),
            secrets: Arc::new(Secrets { saved: token_saved }),
            host: Arc::new(GitHub::with_base_url(&server.uri()).unwrap()),
        };
        Self {
            _directory: directory,
            _server: server,
            github,
            store,
            post,
            review_id,
        }
    }

    async fn post(&self) -> Result<Review, PostReviewError> {
        self.post.post(self.review_id).await
    }

    fn editing(&self) -> EditComment {
        EditComment {
            transactor: self.store.clone(),
            store: self.store.clone(),
            lessons: self.store.clone(),
        }
    }

    fn removing(&self) -> RemoveComment {
        RemoveComment {
            transactor: self.store.clone(),
            store: self.store.clone(),
        }
    }

    async fn stored(&self) -> Review {
        let mut tx = self.store.begin().await.unwrap();
        self.store
            .review(tx.as_mut(), self.review_id)
            .await
            .unwrap()
            .unwrap()
    }
}

async fn draft(store: &SqliteStore, findings: Vec<Finding>) -> Uuid {
    let repository = Repository::watch(Uuid::new_v4(), "acme".to_owned(), "widgets".to_owned());
    let review = NewReview {
        id: Uuid::new_v4(),
        repository_id: repository.id,
        number: 7,
        title: "Add widgets".to_owned(),
        head_sha: HEAD.to_owned(),
        created_at: Utc::now(),
    };
    let mut tx = store.begin().await.unwrap();
    store
        .insert_repository(tx.as_mut(), &repository)
        .await
        .unwrap();
    store.insert_review(tx.as_mut(), &review).await.unwrap();
    let mut claimed = store
        .claim_queued_review(tx.as_mut(), &[])
        .await
        .unwrap()
        .unwrap();
    claimed
        .complete(DraftContent {
            summary: "the summary written when the review ran".to_owned(),
            coverage: Coverage::default(),
            usage: TokenUsage::default(),
            served_models: Vec::new(),
        })
        .unwrap();
    store.update_review(tx.as_mut(), &claimed).await.unwrap();
    let findings: Vec<Finding> = findings
        .into_iter()
        .map(|finding| Finding {
            review_id: review.id,
            ..finding
        })
        .collect();
    store.insert_findings(tx.as_mut(), &findings).await.unwrap();
    tx.commit().await.unwrap();
    review.id
}

fn finding(placement: Placement, path: &str, body: &str) -> Finding {
    Finding {
        id: Uuid::new_v4(),
        review_id: Uuid::nil(),
        severity: Severity::ShouldFix,
        verdict: Verdict::Confirmed,
        location: Some(Location {
            path: path.to_owned(),
            line: 3,
            side: DiffSide::Right,
        }),
        placement,
        scenario: Some("an empty list".to_owned()),
        body: body.to_owned(),
        trail: Vec::new(),
        lesson_id: None,
    }
}

fn one_comment() -> Vec<Finding> {
    vec![finding(Placement::Line, "src/a.rs", "This panics.")]
}

fn posted_as(review: &Review, review_id: u64) {
    assert_eq!(review.state().status, ReviewStatus::Posted);
    assert_eq!(
        review.state().github,
        Some(GithubIds {
            review_id,
            comment_ids: Vec::new()
        })
    );
}

#[tokio::test]
async fn two_clicks_at_once_leave_one_review() {
    let app = App::with_draft(one_comment()).await;

    let (first, second) = tokio::join!(app.post(), app.post());

    for result in [first, second] {
        match result {
            Ok(review) => posted_as(&review, 500),
            Err(error) => assert!(matches!(error, PostReviewError::NotADraft(_)), "{error}"),
        }
    }
    assert_eq!(app.github.pull().submitted.len(), 1);
    posted_as(&app.stored().await, 500);
}

#[tokio::test]
async fn posting_a_posted_review_again_asks_github_nothing() {
    let app = App::with_draft(one_comment()).await;
    let first = app.post().await.unwrap();
    let requests = app.github.pull().requests;

    let again = app.post().await.unwrap();

    assert_eq!(again, first);
    assert_eq!(app.github.pull().requests, requests);
}

#[tokio::test]
async fn a_retry_after_a_lost_response_records_the_review_github_kept() {
    for head_after in [HEAD, NEWER_HEAD] {
        let app = App::with_draft(one_comment()).await;
        app.github.pull().fault = Fault::LosesTheResponse;
        let lost = app.post().await.unwrap();
        assert_eq!(lost.state().status, ReviewStatus::Draft);
        assert_eq!(
            lost.state().reason.as_deref(),
            Some("GitHub is unavailable, status 502")
        );
        app.github.pull().fault = Fault::None;
        app.github.pull().head = head_after.to_owned();

        let retried = app.post().await.unwrap();

        posted_as(&retried, 500);
        assert_eq!(app.github.pull().submitted.len(), 1);
        posted_as(&app.stored().await, 500);
    }
}

#[tokio::test]
async fn a_moved_head_makes_the_draft_stale_and_it_is_never_posted() {
    let app = App::with_draft(one_comment()).await;
    app.github.pull().head = NEWER_HEAD.to_owned();

    let review = app.post().await.unwrap();

    assert_eq!(review.state().status, ReviewStatus::Stale);
    assert_eq!(app.stored().await, review);
    assert!(matches!(
        app.post().await,
        Err(PostReviewError::NotADraft(_))
    ));
    assert!(app.github.pull().submitted.is_empty());
}

#[tokio::test]
async fn only_the_accounts_own_marker_for_this_head_suppresses_posting() {
    let app = App::with_draft(one_comment()).await;
    app.github.has_review(11, STRANGER, HEAD);
    app.github.has_review(12, ACCOUNT, NEWER_HEAD);

    let review = app.post().await.unwrap();

    posted_as(&review, 500);
    assert_eq!(app.github.pull().submitted.len(), 1);
}

#[tokio::test]
async fn a_refused_or_unreachable_post_returns_to_draft_and_can_be_tried_again() {
    for (fault, reason) in [
        (Fault::Refuses, "Line could not be resolved"),
        (Fault::CannotListReviews, "status 503"),
    ] {
        let app = App::with_draft(one_comment()).await;
        app.github.pull().fault = fault;

        let review = app.post().await.unwrap();

        assert_eq!(review.state().status, ReviewStatus::Draft);
        let recorded = review.state().reason.clone().unwrap();
        assert!(recorded.contains(reason), "{recorded}");
        assert_eq!(app.stored().await, review);
        assert!(app.github.pull().submitted.is_empty());

        app.github.pull().fault = Fault::None;
        posted_as(&app.post().await.unwrap(), 500);
    }
}

#[tokio::test]
async fn without_a_saved_token_nothing_is_sent_and_the_draft_says_why() {
    let app = App::build(one_comment(), false).await;

    let review = app.post().await.unwrap();

    assert_eq!(review.state().status, ReviewStatus::Draft);
    assert_eq!(
        review.state().reason.as_deref(),
        Some("no GitHub token is saved")
    );
    assert_eq!(app.github.pull().requests, 0);
}

#[tokio::test]
async fn an_unknown_review_is_refused() {
    let app = App::with_draft(Vec::new()).await;

    let result = app.post.post(Uuid::new_v4()).await;

    assert_eq!(result, Err(PostReviewError::UnknownReview));
}

#[tokio::test]
async fn the_posted_review_is_built_from_the_confirmed_findings_and_cleaned() {
    let mut removed_line = finding(Placement::Line, "src/a.rs", "@dev ![x](u) this leaks.");
    removed_line.severity = Severity::Blocker;
    removed_line.location.as_mut().unwrap().side = DiffSide::Left;
    let rejected = |placement, body| Finding {
        verdict: Verdict::Rejected {
            reason: "bounded by the caller".to_owned(),
        },
        ..finding(placement, "src/r.rs", body)
    };
    let app = App::with_draft(vec![
        removed_line,
        finding(
            Placement::Summary,
            "src/`@team.rs",
            "Open:\n```\nlet a = 1;",
        ),
        finding(Placement::Summary, "src/b.rs", "Ask @someone."),
        rejected(Placement::Line, "rejected on a line"),
        rejected(Placement::Summary, "rejected in the summary"),
    ])
    .await;

    app.post().await.unwrap();

    let sent = app.github.pull().submitted[0].clone();
    assert_eq!(sent["event"], "COMMENT");
    assert_eq!(sent["commit_id"], HEAD);
    assert_eq!(
        sent["comments"],
        json!([{
            "path": "src/a.rs", "line": 3, "side": "LEFT",
            "body": "**blocker**\n\ndev [x](u) this leaks.",
        }])
    );
    assert_eq!(
        sent["body"],
        format!(
            "**should fix** `src/'@team.rs:3`\n\nOpen:\n```\nlet a = 1;\n```\n\n\
             **should fix** `src/b.rs:3`\n\nAsk someone.\n\n\
             <!-- pr-reviewer head={HEAD} -->\n{AI_LINE}"
        )
    );
}

#[tokio::test]
async fn the_posted_review_lists_the_flow_under_each_line_comment_and_summary_entry() {
    let step = |role, path: &str, line, side, checked| TrailStep {
        role,
        path: path.to_owned(),
        line,
        side,
        checked,
    };
    let flow = vec![
        step(TrailRole::Cause, "src/a.rs", 3, DiffSide::Right, true),
        step(TrailRole::Through, "src/gone.rs", 9, DiffSide::Left, true),
        step(
            TrailRole::Breaks,
            "src/unseen.rs",
            5,
            DiffSide::Right,
            false,
        ),
        step(TrailRole::Fix, "src/fix.rs", 12, DiffSide::Right, true),
    ];
    let with_trail = |placement, body, trail| Finding {
        trail,
        ..finding(placement, "src/a.rs", body)
    };
    let app = App::with_draft(vec![
        with_trail(Placement::Line, "This panics.", flow.clone()),
        with_trail(Placement::Summary, "This leaks.", flow),
        with_trail(
            Placement::Summary,
            "This hangs.",
            vec![step(
                TrailRole::Cause,
                "src/a.rs",
                3,
                DiffSide::Right,
                false,
            )],
        ),
    ])
    .await;

    app.post().await.unwrap();

    let sent = app.github.pull().submitted[0].clone();
    let listed = "Flow:\n\n1. cause: `src/a.rs:3`\n\
                  2. through: `src/gone.rs:9` (removed line)\n3. fix: `src/fix.rs:12`";
    assert_eq!(
        sent["comments"][0]["body"],
        format!("**should fix**\n\nThis panics.\n\n{listed}")
    );
    assert_eq!(
        sent["body"],
        format!(
            "**should fix** `src/a.rs:3`\n\nThis leaks.\n\n{listed}\n\n\
             **should fix** `src/a.rs`\n\nThis hangs.\n\n\
             <!-- pr-reviewer head={HEAD} -->\n{AI_LINE}"
        )
    );
}

#[tokio::test]
async fn a_review_with_nothing_confirmed_still_ends_with_the_ai_line() {
    let app = App::with_draft(Vec::new()).await;

    app.post().await.unwrap();

    let sent = app.github.pull().submitted[0].clone();
    assert_eq!(sent["comments"], json!([]));
    assert!(sent["body"].as_str().unwrap().ends_with(AI_LINE));
}

#[tokio::test]
async fn findings_beyond_one_page_are_all_posted() {
    let findings = (0..101).flat_map(|_| one_comment()).map(|finding| Finding {
        id: Uuid::new_v4(),
        ..finding
    });
    let app = App::with_draft(findings.collect()).await;

    app.post().await.unwrap();

    let sent = app.github.pull().submitted[0].clone();
    assert_eq!(sent["comments"].as_array().unwrap().len(), 101);
}

#[tokio::test]
async fn the_posted_review_carries_the_edits_and_leaves_out_the_removed_comment() {
    let edited = finding(Placement::Line, "src/a.rs", "First wording.");
    let removed = finding(Placement::Line, "src/b.rs", "Not worth saying.");
    let (edited_id, removed_id) = (edited.id, removed.id);
    let app = App::with_draft(vec![edited, removed]).await;

    app.editing()
        .run(edited_id, "Second wording, @octocat.")
        .await
        .unwrap();
    app.removing().run(removed_id).await.unwrap();
    app.post().await.unwrap();

    let pull = app.github.pull();
    let comments = pull.submitted[0]["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 1);
    assert_eq!(
        comments[0]["body"],
        json!("**should fix**\n\nSecond wording, octocat.")
    );
}

#[tokio::test]
async fn a_comment_cannot_change_while_the_review_is_being_posted() {
    let comment = finding(Placement::Line, "src/a.rs", "This panics.");
    let id = comment.id;
    let app = App::with_draft(vec![comment]).await;
    app.github.pull().fault = Fault::AnswersSlowly;

    let (posted, (edit, removal, during)) = tokio::join!(app.post(), async {
        while app.github.pull().requests == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let edit = app.editing().run(id, "Too late.").await;
        let removal = app.removing().run(id).await;
        (edit, removal, app.stored().await.state().status)
    });

    assert_eq!(during, ReviewStatus::Posting);
    assert!(matches!(edit, Err(ReviewsError::NotADraft(_))));
    assert!(matches!(removal, Err(ReviewsError::NotADraft(_))));
    posted_as(&posted.unwrap(), 500);
    assert_eq!(
        app.github.pull().submitted[0]["comments"][0]["body"],
        json!("**should fix**\n\nThis panics.")
    );
}
