use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, TimeDelta, Utc};
use pr_reviewer_core::adapter::sqlite::SqliteStore;
use pr_reviewer_core::domain::pagination::PageRequest;
use pr_reviewer_core::domain::provider::ProviderKind;
use pr_reviewer_core::domain::repository::{Repository, Settings};
use pr_reviewer_core::domain::review::{NewReview, Review, ReviewStatus};
use pr_reviewer_core::platform::port::ai_provider::{
    AiError, AiProvider, AssistantTurn, KeyCheck, Message, Prompt, Reply, ReplyFailure, StopReason,
};
use pr_reviewer_core::platform::port::ai_providers::AiProviders;
use pr_reviewer_core::platform::port::code_host::{
    Account, ChangedFile, CodeHost, CodeHostError, CommentKind, Commit, IssueComment,
    NewReview as Submission, PullRequest, PullReview, Reaction, RepoName, ReviewComment,
    TokenCheck,
};
use pr_reviewer_core::platform::port::code_reader::{
    CodeReader, CodeReaderError, CommitId, FileContent, Listing, RemoteRepository, SearchResults,
};
use pr_reviewer_core::platform::port::secret_store::{SecretError, SecretKind, SecretStore};
use pr_reviewer_core::platform::port::store::{Store, StoreError, Transactor, Tx};
use pr_reviewer_core::usecase::learn::Learn;
use pr_reviewer_core::usecase::post_review::PostReview;
use pr_reviewer_core::usecase::run_review::RunReview;
use pr_reviewer_core::usecase::scan::{
    DrainQueue, ReadScanStatus, Recover, RepositoryScan, ReviewNow, ReviewNowError, Scan,
    ScanError, ScanNowError, ScanState,
};
use pr_reviewer_core::usecase::schedule::{Next, ScanLoop, Schedule};
use secrecy::{ExposeSecret, SecretString};
use tempfile::TempDir;
use uuid::Uuid;

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn secret(kind: SecretKind) -> String {
    let name = match kind {
        SecretKind::AiKey(provider) => provider.id(),
        SecretKind::GithubToken => "host",
    };
    [name, "value", "under", "test"].join("-")
}

struct Secrets;

struct NoToken;

#[async_trait]
impl SecretStore for NoToken {
    async fn read(&self, _kind: SecretKind) -> Result<Option<SecretString>, SecretError> {
        Ok(None)
    }

    async fn save(&self, _kind: SecretKind, _secret: &SecretString) -> Result<(), SecretError> {
        unreachable!("scanning saves no token")
    }

    async fn delete(&self, _kind: SecretKind) -> Result<(), SecretError> {
        unreachable!("scanning deletes no token")
    }
}

#[async_trait]
impl SecretStore for Secrets {
    async fn read(&self, kind: SecretKind) -> Result<Option<SecretString>, SecretError> {
        Ok(Some(SecretString::from(secret(kind))))
    }

    async fn save(&self, _kind: SecretKind, _secret: &SecretString) -> Result<(), SecretError> {
        unreachable!("scanning saves no token")
    }

    async fn delete(&self, _kind: SecretKind) -> Result<(), SecretError> {
        unreachable!("scanning deletes no token")
    }
}

#[derive(Default)]
struct GitHub {
    pulls: Mutex<Vec<PullRequest>>,
    broken: Mutex<HashSet<String>>,
    refuses_posts: Mutex<bool>,
    unavailable_runs: Mutex<bool>,
    runs: Mutex<Vec<u64>>,
    posted: Mutex<Vec<u64>>,
    seeded: Mutex<Vec<String>>,
    feedback_read: Mutex<Vec<u64>>,
    pull_reads: Mutex<Vec<String>>,
}

impl GitHub {
    fn open(&self, pull: PullRequest) {
        self.pulls.lock().unwrap().push(pull);
    }

    fn runs(&self) -> Vec<u64> {
        let mut runs = self.runs.lock().unwrap().clone();
        runs.sort_unstable();
        runs
    }
}

#[async_trait]
impl CodeHost for GitHub {
    async fn check_token(&self, _token: &SecretString) -> Result<TokenCheck, CodeHostError> {
        Ok(TokenCheck::Accepted(Account {
            id: 1,
            login: "me".to_owned(),
        }))
    }

    async fn head_commit(
        &self,
        _token: &SecretString,
        repo: &RepoName,
    ) -> Result<String, CodeHostError> {
        self.seeded.lock().unwrap().push(repo.name.clone());
        Ok(HEAD.to_owned())
    }

    async fn open_pull_requests(
        &self,
        token: &SecretString,
        repo: &RepoName,
    ) -> Result<Vec<PullRequest>, CodeHostError> {
        self.pull_reads.lock().unwrap().push(repo.name.clone());
        if self.broken.lock().unwrap().contains(&repo.name) {
            return Err(CodeHostError::Forbidden(format!(
                "not with {}",
                token.expose_secret()
            )));
        }
        Ok(self.pulls.lock().unwrap().clone())
    }

    async fn closed_pull_requests(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
    ) -> Result<Vec<PullRequest>, CodeHostError> {
        Ok(Vec::new())
    }

