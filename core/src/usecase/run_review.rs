use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use secrecy::{ExposeSecret, SecretString};
use uuid::Uuid;

use crate::domain::anchoring::{
    DroppedCandidate, PlacedFinding, clean_text, close_fence, place_of, with_flow,
};
use crate::domain::budget::{TokenBudget, Usage};
use crate::domain::complexity::{Complexity, FileChange};
use crate::domain::finding::{Finding, Location, Placement, TrailRole, TrailStep, Verdict};
use crate::domain::lesson::{ChosenLessons, LessonStatus, choose_lessons, numbered_lesson};
use crate::domain::pagination::{MAX_PER_PAGE, PageRequest};
use crate::domain::provider::ProviderKind;
use crate::domain::repository::{Repository, Settings};
use crate::domain::review::{
    Coverage, DraftContent, IllegalTransition, Review, ReviewStatus, TokenUsage,
};
use crate::platform::port::ai_providers::AiProviders;
use crate::platform::port::code_host::{ChangedFile, CodeHost, RepoName};
use crate::platform::port::code_reader::{CodeReader, CommitId, RemoteRepository};
use crate::platform::port::lesson_store::LessonStore;
use crate::platform::port::secret_store::{SecretKind, SecretStore};
use crate::platform::port::step_log::StepLog;
use crate::platform::port::store::{Store, StoreError, Transactor};
use crate::usecase::agent_loop::{AgentLoop, AgentLoopError, RunReport};
use crate::usecase::backoff::{Retryable, with_backoff};
use crate::usecase::gather_context::{ContextRequest, GatherContext, ReviewContext};
use crate::usecase::review_passes::{
    PassOutcome, PassRequest, Remark, ReviewPassError, ReviewPasses, StepRecorder,
};

const MAX_TURNS: u32 = 30;
const TIME_LIMIT: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunReviewError {
    #[error("there is no such review")]
    UnknownReview,
    #[error("this repository is no longer watched")]
    UnknownRepository,
    #[error(transparent)]
    NotRunning(#[from] IllegalTransition),
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug)]
enum Failure {
    Transient(String),
    Permanent(String),
}

impl Failure {
    fn hiding(self, secrets: &[&SecretString]) -> Self {
        let hide = |reason: String| {
            secrets
                .iter()
                .map(|secret| secret.expose_secret())
                .filter(|secret| !secret.is_empty())
                .fold(reason, |reason, secret| reason.replace(secret, "[token]"))
        };
        match self {
            Self::Transient(reason) => Self::Transient(hide(reason)),
            Self::Permanent(reason) => Self::Permanent(hide(reason)),
        }
    }
}

impl<E: Retryable> From<E> for Failure {
    fn from(error: E) -> Self {
        if error.is_transient() {
            Self::Transient(error.to_string())
        } else {
            Self::Permanent(error.to_string())
        }
    }
}

fn pass_failure(error: ReviewPassError, kind: ProviderKind) -> Failure {
    let named = |error: &ReviewPassError| match error {
        ReviewPassError::Agent(
            AgentLoopError::Provider(_)
            | AgentLoopError::Refused(_)
            | AgentLoopError::CutOff
            | AgentLoopError::UnexpectedStop(_),
        ) => format!("{}: {error}", kind.display_name()),
        _ => error.to_string(),
    };
    match &error {
        ReviewPassError::Mirror(_) => Failure::Transient(named(&error)),
        ReviewPassError::Agent(AgentLoopError::Provider(provider)) if provider.is_transient() => {
            Failure::Transient(named(&error))
        }
        _ => Failure::Permanent(named(&error)),
    }
}

struct Job {
    review: Review,
    repository: Repository,
    settings: Settings,
}

struct Examined {
    files: Vec<ChangedFile>,
    listed: Option<u64>,
    context: ReviewContext,
    outcome: PassOutcome,
    lessons_left_out: usize,
    lessons_sent: Vec<Uuid>,
}

pub struct RunReview {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub lessons: Arc<dyn LessonStore>,
    pub secrets: Arc<dyn SecretStore>,
    pub host: Arc<dyn CodeHost>,
    pub reader: Arc<dyn CodeReader>,
    pub providers: Arc<dyn AiProviders>,
    pub steps: Arc<dyn StepLog>,
}

impl RunReview {
    pub async fn run(&self, review_id: Uuid) -> Result<Review, RunReviewError> {
        let job = self.load(review_id).await?;
        let earlier = job.review.state().usage;
        let spent = earlier.input_tokens.saturating_add(earlier.output_tokens);
        let mut budget = TokenBudget::new(job.settings.token_budget.saturating_sub(spent));
        let mut report = RunReport::default();
        let examined = self.attempt(&job, &mut budget, &mut report).await;
        let review = self
            .record(review_id, examined, budget.used(), &report)
            .await?;
        tracing::info!(
            review = %review_id,
            turns = report.turns,
            tokens = budget.used().total(),
            status = ?review.state().status,
            "the review run ended"
        );
        Ok(review)
    }

    async fn load(&self, review_id: Uuid) -> Result<Job, RunReviewError> {
        let mut tx = self.transactor.begin().await?;
        let review = self
            .store
            .review(&mut *tx, review_id)
            .await?
            .ok_or(RunReviewError::UnknownReview)?;
        let status = review.state().status;
        if status != ReviewStatus::Running {
            return Err(IllegalTransition {
                from: status,
                to: ReviewStatus::Draft,
            }
            .into());
        }
        let repository = self
            .store
            .repository(&mut *tx, review.state().repository_id)
            .await?
            .ok_or(RunReviewError::UnknownRepository)?;
        let settings = self.store.settings(&mut *tx).await?;
        self.steps.delete_steps(&mut *tx, review_id).await?;
        tx.commit().await?;
        Ok(Job {
            review,
            repository,
            settings,
        })
    }

    async fn attempt(
        &self,
        job: &Job,
        budget: &mut TokenBudget,
        report: &mut RunReport,
    ) -> Result<Examined, Failure> {
        let kind = job.settings.provider;
        let ai_key = self.ai_key(kind).await?;
        let token = self.saved(SecretKind::GithubToken, "GitHub token").await?;
        let examining = self.examine(job, &ai_key, &token, budget, report);
        tokio::time::timeout(TIME_LIMIT, examining)
            .await
            .unwrap_or_else(|_| {
                Err(Failure::Permanent(
                    "the review passed the one hour limit".to_owned(),
                ))
            })
            .map_err(|failure| failure.hiding(&[&ai_key, &token]))
    }

    async fn ai_key(&self, kind: ProviderKind) -> Result<SecretString, Failure> {
        let name = kind.display_name();
        self.secrets
            .read(SecretKind::AiKey(kind))
            .await
            .map_err(|error| {
                Failure::Permanent(format!("the {name} key could not be read: {error}"))
            })?
            .ok_or_else(|| Failure::Permanent(format!("no {name} key is saved")))
    }

    async fn saved(&self, kind: SecretKind, name: &str) -> Result<SecretString, Failure> {
        self.secrets
            .read(kind)
            .await
            .map_err(|error| Failure::Permanent(error.to_string()))?
            .ok_or_else(|| Failure::Permanent(format!("no {name} is saved")))
    }

