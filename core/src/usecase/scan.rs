use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use chrono::{DateTime, TimeDelta, Utc};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::Notify;
use uuid::Uuid;

use crate::domain::pagination::{MAX_PER_PAGE, Page, PageRequest};
use crate::domain::provider::ProviderKind;
use crate::domain::repository::Repository;
use crate::domain::review::{IllegalTransition, NewReview, Review, ReviewStatus};
use crate::platform::port::code_host::{CodeHost, CodeHostError, PullRequest, RepoName};
use crate::platform::port::secret_store::{SecretKind, SecretStore};
use crate::platform::port::store::{Store, StoreError, Transactor, Tx};
use crate::usecase::backoff::with_backoff;
use crate::usecase::learn::Learn;
use crate::usecase::post_review::PostReview;
use crate::usecase::record_outcomes::RecordOutcomes;
use crate::usecase::run_review::RunReview;

const DAILY_WINDOW: TimeDelta = TimeDelta::hours(24);
const INTERRUPTED_POST: &str = "the app closed while the review was being posted";

#[derive(Default)]
struct Progress {
    scanning: bool,
    last_started_at: Option<DateTime<Utc>>,
    last_finished_at: Option<DateTime<Utc>>,
    errors: HashMap<Uuid, String>,
}

#[derive(Default)]
pub struct ScanState(Mutex<Progress>);

impl ScanState {
    fn progress(&self) -> MutexGuard<'_, Progress> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn last_started_at(&self) -> Option<DateTime<Utc>> {
        self.progress().last_started_at
    }

    pub fn claim(self: &Arc<Self>) -> Option<ScanClaim> {
        let mut progress = self.progress();
        if progress.scanning {
            return None;
        }
        progress.scanning = true;
        Some(ScanClaim {
            state: self.clone(),
        })
    }

    fn record(&self, repository_id: Uuid, error: Option<String>) {
        let mut progress = self.progress();
        match error {
            Some(error) => progress.errors.insert(repository_id, error),
            None => progress.errors.remove(&repository_id),
        };
    }
}

pub struct ScanClaim {
    state: Arc<ScanState>,
}