    async fn pull_request(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        number: u64,
    ) -> Result<PullRequest, CodeHostError> {
        Ok(self
            .pulls
            .lock()
            .unwrap()
            .iter()
            .find(|pull| pull.number == number)
            .cloned()
            .expect("an open pull request"))
    }

    async fn changed_files(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        number: u64,
    ) -> Result<Vec<ChangedFile>, CodeHostError> {
        self.runs.lock().unwrap().push(number);
        if *self.unavailable_runs.lock().unwrap() {
            return Err(CodeHostError::Unavailable(503));
        }
        Ok(Vec::new())
    }

    async fn review_comments(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        number: u64,
    ) -> Result<Vec<ReviewComment>, CodeHostError> {
        self.feedback_read.lock().unwrap().push(number);
        Ok(Vec::new())
    }

    async fn issue_comments(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        _number: u64,
    ) -> Result<Vec<IssueComment>, CodeHostError> {
        Ok(Vec::new())
    }

    async fn reviews(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        _number: u64,
    ) -> Result<Vec<PullReview>, CodeHostError> {
        Ok(Vec::new())
    }

    async fn commits(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        _number: u64,
    ) -> Result<Vec<Commit>, CodeHostError> {
        Ok(Vec::new())
    }

    async fn reactions(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        _kind: CommentKind,
        _comment_id: u64,
    ) -> Result<Vec<Reaction>, CodeHostError> {
        Ok(Vec::new())
    }

    async fn has_write_access(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        login: &str,
    ) -> Result<bool, CodeHostError> {
        match login {
            "writer" => Ok(true),
            "gone" => Err(CodeHostError::NotFound("no such user".to_owned())),
            "unknown" => Err(CodeHostError::Forbidden("cannot tell".to_owned())),
            _ => Ok(false),
        }
    }

    async fn create_review(
        &self,
        _token: &SecretString,
        _repo: &RepoName,
        number: u64,
        _review: &Submission,
    ) -> Result<u64, CodeHostError> {
        self.posted.lock().unwrap().push(number);
        if *self.refuses_posts.lock().unwrap() {
            return Err(CodeHostError::Unprocessable("no".to_owned()));
        }
        Ok(500 + number)
    }
}

struct Reader;

#[async_trait]
impl CodeReader for Reader {
    async fn fetch(
        &self,
        _repository: &RemoteRepository,
        _commits: &[CommitId],
        _token: &SecretString,
    ) -> Result<(), CodeReaderError> {
        Ok(())
    }

    async fn read_file(
        &self,
        _repository: &RemoteRepository,
        _commit: &CommitId,
        _path: &str,
        _first_line: usize,
    ) -> Result<FileContent, CodeReaderError> {
        Ok(FileContent {
            text: String::new(),
            note: None,
        })
    }

    async fn search(
        &self,
        _repository: &RemoteRepository,
        _commit: &CommitId,
        _text: &str,
    ) -> Result<SearchResults, CodeReaderError> {
        Ok(SearchResults {
            matches: Vec::new(),
            note: None,
        })
    }

    async fn list(
        &self,
        _repository: &RemoteRepository,
        _commit: &CommitId,
        _directory: &str,
    ) -> Result<Listing, CodeReaderError> {
        Ok(Listing {
            entries: Vec::new(),
            note: None,
        })
    }
}

struct Model {
    echoes_the_key: bool,
}

#[async_trait]
impl AiProvider for Model {
    async fn check_key(&self, _key: &SecretString) -> Result<KeyCheck, AiError> {
        Ok(KeyCheck::Accepted)
    }

    async fn reply(
        &self,
        key: &SecretString,
        _prompt: &Prompt,
        _history: &[Message],
    ) -> Result<Reply, ReplyFailure> {
        if self.echoes_the_key {
            return Err(AiError::InvalidRequest(format!("bad key {}", key.expose_secret())).into());
        }
        Ok(Reply {
            turn: AssistantTurn(serde_json::Value::Null),
            text: r#"{"candidates":[],"verdicts":[],"comments":[],"lessons":[]}"#.to_owned(),
            tool_calls: Vec::new(),
            stop: StopReason::EndTurn,
            usage: Default::default(),
            model: "model-served".to_owned(),
            fell_back: false,
        })
    }
}

struct Providers {
    echoes_the_key: bool,
}

impl AiProviders for Providers {
    fn for_kind(&self, _kind: ProviderKind) -> Arc<dyn AiProvider> {
        Arc::new(Model {
            echoes_the_key: self.echoes_the_key,
        })
    }
}

struct FailsSecondTransaction {
    store: Arc<SqliteStore>,
    begun: AtomicUsize,
}

#[async_trait]
impl Transactor for FailsSecondTransaction {
    async fn begin(&self) -> Result<Box<Tx>, StoreError> {
        if self.begun.fetch_add(1, Ordering::SeqCst) == 1 {
            return Err(StoreError::Failed("busy".to_owned()));
        }
        self.store.begin().await
    }
}

struct App {
    store: Arc<SqliteStore>,
    github: Arc<GitHub>,
    state: Arc<ScanState>,
    wake: Arc<tokio::sync::Notify>,
    echoes_the_key: bool,
    _data: TempDir,
}