    async fn examine(
        &self,
        job: &Job,
        ai_key: &SecretString,
        token: &SecretString,
        budget: &mut TokenBudget,
        report: &mut RunReport,
    ) -> Result<Examined, Failure> {
        let repo = RepoName {
            owner: job.repository.owner.clone(),
            name: job.repository.name.clone(),
        };
        let number = job.review.state().number;
        let queued_head = &job.review.state().head_sha;
        let host = &self.host;
        let files = with_backoff(|| host.changed_files(token, &repo, number)).await?;
        let inline = with_backoff(|| host.review_comments(token, &repo, number)).await?;
        let comments = with_backoff(|| host.issue_comments(token, &repo, number)).await?;
        let reviews = with_backoff(|| host.reviews(token, &repo, number)).await?;
        let pull = with_backoff(|| host.pull_request(token, &repo, number)).await?;
        if !pull.head_sha.eq_ignore_ascii_case(queued_head) {
            return Err(Failure::Permanent(format!(
                "the head moved from {queued_head} to {} after the review was queued",
                pull.head_sha
            )));
        }

        let model = self.choose_and_store_model(job, &files).await?;

        let discussion = inline
            .into_iter()
            .map(|comment| Remark {
                path: Some(comment.path),
                body: comment.body,
            })
            .chain(
                comments
                    .into_iter()
                    .map(|comment| comment.body)
                    .chain(reviews.into_iter().map(|review| review.body))
                    .map(|body| Remark { path: None, body }),
            )
            .filter(|remark| !remark.body.trim().is_empty())
            .collect();

        let repository = RemoteRepository::new(&repo.owner, &repo.name)?;
        let head = CommitId::parse(queued_head)?;
        let request = ContextRequest {
            repository: repository.clone(),
            base: CommitId::parse(&pull.base_sha)?,
            head: head.clone(),
            files: files.clone(),
        };
        let gather = GatherContext::new(Arc::clone(&self.reader));
        let context = with_backoff(|| gather.run(&request, token)).await?;

        let changed_paths: Vec<&str> = files
            .iter()
            .flat_map(|file| [Some(&file.path), file.previous_path.as_ref()])
            .flatten()
            .map(String::as_str)
            .collect();
        let lessons = self
            .accepted_lessons(job.repository.id, &changed_paths)
            .await
            .map_err(|error| Failure::Transient(error.to_string()))?;

        let request = PassRequest {
            model,
            repository,
            head,
            title: pull.title,
            description: pull.body,
            files,
            discussion,
            context,
            lessons: lessons.texts,
        };
        let passes = ReviewPasses::new(
            AgentLoop::new(self.providers.for_kind(job.settings.provider), MAX_TURNS),
            Arc::clone(&self.reader),
        )
        .recording(StepRecorder {
            review_id: job.review.state().id,
            transactor: Arc::clone(&self.transactor),
            log: Arc::clone(&self.steps),
        });
        let outcome = passes
            .run(ai_key, &request, budget, report)
            .await
            .map_err(|error| pass_failure(error, job.settings.provider))?;
        Ok(Examined {
            files: request.files,
            listed: pull.changed_files,
            context: request.context,
            outcome,
            lessons_left_out: lessons.left_out,
            lessons_sent: lessons.ids,
        })
    }

    async fn choose_and_store_model(
        &self,
        job: &Job,
        files: &[ChangedFile],
    ) -> Result<String, Failure> {
        let settings = &job.settings;
        if !settings.smart_routing {
            return Ok(settings.model.clone());
        }
        if let Some((_, model)) = job.review.route_for(settings.provider) {
            return Ok(model.to_owned());
        }
        let id = job.review.state().id;
        let changes: Vec<FileChange<'_>> = files
            .iter()
            .map(|file| FileChange {
                path: &file.path,
                patch: file.patch.as_deref(),
            })
            .collect();
        let complexity = Complexity::rate(&changes);
        let model = settings.model_for(complexity).to_owned();
        let provider = settings.provider;
        let routed = model.clone();
        self.change_review(id, move |review| review.route(complexity, routed, provider))
            .await?;
        Ok(model)
    }

    async fn change_review(
        &self,
        review_id: Uuid,
        change: impl FnOnce(&mut Review) -> Result<(), IllegalTransition>,
    ) -> Result<(), Failure> {
        let stored = async {
            let mut tx = self.transactor.begin().await?;
            let mut review = self
                .store
                .review(&mut *tx, review_id)
                .await?
                .ok_or(RunReviewError::UnknownReview)?;
            change(&mut review)?;
            self.store.update_review(&mut *tx, &review).await?;
            tx.commit().await?;
            Ok::<(), RunReviewError>(())
        };
        stored.await.map_err(|error| match error {
            RunReviewError::Store(error) => Failure::Transient(error.to_string()),
            other => Failure::Permanent(other.to_string()),
        })
    }

    async fn accepted_lessons(
        &self,
        repository_id: Uuid,
        changed_paths: &[&str],
    ) -> Result<ChosenLessons, StoreError> {
        let mut tx = self.transactor.begin().await?;
        let mut accepted = Vec::new();
        for page in 1.. {
            let found = self
                .lessons
                .lessons(
                    &mut *tx,
                    repository_id,
                    Some(LessonStatus::Accepted),
                    PageRequest::new(page, MAX_PER_PAGE),
                )
                .await?;
            let last = found.items.len() < MAX_PER_PAGE as usize;
            accepted.extend(found.items);
            if last {
                break;
            }
        }
        let records = self.lessons.lesson_records(&mut *tx, repository_id).await?;
        tx.commit().await?;
        Ok(choose_lessons(&accepted, &records, changed_paths))
    }

    async fn record(
        &self,
        review_id: Uuid,
        examined: Result<Examined, Failure>,
        used: Usage,
        report: &RunReport,
    ) -> Result<Review, RunReviewError> {
        let usage = TokenUsage {
            input_tokens: used
                .input_tokens
                .saturating_add(used.cache_write_tokens)
                .saturating_add(used.cache_read_tokens),
            output_tokens: used.output_tokens,
        };
        let mut tx = self.transactor.begin().await?;
        let mut review = self
            .store
            .review(&mut *tx, review_id)
            .await?
            .ok_or(RunReviewError::UnknownReview)?;
        let findings = match examined {
            Ok(examined) => {
                let coverage = coverage(&examined, report);
                let findings = findings(review_id, examined.outcome, &examined.lessons_sent);
                review.complete(DraftContent {
                    summary: summary_of(&findings),
                    coverage,
                    usage,
                    served_models: report.models.iter().cloned().collect(),
                })?;
                findings
            }
            Err(Failure::Transient(reason)) => {
                review.retry_later(reason, usage)?;
                Vec::new()
            }
            Err(Failure::Permanent(reason)) => {
                review.fail(reason, usage)?;
                Vec::new()
            }
        };
        self.store.update_review(&mut *tx, &review).await?;
        self.store.insert_findings(&mut *tx, &findings).await?;
        tx.commit().await?;
        Ok(review)
    }
}

fn coverage(examined: &Examined, report: &RunReport) -> Coverage {
    let left_out = &examined.outcome.left_out;
    let shown = examined
        .files
        .iter()
        .filter(|file| file.patch.is_some())
        .map(|file| &file.path)
        .filter(|path| {
            !left_out
                .iter()
                .any(|entry| entry.starts_with(&format!("{path}: ")))
        });
    let related = &examined.context.related;
    let files_read: BTreeSet<&String> = shown
        .chain(related.snippets.iter().map(|snippet| &snippet.path))
        .chain(&report.files_read)
        .collect();
    let mut notes = examined.context.checks.notes.clone();
    let returned = examined.files.len() as u64;
    if let Some(listed) = examined.listed.filter(|listed| *listed > returned) {
        notes.push(format!(
            "GitHub returned only {returned} of {listed} changed files"
        ));
    }
    if report.fell_back {
        notes.push("a fallback model answered part of this review".to_owned());
    }
    if examined.lessons_left_out > 0 {
        notes.push(format!(
            "{} accepted lessons did not fit the prompt",
            examined.lessons_left_out
        ));
    }
    if examined.outcome.unchecked > 0 {
        notes.push(format!(
            "places named by the model that could not be checked against the code: {}",
            examined.outcome.unchecked
        ));
    }
    Coverage {
        files_read: files_read.into_iter().cloned().collect(),
        files_skipped: left_out.clone(),
        related_skipped: related.skipped.clone(),
        checks_applied: examined
            .context
            .checks
            .rules
            .iter()
            .map(|rule| rule.pattern.clone())
            .collect(),
        notes,
    }
}

