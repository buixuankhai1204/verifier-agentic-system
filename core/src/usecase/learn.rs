use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use secrecy::SecretString;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::domain::budget::TokenBudget;
use crate::domain::bug_fix::{MergedFix, fixes_a_bug, merged_recently, next_fixes};
use crate::domain::lesson::{
    Evidence, EvidenceSource, LESSON_TEXT_BYTES, Lesson, LessonOrigin, LessonStatus, path_glob,
};
use crate::domain::pagination::{MAX_PER_PAGE, PageRequest};
use crate::domain::repository::{Repository, Settings};
use crate::domain::review::Review;
use crate::platform::port::ai_provider::{ToolCall, ToolSpec};
use crate::platform::port::ai_providers::AiProviders;
use crate::platform::port::code_host::{
    Account, ChangedFile, CodeHost, CodeHostError, CommentKind, Commit, PullRequest, RepoName,
    ReviewComment,
};
use crate::platform::port::code_reader::{CodeReader, CodeReaderError, CommitId, RemoteRepository};
use crate::platform::port::lesson_store::{Correction, CorrectionKind, LessonStore};
use crate::platform::port::secret_store::{SecretError, SecretKind, SecretStore};
use crate::platform::port::store::{Store, StoreError, Transactor, Tx};
use crate::usecase::agent_loop::{AgentLoop, AgentLoopError, Pass, RunReport, ToolOutput, Tools};
use crate::usecase::backoff::with_backoff;
use crate::usecase::prompts::learn as prompts;

const PULLS_PER_SCAN: usize = 20;
const MATERIAL_BYTES: usize = 100_000;
const FILE_BYTES: usize = 30_000;
const BODY_BYTES: usize = 4_000;
const EXCERPT_BYTES: usize = 500;
const SEED_FILES: [&str; 2] = ["CLAUDE.md", "README.md"];