impl App {
    async fn new() -> Self {
        let data = TempDir::new().unwrap();
        let store = SqliteStore::open(&data.path().join("test.sqlite"))
            .await
            .unwrap();
        Self {
            store: Arc::new(store),
            github: Arc::new(GitHub::default()),
            state: Arc::new(ScanState::default()),
            wake: Arc::new(tokio::sync::Notify::new()),
            echoes_the_key: false,
            _data: data,
        }
    }

    async fn watch(&self, name: &str, auto_post: bool) -> Uuid {
        let mut repository = Repository::watch(Uuid::new_v4(), "acme".to_owned(), name.to_owned());
        repository.auto_post = auto_post;
        let mut tx = self.store.begin().await.unwrap();
        self.store
            .insert_repository(tx.as_mut(), &repository)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        repository.id
    }

    async fn limit(&self, daily: u32) {
        let settings = Settings::new("model", 1_000, daily).unwrap();
        let mut tx = self.store.begin().await.unwrap();
        self.store
            .save_settings(tx.as_mut(), &settings)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    async fn choose(&self, provider: ProviderKind) {
        let mut settings = Settings::new("model", 1_000, 20).unwrap();
        settings.provider = provider;
        let mut tx = self.store.begin().await.unwrap();
        self.store
            .save_settings(tx.as_mut(), &settings)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    fn scanner(&self) -> Scan {
        self.scanner_with(Arc::new(Secrets))
    }

    fn scanner_with(&self, secrets: Arc<dyn SecretStore>) -> Scan {
        Scan {
            transactor: self.store.clone(),
            store: self.store.clone(),
            secrets,
            host: self.github.clone(),
            learn: Learn {
                transactor: self.store.clone(),
                store: self.store.clone(),
                lessons: self.store.clone(),
                secrets: Arc::new(Secrets),
                host: self.github.clone(),
                reader: Arc::new(Reader),
                providers: Arc::new(Providers {
                    echoes_the_key: self.echoes_the_key,
                }),
            },
            state: self.state.clone(),
            wake: self.wake.clone(),
        }
    }

    async fn scan(&self) {
        self.scanner().run(Utc::now()).await.unwrap();
    }

    fn schedule(&self) -> Schedule {
        Schedule {
            transactor: self.store.clone(),
            store: self.store.clone(),
        }
    }

    async fn configure(&self, interval: u32, auto_scan: bool) {
        let mut settings = Settings::new("model", 1_000, 20).unwrap();
        settings.scan_interval_minutes = interval;
        settings.auto_scan = auto_scan;
        let mut tx = self.store.begin().await.unwrap();
        self.store
            .save_settings(tx.as_mut(), &settings)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    fn queue(&self) -> DrainQueue {
        DrainQueue {
            transactor: self.store.clone(),
            store: self.store.clone(),
            run_review: RunReview {
                transactor: self.store.clone(),
                store: self.store.clone(),
                lessons: self.store.clone(),
                secrets: Arc::new(Secrets),
                host: self.github.clone(),
                reader: Arc::new(Reader),
                steps: self.store.clone(),
                providers: Arc::new(Providers {
                    echoes_the_key: self.echoes_the_key,
                }),
            },
            post_review: PostReview {
                transactor: self.store.clone(),
                store: self.store.clone(),
                secrets: Arc::new(Secrets),
                host: self.github.clone(),
            },
        }
    }

    async fn drain(&self) {
        self.queue().run().await.unwrap();
    }

    async fn recover(&self) {
        Recover {
            transactor: self.store.clone(),
            store: self.store.clone(),
        }
        .run()
        .await
        .unwrap();
    }

    async fn review_now(&self, id: Uuid) -> Result<Review, ReviewNowError> {
        ReviewNow {
            transactor: self.store.clone(),
            store: self.store.clone(),
        }
        .run(id)
        .await
    }

    async fn status(&self, now: DateTime<Utc>) -> Vec<RepositoryScan> {
        ReadScanStatus {
            transactor: self.store.clone(),
            store: self.store.clone(),
            state: self.state.clone(),
        }
        .run(now, PageRequest::new(1, 20))
        .await
        .unwrap()
        .repositories
        .items
    }

    async fn reviews(&self) -> Vec<Review> {
        let mut tx = self.store.begin().await.unwrap();
        let mut reviews = self
            .store
            .reviews(tx.as_mut(), PageRequest::new(1, 100))
            .await
            .unwrap()
            .items;
        reviews.sort_by_key(|review| review.state().number);
        reviews
    }

    async fn numbers(&self) -> Vec<u64> {
        self.reviews()
            .await
            .iter()
            .map(|review| review.state().number)
            .collect()
    }

    async fn statuses(&self) -> Vec<ReviewStatus> {
        self.reviews()
            .await
            .iter()
            .map(|review| review.state().status)
            .collect()
    }

    async fn stored(&self, repository_id: Uuid, number: u64, status: ReviewStatus) -> Uuid {
        let new = NewReview {
            id: Uuid::new_v4(),
            repository_id,
            number,
            title: "Stored".to_owned(),
            head_sha: HEAD.to_owned(),
            created_at: Utc::now(),
        };
        let mut tx = self.store.begin().await.unwrap();
        self.store.insert_review(tx.as_mut(), &new).await.unwrap();
        let mut state = Review::queued(new.clone()).state().clone();
        state.status = status;
        self.store
            .update_review(tx.as_mut(), &Review::restore(state))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        new.id
    }
}

fn pull(number: u64, branch: &str) -> PullRequest {
    PullRequest {
        number,
        title: format!("Change {number}"),
        body: String::new(),
        author: None,
        head_branch: branch.to_owned(),
        head_sha: HEAD.to_owned(),
        head_in_repository: true,
        base_branch: "main".to_owned(),
        base_sha: HEAD.to_owned(),
        draft: false,
        changed_files: Some(0),
        closed: false,
        merged_at: None,
        labels: Vec::new(),
    }
}

fn fork(number: u64, author: &str) -> PullRequest {
    PullRequest {
        head_in_repository: false,
        author: Some(Account {
            id: number,
            login: author.to_owned(),
        }),
        ..pull(number, "task/fork")
    }
}

#[tokio::test]
async fn only_matching_branches_with_a_trusted_head_are_queued() {
    let app = App::new().await;
    let repository = app.watch("web", false).await;
    app.github.open(pull(1, "task/epic/T1"));
    app.github.open(pull(2, "feature/other"));
    app.github.open(fork(3, "stranger"));
    app.github.open(fork(4, "writer"));
    app.github.open(fork(5, "gone"));
    app.github.open(PullRequest {
        author: None,
        ..fork(6, "writer")
    });

    app.scan().await;

    assert_eq!(app.numbers().await, [1, 4]);
    assert_eq!(app.status(Utc::now()).await[0].error, None);
    assert_eq!(app.reviews().await[0].state().repository_id, repository);
}

#[tokio::test]
async fn a_fork_whose_access_cannot_be_read_is_reported_and_the_others_are_still_queued() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(fork(1, "unknown"));
    app.github.open(pull(2, "task/b"));

    app.scan().await;

    assert_eq!(app.numbers().await, [2]);
    let error = app.status(Utc::now()).await[0].error.clone().unwrap();
    assert!(error.contains("cannot tell"), "{error}");
}

#[tokio::test]
async fn overlapping_ticks_and_a_restart_never_review_one_head_twice() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(pull(1, "task/a"));
    app.github.open(pull(2, "task/b"));

    let (first, second) = (app.scanner(), app.scanner());
    let now = Utc::now();
    let (one, two) = tokio::join!(first.run(now), second.run(now));
    assert_eq!(
        [one, two].iter().filter(|run| run.is_ok()).count(),
        1,
        "exactly one scan runs"
    );
    assert_eq!(app.reviews().await.len(), 2);
    let (first, second) = (app.queue(), app.queue());
    let (one, two) = tokio::join!(first.run(), second.run());
    one.unwrap();
    two.unwrap();
    app.recover().await;
    app.scan().await;
    app.drain().await;

    assert_eq!(app.numbers().await, [1, 2]);
    assert_eq!(app.github.runs(), [1, 2]);
}

#[tokio::test]
async fn a_restart_queues_running_reviews_again_and_returns_posting_ones_to_draft() {
    let app = App::new().await;
    let repository = app.watch("web", true).await;
    for (number, status) in [
        (1, ReviewStatus::Running),
        (2, ReviewStatus::Posting),
        (3, ReviewStatus::Draft),
        (4, ReviewStatus::Failed),
    ] {
        app.stored(repository, number, status).await;
    }

    app.recover().await;

    assert_eq!(
        app.statuses().await,
        [
            ReviewStatus::Queued,
            ReviewStatus::Draft,
            ReviewStatus::Draft,
            ReviewStatus::Failed
        ]
    );
    assert!(app.reviews().await[1].state().reason.is_some());
}

#[tokio::test]
async fn every_interrupted_review_is_recovered_when_there_are_more_than_a_page() {
    let app = App::new().await;
    let repository = app.watch("web", false).await;
    for number in 1..=101 {
        app.stored(repository, number, ReviewStatus::Running).await;
    }

    app.recover().await;

    let mut tx = app.store.begin().await.unwrap();
    let left = app
        .store
        .reviews_with_status(tx.as_mut(), ReviewStatus::Running, PageRequest::new(1, 1))
        .await
        .unwrap();
    assert_eq!(left.total, 0);
}

#[tokio::test]
async fn a_restarted_post_stays_a_draft_even_with_auto_post_on() {
    let app = App::new().await;
    let repository = app.watch("web", true).await;
    app.github.open(pull(1, "task/a"));
    app.stored(repository, 1, ReviewStatus::Posting).await;

    app.recover().await;
    app.scan().await;
    app.drain().await;

    assert_eq!(app.statuses().await, [ReviewStatus::Draft]);
    assert!(app.github.posted.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_fresh_draft_is_posted_only_with_auto_post_on() {
    for (auto_post, expected, posts) in [
        (true, ReviewStatus::Posted, vec![1]),
        (false, ReviewStatus::Draft, vec![]),
    ] {
        let app = App::new().await;
        app.watch("web", auto_post).await;
        app.github.open(pull(1, "task/a"));

        app.scan().await;
        app.drain().await;

        assert_eq!(app.statuses().await, [expected], "{auto_post}");
        assert_eq!(*app.github.posted.lock().unwrap(), posts, "{auto_post}");
    }
}

#[tokio::test]
async fn a_failed_auto_post_leaves_a_draft_that_is_not_posted_again() {
    let app = App::new().await;
    app.watch("web", true).await;
    app.github.open(pull(1, "task/a"));
    *app.github.refuses_posts.lock().unwrap() = true;

    app.scan().await;
    app.drain().await;
    app.scan().await;
    app.drain().await;

    let review = app.reviews().await.remove(0);
    assert_eq!(review.state().status, ReviewStatus::Draft);
    assert!(review.state().reason.is_some());
    assert_eq!(*app.github.posted.lock().unwrap(), [1]);
}

#[tokio::test]
async fn one_repository_failing_does_not_stop_the_others_and_its_error_hides_the_token() {
    let app = App::new().await;
    let broken = app.watch("api", false).await;
    let healthy = app.watch("web", false).await;
    app.github.broken.lock().unwrap().insert("api".to_owned());
    app.github.open(pull(1, "task/a"));

    app.scan().await;

    let status = app.status(Utc::now()).await;
    assert_eq!(status[0].repository_id, broken);
    let error = status[0].error.clone().unwrap();
    assert!(error.contains("not with [token]"), "{error}");
    assert_eq!(
        (status[1].repository_id, &status[1].error),
        (healthy, &None)
    );
    assert_eq!(app.reviews().await[0].state().repository_id, healthy);

    app.github.broken.lock().unwrap().clear();
    app.scan().await;

    assert_eq!(app.status(Utc::now()).await[0].error, None);
}

#[tokio::test]
async fn a_failing_provider_call_leaves_neither_its_key_nor_the_github_token_in_the_status() {
    for provider in ProviderKind::ALL {
        let mut app = App::new().await;
        app.echoes_the_key = true;
        app.choose(provider).await;
        let repository = app.watch("api", false).await;

        app.scan().await;

        let status = app.status(Utc::now()).await;
        assert_eq!(status[0].repository_id, repository);
        let error = status[0].error.clone().unwrap();
        assert!(error.contains("bad key [token]"), "{provider:?}: {error}");
        assert!(
            !error.contains(&secret(SecretKind::AiKey(provider))),
            "{error}"
        );
    }
}

struct SwitchesAfterAsking {
    store: Arc<SqliteStore>,
}

impl AiProviders for SwitchesAfterAsking {
    fn for_kind(&self, kind: ProviderKind) -> Arc<dyn AiProvider> {
        let store = self.store.clone();
        let other = ProviderKind::ALL
            .into_iter()
            .find(|candidate| *candidate != kind)
            .unwrap();
        tokio::task::block_in_place(|| {
            tokio::runtime::Handle::current().block_on(async {
                let mut settings = Settings::new("model", 1_000, 20).unwrap();
                settings.provider = other;
                let mut tx = store.begin().await.unwrap();
                store.save_settings(tx.as_mut(), &settings).await.unwrap();
                tx.commit().await.unwrap();
            })
        });
        Arc::new(Model {
            echoes_the_key: true,
        })
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_changed_while_the_learn_call_ran_still_has_its_key_hidden() {
    let app = App::new().await;
    app.choose(ProviderKind::Gemini).await;
    app.watch("api", false).await;
    let mut scanner = app.scanner();
    scanner.learn.providers = Arc::new(SwitchesAfterAsking {
        store: app.store.clone(),
    });

    scanner.run(Utc::now()).await.unwrap();

    let error = app.status(Utc::now()).await[0].error.clone().unwrap();
    assert!(error.contains("bad key [token]"), "{error}");
    assert!(
        !error.contains(&secret(SecretKind::AiKey(ProviderKind::Gemini))),
        "{error}"
    );
}

#[tokio::test]
async fn each_scan_runs_the_learn_pass_and_a_new_repository_gets_the_first_one() {
    let app = App::new().await;
    let first = app.watch("api", false).await;
    let posted = app.stored(first, 9, ReviewStatus::Posted).await;
    let mut tx = app.store.begin().await.unwrap();
    let review = app
        .store
        .review(tx.as_mut(), posted)
        .await
        .unwrap()
        .unwrap();
    let mut state = review.state().clone();
    state.github = Some(pr_reviewer_core::domain::review::GithubIds {
        review_id: 1,
        comment_ids: Vec::new(),
    });
    app.store
        .update_review(tx.as_mut(), &Review::restore(state))
        .await
        .unwrap();
    tx.commit().await.unwrap();

    app.scan().await;
    app.watch("web", false).await;
    app.scan().await;

    assert_eq!(*app.github.seeded.lock().unwrap(), ["api", "web"]);
    assert_eq!(*app.github.feedback_read.lock().unwrap(), [9, 9]);
}

#[tokio::test]
async fn the_daily_limit_stops_queueing_until_a_day_has_passed() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.limit(2).await;
    for number in [3, 1, 2] {
        app.github.open(pull(number, "task/a"));
    }
    let now = Utc::now();

    assert!(!app.status(now).await[0].daily_limit_reached);
    app.scanner().run(now).await.unwrap();
    app.scanner().run(now).await.unwrap();

    assert_eq!(app.numbers().await, [1, 2]);
    assert!(app.status(now).await[0].daily_limit_reached);

    let tomorrow = now + TimeDelta::hours(25);
    assert!(!app.status(tomorrow).await[0].daily_limit_reached);
    app.scanner().run(tomorrow).await.unwrap();

    assert_eq!(app.numbers().await, [1, 2, 3]);
}

#[tokio::test]
async fn each_watched_repository_has_its_own_daily_limit() {
    let app = App::new().await;
    app.watch("api", false).await;
    app.watch("web", false).await;
    app.limit(2).await;
    for number in [1, 2, 3] {
        app.github.open(pull(number, "task/a"));
    }
    let now = Utc::now();

    app.scanner().run(now).await.unwrap();

    assert_eq!(app.numbers().await, [1, 1, 2, 2]);
    let reached: Vec<bool> = app
        .status(now)
        .await
        .iter()
        .map(|repository| repository.daily_limit_reached)
        .collect();
    assert_eq!(reached, [true, true]);
}

#[tokio::test]
async fn a_draft_that_cannot_be_auto_posted_for_a_store_error_does_not_stop_the_drain() {
    let app = App::new().await;
    app.watch("web", true).await;
    app.github.open(pull(1, "task/a"));
    app.github.open(pull(2, "task/b"));
    app.scan().await;
    let mut queue = app.queue();
    queue.transactor = Arc::new(FailsSecondTransaction {
        store: app.store.clone(),
        begun: AtomicUsize::new(0),
    });

    queue.run().await.unwrap();

    assert_eq!(app.github.runs(), [1, 2]);
    assert_eq!(app.github.posted.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_review_queued_again_by_a_transient_failure_waits_for_the_next_drain() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(pull(1, "task/a"));
    *app.github.unavailable_runs.lock().unwrap() = true;
    app.scan().await;

    app.drain().await;

    let review = app.reviews().await.remove(0);
    assert_eq!(
        (review.state().status, review.state().attempts),
        (ReviewStatus::Queued, 1)
    );
}

#[tokio::test]
async fn only_a_failed_review_is_queued_again_and_its_attempts_start_over() {
    let app = App::new().await;
    let repository = app.watch("web", false).await;
    let failed = app.stored(repository, 1, ReviewStatus::Failed).await;

    let review = app.review_now(failed).await.unwrap();

    assert_eq!(
        (review.state().status, review.state().attempts),
        (ReviewStatus::Queued, 0)
    );
    assert_eq!(app.statuses().await, [ReviewStatus::Queued]);
    assert!(matches!(
        app.review_now(failed).await,
        Err(ReviewNowError::NotFailed(_))
    ));
    for (number, status) in [
        (2, ReviewStatus::Running),
        (3, ReviewStatus::Draft),
        (4, ReviewStatus::Posting),
        (5, ReviewStatus::Posted),
        (6, ReviewStatus::Stale),
    ] {
        let id = app.stored(repository, number, status).await;
        assert!(
            matches!(app.review_now(id).await, Err(ReviewNowError::NotFailed(_))),
            "{status:?}"
        );
    }
    assert_eq!(
        app.review_now(Uuid::nil()).await,
        Err(ReviewNowError::UnknownReview)
    );
}

struct CannotBegin;

#[async_trait]
impl Transactor for CannotBegin {
    async fn begin(&self) -> Result<Box<Tx>, StoreError> {
        Err(StoreError::Failed("locked".to_owned()))
    }
}

#[tokio::test]
async fn the_schedule_scans_at_once_when_nothing_has_run_and_then_waits_for_the_interval() {
    let app = App::new().await;
    app.configure(30, true).await;
    let now = Utc::now();
    assert_eq!(app.schedule().next(now, None).await, Next::ScanNow);
    let started = now - TimeDelta::minutes(10);
    assert_eq!(
        app.schedule().next(now, Some(started)).await,
        Next::At(started + TimeDelta::minutes(30))
    );
    let later = started + TimeDelta::minutes(30);
    assert_eq!(
        app.schedule().next(later, Some(started)).await,
        Next::ScanNow
    );
}

#[tokio::test]
async fn a_saved_interval_moves_the_next_scan_time_without_a_restart() {
    let app = App::new().await;
    let now = Utc::now();
    let started = now - TimeDelta::minutes(10);
    app.configure(30, true).await;
    assert_eq!(
        app.schedule().next(now, Some(started)).await,
        Next::At(started + TimeDelta::minutes(30))
    );
    app.configure(5, true).await;
    assert_eq!(app.schedule().next(now, Some(started)).await, Next::ScanNow);
    app.configure(60, true).await;
    assert_eq!(
        app.schedule().next(now, Some(started)).await,
        Next::At(started + TimeDelta::minutes(60))
    );
}

#[tokio::test]
async fn with_automatic_scan_off_the_schedule_waits_to_be_woken_and_queued_reviews_still_run() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(pull(1, "task/a"));
    app.scan().await;
    app.configure(5, false).await;
    let long_ago = Utc::now() - TimeDelta::days(1);
    assert_eq!(
        app.schedule().next(Utc::now(), None).await,
        Next::UntilWoken
    );
    assert_eq!(
        app.schedule().next(Utc::now(), Some(long_ago)).await,
        Next::UntilWoken
    );
    app.drain().await;
    assert_eq!(app.reviews().await[0].state().status, ReviewStatus::Draft);
}

#[tokio::test]
async fn unreadable_settings_make_the_schedule_retry_in_five_minutes() {
    let app = App::new().await;
    let schedule = Schedule {
        transactor: Arc::new(CannotBegin),
        store: app.store.clone(),
    };
    assert_eq!(
        schedule.next(Utc::now(), None).await,
        Next::RetryIn(TimeDelta::minutes(5))
    );
}

#[tokio::test]
async fn a_scan_that_finds_another_running_returns_already_scanning_and_reads_nothing() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(pull(1, "task/a"));
    let claim = app.state.claim().unwrap();
    assert_eq!(app.state.last_started_at(), None);
    assert_eq!(
        app.scanner().run(Utc::now()).await,
        Err(ScanError::AlreadyScanning)
    );
    assert!(app.reviews().await.is_empty());
    drop(claim);
    app.scan().await;
    assert_eq!(app.reviews().await.len(), 1);
}

#[tokio::test]
async fn only_one_of_two_claims_made_at_once_succeeds() {
    let state = Arc::new(ScanState::default());
    let first = state.claim();
    assert!(first.is_some());
    assert!(state.claim().is_none());
    drop(first);
    assert!(state.claim().is_some());
}

#[tokio::test]
async fn a_scan_that_panics_clears_the_scanning_flag() {
    let state = Arc::new(ScanState::default());
    let held = state.clone();
    let panicked = tokio::spawn(async move {
        let _claim = held.claim().unwrap();
        panic!("the scan blew up");
    })
    .await;
    assert!(panicked.is_err());
    assert!(state.claim().is_some());
}

#[tokio::test]
async fn a_finished_scan_records_its_start_time_and_frees_the_flag() {
    let app = App::new().await;
    let started = Utc::now() - TimeDelta::minutes(3);
    let scanner = app.scanner();
    let running = tokio::spawn(async move { scanner.run(started).await });
    running.await.unwrap().unwrap();
    assert_eq!(app.state.last_started_at(), Some(started));
    assert!(app.state.claim().is_some());
}

#[tokio::test]
async fn a_tick_that_meets_a_running_scan_waits_without_looping_and_resumes_when_it_ends() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(pull(1, "task/a"));
    let claim = app.state.claim().unwrap();
    let scan_loop = Arc::new(ScanLoop {
        schedule: app.schedule(),
        scan: app.scanner(),
        state: app.state.clone(),
        wake: app.wake.clone(),
        queued: Arc::new(tokio::sync::Notify::new()),
    });
    let ticking = tokio::spawn({
        let scan_loop = scan_loop.clone();
        async move { scan_loop.step(Utc::now()).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert!(!ticking.is_finished());
    assert!(app.reviews().await.is_empty());
    drop(claim);
    app.scan().await;
    tokio::time::timeout(std::time::Duration::from_secs(5), ticking)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn the_start_time_is_recorded_only_when_a_scan_finishes() {
    let app = App::new().await;
    let started = Utc::now() - TimeDelta::minutes(3);
    drop(app.state.claim());
    assert_eq!(app.state.last_started_at(), None);
    app.scanner().run(started).await.unwrap();
    assert_eq!(app.state.last_started_at(), Some(started));
}

async fn with_feedback(app: &App, repository_id: Uuid, number: u64) {
    let posted = app
        .stored(repository_id, number, ReviewStatus::Posted)
        .await;
    let mut tx = app.store.begin().await.unwrap();
    let review = app
        .store
        .review(tx.as_mut(), posted)
        .await
        .unwrap()
        .unwrap();
    let mut state = review.state().clone();
    state.github = Some(pr_reviewer_core::domain::review::GithubIds {
        review_id: 1,
        comment_ids: Vec::new(),
    });
    app.store
        .update_review(tx.as_mut(), &Review::restore(state))
        .await
        .unwrap();
    tx.commit().await.unwrap();
}

fn learned(app: &App) -> (Vec<String>, Vec<u64>) {
    let mut seeded = app.github.seeded.lock().unwrap().clone();
    seeded.sort();
    let mut feedback = app.github.feedback_read.lock().unwrap().clone();
    feedback.sort_unstable();
    (seeded, feedback)
}

async fn scan_now(app: &App, target: Option<Uuid>, now: DateTime<Utc>) -> Result<(), ScanNowError> {
    let scanner = app.scanner();
    let prepared = scanner.prepare(target, now).await?;
    scanner.run_prepared(prepared, now).await;
    Ok(())
}

#[tokio::test]
async fn scan_now_for_all_queues_what_a_scheduled_scan_queues_and_learns() {
    let scheduled = App::new().await;
    let manual = App::new().await;
    for app in [&scheduled, &manual] {
        let api = app.watch("api", false).await;
        app.watch("web", false).await;
        with_feedback(app, api, 9).await;
        app.limit(3).await;
        for number in [3, 1, 2] {
            app.github.open(pull(number, "task/a"));
        }
    }
    let now = Utc::now();

    scheduled.scanner().run(now).await.unwrap();
    scan_now(&manual, None, now).await.unwrap();

    assert_eq!(manual.numbers().await, scheduled.numbers().await);
    assert_eq!(manual.numbers().await, [1, 1, 2, 2, 3, 9]);
    assert_eq!(learned(&manual), learned(&scheduled));
    assert_eq!(
        learned(&manual),
        (vec!["api".to_owned(), "web".to_owned()], vec![9])
    );
    assert_eq!(manual.state.last_started_at(), Some(now));
}

#[tokio::test]
async fn scan_now_for_one_repository_queues_and_learns_only_that_one() {
    let app = App::new().await;
    let api = app.watch("api", false).await;
    let web = app.watch("web", false).await;
    with_feedback(&app, api, 8).await;
    with_feedback(&app, web, 9).await;
    app.github.open(pull(1, "task/a"));

    scan_now(&app, Some(web), Utc::now()).await.unwrap();

    assert_eq!(app.numbers().await, [1, 8, 9]);
    assert_eq!(learned(&app), (vec!["web".to_owned()], vec![9]));
}

#[tokio::test]
async fn a_scan_now_while_one_runs_is_refused_and_two_at_once_start_one() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(pull(1, "task/a"));
    let scanner = app.scanner();
    let now = Utc::now();

    let (first, second) = tokio::join!(scanner.prepare(None, now), scanner.prepare(None, now));

    let (started, refused) = match (first, second) {
        (Ok(started), Err(refused)) | (Err(refused), Ok(started)) => (started, refused),
        _ => panic!("exactly one of two concurrent scans starts"),
    };
    assert_eq!(refused, ScanNowError::AlreadyScanning);
    assert!(app.reviews().await.is_empty());
    scanner.run_prepared(started, now).await;
    assert_eq!(app.reviews().await.len(), 1);
    assert_eq!(*app.github.pull_reads.lock().unwrap(), ["web"]);
    assert!(app.state.claim().is_some());
}

#[tokio::test]
async fn a_scan_now_without_a_token_names_the_token_queues_nothing_and_frees_the_flag() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(pull(1, "task/a"));

    let refused = app
        .scanner_with(Arc::new(NoToken))
        .prepare(None, Utc::now())
        .await;

    match refused {
        Err(ScanNowError::Token(reason)) => assert!(reason.contains("token"), "{reason}"),
        other => panic!("expected a token refusal, got {:?}", other.err()),
    }
    assert!(app.reviews().await.is_empty());
    assert!(app.state.claim().is_some());
}

#[tokio::test]
async fn a_scan_now_with_every_repository_at_its_limit_is_refused_and_queues_nothing() {
    let app = App::new().await;
    let api = app.watch("api", false).await;
    let web = app.watch("web", false).await;
    app.limit(1).await;
    app.stored(api, 9, ReviewStatus::Draft).await;
    app.stored(web, 9, ReviewStatus::Draft).await;
    app.github.open(pull(1, "task/a"));

    let refused = scan_now(&app, None, Utc::now()).await;

    assert_eq!(refused, Err(ScanNowError::DailyLimitReached));
    assert_eq!(app.numbers().await, [9, 9]);
    assert!(app.github.seeded.lock().unwrap().is_empty());
    assert!(app.state.claim().is_some());
}

#[tokio::test]
async fn a_scan_now_with_one_repository_under_its_limit_queues_for_that_one_but_learns_for_both() {
    let app = App::new().await;
    let api = app.watch("api", false).await;
    app.watch("web", false).await;
    app.limit(2).await;
    with_feedback(&app, api, 9).await;
    app.stored(api, 10, ReviewStatus::Draft).await;
    app.github.open(pull(1, "task/a"));

    scan_now(&app, None, Utc::now()).await.unwrap();

    assert_eq!(app.numbers().await, [1, 9, 10]);
    assert_eq!(*app.github.pull_reads.lock().unwrap(), ["web"]);
    assert_eq!(
        learned(&app),
        (vec!["api".to_owned(), "web".to_owned()], vec![9])
    );
}

#[tokio::test]
async fn a_scan_now_for_an_unknown_repository_fails_and_frees_the_flag() {
    let app = App::new().await;
    app.watch("web", false).await;
    app.github.open(pull(1, "task/a"));

    let refused = scan_now(&app, Some(Uuid::new_v4()), Utc::now()).await;

    assert_eq!(refused, Err(ScanNowError::UnknownRepository));
    assert!(app.reviews().await.is_empty());
    assert!(app.state.claim().is_some());
}

#[tokio::test]
async fn a_finished_scan_now_wakes_the_scanner_loop() {
    let app = App::new().await;
    app.watch("web", false).await;

    scan_now(&app, None, Utc::now()).await.unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(2), app.wake.notified())
        .await
        .expect("the loop is woken when the scan ends");
}