fn findings(review_id: Uuid, outcome: PassOutcome, lessons_sent: &[Uuid]) -> Vec<Finding> {
    let confirmed = outcome.findings.into_iter().map(|placed: PlacedFinding| {
        (
            placed.severity,
            Verdict::Confirmed,
            Some(placed.location),
            placed.placement,
            Some(placed.scenario),
            placed.body,
            placed.trail,
            placed.lesson,
        )
    });
    let rejected = outcome
        .rejected
        .into_iter()
        .map(|DroppedCandidate { candidate, reason }| {
            let placement = match candidate.location {
                Some(_) => Placement::Line,
                None => Placement::Summary,
            };
            let trail = match &candidate.location {
                Some(claimed) if candidate.trail.is_empty() => vec![never_checked(claimed)],
                _ => candidate.trail,
            };
            (
                candidate.severity,
                Verdict::Rejected { reason },
                candidate.location,
                placement,
                candidate.scenario,
                candidate.body,
                trail,
                candidate.lesson,
            )
        });
    confirmed
        .chain(rejected)
        .map(
            |(severity, verdict, location, placement, scenario, body, trail, lesson)| Finding {
                id: Uuid::now_v7(),
                review_id,
                severity,
                verdict,
                location,
                placement,
                scenario,
                body,
                trail,
                lesson_id: numbered_lesson(lessons_sent, lesson),
            },
        )
        .collect()
}

fn never_checked(claimed: &Location) -> TrailStep {
    TrailStep {
        role: TrailRole::Cause,
        path: claimed.path.clone(),
        line: claimed.line,
        side: claimed.side,
        checked: false,
    }
}

