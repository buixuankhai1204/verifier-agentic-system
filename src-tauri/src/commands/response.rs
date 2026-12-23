use pr_reviewer_core::domain::complexity::Complexity;
use pr_reviewer_core::domain::finding::{
    DiffSide, Placement, Severity, TrailRole, TrailStep, Verdict,
};
use pr_reviewer_core::domain::lesson::{
    CommentResults, Evidence, EvidenceSource, LessonOrigin, LessonRecord, LessonStatus,
};
use pr_reviewer_core::domain::pagination::Page;
use pr_reviewer_core::domain::provider::ProviderKind;
use pr_reviewer_core::domain::repository::{Repository, Settings};
use pr_reviewer_core::domain::review::{Review, ReviewStatus};
use pr_reviewer_core::domain::review_step::{ReviewStep, StepPage};
use pr_reviewer_core::usecase::lessons::ListedLesson;
use pr_reviewer_core::usecase::reviews::{ListedFinding, ListedReview};
use pr_reviewer_core::usecase::scan::{RepositoryScan, ScanStatus};
use pr_reviewer_core::usecase::settings::{ProviderOption, SavedTokens};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedTokensResponse {
    ai_key: bool,
    ai_keys: BTreeMap<&'static str, bool>,
    github_token: bool,
}

impl From<SavedTokens> for SavedTokensResponse {
    fn from(saved: SavedTokens) -> Self {
        Self {
            ai_key: saved.ai_key(ProviderKind::Anthropic),
            ai_keys: saved
                .ai_keys
                .iter()
                .map(|(kind, saved)| (kind.id(), *saved))
                .collect(),
            github_token: saved.github_token,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesResponse {
    provider: &'static str,
    model: String,
    token_budget: u64,
    daily_review_limit: u32,
    scan_interval_minutes: u32,
    auto_scan: bool,
    smart_routing: bool,
    model_low: String,
    model_high: String,
}

impl From<Settings> for PreferencesResponse {
    fn from(settings: Settings) -> Self {
        Self {
            provider: settings.provider.id(),
            model: settings.model,
            token_budget: settings.token_budget,
            daily_review_limit: settings.daily_review_limit,
            scan_interval_minutes: settings.scan_interval_minutes,
            auto_scan: settings.auto_scan,
            smart_routing: settings.smart_routing,
            model_low: settings.model_low,
            model_high: settings.model_high,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderResponse {
    id: &'static str,
    name: &'static str,
    default_model: &'static str,
    suggested_models: &'static [&'static str],
    key_saved: bool,
}

impl From<ProviderOption> for ProviderResponse {
    fn from(option: ProviderOption) -> Self {
        Self {
            id: option.kind.id(),
            name: option.kind.display_name(),
            default_model: option.kind.default_model(),
            suggested_models: option.kind.suggested_models(),
            key_saved: option.key_saved,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryResponse {
    id: Uuid,
    owner: String,
    name: String,
    branch_pattern: String,
    auto_post: bool,
}

impl From<Repository> for RepositoryResponse {
    fn from(repository: Repository) -> Self {
        Self {
            id: repository.id,
            owner: repository.owner,
            name: repository.name,
            branch_pattern: repository.branch_pattern,
            auto_post: repository.auto_post,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StatusResponse {
    Queued,
    Running,
    Draft,
    Posting,
    Posted,
    Stale,
    Failed,
}

impl From<ReviewStatus> for StatusResponse {
    fn from(status: ReviewStatus) -> Self {
        match status {
            ReviewStatus::Queued => Self::Queued,
            ReviewStatus::Running => Self::Running,
            ReviewStatus::Draft => Self::Draft,
            ReviewStatus::Posting => Self::Posting,
            ReviewStatus::Posted => Self::Posted,
            ReviewStatus::Stale => Self::Stale,
            ReviewStatus::Failed => Self::Failed,
        }
    }
}

impl From<StatusResponse> for ReviewStatus {
    fn from(status: StatusResponse) -> Self {
        match status {
            StatusResponse::Queued => Self::Queued,
            StatusResponse::Running => Self::Running,
            StatusResponse::Draft => Self::Draft,
            StatusResponse::Posting => Self::Posting,
            StatusResponse::Posted => Self::Posted,
            StatusResponse::Stale => Self::Stale,
            StatusResponse::Failed => Self::Failed,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedReviewResponse {
    #[serde(flatten)]
    review: ReviewResponse,
    repository: String,
}

impl From<ListedReview> for ListedReviewResponse {
    fn from(listed: ListedReview) -> Self {
        Self {
            review: listed.review.into(),
            repository: listed.repository,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewResponse {
    id: Uuid,
    repository_id: Uuid,
    number: u64,
    title: String,
    head_sha: String,
    created_at: String,
    status: StatusResponse,
    reason: Option<String>,
    summary: String,
    files_read: Vec<String>,
    files_skipped: Vec<String>,
    related_skipped: Vec<String>,
    checks_applied: Vec<String>,
    notes: Vec<String>,
    input_tokens: u64,
    output_tokens: u64,
    served_models: Vec<String>,
    complexity: Option<&'static str>,
    routed_model: Option<String>,
}

impl From<Review> for ReviewResponse {
    fn from(review: Review) -> Self {
        let state = review.state().clone();
        Self {
            id: state.id,
            repository_id: state.repository_id,
            number: state.number,
            title: state.title,
            head_sha: state.head_sha,
            created_at: state.created_at.to_rfc3339(),
            status: state.status.into(),
            reason: state.reason,
            summary: state.summary,
            files_read: state.coverage.files_read,
            files_skipped: state.coverage.files_skipped,
            related_skipped: state.coverage.related_skipped,
            checks_applied: state.coverage.checks_applied,
            notes: state.coverage.notes,
            input_tokens: state.usage.input_tokens,
            output_tokens: state.usage.output_tokens,
            served_models: state.served_models,
            complexity: state.complexity.map(Complexity::id),
            routed_model: state.routed_model,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SeverityResponse {
    Blocker,
    ShouldFix,
    Nit,
    Question,
}

impl From<Severity> for SeverityResponse {
    fn from(severity: Severity) -> Self {
        match severity {
            Severity::Blocker => Self::Blocker,
            Severity::ShouldFix => Self::ShouldFix,
            Severity::Nit => Self::Nit,
            Severity::Question => Self::Question,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SideResponse {
    Left,
    Right,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlacementResponse {
    Line,
    Summary,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingResponse {
    id: Uuid,
    review_id: Uuid,
    severity: SeverityResponse,
    rejection_reason: Option<String>,
    path: Option<String>,
    line: Option<u32>,
    side: Option<SideResponse>,
    placement: PlacementResponse,
    scenario: Option<String>,
    body: String,
    trail: Vec<TrailStepResponse>,
    lesson: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrailStepResponse {
    role: TrailRoleResponse,
    path: String,
    line: u32,
    side: SideResponse,
    checked: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TrailRoleResponse {
    Cause,
    Through,
    Breaks,
    Fix,
}

impl From<DiffSide> for SideResponse {
    fn from(side: DiffSide) -> Self {
        match side {
            DiffSide::Left => Self::Left,
            DiffSide::Right => Self::Right,
        }
    }
}

impl From<TrailStep> for TrailStepResponse {
    fn from(step: TrailStep) -> Self {
        Self {
            role: match step.role {
                TrailRole::Cause => TrailRoleResponse::Cause,
                TrailRole::Through => TrailRoleResponse::Through,
                TrailRole::Breaks => TrailRoleResponse::Breaks,
                TrailRole::Fix => TrailRoleResponse::Fix,
            },
            path: step.path,
            line: step.line,
            side: step.side.into(),
            checked: step.checked,
        }
    }
}

impl From<ListedFinding> for FindingResponse {
    fn from(ListedFinding { finding, lesson }: ListedFinding) -> Self {
        let (path, line, side) = match finding.location {
            Some(location) => (
                Some(location.path),
                Some(location.line),
                Some(location.side.into()),
            ),
            None => (None, None, None),
        };
        Self {
            id: finding.id,
            review_id: finding.review_id,
            severity: finding.severity.into(),
            rejection_reason: match finding.verdict {
                Verdict::Confirmed => None,
                Verdict::Rejected { reason } => Some(reason),
            },
            path,
            line,
            side,
            placement: match finding.placement {
                Placement::Line => PlacementResponse::Line,
                Placement::Summary => PlacementResponse::Summary,
            },
            scenario: finding.scenario,
            body: finding.body,
            trail: finding.trail.into_iter().map(Into::into).collect(),
            lesson,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanStatusResponse {
    scanning: bool,
    last_finished_at: Option<String>,
    repositories: PageResponse<RepositoryScanResponse>,
}

impl From<ScanStatus> for ScanStatusResponse {
    fn from(status: ScanStatus) -> Self {
        Self {
            scanning: status.scanning,
            last_finished_at: status.last_finished_at.map(|at| at.to_rfc3339()),
            repositories: status.repositories.into(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepositoryScanResponse {
    repository_id: Uuid,
    daily_limit_reached: bool,
    error: Option<String>,
}

impl From<RepositoryScan> for RepositoryScanResponse {
    fn from(scan: RepositoryScan) -> Self {
        Self {
            repository_id: scan.repository_id,
            daily_limit_reached: scan.daily_limit_reached,
            error: scan.error,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageResponse<T> {
    items: Vec<T>,
    total: u64,
    page: u32,
    per_page: u32,
}

impl<T, U: From<T>> From<Page<T>> for PageResponse<U> {
    fn from(page: Page<T>) -> Self {
        Self {
            items: page.items.into_iter().map(U::from).collect(),
            total: page.total,
            page: page.request.page(),
            per_page: page.request.per_page(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepResponse {
    id: Uuid,
    position: u32,
    tool: String,
    target: String,
    outcome: String,
}

impl From<ReviewStep> for StepResponse {
    fn from(step: ReviewStep) -> Self {
        Self {
            id: step.id,
            position: step.position,
            tool: step.tool,
            target: step.target,
            outcome: step.outcome,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepPageResponse {
    items: Vec<StepResponse>,
    total: u64,
    page: u32,
    per_page: u32,
    truncated: bool,
}

impl From<StepPage> for StepPageResponse {
    fn from(page: StepPage) -> Self {
        Self {
            items: page.items.into_iter().map(StepResponse::from).collect(),
            total: page.total,
            page: page.request.page(),
            per_page: page.request.per_page(),
            truncated: page.truncated,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LessonStatusResponse {
    Proposed,
    Accepted,
    Retired,
}

impl From<LessonStatus> for LessonStatusResponse {
    fn from(status: LessonStatus) -> Self {
        match status {
            LessonStatus::Proposed => Self::Proposed,
            LessonStatus::Accepted => Self::Accepted,
            LessonStatus::Retired => Self::Retired,
        }
    }
}

impl From<LessonStatusResponse> for LessonStatus {
    fn from(status: LessonStatusResponse) -> Self {
        match status {
            LessonStatusResponse::Proposed => Self::Proposed,
            LessonStatusResponse::Accepted => Self::Accepted,
            LessonStatusResponse::Retired => Self::Retired,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceSourceResponse {
    File,
    ReviewComment,
    IssueComment,
    Review,
    Reaction,
    Commit,
}

impl From<EvidenceSource> for EvidenceSourceResponse {
    fn from(source: EvidenceSource) -> Self {
        match source {
            EvidenceSource::File => Self::File,
            EvidenceSource::ReviewComment => Self::ReviewComment,
            EvidenceSource::IssueComment => Self::IssueComment,
            EvidenceSource::Review => Self::Review,
            EvidenceSource::Reaction => Self::Reaction,
            EvidenceSource::Commit => Self::Commit,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceResponse {
    source: EvidenceSourceResponse,
    reference: String,
    author: Option<String>,
    excerpt: String,
}

impl From<Evidence> for EvidenceResponse {
    fn from(evidence: Evidence) -> Self {
        Self {
            source: evidence.source.into(),
            reference: evidence.reference,
            author: evidence.author,
            excerpt: evidence.excerpt,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LessonOriginResponse {
    Document,
    Feedback,
    Correction,
    Fix,
}

impl From<LessonOrigin> for LessonOriginResponse {
    fn from(origin: LessonOrigin) -> Self {
        match origin {
            LessonOrigin::Document => Self::Document,
            LessonOrigin::Feedback => Self::Feedback,
            LessonOrigin::Correction => Self::Correction,
            LessonOrigin::Fix => Self::Fix,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonRecordResponse {
    raised: u64,
    changed: u64,
    unchanged: u64,
    removed: u64,
}

impl From<LessonRecord> for LessonRecordResponse {
    fn from(record: LessonRecord) -> Self {
        Self {
            raised: record.raised,
            changed: record.changed,
            unchanged: record.unchanged,
            removed: record.removed,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommentResultsResponse {
    changed: u64,
    unchanged: u64,
    removed: u64,
}

impl From<CommentResults> for CommentResultsResponse {
    fn from(results: CommentResults) -> Self {
        Self {
            changed: results.changed,
            unchanged: results.unchanged,
            removed: results.removed,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LessonResponse {
    id: Uuid,
    repository_id: Uuid,
    status: LessonStatusResponse,
    text: String,
    path: Option<String>,
    evidence: Vec<EvidenceResponse>,
    created_at: String,
    origin: Option<LessonOriginResponse>,
    record: LessonRecordResponse,
    not_helping: bool,
}

impl From<ListedLesson> for LessonResponse {
    fn from(ListedLesson { lesson, record }: ListedLesson) -> Self {
        Self {
            id: lesson.id,
            repository_id: lesson.repository_id,
            status: lesson.status.into(),
            text: lesson.text,
            path: lesson.path,
            evidence: lesson.evidence.into_iter().map(Into::into).collect(),
            created_at: lesson.created_at.to_rfc3339(),
            origin: lesson.origin.map(Into::into),
            not_helping: record.not_helping(),
            record: record.into(),
        }
    }
}