impl Drop for ScanClaim {
    fn drop(&mut self) {
        self.state.progress().scanning = false;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScanError {
    #[error("a scan is already running")]
    AlreadyScanning,
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ScanNowError {
    #[error("a scan is already running")]
    AlreadyScanning,
    #[error("the repository is not watched")]
    UnknownRepository,
    #[error("every repository has reached its daily review limit")]
    DailyLimitReached,
    #[error("the GitHub token could not be read: {0}")]
    Token(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

struct Target {
    repository: Repository,
    may_queue: bool,
}

pub struct PreparedScan {
    claim: ScanClaim,
    targets: Vec<Target>,
}

pub struct Scan {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub secrets: Arc<dyn SecretStore>,
    pub host: Arc<dyn CodeHost>,
    pub learn: Learn,
    pub outcomes: RecordOutcomes,
    pub state: Arc<ScanState>,
    pub wake: Arc<Notify>,
}

impl Scan {
    pub async fn run(&self, now: DateTime<Utc>) -> Result<(), ScanError> {
        let claim = self.state.claim().ok_or(ScanError::AlreadyScanning)?;
        let repositories = self.repositories().await;
        if let Ok(repositories) = &repositories {
            let targets = repositories
                .iter()
                .cloned()
                .map(|repository| Target {
                    repository,
                    may_queue: true,
                })
                .collect();
            self.every_repository(targets, now).await;
        }
        {
            let mut progress = self.state.progress();
            progress.last_started_at = Some(now);
            progress.last_finished_at = Some(now);
        }
        drop(claim);
        self.wake.notify_one();
        repositories?;
        Ok(())
    }

    pub async fn prepare(
        &self,
        target: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<PreparedScan, ScanNowError> {
        let claim = self.state.claim().ok_or(ScanNowError::AlreadyScanning)?;
        let targets = self.targets(target, now).await?;
        match self.secrets.read(SecretKind::GithubToken).await {
            Ok(Some(_)) => Ok(PreparedScan { claim, targets }),
            Ok(None) => Err(ScanNowError::Token("no GitHub token is saved".to_owned())),
            Err(error) => Err(ScanNowError::Token(error.to_string())),
        }
    }

    pub async fn run_prepared(&self, prepared: PreparedScan, now: DateTime<Utc>) {
        let PreparedScan { claim, targets } = prepared;
        self.every_repository(targets, now).await;
        {
            let mut progress = self.state.progress();
            progress.last_started_at = Some(now);
            progress.last_finished_at = Some(now);
        }
        drop(claim);
        self.wake.notify_one();
    }

    async fn targets(
        &self,
        target: Option<Uuid>,
        now: DateTime<Utc>,
    ) -> Result<Vec<Target>, ScanNowError> {
        let mut tx = self.transactor.begin().await?;
        let limit = u64::from(self.store.settings(&mut *tx).await?.daily_review_limit);
        let targets = match target {
            Some(id) => vec![
                self.store
                    .repository(&mut *tx, id)
                    .await?
                    .ok_or(ScanNowError::UnknownRepository)?,
            ],
            None => self.all_repositories(&mut tx).await?,
        };
        let mut found = Vec::new();
        for repository in targets {
            let queued = self
                .store
                .reviews_created_since(&mut *tx, repository.id, now - DAILY_WINDOW)
                .await?;
            found.push(Target {
                repository,
                may_queue: queued < limit,
            });
        }
        tx.commit().await?;
        if found.iter().all(|target| !target.may_queue) {
            return Err(ScanNowError::DailyLimitReached);
        }
        Ok(found)
    }

    async fn every_repository(&self, targets: Vec<Target>, now: DateTime<Utc>) {
        for Target {
            repository,
            may_queue,
        } in targets
        {
            let queued = if may_queue {
                self.queue(&repository, now).await.err()
            } else {
                None
            };
            let learned = match self.learn.run(repository.id, now).await {
                Ok(_) => None,
                Err(error) => Some(error.to_string()),
            };
            let recorded = match self.outcomes.run(&repository, now).await {
                Ok(()) => None,
                Err(error) => Some(error.to_string()),
            };
            let failures: Vec<String> = queued.into_iter().chain(learned).chain(recorded).collect();
            let error = match (!failures.is_empty()).then(|| failures.join("; ")) {
                Some(error) => Some(self.hidden(error).await),
                None => None,
            };
            if let Some(error) = &error {
                tracing::warn!(repository = %repository.id, %error, "the scan failed");
            }
            self.state.record(repository.id, error);
        }
    }

    async fn repositories(&self) -> Result<Vec<Repository>, StoreError> {
        let mut tx = self.transactor.begin().await?;
        let repositories = self.all_repositories(&mut tx).await?;
        tx.commit().await?;
        Ok(repositories)
    }

    async fn all_repositories(&self, tx: &mut Box<Tx>) -> Result<Vec<Repository>, StoreError> {
        let mut repositories = Vec::new();
        for page in 1.. {
            let found = self
                .store
                .repositories(&mut **tx, PageRequest::new(page, MAX_PER_PAGE))
                .await?;
            let last = found.items.len() < MAX_PER_PAGE as usize;
            repositories.extend(found.items);
            if last {
                break;
            }
        }
        Ok(repositories)
    }

    async fn queue(&self, repository: &Repository, now: DateTime<Utc>) -> Result<(), String> {
        let token = self
            .secrets
            .read(SecretKind::GithubToken)
            .await
            .map_err(|error| error.to_string())?
            .ok_or("no GitHub token is saved")?;
        let repo = RepoName {
            owner: repository.owner.clone(),
            name: repository.name.clone(),
        };
        let pulls = with_backoff(|| self.host.open_pull_requests(&token, &repo))
            .await
            .map_err(|error| error.to_string())?;
        let mut trusted = Vec::new();
        let mut unchecked = None;
        for pull in pulls {
            if !repository.reviews_branch(&pull.head_branch) {
                continue;
            }
            match self.is_trusted(&token, &repo, &pull).await {
                Ok(true) => trusted.push(pull),
                Ok(false) => {}
                Err(error) => unchecked = Some(error.to_string()),
            }
        }
        trusted.sort_by_key(|pull| pull.number);
        self.insert(repository.id, trusted, now)
            .await
            .map_err(|error| error.to_string())?;
        unchecked.map_or(Ok(()), Err)
    }

    async fn is_trusted(
        &self,
        token: &SecretString,
        repo: &RepoName,
        pull: &PullRequest,
    ) -> Result<bool, CodeHostError> {
        if pull.head_in_repository {
            return Ok(true);
        }
        let Some(author) = &pull.author else {
            return Ok(false);
        };
        match with_backoff(|| self.host.has_write_access(token, repo, &author.login)).await {
            Err(CodeHostError::NotFound(_)) => Ok(false),
            answered => answered,
        }
    }

    async fn insert(
        &self,
        repository_id: Uuid,
        pulls: Vec<PullRequest>,
        now: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        let mut tx = self.transactor.begin().await?;
        let limit = u64::from(self.store.settings(&mut *tx).await?.daily_review_limit);
        let mut queued = self
            .store
            .reviews_created_since(&mut *tx, repository_id, now - DAILY_WINDOW)
            .await?;
        for pull in pulls {
            if queued >= limit {
                break;
            }
            let review = NewReview {
                id: Uuid::new_v4(),
                repository_id,
                number: pull.number,
                title: pull.title,
                head_sha: pull.head_sha,
                created_at: now,
            };
            if self.store.insert_review(&mut *tx, &review).await? {
                queued += 1;
            }
        }
        tx.commit().await
    }

    async fn hidden(&self, mut reason: String) -> String {
        let kinds = ProviderKind::ALL
            .into_iter()
            .map(SecretKind::AiKey)
            .chain([SecretKind::GithubToken]);
        for kind in kinds {
            if let Ok(Some(secret)) = self.secrets.read(kind).await
                && !secret.expose_secret().is_empty()
            {
                reason = reason.replace(secret.expose_secret(), "[token]");
            }
        }
        reason
    }
}

pub struct Recover {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl Recover {
    pub async fn run(&self) -> Result<(), StoreError> {
        let mut tx = self.transactor.begin().await?;
        self.release(
            &mut tx,
            ReviewStatus::Running,
            Review::requeue_after_restart,
        )
        .await?;
        self.release(&mut tx, ReviewStatus::Posting, |review| {
            review.return_to_draft(Some(INTERRUPTED_POST.to_owned()))
        })
        .await?;
        tx.commit().await
    }

    async fn release(
        &self,
        tx: &mut Box<Tx>,
        status: ReviewStatus,
        change: impl Fn(&mut Review) -> Result<(), IllegalTransition>,
    ) -> Result<(), StoreError> {
        loop {
            let found = self
                .store
                .reviews_with_status(&mut **tx, status, PageRequest::new(1, MAX_PER_PAGE))
                .await?;
            if found.items.is_empty() {
                return Ok(());
            }
            for mut review in found.items {
                change(&mut review).map_err(|error| StoreError::Failed(error.to_string()))?;
                self.store.update_review(&mut **tx, &review).await?;
            }
        }
    }
}

pub struct DrainQueue {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub run_review: RunReview,
    pub post_review: PostReview,
}

impl DrainQueue {
    pub async fn run(&self) -> Result<(), StoreError> {
        let mut tried = Vec::new();
        while let Some(id) = self.claim(&tried).await? {
            tried.push(id);
            match self.run_review.run(id).await {
                Ok(review) if review.state().status == ReviewStatus::Draft => {
                    if let Err(error) = self.auto_post(&review).await {
                        tracing::error!(review = %id, %error, "the draft could not be auto-posted");
                    }
                }
                Ok(_) => {}
                Err(error) => tracing::error!(review = %id, %error, "the review could not run"),
            }
        }
        Ok(())
    }

    async fn claim(&self, tried: &[Uuid]) -> Result<Option<Uuid>, StoreError> {
        let mut tx = self.transactor.begin().await?;
        let claimed = self.store.claim_queued_review(&mut *tx, tried).await?;
        tx.commit().await?;
        Ok(claimed.map(|review| review.state().id))
    }

    async fn auto_post(&self, review: &Review) -> Result<(), StoreError> {
        let mut tx = self.transactor.begin().await?;
        let repository = self
            .store
            .repository(&mut *tx, review.state().repository_id)
            .await?;
        tx.commit().await?;
        if repository.is_some_and(|repository| repository.auto_post)
            && let Err(error) = self.post_review.post(review.state().id).await
        {
            tracing::warn!(review = %review.state().id, %error, "the draft was not posted");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReviewNowError {
    #[error("there is no such review")]
    UnknownReview,
    #[error(transparent)]
    NotFailed(#[from] IllegalTransition),
    #[error(transparent)]
    Store(#[from] StoreError),
}

pub struct ReviewNow {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
}

impl ReviewNow {
    pub async fn run(&self, review_id: Uuid) -> Result<Review, ReviewNowError> {
        let mut tx = self.transactor.begin().await?;
        let mut review = self
            .store
            .review(&mut *tx, review_id)
            .await?
            .ok_or(ReviewNowError::UnknownReview)?;
        review.review_now()?;
        self.store.update_review(&mut *tx, &review).await?;
        tx.commit().await?;
        Ok(review)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryScan {
    pub repository_id: Uuid,
    pub daily_limit_reached: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanStatus {
    pub scanning: bool,
    pub last_finished_at: Option<DateTime<Utc>>,
    pub repositories: Page<RepositoryScan>,
}

pub struct ReadScanStatus {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub state: Arc<ScanState>,
}

impl ReadScanStatus {
    pub async fn run(
        &self,
        now: DateTime<Utc>,
        page: PageRequest,
    ) -> Result<ScanStatus, StoreError> {
        let mut tx = self.transactor.begin().await?;
        let limit = u64::from(self.store.settings(&mut *tx).await?.daily_review_limit);
        let found = self.store.repositories(&mut *tx, page).await?;
        let mut reached = Vec::new();
        for repository in &found.items {
            let queued = self
                .store
                .reviews_created_since(&mut *tx, repository.id, now - DAILY_WINDOW)
                .await?;
            reached.push((repository.id, queued >= limit));
        }
        tx.commit().await?;
        let progress = self.state.progress();
        let items = reached
            .into_iter()
            .map(|(repository_id, daily_limit_reached)| RepositoryScan {
                repository_id,
                daily_limit_reached,
                error: progress.errors.get(&repository_id).cloned(),
            })
            .collect();
        Ok(ScanStatus {
            scanning: progress.scanning,
            last_finished_at: progress.last_finished_at,
            repositories: Page {
                items,
                total: found.total,
                request: found.request,
            },
        })
    }
}