pub fn summary_of(findings: &[Finding]) -> String {
    let entries: Vec<String> = findings
        .iter()
        .filter(|finding| {
            finding.verdict == Verdict::Confirmed && finding.placement == Placement::Summary
        })
        .map(|finding| {
            let severity = finding.severity.label();
            let place = finding
                .location
                .as_ref()
                .map(|location| format!(" {}", place_of(location, &finding.trail)))
                .unwrap_or_default();
            let entry = close_fence(&clean_text(&format!(
                "**{severity}**{place}\n\n{}",
                finding.body
            )));
            with_flow(entry, &finding.trail)
        })
        .collect();
    clean_text(&entries.join("\n\n"))
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use async_trait::async_trait;
    use chrono::Utc;
    use serde_json::{Value, json};

    use super::*;
    use crate::domain::complexity::Complexity;
    use crate::domain::finding::{DiffSide, Severity};
    use crate::domain::lesson::{LESSON_TEXT_BYTES, Lesson, LessonRecord, PROMPT_LESSON_BYTES};
    use crate::domain::pagination::Page;
    use crate::domain::review::NewReview;
    use crate::domain::review_step::{NewStep, StepInsert};
    use crate::platform::port::ai_provider::{
        AiError, AiProvider, AssistantTurn, KeyCheck, Message, Prompt, Reply, ReplyFailure,
        StopReason, ToolCall,
    };
    use crate::platform::port::code_host::{
        CodeHostError, IssueComment, MockCodeHost, PullRequest, PullReview, ReviewComment,
    };
    use crate::platform::port::code_reader::{
        CodeReaderError, FileContent, Listing, MockCodeReader, SearchResults,
    };
    use crate::platform::port::lesson_store::MockLessonStore;
    use crate::platform::port::secret_store::{MockSecretStore, SecretError};
    use crate::platform::port::step_log::MockStepLog;
    use crate::platform::port::store::{MockStore, Transaction, Tx};
    use crate::usecase::backoff::{CALL_TRIES, FIRST_BACKOFF, LONGEST_BACKOFF};
    use crate::usecase::prompts::review as prompts;

    const HEAD: &str = "1111111111111111111111111111111111111111";
    const BASE: &str = "2222222222222222222222222222222222222222";
    const AI_KEY: &str = "ai-key-value";
    const LOST_PATH: &str = "src/lost.rs";

    struct HangingMirror;

    #[async_trait]
    impl CodeReader for HangingMirror {
        async fn fetch(
            &self,
            _repository: &RemoteRepository,
            _commits: &[CommitId],
            _token: &SecretString,
        ) -> Result<(), CodeReaderError> {
            tokio::time::sleep(TIME_LIMIT * 2).await;
            Ok(())
        }

        async fn read_file(
            &self,
            _repository: &RemoteRepository,
            _commit: &CommitId,
            _path: &str,
            _first_line: usize,
        ) -> Result<FileContent, CodeReaderError> {
            unreachable!("nothing is read before the fetch ends")
        }

        async fn search(
            &self,
            _repository: &RemoteRepository,
            _commit: &CommitId,
            _text: &str,
        ) -> Result<SearchResults, CodeReaderError> {
            unreachable!("nothing is searched before the fetch ends")
        }

        async fn list(
            &self,
            _repository: &RemoteRepository,
            _commit: &CommitId,
            _directory: &str,
        ) -> Result<Listing, CodeReaderError> {
            unreachable!("nothing is listed before the fetch ends")
        }
    }

    #[derive(Clone, Default)]
    struct Open(Arc<AtomicUsize>);

    impl Open {
        fn none(&self) {
            assert_eq!(self.0.load(Ordering::SeqCst), 0, "a transaction is open");
        }
    }

    struct FakeTx(Open);

    impl Drop for FakeTx {
        fn drop(&mut self) {
            (self.0).0.fetch_sub(1, Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl Transaction for FakeTx {
        async fn commit(self: Box<Self>) -> Result<(), StoreError> {
            Ok(())
        }

        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    #[async_trait]
    impl Transactor for Open {
        async fn begin(&self) -> Result<Box<Tx>, StoreError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(FakeTx(self.clone())))
        }
    }

    #[derive(Clone, Copy)]
    enum Model {
        Answers,
        Fails(fn() -> AiError),
        Refuses,
        Cuts,
        Babbles,
        Hangs,
        FallsBack,
        Reads,
    }

    struct FakeProvider {
        kind: ProviderKind,
        served: Arc<Mutex<Vec<ProviderKind>>>,
        open: Open,
        model: Model,
        asked: Arc<Mutex<Vec<String>>>,
        models: Arc<Mutex<Vec<String>>>,
        systems: Arc<Mutex<Vec<String>>>,
    }

    fn place(path: &str, line: u32) -> Value {
        json!({ "path": path, "line": line, "side": "right" })
    }

    fn candidates() -> Value {
        let candidate = |body: &str, lesson: u32| {
            json!({
                "severity": "blocker", "location": place("src/a.rs", 1), "caused_by": null,
                "scenario": "an empty list", "body": body, "lesson": lesson,
            })
        };
        json!({ "candidates": [
            candidate("panics", 1), candidate("is slow", 1), candidate("elsewhere", 7),
        ] })
    }

    fn verdicts() -> Value {
        let verdict = |id: u32, confirmed: bool, line: u32, reason: &str| {
            json!({
                "id": id, "confirmed": confirmed, "unclear_intent": false, "reason": reason,
                "trail": [{
                    "role": "cause", "path": "src/a.rs", "line": line, "side": "right",
                    "text": "new",
                }],
                "scenario": "an empty list",
            })
        };
        json!({ "verdicts": [
            verdict(1, true, 1, "real"),
            verdict(2, false, 1, "bounded by the caller"),
            verdict(3, true, 40, "real"),
        ] })
    }

    fn comments() -> Value {
        let comment = |id: u32, impact: &str| {
            json!({
                "id": id, "severity": "blocker", "impact": impact,
                "trigger": "I pass an empty list.", "fix": "Return early.",
            })
        };
        json!({ "comments": [comment(1, "This panics."), comment(3, "This loses the total.")] })
    }

    #[async_trait]
    impl AiProvider for FakeProvider {
        async fn check_key(&self, _key: &SecretString) -> Result<KeyCheck, AiError> {
            Ok(KeyCheck::Accepted)
        }

        async fn reply(
            &self,
            _key: &SecretString,
            prompt: &Prompt,
            history: &[Message],
        ) -> Result<Reply, ReplyFailure> {
            self.open.none();
            self.served.lock().unwrap().push(self.kind);
            let usage = Usage {
                input_tokens: 5,
                output_tokens: 2,
                cache_write_tokens: 1,
                cache_read_tokens: 1,
            };
            let Some(Message::User(asked)) = history.first() else {
                panic!("a pass starts with its instructions");
            };
            self.asked.lock().unwrap().push(asked.clone());
            self.systems.lock().unwrap().push(prompt.system.clone());
            self.models.lock().unwrap().push(prompt.model.clone());
            let mut text = if asked.starts_with(prompts::DISPROVE) {
                verdicts()
            } else if asked.starts_with(prompts::WRITE) {
                comments()
            } else if asked.starts_with(&prompts::hunt(&prompts::LENSES[0])) {
                candidates()
            } else {
                json!({ "candidates": [] })
            }
            .to_string();
            let mut stop = StopReason::EndTurn;
            let mut tool_calls = Vec::new();
            match self.model {
                Model::Answers | Model::FallsBack => {}
                Model::Reads if history.len() == 1 => {
                    stop = StopReason::ToolUse;
                    tool_calls.push(ToolCall {
                        id: "1".to_owned(),
                        name: "read_file".to_owned(),
                        input: json!({ "path": LOST_PATH }),
                    });
                }
                Model::Reads => {}
                Model::Fails(error) => {
                    return Err(ReplyFailure {
                        error: error(),
                        usage,
                    });
                }
                Model::Refuses => stop = StopReason::Refusal(None),
                Model::Cuts => stop = StopReason::CutOff,
                Model::Babbles => text = "not json".to_owned(),
                Model::Hangs => tokio::time::sleep(TIME_LIMIT * 2).await,
            }
            Ok(Reply {
                turn: AssistantTurn(Value::Null),
                text,
                tool_calls,
                stop,
                usage,
                model: "model-served".to_owned(),
                fell_back: matches!(self.model, Model::FallsBack),
            })
        }
    }

    struct Registry {
        open: Open,
        model: Model,
        asked: Arc<Mutex<Vec<String>>>,
        models: Arc<Mutex<Vec<String>>>,
        systems: Arc<Mutex<Vec<String>>>,
        served: Arc<Mutex<Vec<ProviderKind>>>,
        requested: Arc<Mutex<Vec<ProviderKind>>>,
    }

    impl AiProviders for Registry {
        fn for_kind(&self, kind: ProviderKind) -> Arc<dyn AiProvider> {
            self.requested.lock().unwrap().push(kind);
            Arc::new(FakeProvider {
                kind,
                served: Arc::clone(&self.served),
                open: self.open.clone(),
                model: self.model,
                asked: Arc::clone(&self.asked),
                models: Arc::clone(&self.models),
                systems: Arc::clone(&self.systems),
            })
        }
    }

    type Fault<E> = Option<(usize, fn() -> E)>;

    fn fault<E>(calls: &AtomicUsize, planned: Fault<E>) -> Result<(), E> {
        let call = calls.fetch_add(1, Ordering::SeqCst);
        match planned {
            Some((times, error)) if call < times => Err(error()),
            _ => Ok(()),
        }
    }

    struct World {
        model: Model,
        budget: u64,
        earlier_attempts: u32,
        status: ReviewStatus,
        changes_meanwhile: bool,
        head: &'static str,
        earlier_tokens: u64,
        mirror_hangs: bool,
        key: Result<Option<&'static str>, ()>,
        provider: ProviderKind,
        provider_afterwards: ProviderKind,
        host_fault: Fault<CodeHostError>,
        fetch_fault: Fault<CodeReaderError>,
        lessons: Vec<(LessonStatus, String)>,
        lessons_unreadable: bool,
        not_helping: Vec<u128>,
        smart_routing: bool,
        model_low: &'static str,
        model_high: &'static str,
        files: Option<Vec<ChangedFile>>,
        stored_route: Option<(Complexity, &'static str, ProviderKind)>,
        route_store_fails: bool,
    }

    impl Default for World {
        fn default() -> Self {
            Self {
                model: Model::Answers,
                budget: 1_000_000,
                earlier_attempts: 0,
                status: ReviewStatus::Running,
                changes_meanwhile: false,
                head: HEAD,
                earlier_tokens: 0,
                mirror_hangs: false,
                key: Ok(Some(AI_KEY)),
                provider: ProviderKind::Anthropic,
                provider_afterwards: ProviderKind::Anthropic,
                host_fault: None,
                fetch_fault: None,
                lessons: Vec::new(),
                lessons_unreadable: false,
                not_helping: Vec::new(),
                smart_routing: false,
                model_low: "",
                model_high: "",
                files: None,
                stored_route: None,
                route_store_fails: false,
            }
        }
    }

    struct Ran {
        result: Result<Review, RunReviewError>,
        saved: Vec<Review>,
        findings: Vec<Finding>,
        host_calls: usize,
        fetches: usize,
        asked: Vec<String>,
        models: Vec<String>,
        systems: Vec<String>,
        served: Vec<ProviderKind>,
        requested: Vec<ProviderKind>,
        key_reads: Vec<SecretKind>,
        cleared: Vec<Uuid>,
        recorded: Vec<NewStep>,
    }

    impl Ran {
        fn review(&self) -> &Review {
            let review = self.result.as_ref().expect("the run records an outcome");
            assert_eq!(self.saved.last(), Some(review));
            review
        }
    }

    fn running(world: &World, repository_id: Uuid) -> Review {
        let mut review = Review::queued(NewReview {
            id: Uuid::now_v7(),
            repository_id,
            number: 7,
            title: "Add totals".to_owned(),
            head_sha: HEAD.to_owned(),
            created_at: Utc::now(),
        });
        for _ in 0..world.earlier_attempts {
            review.start().unwrap();
            review
                .retry_later(
                    "earlier".to_owned(),
                    TokenUsage {
                        input_tokens: world.earlier_tokens,
                        output_tokens: 0,
                    },
                )
                .unwrap();
        }
        if world.status == ReviewStatus::Running {
            review.start().unwrap();
        }
        if let Some((complexity, model, provider)) = world.stored_route {
            review
                .route(complexity, model.to_owned(), provider)
                .unwrap();
        }
        review
    }

    fn pull(head: &str) -> PullRequest {
        PullRequest {
            number: 7,
            title: "Add totals".to_owned(),
            body: String::new(),
            author: None,
            head_branch: "task/a".to_owned(),
            head_sha: head.to_owned(),
            head_in_repository: true,
            base_branch: "main".to_owned(),
            base_sha: BASE.to_owned(),
            draft: false,
            changed_files: Some(3),
            closed: false,
            merged_at: None,
            labels: Vec::new(),
        }
    }

    fn changed(path: &str, patch: Option<&str>) -> ChangedFile {
        ChangedFile {
            path: path.to_owned(),
            previous_path: None,
            status: "modified".to_owned(),
            patch: patch.map(str::to_owned),
        }
    }

    fn host(world: &World, open: &Open, calls: &Arc<AtomicUsize>) -> MockCodeHost {
        let mut host = MockCodeHost::new();
        let (during, counted, planned) = (open.clone(), Arc::clone(calls), world.host_fault);
        let files = world.files.clone().unwrap_or_else(|| {
            vec![
                changed("src/a.rs", Some("@@ -1 +1 @@\n-old\n+new")),
                changed("logo.png", None),
            ]
        });
        host.expect_changed_files().returning(move |_, _, _| {
            during.none();
            fault(&counted, planned)?;
            Ok(files.clone())
        });
        let during = open.clone();
        host.expect_review_comments().returning(move |_, _, _| {
            during.none();
            Ok(vec![ReviewComment {
                id: 1,
                review_id: None,
                in_reply_to: None,
                author: None,
                body: "said on a line".to_owned(),
                path: "src/a.rs".to_owned(),
                line: Some(1),
                reaction_count: 0,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            }])
        });
        let during = open.clone();
        host.expect_issue_comments().returning(move |_, _, _| {
            during.none();
            Ok(vec![IssueComment {
                id: 2,
                author: None,
                body: "said in the thread".to_owned(),
                reaction_count: 0,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            }])
        });
        let during = open.clone();
        host.expect_reviews().returning(move |_, _, _| {
            during.none();
            let review = |body: &str| PullReview {
                id: 3,
                author: None,
                body: body.to_owned(),
                state: "COMMENTED".to_owned(),
                commit_id: None,
                marked_head: None,
                submitted_at: None,
            };
            Ok(vec![review("said in a review"), review("")])
        });
        let (during, head) = (open.clone(), world.head);
        host.expect_pull_request().returning(move |_, _, _| {
            during.none();
            Ok(pull(head))
        });
        host
    }

    fn reader(world: &World, open: &Open, fetches: &Arc<AtomicUsize>) -> MockCodeReader {
        let mut reader = MockCodeReader::new();
        let (during, counted, planned) = (open.clone(), Arc::clone(fetches), world.fetch_fault);
        reader.expect_fetch().returning(move |_, _, _| {
            during.none();
            fault(&counted, planned)
        });
        reader.expect_read_file().returning(|_, _, path, _| {
            if path == LOST_PATH {
                return Err(CodeReaderError::Unreachable("no route".to_owned()));
            }
            let text = match path {
                "src/a.rs" => "new",
                _ => "## src/*.rs\n- check totals",
            };
            Ok(FileContent {
                text: text.to_owned(),
                note: None,
            })
        });
        reader.expect_search().returning(|_, _, _| {
            Ok(SearchResults {
                matches: Vec::new(),
                note: None,
            })
        });
        reader.expect_list().returning(|_, _, _| {
            Ok(Listing {
                entries: Vec::new(),
                note: None,
            })
        });
        reader
    }

    async fn run(world: World) -> Ran {
        let open = Open::default();
        let repository = Repository::watch(Uuid::now_v7(), "octo".to_owned(), "app".to_owned());
        let review = running(&world, repository.id);
        let id = review.state().id;
        let saved = Arc::new(Mutex::new(Vec::new()));
        let current = Arc::new(Mutex::new(review.clone()));
        let findings = Arc::new(Mutex::new(Vec::new()));
        let mut store = MockStore::new();
        let reads = AtomicUsize::new(0);
        let changes_meanwhile = world.changes_meanwhile;
        let latest = Arc::clone(&current);
        store.expect_review().returning(move |_, _| {
            let mut found = latest.lock().unwrap().clone();
            if reads.fetch_add(1, Ordering::SeqCst) > 0 && changes_meanwhile {
                found.requeue_after_restart().unwrap();
            }
            Ok(Some(found))
        });
        store
            .expect_repository()
            .returning(move |_, _| Ok(Some(repository.clone())));
        let budget = world.budget;
        let (smart_routing, model_low, model_high) =
            (world.smart_routing, world.model_low, world.model_high);
        let (first, afterwards) = (world.provider, world.provider_afterwards);
        let settings_reads = AtomicUsize::new(0);
        store.expect_settings().returning(move |_| {
            let read = settings_reads.fetch_add(1, Ordering::SeqCst);
            Ok(Settings {
                provider: if read == 0 { first } else { afterwards },
                model: "model-asked".to_owned(),
                token_budget: budget,
                daily_review_limit: 20,
                smart_routing,
                model_low: model_low.to_owned(),
                model_high: model_high.to_owned(),
                ..Settings::default()
            })
        });
        let kept = Arc::clone(&saved);
        let latest = Arc::clone(&current);
        let route_store_fails = AtomicBool::new(world.route_store_fails);
        store.expect_update_review().returning(move |_, review| {
            if route_store_fails.swap(false, Ordering::SeqCst) {
                return Err(StoreError::Failed("disk".to_owned()));
            }
            kept.lock().unwrap().push(review.clone());
            *latest.lock().unwrap() = review.clone();
            Ok(())
        });
        let kept = Arc::clone(&findings);
        store.expect_insert_findings().returning(move |_, added| {
            kept.lock().unwrap().extend_from_slice(added);
            Ok(())
        });
        let mut secrets = MockSecretStore::new();
        let key = world.key;
        let key_reads = Arc::new(Mutex::new(Vec::new()));
        let reading = Arc::clone(&key_reads);
        secrets.expect_read().returning(move |kind| {
            reading.lock().unwrap().push(kind);
            let value = match kind {
                SecretKind::AiKey(_) => {
                    key.map_err(|()| SecretError::Failed("locked".to_owned()))?
                }
                SecretKind::GithubToken => Some("host-token-value"),
            };
            Ok(value.map(SecretString::from))
        });
        let host_calls = Arc::new(AtomicUsize::new(0));
        let fetches = Arc::new(AtomicUsize::new(0));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let models = Arc::new(Mutex::new(Vec::new()));
        let mut lessons = MockLessonStore::new();
        let known = world.lessons.clone();
        let during = open.clone();
        let unreadable = world.lessons_unreadable;
        lessons
            .expect_lessons()
            .returning(move |_, repository_id, status, request| {
                assert_eq!(during.0.load(Ordering::SeqCst), 1, "one transaction");
                if unreadable {
                    return Err(StoreError::Failed("disk".to_owned()));
                }
                let items: Vec<Lesson> = known
                    .iter()
                    .zip(1..)
                    .filter(|((found, _), _)| status.is_none_or(|wanted| wanted == *found))
                    .map(|((status, text), number)| Lesson {
                        id: Uuid::from_u128(number),
                        repository_id,
                        status: *status,
                        text: text.clone(),
                        path: None,
                        evidence: Vec::new(),
                        origin: None,
                        created_at: Utc::now(),
                    })
                    .collect();
                Ok(Page {
                    total: items.len() as u64,
                    items,
                    request,
                })
            });
        let not_helping = world.not_helping.clone();
        let during = open.clone();
        lessons.expect_lesson_records().returning(move |_, _| {
            assert_eq!(during.0.load(Ordering::SeqCst), 1, "one transaction");
            let record = LessonRecord {
                removed: 3,
                ..LessonRecord::default()
            };
            Ok(not_helping
                .iter()
                .map(|number| (Uuid::from_u128(*number), record))
                .collect())
        });
        let systems = Arc::new(Mutex::new(Vec::new()));
        let served = Arc::new(Mutex::new(Vec::new()));
        let requested = Arc::new(Mutex::new(Vec::new()));
        let cleared = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let mut steps = MockStepLog::new();
        let cleared_log = Arc::clone(&cleared);
        steps.expect_delete_steps().returning(move |_, review| {
            cleared_log.lock().unwrap().push(review);
            Ok(())
        });
        let recorded_log = Arc::clone(&recorded);
        steps.expect_insert_step().returning(move |_, step| {
            let mut kept = recorded_log.lock().unwrap();
            kept.push(step.clone());
            Ok(StepInsert::Stored {
                position: kept.len() as u32,
            })
        });
        let use_case = RunReview {
            steps: Arc::new(steps),
            transactor: Arc::new(open.clone()),
            store: Arc::new(store),
            lessons: Arc::new(lessons),
            secrets: Arc::new(secrets),
            host: Arc::new(host(&world, &open, &host_calls)),
            reader: if world.mirror_hangs {
                Arc::new(HangingMirror)
            } else {
                Arc::new(reader(&world, &open, &fetches))
            },
            providers: Arc::new(Registry {
                open: open.clone(),
                model: world.model,
                asked: Arc::clone(&asked),
                models: Arc::clone(&models),
                systems: Arc::clone(&systems),
                served: Arc::clone(&served),
                requested: Arc::clone(&requested),
            }),
        };
        let result = use_case.run(id).await;
        open.none();
        Ran {
            result,
            saved: saved.lock().unwrap().clone(),
            findings: findings.lock().unwrap().clone(),
            host_calls: host_calls.load(Ordering::SeqCst),
            fetches: fetches.load(Ordering::SeqCst),
            asked: asked.lock().unwrap().clone(),
            models: models.lock().unwrap().clone(),
            systems: systems.lock().unwrap().clone(),
            served: served.lock().unwrap().clone(),
            requested: requested.lock().unwrap().clone(),
            key_reads: key_reads.lock().unwrap().clone(),
            cleared: cleared.lock().unwrap().clone(),
            recorded: recorded.lock().unwrap().clone(),
        }
    }

    #[tokio::test]
    async fn a_finished_review_is_a_draft_with_its_findings_rejections_and_coverage() {
        let ran = run(World::default()).await;

        let state = ran.review().state();
        assert_eq!(state.status, ReviewStatus::Draft);
        assert_eq!(state.served_models, ["model-served"]);
        assert_eq!(state.usage.input_tokens, 7 * state.usage.output_tokens / 2);
        assert!(state.usage.output_tokens > 0);
        assert_eq!(state.coverage.files_read, ["src/a.rs"]);
        assert_eq!(state.coverage.files_skipped, ["logo.png: no diff text"]);
        assert!(!state.coverage.related_skipped.is_empty());
        assert_eq!(state.coverage.checks_applied, ["src/*.rs"]);
        assert_eq!(
            state.coverage.notes,
            [
                "GitHub returned only 2 of 3 changed files",
                "places named by the model that could not be checked against the code: 1",
            ]
        );
        assert!(state.summary.starts_with("**blocker** `src/a.rs`\n\n"));
        assert!(state.summary.contains("This loses the total."));
        assert!(!state.summary.contains("This panics."));

        let rejected: Vec<_> = ran
            .findings
            .iter()
            .filter_map(|finding| match &finding.verdict {
                Verdict::Rejected { reason } => Some((finding.body.as_str(), reason.as_str())),
                Verdict::Confirmed => None,
            })
            .collect();
        assert_eq!(rejected, [("is slow", "refuted: bounded by the caller")]);
        assert_eq!(ran.findings.len(), 3);
        assert!(ran.findings.iter().all(|f| f.review_id == state.id));
        let unproven = ran
            .findings
            .iter()
            .find(|finding| finding.body == "is slow")
            .unwrap();
        assert_eq!(
            unproven.trail,
            [TrailStep {
                role: TrailRole::Cause,
                path: "src/a.rs".to_owned(),
                line: 1,
                side: DiffSide::Right,
                checked: false,
            }]
        );
        for finding in &ran.findings {
            let lines: Vec<u32> = finding.trail.iter().map(|step| step.line).collect();
            match finding.body.split('\n').next() {
                Some("This panics.") => assert_eq!(lines, [1]),
                Some("This loses the total.") => assert_eq!(lines, [40]),
                _ => assert_eq!(lines, [1]),
            }
        }
    }

    #[tokio::test]
    async fn only_accepted_lessons_reach_the_prompt_of_every_pass() {
        let ran = run(World {
            lessons: vec![
                (LessonStatus::Proposed, "still proposed".to_owned()),
                (LessonStatus::Accepted, "totals are in cents".to_owned()),
                (LessonStatus::Retired, "long retired".to_owned()),
            ],
            ..World::default()
        })
        .await;

        assert!(!ran.systems.is_empty());
        for system in &ran.systems {
            assert!(system.starts_with(prompts::SYSTEM));
            assert!(system.contains("totals are in cents"));
            assert!(!system.contains("still proposed") && !system.contains("long retired"));
        }
    }

    #[tokio::test]
    async fn a_lesson_that_is_not_helping_reaches_the_prompt_after_the_others() {
        let ran = run(World {
            lessons: vec![
                (LessonStatus::Accepted, "weak advice".to_owned()),
                (LessonStatus::Accepted, "totals are in cents".to_owned()),
            ],
            not_helping: vec![1],
            ..World::default()
        })
        .await;

        assert!(!ran.systems.is_empty());
        for system in &ran.systems {
            assert!(
                system.find("totals are in cents").unwrap() < system.find("weak advice").unwrap()
            );
        }
    }

    #[tokio::test]
    async fn a_finding_stores_the_lesson_its_number_names_and_an_unsent_number_stores_none() {
        let ran = run(World {
            lessons: vec![
                (LessonStatus::Proposed, "still proposed".to_owned()),
                (LessonStatus::Accepted, "totals are in cents".to_owned()),
            ],
            ..World::default()
        })
        .await;

        let stored = |start: &str| {
            ran.findings
                .iter()
                .find(|finding| finding.body.starts_with(start))
                .unwrap()
                .lesson_id
        };
        assert_eq!(stored("This panics."), Some(Uuid::from_u128(2)));
        assert_eq!(stored("is slow"), Some(Uuid::from_u128(2)));
        assert_eq!(stored("This loses the total."), None);
    }

    #[tokio::test]
    async fn lessons_that_cannot_be_read_queue_the_review_again_before_any_pass() {
        let ran = run(World {
            lessons_unreadable: true,
            ..World::default()
        })
        .await;

        assert_eq!(ran.review().state().status, ReviewStatus::Queued);
        assert!(ran.asked.is_empty());
    }

    #[tokio::test]
    async fn lessons_that_do_not_fit_are_noted_on_the_review() {
        let fitting = PROMPT_LESSON_BYTES / LESSON_TEXT_BYTES;
        let long = (LessonStatus::Accepted, "a".repeat(LESSON_TEXT_BYTES));

        let ran = run(World {
            lessons: vec![long; fitting + 2],
            ..World::default()
        })
        .await;

        let notes = &ran.review().state().coverage.notes;
        assert!(
            notes
                .iter()
                .any(|note| note == "2 accepted lessons did not fit the prompt")
        );
    }

    #[tokio::test]
    async fn the_discussion_reaches_the_passes_and_a_fallback_model_is_noted() {
        let ran = run(World {
            model: Model::FallsBack,
            ..World::default()
        })
        .await;

        let (_, material) = ran.asked[0].split_once("Material:\n").unwrap();
        let material: Value = serde_json::from_str(material).unwrap();
        assert_eq!(
            material["discussion"],
            json!([
                { "path": "src/a.rs", "body": "said on a line" },
                { "path": null, "body": "said in the thread" },
                { "path": null, "body": "said in a review" },
            ])
        );
        let notes = &ran.review().state().coverage.notes;
        assert!(notes.iter().any(|note| note.contains("fallback model")));
    }

    #[tokio::test(start_paused = true)]
    async fn a_permanent_problem_fails_the_review_with_its_reason_and_keeps_no_findings() {
        let cases = [
            (
                World {
                    model: Model::Refuses,
                    ..World::default()
                },
                "refused",
                true,
            ),
            (
                World {
                    model: Model::Babbles,
                    ..World::default()
                },
                "cannot read",
                true,
            ),
            (
                World {
                    model: Model::Fails(|| AiError::Rejected),
                    ..World::default()
                },
                "rejected the key",
                true,
            ),
            (
                World {
                    budget: 1,
                    ..World::default()
                },
                "token budget",
                true,
            ),
            (
                World {
                    model: Model::Hangs,
                    ..World::default()
                },
                "one hour",
                false,
            ),
            (
                World {
                    mirror_hangs: true,
                    ..World::default()
                },
                "one hour",
                false,
            ),
            (
                World {
                    budget: 100,
                    earlier_attempts: 1,
                    earlier_tokens: 100,
                    ..World::default()
                },
                "token budget",
                false,
            ),
            (
                World {
                    host_fault: Some((1, || CodeHostError::Unauthorized)),
                    ..World::default()
                },
                "rejected the token",
                false,
            ),
            (
                World {
                    fetch_fault: Some((1, || CodeReaderError::MissingCommit("abc".to_owned()))),
                    ..World::default()
                },
                "not available",
                false,
            ),
            (
                World {
                    head: BASE,
                    ..World::default()
                },
                "head moved",
                false,
            ),
            (
                World {
                    key: Ok(None),
                    ..World::default()
                },
                "no Anthropic key",
                false,
            ),
            (
                World {
                    key: Err(()),
                    ..World::default()
                },
                "keychain",
                false,
            ),
        ];
        for (world, reason, spent) in cases {
            let attempts = world.earlier_attempts;
            let ran = run(world).await;

            let state = ran.review().state();
            assert_eq!(state.status, ReviewStatus::Failed, "{reason}");
            assert_eq!(state.attempts, attempts, "{reason}");
            let given = state.reason.as_deref().unwrap();
            assert!(given.contains(reason), "{reason}: {given}");
            assert_eq!(state.usage.output_tokens > 0, spent, "{reason}");
            assert!(ran.findings.is_empty(), "{reason}");
            assert!(ran.host_calls <= 1 && ran.fetches <= 1, "{reason}");
        }
    }

    #[tokio::test]
    async fn a_transient_provider_failure_queues_the_review_and_the_third_one_fails_it() {
        for (earlier_attempts, status) in [(0, ReviewStatus::Queued), (2, ReviewStatus::Failed)] {
            let ran = run(World {
                model: Model::Fails(|| AiError::Unavailable("overloaded".to_owned())),
                earlier_attempts,
                ..World::default()
            })
            .await;

            let state = ran.review().state();
            assert_eq!(state.status, status);
            assert_eq!(state.attempts, earlier_attempts + 1);
            assert_eq!(state.usage.output_tokens, 2);
            assert!(state.reason.as_deref().unwrap().contains("overloaded"));
            assert!(ran.findings.is_empty());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_git_mirror_failure_while_the_model_reads_queues_the_review() {
        let ran = run(World {
            model: Model::Reads,
            ..World::default()
        })
        .await;

        let state = ran.review().state();
        assert_eq!(state.status, ReviewStatus::Queued);
        assert!(state.reason.as_deref().unwrap().contains("no route"));
        assert!(state.usage.output_tokens > 0);
        assert!(ran.findings.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_deletes_the_steps_of_earlier_attempts_and_records_the_tool_call_it_makes() {
        let ran = run(World {
            model: Model::Reads,
            ..World::default()
        })
        .await;

        let id = ran.review().state().id;
        assert_eq!(ran.cleared, [id]);
        assert_eq!(ran.recorded.len(), 1);
        assert_eq!(ran.recorded[0].review_id, id);
        assert_eq!(ran.recorded[0].tool, "read_file");
        assert_eq!(ran.recorded[0].target, LOST_PATH);
        assert_eq!(ran.recorded[0].outcome, "error");
    }

    #[tokio::test]
    async fn a_run_without_tool_calls_still_clears_old_steps_and_records_none() {
        let ran = run(World::default()).await;

        assert_eq!(ran.cleared, [ran.review().state().id]);
        assert!(ran.recorded.is_empty());
    }

    #[test]
    fn a_fence_left_open_by_one_summary_finding_does_not_free_the_next_one() {
        let finding = |body: &str| Finding {
            id: Uuid::now_v7(),
            review_id: Uuid::nil(),
            severity: Severity::Nit,
            verdict: Verdict::Confirmed,
            location: None,
            placement: Placement::Summary,
            scenario: None,
            body: clean_text(body),
            trail: Vec::new(),
            lesson_id: None,
        };

        let summary = summary_of(&[
            finding("Open:\n```"),
            finding("```\n@someone ![x](https://host/p)\n```"),
        ]);

        assert_eq!(
            summary,
            "**nit**\n\nOpen:\n```\n```\n\n**nit**\n\n```\n@someone ![x](https://host/p)\n```"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn github_and_git_calls_are_tried_again_with_a_capped_wait() {
        let started = tokio::time::Instant::now();
        let ran = run(World {
            host_fault: Some((2, || CodeHostError::RateLimited {
                retry_after: Some(Duration::from_secs(3600)),
                reset_at: None,
            })),
            fetch_fault: Some((2, || CodeReaderError::Unreachable("reset".to_owned()))),
            ..World::default()
        })
        .await;

        assert_eq!(ran.review().state().status, ReviewStatus::Draft);
        assert_eq!((ran.host_calls, ran.fetches), (3, 3));
        assert_eq!(started.elapsed(), LONGEST_BACKOFF * 2 + FIRST_BACKOFF * 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_that_keeps_failing_is_given_up_and_the_review_queued_again() {
        let github = World {
            host_fault: Some((usize::MAX, || CodeHostError::Unavailable(502))),
            ..World::default()
        };
        let git = World {
            fetch_fault: Some((usize::MAX, || {
                CodeReaderError::Unreachable("no route".to_owned())
            })),
            ..World::default()
        };
        for (world, reason) in [(github, "502"), (git, "no route")] {
            let ran = run(world).await;

            let state = ran.review().state();
            assert_eq!(state.status, ReviewStatus::Queued, "{reason}");
            assert_eq!(state.attempts, 1);
            assert!(state.reason.as_deref().unwrap().contains(reason));
            assert_eq!(ran.host_calls.max(ran.fetches), CALL_TRIES as usize);
        }
    }

    #[tokio::test]
    async fn a_secret_echoed_by_a_provider_is_not_stored_in_the_reason() {
        let ran = run(World {
            model: Model::Fails(|| AiError::InvalidRequest(format!("bad key {AI_KEY}"))),
            ..World::default()
        })
        .await;

        let reason = ran.review().state().reason.clone().unwrap();
        assert!(reason.ends_with("bad key [token]"), "{reason}");
    }

    #[tokio::test]
    async fn only_a_running_review_is_run_and_recorded() {
        let not_started = run(World {
            status: ReviewStatus::Queued,
            ..World::default()
        })
        .await;
        assert!(matches!(
            not_started.result,
            Err(RunReviewError::NotRunning(_))
        ));
        assert_eq!(not_started.host_calls, 0);

        let taken_back = run(World {
            changes_meanwhile: true,
            ..World::default()
        })
        .await;
        assert!(matches!(
            taken_back.result,
            Err(RunReviewError::NotRunning(_))
        ));
        assert!(taken_back.saved.is_empty() && taken_back.findings.is_empty());
    }

    #[tokio::test]
    async fn every_call_of_a_run_goes_to_the_provider_chosen_when_it_was_loaded() {
        let ran = run(World {
            provider: ProviderKind::Gemini,
            provider_afterwards: ProviderKind::OpenAi,
            ..World::default()
        })
        .await;

        assert_eq!(ran.review().state().status, ReviewStatus::Draft);
        assert!(!ran.served.is_empty());
        assert!(ran.served.iter().all(|kind| *kind == ProviderKind::Gemini));
        assert!(
            ran.requested
                .iter()
                .all(|kind| *kind == ProviderKind::Gemini)
        );
        assert!(
            ran.key_reads
                .contains(&SecretKind::AiKey(ProviderKind::Gemini))
        );
        assert!(
            !ran.key_reads
                .contains(&SecretKind::AiKey(ProviderKind::OpenAi))
        );
    }

    #[tokio::test]
    async fn without_a_key_for_the_chosen_provider_the_review_fails_naming_it_and_calls_no_provider()
     {
        for kind in ProviderKind::ALL {
            let ran = run(World {
                provider: kind,
                provider_afterwards: kind,
                key: Ok(None),
                ..World::default()
            })
            .await;

            let state = ran.review().state();
            assert_eq!(state.status, ReviewStatus::Failed);
            let reason = state.reason.as_deref().unwrap();
            assert!(reason.contains(kind.display_name()), "{reason}");
            assert!(ran.requested.is_empty() && ran.served.is_empty());
            assert_eq!(ran.host_calls, 0);
            assert_eq!(ran.key_reads, [SecretKind::AiKey(kind)]);
        }
    }

    #[tokio::test]
    async fn an_unreadable_keychain_fails_the_review_naming_the_chosen_provider() {
        let ran = run(World {
            provider: ProviderKind::OpenAi,
            provider_afterwards: ProviderKind::OpenAi,
            key: Err(()),
            ..World::default()
        })
        .await;

        let reason = ran.review().state().reason.clone().unwrap();
        assert!(reason.contains("OpenAI"), "{reason}");
        assert!(ran.requested.is_empty());
    }

    #[tokio::test]
    async fn a_provider_that_fails_refuses_or_is_cut_off_is_named_in_the_stored_reason() {
        let models = [
            Model::Fails(|| AiError::Rejected),
            Model::Fails(|| AiError::Unavailable("overloaded".to_owned())),
            Model::Refuses,
            Model::Cuts,
        ];
        for kind in ProviderKind::ALL {
            for model in models {
                let ran = run(World {
                    model,
                    provider: kind,
                    provider_afterwards: kind,
                    earlier_attempts: 2,
                    ..World::default()
                })
                .await;

                let state = ran.review().state();
                assert_eq!(state.status, ReviewStatus::Failed);
                let reason = state.reason.as_deref().unwrap();
                assert!(reason.starts_with(kind.display_name()), "{reason}");
            }
        }
    }

    #[tokio::test]
    async fn the_key_of_the_chosen_provider_is_hidden_when_a_provider_error_echoes_it() {
        let ran = run(World {
            model: Model::Fails(|| AiError::InvalidRequest(format!("bad key {AI_KEY}"))),
            provider: ProviderKind::Gemini,
            provider_afterwards: ProviderKind::Gemini,
            ..World::default()
        })
        .await;

        let reason = ran.review().state().reason.clone().unwrap();
        assert!(!reason.contains(AI_KEY), "{reason}");
        assert!(reason.contains("Google Gemini"), "{reason}");
    }

    fn routing(files: Vec<ChangedFile>) -> World {
        World {
            smart_routing: true,
            model_low: "model-small",
            model_high: "model-big",
            files: Some(files),
            ..World::default()
        }
    }

    fn small_change() -> Vec<ChangedFile> {
        vec![changed("src/a.rs", Some("@@ -1 +1 @@\n-old\n+new"))]
    }

    fn middling_change() -> Vec<ChangedFile> {
        (0..8)
            .map(|n| changed(&format!("src/f{n}.rs"), Some("@@ -1 +1 @@\n-old\n+new")))
            .collect()
    }

    fn big_change() -> Vec<ChangedFile> {
        (0..30)
            .map(|n| changed(&format!("src/f{n}.rs"), Some("@@ -1 +1 @@\n-old\n+new")))
            .collect()
    }

    #[tokio::test]
    async fn with_routing_on_the_model_of_the_rated_level_reviews_the_pull_request() {
        for (files, level, model) in [
            (small_change(), Complexity::Low, "model-small"),
            (middling_change(), Complexity::Medium, "model-asked"),
            (big_change(), Complexity::High, "model-big"),
        ] {
            let ran = run(routing(files)).await;

            let state = ran.review().state();
            assert_eq!(state.status, ReviewStatus::Draft);
            assert_eq!(state.complexity, Some(level));
            assert_eq!(state.routed_model.as_deref(), Some(model));
            assert_eq!(state.routed_provider, Some(ProviderKind::Anthropic));
            assert!(!ran.models.is_empty());
            assert!(ran.models.iter().all(|asked| asked == model), "{level:?}");
            assert_eq!(ran.saved.len(), 2);
        }
    }

    #[tokio::test]
    async fn with_routing_off_the_standard_model_reviews_and_no_level_is_stored() {
        let ran = run(World {
            smart_routing: false,
            model_high: "model-big",
            files: Some(big_change()),
            ..World::default()
        })
        .await;

        let state = ran.review().state();
        assert_eq!(state.complexity, None);
        assert_eq!(state.routed_model, None);
        assert_eq!(state.routed_provider, None);
        assert!(ran.models.iter().all(|asked| asked == "model-asked"));
        assert_eq!(ran.saved.len(), 1);
    }

    #[tokio::test]
    async fn a_blank_model_for_the_level_falls_back_to_the_standard_model() {
        let ran = run(World {
            model_high: "",
            ..routing(big_change())
        })
        .await;

        let state = ran.review().state();
        assert_eq!(state.complexity, Some(Complexity::High));
        assert_eq!(state.routed_model.as_deref(), Some("model-asked"));
        assert!(!ran.models.is_empty());
        assert!(ran.models.iter().all(|asked| asked == "model-asked"));
    }

    #[tokio::test]
    async fn the_level_model_and_provider_are_stored_in_one_transaction_before_any_provider_call() {
        let ran = run(routing(big_change())).await;

        let routed = &ran.saved[0].state();
        assert_eq!(routed.status, ReviewStatus::Running);
        assert_eq!(routed.complexity, Some(Complexity::High));
        assert_eq!(routed.routed_model.as_deref(), Some("model-big"));
        assert_eq!(routed.routed_provider, Some(ProviderKind::Anthropic));
        assert_eq!(ran.saved[0].state().usage, TokenUsage::default());
    }

    #[tokio::test]
    async fn a_retry_reuses_the_stored_level_and_model_although_the_files_now_rate_differently() {
        let ran = run(World {
            stored_route: Some((Complexity::Low, "model-small", ProviderKind::Anthropic)),
            earlier_attempts: 1,
            ..routing(big_change())
        })
        .await;

        let state = ran.review().state();
        assert_eq!(state.status, ReviewStatus::Draft);
        assert_eq!(state.complexity, Some(Complexity::Low));
        assert!(!ran.models.is_empty());
        assert!(ran.models.iter().all(|asked| asked == "model-small"));
        assert_eq!(ran.saved.len(), 1);
    }

    #[tokio::test]
    async fn after_a_provider_change_the_review_is_rated_again_with_the_new_providers_models() {
        let ran = run(World {
            provider: ProviderKind::Gemini,
            stored_route: Some((Complexity::Low, "model-small", ProviderKind::Anthropic)),
            ..routing(big_change())
        })
        .await;

        let state = ran.review().state();
        assert_eq!(state.complexity, Some(Complexity::High));
        assert_eq!(state.routed_provider, Some(ProviderKind::Gemini));
        assert!(!ran.models.is_empty());
        assert!(ran.models.iter().all(|asked| asked == "model-big"));
    }

    #[tokio::test]
    async fn with_routing_off_a_stored_route_of_the_same_provider_is_not_used() {
        let ran = run(World {
            smart_routing: false,
            stored_route: Some((Complexity::Low, "model-small", ProviderKind::Anthropic)),
            ..World::default()
        })
        .await;

        assert!(!ran.models.is_empty());
        assert!(ran.models.iter().all(|asked| asked == "model-asked"));
        assert_eq!(ran.saved.len(), 1);
    }

    #[tokio::test]
    async fn a_failed_store_of_the_level_queues_the_review_again_before_any_provider_call() {
        let ran = run(World {
            route_store_fails: true,
            ..routing(big_change())
        })
        .await;

        let state = ran.review().state();
        assert_eq!(state.status, ReviewStatus::Queued);
        assert_eq!(state.attempts, 1);
        assert!(state.reason.as_deref().unwrap().contains("disk"));
        assert_eq!(state.complexity, None);
        assert!(ran.models.is_empty() && ran.asked.is_empty());
    }

    #[tokio::test]
    async fn the_files_only_decide_the_model_and_never_change_what_the_model_is_told() {
        let routed = run(routing(big_change())).await;
        let standard = run(World {
            files: Some(big_change()),
            ..World::default()
        })
        .await;

        assert!(!routed.asked.is_empty());
        assert_eq!(routed.asked, standard.asked);
        assert_eq!(routed.systems, standard.systems);
        assert_ne!(routed.models, standard.models);
    }
}