#[derive(Debug, thiserror::Error)]
pub enum LearnError {
    #[error("this repository is no longer watched")]
    UnknownRepository,
    #[error("no {0} is saved")]
    NoToken(&'static str),
    #[error("no {0} key is saved")]
    NoAiKey(&'static str),
    #[error("the {name} key could not be read: {error}")]
    AiKeyUnreadable {
        name: &'static str,
        error: SecretError,
    },
    #[error(transparent)]
    Keychain(#[from] SecretError),
    #[error("{name}: {error}")]
    ProviderFailed {
        name: &'static str,
        error: AgentLoopError,
    },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Host(#[from] CodeHostError),
    #[error(transparent)]
    Reader(#[from] CodeReaderError),
    #[error(transparent)]
    Agent(#[from] AgentLoopError),
    #[error("the model sent output the app cannot read: {0}")]
    InvalidOutput(String),
    #[error("bug fix #{number}: {error}")]
    Fix { number: u64, error: Box<LearnError> },
    #[error("{}", joined(.0))]
    Passes(Vec<LearnError>),
}

fn joined(failures: &[LearnError]) -> String {
    failures
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

struct Item {
    key: String,
    origin: LessonOrigin,
    evidence: Evidence,
    material: Value,
}

#[derive(Deserialize)]
struct Proposals {
    lessons: Vec<Proposal>,
}

#[derive(Deserialize)]
struct Proposal {
    text: String,
    path: Option<String>,
    evidence: Vec<usize>,
}

struct Job {
    repository: Repository,
    settings: Settings,
    ai_key: SecretString,
    token: SecretString,
    now: DateTime<Utc>,
}

impl Job {
    fn repo(&self) -> RepoName {
        RepoName {
            owner: self.repository.owner.clone(),
            name: self.repository.name.clone(),
        }
    }
}

struct Pull {
    number: u64,
    head_sha: String,
    since: DateTime<Utc>,
}

#[derive(Default)]
struct Posted {
    pulls: Vec<Pull>,
    own_reviews: HashSet<u64>,
    own_comments: HashSet<u64>,
}

impl Posted {
    fn read(reviews: &[Review]) -> Self {
        let mut posted = Self::default();
        for review in reviews {
            let state = review.state();
            if let Some(github) = &state.github {
                posted.own_reviews.insert(github.review_id);
                posted.own_comments.extend(&github.comment_ids);
            }
            match posted
                .pulls
                .iter_mut()
                .find(|pull| pull.number == state.number)
            {
                Some(pull) if state.created_at < pull.since => {
                    pull.since = state.created_at;
                    pull.head_sha.clone_from(&state.head_sha);
                }
                Some(_) => {}
                None => posted.pulls.push(Pull {
                    number: state.number,
                    head_sha: state.head_sha.clone(),
                    since: state.created_at,
                }),
            }
        }
        posted.pulls.truncate(PULLS_PER_SCAN);
        posted
    }
}

struct Writers<'a> {
    host: &'a dyn CodeHost,
    token: &'a SecretString,
    repo: RepoName,
    known: HashMap<String, bool>,
}

impl Writers<'_> {
    async fn include(&mut self, login: &str) -> Result<bool, CodeHostError> {
        if let Some(writes) = self.known.get(login) {
            return Ok(*writes);
        }
        let asked = with_backoff(|| self.host.has_write_access(self.token, &self.repo, login));
        let writes = match asked.await {
            Err(CodeHostError::NotFound(_)) => false,
            answered => answered?,
        };
        self.known.insert(login.to_owned(), writes);
        Ok(writes)
    }

    async fn may_quote(
        &mut self,
        own: bool,
        author: Option<&Account>,
    ) -> Result<bool, CodeHostError> {
        match author {
            _ if own => Ok(true),
            Some(author) => self.include(&author.login).await,
            None => Ok(false),
        }
    }
}

struct NoTools;

#[async_trait]
impl Tools for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    async fn run(&self, _call: &ToolCall) -> ToolOutput {
        ToolOutput {
            content: "there are no tools".to_owned(),
            is_error: true,
            files_read: Vec::new(),
        }
    }
}

pub struct Learn {
    pub transactor: Arc<dyn Transactor>,
    pub store: Arc<dyn Store>,
    pub lessons: Arc<dyn LessonStore>,
    pub secrets: Arc<dyn SecretStore>,
    pub host: Arc<dyn CodeHost>,
    pub reader: Arc<dyn CodeReader>,
    pub providers: Arc<dyn AiProviders>,
}

impl Learn {
    pub async fn run(&self, repository_id: Uuid, now: DateTime<Utc>) -> Result<usize, LearnError> {
        let job = self.load(repository_id, now).await?;
        let mut proposed = 0;
        let mut failures = Vec::new();
        let mut seeded = job.repository.feedback_mark.is_some();
        if !seeded {
            match self.document_pass(&job).await {
                Ok(inserted) => {
                    proposed += inserted;
                    seeded = true;
                }
                Err(error) => failures.push(error),
            }
        }
        match self.feedback_pass(&job, seeded.then_some(job.now)).await {
            Ok(inserted) => proposed += inserted,
            Err(error) => failures.push(error),
        }
        match self.fix_passes(&job, &mut failures).await {
            Ok(inserted) => proposed += inserted,
            Err(error) => failures.push(error),
        }
        if !failures.is_empty() {
            tracing::warn!(
                repository = %job.repository.id,
                failed = failures.len(),
                "learning passes failed"
            );
        }
        match failures.len() {
            0 => Ok(proposed),
            1 => Err(failures.remove(0)),
            _ => Err(LearnError::Passes(failures)),
        }
    }

    async fn document_pass(&self, job: &Job) -> Result<usize, LearnError> {
        let documents = self.documents(job).await?;
        self.propose(job, prompts::FIRST, documents, Some(DateTime::UNIX_EPOCH))
            .await
    }

    async fn feedback_pass(
        &self,
        job: &Job,
        mark: Option<DateTime<Utc>>,
    ) -> Result<usize, LearnError> {
        let items = self.feedback(job).await?;
        self.propose(job, prompts::FEEDBACK, items, mark).await
    }

    async fn fix_passes(
        &self,
        job: &Job,
        failures: &mut Vec<LearnError>,
    ) -> Result<usize, LearnError> {
        let repo = job.repo();
        let closed = with_backoff(|| self.host.closed_pull_requests(&job.token, &repo)).await?;
        let fixes: Vec<(MergedFix, PullRequest)> = closed
            .into_iter()
            .filter_map(|pull| {
                let merged_at = pull.merged_at?;
                (merged_recently(merged_at, job.now) && fixes_a_bug(&pull.title, &pull.labels))
                    .then_some((
                        MergedFix {
                            number: pull.number,
                            merged_at,
                        },
                        pull,
                    ))
            })
            .collect();
        if fixes.is_empty() {
            return Ok(0);
        }
        let (chosen, mut known) = self.unread_fixes(job.repository.id, &fixes).await?;
        let mut writers = self.writers(job);
        let mut proposed = 0;
        let mut read = 0;
        for number in chosen {
            let Some((_, pull)) = fixes.iter().find(|(fix, _)| fix.number == number) else {
                continue;
            };
            match self.fix_pass(job, pull, &known, &mut writers).await {
                Ok(inserted) => {
                    read += 1;
                    proposed += inserted.len();
                    known.splice(0..0, inserted.into_iter().map(|lesson| lesson.text));
                }
                Err(error) => {
                    let counted = caused_by_the_fix(&error);
                    failures.push(LearnError::Fix {
                        number,
                        error: Box::new(error),
                    });
                    let mut tx = self.transactor.begin().await?;
                    self.lessons
                        .record_fix_attempt(
                            &mut *tx,
                            job.repository.id,
                            number,
                            u32::from(counted),
                            job.now,
                        )
                        .await?;
                    tx.commit().await?;
                    if !counted {
                        break;
                    }
                }
            }
        }
        tracing::info!(repository = %job.repository.id, read, "bug fixes read");
        Ok(proposed)
    }

    async fn unread_fixes(
        &self,
        repository_id: Uuid,
        fixes: &[(MergedFix, PullRequest)],
    ) -> Result<(Vec<u64>, Vec<String>), StoreError> {
        let keys: Vec<String> = fixes.iter().map(|(fix, _)| fix_key(fix.number)).collect();
        let numbers: Vec<u64> = fixes.iter().map(|(fix, _)| fix.number).collect();
        let mut tx = self.transactor.begin().await?;
        let seen = self
            .lessons
            .learned_feedback(&mut *tx, repository_id, &keys)
            .await?;
        let attempts = self
            .lessons
            .fix_attempts(&mut *tx, repository_id, &numbers)
            .await?;
        let known = self.known(&mut *tx, repository_id).await?;
        tx.commit().await?;
        let unread: Vec<MergedFix> = fixes
            .iter()
            .map(|(fix, _)| *fix)
            .filter(|fix| !seen.contains(&fix_key(fix.number)))
            .collect();
        Ok((next_fixes(&unread, &attempts), known))
    }

    async fn fix_pass(
        &self,
        job: &Job,
        pull: &PullRequest,
        known: &[String],
        writers: &mut Writers<'_>,
    ) -> Result<Vec<Lesson>, LearnError> {
        let items = [self.fix(job, pull, writers).await?];
        let proposals = self
            .ask(job, prompts::FIX, &items, known)
            .await?
            .into_iter()
            .map(|proposal| Proposal {
                evidence: vec![1],
                ..proposal
            })
            .collect();
        Ok(self.record(job, &items, proposals, None, 1).await?)
    }

    async fn fix(
        &self,
        job: &Job,
        pull: &PullRequest,
        writers: &mut Writers<'_>,
    ) -> Result<Item, LearnError> {
        let (host, token, repo, number) = (&self.host, &job.token, job.repo(), pull.number);
        let files = with_backoff(|| host.changed_files(token, &repo, number)).await?;
        let commits = with_backoff(|| host.commits(token, &repo, number)).await?;
        let inline = with_backoff(|| host.review_comments(token, &repo, number)).await?;
        let thread = with_backoff(|| host.issue_comments(token, &repo, number)).await?;

        let trusted = writers.may_quote(false, pull.author.as_ref()).await?;
        let mut comments = Vec::new();
        let said = inline
            .iter()
            .map(|comment| (comment.author.as_ref(), Some(&comment.path), &comment.body))
            .chain(
                thread
                    .iter()
                    .map(|comment| (comment.author.as_ref(), None, &comment.body)),
            );
        for (author, path, body) in said {
            if writers.may_quote(false, author).await? {
                comments.push(json!({ "path": path, "text": clip(body, BODY_BYTES) }));
            }
        }
        let mut messages = Vec::new();
        for commit in commits.iter().filter(|_| trusted) {
            if writers.may_quote(false, commit.author.as_ref()).await? {
                messages.push(json!(clip(&commit.message, BODY_BYTES)));
            }
        }
        Ok(fixed(pull, trusted, comments, messages, &files))
    }

    fn writers<'a>(&'a self, job: &'a Job) -> Writers<'a> {
        Writers {
            host: self.host.as_ref(),
            token: &job.token,
            repo: job.repo(),
            known: HashMap::new(),
        }
    }

    async fn load(&self, repository_id: Uuid, now: DateTime<Utc>) -> Result<Job, LearnError> {
        let mut tx = self.transactor.begin().await?;
        let repository = self
            .store
            .repository(&mut *tx, repository_id)
            .await?
            .ok_or(LearnError::UnknownRepository)?;
        let settings = self.store.settings(&mut *tx).await?;
        tx.commit().await?;
        let kind = settings.provider;
        let ai_key = self
            .secrets
            .read(SecretKind::AiKey(kind))
            .await
            .map_err(|error| LearnError::AiKeyUnreadable {
                name: kind.display_name(),
                error,
            })?
            .ok_or(LearnError::NoAiKey(kind.display_name()))?;
        Ok(Job {
            repository,
            settings,
            ai_key,
            token: self.saved(SecretKind::GithubToken, "GitHub token").await?,
            now,
        })
    }

    async fn saved(
        &self,
        kind: SecretKind,
        name: &'static str,
    ) -> Result<SecretString, LearnError> {
        self.secrets
            .read(kind)
            .await?
            .ok_or(LearnError::NoToken(name))
    }

    async fn documents(&self, job: &Job) -> Result<Vec<Item>, LearnError> {
        let repo = job.repo();
        let head = with_backoff(|| self.host.head_commit(&job.token, &repo)).await?;
        let commit = CommitId::parse(&head)?;
        let repository = RemoteRepository::new(&repo.owner, &repo.name)?;
        let commits = [commit.clone()];
        with_backoff(|| self.reader.fetch(&repository, &commits, &job.token)).await?;
        let mut documents = Vec::new();
        for path in SEED_FILES {
            let text = match self.reader.read_file(&repository, &commit, path, 1).await {
                Ok(content) => content.text,
                Err(
                    CodeReaderError::NotFound(_)
                    | CodeReaderError::NotAFile(_)
                    | CodeReaderError::Symlink(_)
                    | CodeReaderError::Binary(_),
                ) => continue,
                Err(error) => return Err(error.into()),
            };
            documents.push(Item {
                key: format!("file:{path}"),
                origin: LessonOrigin::Document,
                evidence: Evidence {
                    source: EvidenceSource::File,
                    reference: format!("{path}@{head}"),
                    author: None,
                    excerpt: clip(&text, EXCERPT_BYTES),
                },
                material: json!({ "path": path, "text": clip(&text, FILE_BYTES) }),
            });
        }
        Ok(documents)
    }

    async fn posted(&self, repository_id: Uuid) -> Result<Posted, LearnError> {
        let mut tx = self.transactor.begin().await?;
        let mut reviews = Vec::new();
        for page in 1.. {
            let found = self
                .lessons
                .posted_reviews(
                    &mut *tx,
                    repository_id,
                    PageRequest::new(page, MAX_PER_PAGE),
                )
                .await?;
            let last = found.items.len() < MAX_PER_PAGE as usize;
            reviews.extend(found.items);
            if last {
                break;
            }
        }
        tx.commit().await?;
        Ok(Posted::read(&reviews))
    }

    async fn feedback(&self, job: &Job) -> Result<Vec<Item>, LearnError> {
        let posted = self.posted(job.repository.id).await?;
        let mut writers = self.writers(job);
        let mut items = Vec::new();
        for pull in &posted.pulls {
            items.extend(self.on_pull(job, &posted, pull, &mut writers).await?);
        }
        let items = self.unread(job.repository.id, items).await?;
        written_by_writers(&mut writers, items).await
    }

    async fn on_pull(
        &self,
        job: &Job,
        posted: &Posted,
        pull: &Pull,
        writers: &mut Writers<'_>,
    ) -> Result<Vec<Item>, LearnError> {
        let (host, token, repo, number) = (&self.host, &job.token, job.repo(), pull.number);
        let inline = with_backoff(|| host.review_comments(token, &repo, number)).await?;
        let thread = with_backoff(|| host.issue_comments(token, &repo, number)).await?;
        let reviews = with_backoff(|| host.reviews(token, &repo, number)).await?;
        let commits = with_backoff(|| host.commits(token, &repo, number)).await?;

        let is_own = |id: u64, review_id: Option<u64>| {
            posted.own_comments.contains(&id)
                || review_id.is_some_and(|id| posted.own_reviews.contains(&id))
        };
        let parents: HashMap<u64, &ReviewComment> =
            inline.iter().map(|comment| (comment.id, comment)).collect();
        let mut items = Vec::new();
        for comment in &inline {
            let own = is_own(comment.id, comment.review_id);
            let reference = format!("pull/{number}#discussion_r{}", comment.id);
            if !own && comment.created_at > pull.since {
                let parent = comment.in_reply_to.and_then(|id| parents.get(&id));
                let on_app_comment =
                    parent.is_some_and(|parent| is_own(parent.id, parent.review_id));
                let quoted = match parent {
                    Some(parent)
                        if writers
                            .may_quote(on_app_comment, parent.author.as_ref())
                            .await? =>
                    {
                        Some(clip(&parent.body, BODY_BYTES))
                    }
                    _ => None,
                };
                items.extend(item(
                    format!("review-comment:{}", comment.id),
                    EvidenceSource::ReviewComment,
                    reference.clone(),
                    comment.author.as_ref(),
                    &comment.body,
                    json!({
                        "path": comment.path,
                        "in_reply_to": quoted,
                        "on_app_comment": on_app_comment,
                    }),
                ));
            }
            if comment.reaction_count > 0 && writers.may_quote(own, comment.author.as_ref()).await?
            {
                let on = json!({ "path": comment.path, "on_app_comment": own });
                items.extend(
                    self.reactions(
                        job,
                        pull,
                        CommentKind::Review,
                        comment.id,
                        &comment.body,
                        on,
                    )
                    .await?,
                );
            }
        }
        for comment in &thread {
            if comment.created_at > pull.since {
                items.extend(item(
                    format!("issue-comment:{}", comment.id),
                    EvidenceSource::IssueComment,
                    format!("pull/{number}#issuecomment-{}", comment.id),
                    comment.author.as_ref(),
                    &comment.body,
                    json!({}),
                ));
            }
            if comment.reaction_count > 0
                && writers.may_quote(false, comment.author.as_ref()).await?
            {
                let on = json!({ "on_app_comment": false });
                items.extend(
                    self.reactions(job, pull, CommentKind::Issue, comment.id, &comment.body, on)
                        .await?,
                );
            }
        }
        for review in &reviews {
            let new = review.submitted_at.is_some_and(|at| at > pull.since);
            if new && !posted.own_reviews.contains(&review.id) && !review.body.trim().is_empty() {
                items.extend(item(
                    format!("review:{}", review.id),
                    EvidenceSource::Review,
                    format!("pull/{number}#pullrequestreview-{}", review.id),
                    review.author.as_ref(),
                    &review.body,
                    json!({ "state": review.state }),
                ));
            }
        }
        for commit in after_review(&commits, pull) {
            items.extend(item(
                format!("commit:{}", commit.sha),
                EvidenceSource::Commit,
                format!("commit/{}", commit.sha),
                commit.author.as_ref(),
                &commit.message,
                json!({ "pull": number }),
            ));
        }
        Ok(items)
    }

    async fn reactions(
        &self,
        job: &Job,
        pull: &Pull,
        kind: CommentKind,
        comment_id: u64,
        comment: &str,
        on: Value,
    ) -> Result<Vec<Item>, LearnError> {
        let repo = job.repo();
        let reactions =
            with_backoff(|| self.host.reactions(&job.token, &repo, kind, comment_id)).await?;
        let (thread, anchor) = match kind {
            CommentKind::Review => ("review-comment", "discussion_r"),
            CommentKind::Issue => ("issue-comment", "issuecomment-"),
        };
        Ok(reactions
            .into_iter()
            .filter(|reaction| reaction.created_at > pull.since)
            .filter_map(|reaction| {
                let login = &reaction.author.as_ref()?.login;
                item(
                    format!(
                        "reaction:{thread}:{comment_id}:{login}:{}",
                        reaction.content
                    ),
                    EvidenceSource::Reaction,
                    format!("pull/{}#{anchor}{comment_id}", pull.number),
                    reaction.author.as_ref(),
                    &format!("{} on: {comment}", reaction.content),
                    on.clone(),
                )
            })
            .collect())
    }

    async fn unread(
        &self,
        repository_id: Uuid,
        feedback: Vec<Item>,
    ) -> Result<Vec<Item>, LearnError> {
        let mut tx = self.transactor.begin().await?;
        let mut items = Vec::new();
        for page in 1.. {
            let found = self
                .lessons
                .corrections(
                    &mut *tx,
                    repository_id,
                    PageRequest::new(page, MAX_PER_PAGE),
                )
                .await?;
            let last = found.items.len() < MAX_PER_PAGE as usize;
            items.extend(found.items.into_iter().map(corrected));
            if last {
                break;
            }
        }
        items.extend(feedback);
        let keys: Vec<String> = items.iter().map(|item| item.key.clone()).collect();
        let seen = self
            .lessons
            .learned_feedback(&mut *tx, repository_id, &keys)
            .await?;
        tx.commit().await?;
        Ok(items
            .into_iter()
            .filter(|item| !seen.contains(&item.key))
            .collect())
    }

    async fn propose(
        &self,
        job: &Job,
        task: &str,
        items: Vec<Item>,
        mark: Option<DateTime<Utc>>,
    ) -> Result<usize, LearnError> {
        let items = within_cap(items);
        let proposals = if items.is_empty() {
            Vec::new()
        } else {
            let mut tx = self.transactor.begin().await?;
            let known = self.known(&mut *tx, job.repository.id).await?;
            tx.commit().await?;
            self.ask(job, task, &items, &known).await?
        };
        Ok(self
            .record(job, &items, proposals, mark, usize::MAX)
            .await?
            .len())
    }

    async fn record(
        &self,
        job: &Job,
        items: &[Item],
        proposals: Vec<Proposal>,
        mark: Option<DateTime<Utc>>,
        most: usize,
    ) -> Result<Vec<Lesson>, StoreError> {
        let repository_id = job.repository.id;
        let mut tx = self.transactor.begin().await?;
        let mut fresh = HashSet::new();
        for (index, item) in items.iter().enumerate() {
            if self
                .lessons
                .record_feedback(&mut *tx, repository_id, &item.key)
                .await?
            {
                fresh.insert(index + 1);
            }
        }
        let mut known: HashSet<String> = if proposals.is_empty() {
            HashSet::new()
        } else {
            self.known(&mut *tx, repository_id)
                .await?
                .iter()
                .map(|text| normalised(text))
                .collect()
        };
        let mut inserted = Vec::new();
        for proposal in proposals {
            if inserted.len() == most {
                break;
            }
            let Ok(path) = path_glob(proposal.path.as_deref()) else {
                continue;
            };
            let text = clip(proposal.text.trim(), LESSON_TEXT_BYTES);
            let cited: Vec<usize> = proposal
                .evidence
                .into_iter()
                .filter(|id| (1..=items.len()).contains(id))
                .collect();
            if text.is_empty()
                || !cited.iter().any(|id| fresh.contains(id))
                || !known.insert(normalised(&text))
            {
                continue;
            }
            let lesson = Lesson {
                id: Uuid::now_v7(),
                repository_id,
                status: LessonStatus::Proposed,
                text,
                path,
                evidence: cited
                    .iter()
                    .map(|id| items[id - 1].evidence.clone())
                    .collect(),
                origin: origin_of(cited.iter().map(|id| items[id - 1].origin)),
                created_at: job.now,
            };
            self.lessons.insert_lesson(&mut *tx, &lesson).await?;
            inserted.push(lesson);
        }
        if let Some(mark) = mark {
            self.lessons
                .move_feedback_mark(&mut *tx, repository_id, mark)
                .await?;
        }
        tx.commit().await?;
        log_proposed(repository_id, &inserted);
        Ok(inserted)
    }

    async fn known(&self, tx: &mut Tx, repository_id: Uuid) -> Result<Vec<String>, StoreError> {
        let mut known = Vec::new();
        for page in 1.. {
            let found = self
                .lessons
                .lessons(
                    tx,
                    repository_id,
                    None,
                    PageRequest::new(page, MAX_PER_PAGE),
                )
                .await?;
            let last = found.items.len() < MAX_PER_PAGE as usize;
            known.extend(found.items.into_iter().map(|lesson| lesson.text));
            if last {
                break;
            }
        }
        Ok(known)
    }

    async fn ask(
        &self,
        job: &Job,
        task: &str,
        items: &[Item],
        known: &[String],
    ) -> Result<Vec<Proposal>, LearnError> {
        let listed: Vec<Value> = items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let mut listed = item.material.clone();
                listed["id"] = json!(index + 1);
                listed
            })
            .collect();
        let newest_known: Vec<&String> = known.iter().take(MAX_PER_PAGE as usize).collect();
        let material = json!({ "items": listed, "known_lessons": newest_known });
        let pass = Pass {
            model: job.settings.model.clone(),
            system: prompts::SYSTEM.to_owned(),
            instructions: format!("{task}\n\nMaterial:\n{material}"),
            output_schema: Some(prompts::schema()),
        };
        let mut budget = TokenBudget::new(job.settings.token_budget);
        let mut report = RunReport::default();
        let reply = AgentLoop::new(self.providers.for_kind(job.settings.provider), 1)
            .run(&job.ai_key, pass, &NoTools, &mut budget, &mut report)
            .await;
        tracing::info!(
            repository = %job.repository.id,
            tokens = budget.used().total(),
            "the learn pass ended"
        );
        let reply = reply.map_err(|error| match error {
            AgentLoopError::Provider(_)
            | AgentLoopError::Refused(_)
            | AgentLoopError::CutOff
            | AgentLoopError::UnexpectedStop(_) => LearnError::ProviderFailed {
                name: job.settings.provider.display_name(),
                error,
            },
            other => LearnError::Agent(other),
        });
        let proposals: Proposals = serde_json::from_str(&reply?)
            .map_err(|error| LearnError::InvalidOutput(error.to_string()))?;
        Ok(proposals.lessons)
    }
}

fn item(
    key: String,
    source: EvidenceSource,
    reference: String,
    author: Option<&Account>,
    body: &str,
    mut material: Value,
) -> Option<Item> {
    let login = author?.login.clone();
    material["source"] = json!(reference);
    material["author"] = json!(login);
    material["text"] = json!(clip(body, BODY_BYTES));
    Some(Item {
        key,
        origin: LessonOrigin::Feedback,
        evidence: Evidence {
            source,
            reference,
            author: Some(login),
            excerpt: clip(body, EXCERPT_BYTES),
        },
        material,
    })
}

async fn written_by_writers(
    writers: &mut Writers<'_>,
    items: Vec<Item>,
) -> Result<Vec<Item>, LearnError> {
    let mut kept = Vec::new();
    for item in items {
        if item.origin == LessonOrigin::Correction {
            kept.push(item);
            continue;
        }
        let Some(login) = item.evidence.author.as_deref() else {
            continue;
        };
        if writers.include(login).await? {
            kept.push(item);
        }
    }
    Ok(kept)
}

fn corrected(correction: Correction) -> Item {
    let (prefix, act) = match correction.kind {
        CorrectionKind::Removed => ("dismissed", "removed"),
        CorrectionKind::Edited => ("edited", "edited"),
    };
    let reference = format!("pull/{}", correction.number);
    let mut material = json!({
        "source": reference,
        "correction": act,
        "path": correction.path,
        "text": clip(&correction.body, BODY_BYTES),
    });
    if let Some(original) = correction
        .original_body
        .filter(|original| *original != correction.body)
    {
        material["model_text"] = json!(clip(&original, BODY_BYTES));
    }
    Item {
        key: format!("{prefix}:{}", correction.finding_id),
        origin: LessonOrigin::Correction,
        evidence: Evidence {
            source: EvidenceSource::ReviewComment,
            reference,
            author: None,
            excerpt: clip(&correction.body, EXCERPT_BYTES),
        },
        material,
    }
}

fn fix_key(number: u64) -> String {
    format!("fix:{number}")
}

fn fixed(
    pull: &PullRequest,
    trusted: bool,
    comments: Vec<Value>,
    messages: Vec<Value>,
    files: &[ChangedFile],
) -> Item {
    let reference = format!("pull/{}", pull.number);
    let mut material = json!({ "source": reference, "pull": pull.number });
    if trusted {
        material["title"] = json!(clip(&pull.title, BODY_BYTES));
        material["description"] = json!(clip(&pull.body, BODY_BYTES));
    }
    let mut words = (MATERIAL_BYTES / 2).saturating_sub(material.to_string().len());
    let comments = fitting(comments.into_iter(), &mut words);
    let messages = fitting(messages.into_iter(), &mut words);
    material["comments"] = json!(comments);
    material["commits"] = json!(messages);
    let room = MATERIAL_BYTES.saturating_sub(material.to_string().len());
    let (diff, left_out) = diff_within(files, room);
    material["files"] = json!(diff);
    if left_out > 0 {
        material["files_left_out"] = json!(left_out);
    }
    let paths: Vec<&str> = files.iter().map(|file| file.path.as_str()).collect();
    let (author, excerpt) = match &pull.author {
        Some(author) if trusted => (Some(author.login.clone()), pull.title.clone()),
        _ => (None, paths.join(", ")),
    };
    Item {
        key: fix_key(pull.number),
        origin: LessonOrigin::Fix,
        evidence: Evidence {
            source: EvidenceSource::Commit,
            reference,
            author,
            excerpt: clip(&excerpt, EXCERPT_BYTES),
        },
        material,
    }
}

fn diff_within(files: &[ChangedFile], mut room: usize) -> (Vec<Value>, usize) {
    let mut listed = Vec::new();
    for file in files {
        let entry = json!({
            "path": file.path,
            "status": file.status,
            "patch": null,
            "cut": file.patch.is_some(),
        });
        if let Some(left) = room.checked_sub(entry.to_string().len()) {
            room = left;
            listed.push((entry, file.patch.as_deref()));
        }
    }
    let mut smallest_first: Vec<_> = listed
        .iter_mut()
        .filter_map(|(entry, patch)| patch.map(|patch| (entry, patch)))
        .collect();
    smallest_first.sort_by_key(|(_, patch)| patch.len());
    for (entry, patch) in smallest_first {
        let Some(part) = clipped_to_fit(patch, room) else {
            continue;
        };
        room -= json!(part).to_string().len();
        entry["cut"] = json!(part.len() < patch.len());
        entry["patch"] = json!(part);
    }
    let left_out = files.len() - listed.len();
    (
        listed.into_iter().map(|(entry, _)| entry).collect(),
        left_out,
    )
}

fn clipped_to_fit(patch: &str, room: usize) -> Option<String> {
    let mut bytes = patch.len().min(FILE_BYTES);
    while bytes > 0 {
        let part = clip(patch, bytes);
        let size = json!(part).to_string().len();
        if size <= room {
            return Some(part);
        }
        bytes = bytes * room / size;
    }
    None
}

fn fitting(values: impl Iterator<Item = Value>, room: &mut usize) -> Vec<Value> {
    values
        .filter(|value| {
            let left = room.checked_sub(value.to_string().len());
            *room = left.unwrap_or(*room);
            left.is_some()
        })
        .collect()
}

fn caused_by_the_fix(error: &LearnError) -> bool {
    match error {
        LearnError::InvalidOutput(_) => true,
        LearnError::ProviderFailed { error, .. } | LearnError::Agent(error) => {
            !matches!(error, AgentLoopError::Provider(_))
        }
        LearnError::Host(error) => matches!(
            error,
            CodeHostError::NotFound(_) | CodeHostError::Unprocessable(_)
        ),
        _ => false,
    }
}

fn origin_of(mut cited: impl Iterator<Item = LessonOrigin>) -> Option<LessonOrigin> {
    let first = cited.next()?;
    Some(
        cited
            .find(|origin| *origin == LessonOrigin::Correction)
            .unwrap_or(first),
    )
}

fn log_proposed(repository_id: Uuid, lessons: &[Lesson]) {
    let of = |wanted| {
        lessons
            .iter()
            .filter(|lesson| lesson.origin == Some(wanted))
            .count()
    };
    tracing::info!(
        repository = %repository_id,
        document = of(LessonOrigin::Document),
        feedback = of(LessonOrigin::Feedback),
        correction = of(LessonOrigin::Correction),
        fix = of(LessonOrigin::Fix),
        "lessons proposed"
    );
}

fn after_review<'a>(commits: &'a [Commit], pull: &'a Pull) -> impl Iterator<Item = &'a Commit> {
    let reviewed = commits
        .iter()
        .position(|commit| commit.sha.eq_ignore_ascii_case(&pull.head_sha));
    commits
        .iter()
        .enumerate()
        .filter(move |(index, commit)| match reviewed {
            Some(reviewed) => *index > reviewed,
            None => commit.committed_at.is_some_and(|at| at > pull.since),
        })
        .map(|(_, commit)| commit)
}

fn within_cap(items: Vec<Item>) -> Vec<Item> {
    let mut room = MATERIAL_BYTES;
    items
        .into_iter()
        .take_while(|item| {
            let size = item.material.to_string().len();
            let fits = size <= room;
            room = room.saturating_sub(size);
            fits
        })
        .collect()
}

fn normalised(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn clip(text: &str, bytes: usize) -> String {
    text[..text.floor_char_boundary(bytes)].to_owned()
}

#[cfg(test)]
mod tests;
