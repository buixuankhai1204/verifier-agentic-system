use chrono::{DateTime, Utc};
use uuid::Uuid;

use super::complexity::Complexity;
use super::provider::ProviderKind;

pub const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewStatus {
    Queued,
    Running,
    Draft,
    Posting,
    Posted,
    Stale,
    Failed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Coverage {
    pub files_read: Vec<String>,
    pub files_skipped: Vec<String>,
    pub related_skipped: Vec<String>,
    pub checks_applied: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
}

impl TokenUsage {
    fn plus(self, other: Self) -> Self {
        Self {
            input_tokens: self.input_tokens.saturating_add(other.input_tokens),
            output_tokens: self.output_tokens.saturating_add(other.output_tokens),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewReview {
    pub id: Uuid,
    pub repository_id: Uuid,
    pub number: u64,
    pub title: String,
    pub head_sha: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftContent {
    pub summary: String,
    pub coverage: Coverage,
    pub usage: TokenUsage,
    pub served_models: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubIds {
    pub review_id: u64,
    pub comment_ids: Vec<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewState {
    pub id: Uuid,
    pub repository_id: Uuid,
    pub number: u64,
    pub title: String,
    pub head_sha: String,
    pub created_at: DateTime<Utc>,
    pub status: ReviewStatus,
    pub attempts: u32,
    pub reason: Option<String>,
    pub summary: String,
    pub coverage: Coverage,
    pub usage: TokenUsage,
    pub served_models: Vec<String>,
    pub github: Option<GithubIds>,
    pub complexity: Option<Complexity>,
    pub routed_model: Option<String>,
    pub routed_provider: Option<ProviderKind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a {from:?} review cannot move to {to:?}")]
pub struct IllegalTransition {
    pub from: ReviewStatus,
    pub to: ReviewStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("only a draft can be changed")]
pub struct NotADraft;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review(ReviewState);

impl Review {
    pub fn queued(new: NewReview) -> Self {
        Self(ReviewState {
            id: new.id,
            repository_id: new.repository_id,
            number: new.number,
            title: new.title,
            head_sha: new.head_sha,
            created_at: new.created_at,
            status: ReviewStatus::Queued,
            attempts: 0,
            reason: None,
            summary: String::new(),
            coverage: Coverage::default(),
            usage: TokenUsage::default(),
            served_models: Vec::new(),
            github: None,
            complexity: None,
            routed_model: None,
            routed_provider: None,
        })
    }

    pub fn restore(state: ReviewState) -> Self {
        Self(state)
    }

    pub fn state(&self) -> &ReviewState {
        &self.0
    }

    pub fn start(&mut self) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Queued, ReviewStatus::Running)
    }

    pub fn complete(&mut self, draft: DraftContent) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Running, ReviewStatus::Draft)?;
        self.0.summary = draft.summary;
        self.0.coverage = draft.coverage;
        self.0.usage = self.0.usage.plus(draft.usage);
        self.0.served_models = draft.served_models;
        Ok(())
    }

    pub fn route(
        &mut self,
        complexity: Complexity,
        model: String,
        provider: ProviderKind,
    ) -> Result<(), IllegalTransition> {
        self.require_running()?;
        self.0.complexity = Some(complexity);
        self.0.routed_model = Some(model);
        self.0.routed_provider = Some(provider);
        Ok(())
    }

    pub fn clear_route(&mut self) -> Result<(), IllegalTransition> {
        self.require_running()?;
        self.0.complexity = None;
        self.0.routed_model = None;
        self.0.routed_provider = None;
        Ok(())
    }

    pub fn route_for(&self, provider: ProviderKind) -> Option<(Complexity, &str)> {
        match (
            &self.0.complexity,
            &self.0.routed_model,
            self.0.routed_provider,
        ) {
            (Some(complexity), Some(model), Some(routed)) if routed == provider => {
                Some((*complexity, model))
            }
            _ => None,
        }
    }

    fn require_running(&self) -> Result<(), IllegalTransition> {
        if self.0.status == ReviewStatus::Running {
            Ok(())
        } else {
            Err(IllegalTransition {
                from: self.0.status,
                to: ReviewStatus::Running,
            })
        }
    }

    pub fn requeue_after_restart(&mut self) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Running, ReviewStatus::Queued)
    }

    pub fn retry_later(
        &mut self,
        reason: String,
        usage: TokenUsage,
    ) -> Result<(), IllegalTransition> {
        let attempts = self.0.attempts.saturating_add(1);
        let next = if attempts < MAX_ATTEMPTS {
            ReviewStatus::Queued
        } else {
            ReviewStatus::Failed
        };
        self.advance(ReviewStatus::Running, next)?;
        self.0.attempts = attempts;
        self.0.reason = Some(reason);
        self.0.usage = self.0.usage.plus(usage);
        Ok(())
    }

    pub fn fail(&mut self, reason: String, usage: TokenUsage) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Running, ReviewStatus::Failed)?;
        self.0.reason = Some(reason);
        self.0.usage = self.0.usage.plus(usage);
        Ok(())
    }

    pub fn review_now(&mut self) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Failed, ReviewStatus::Queued)?;
        self.0.attempts = 0;
        self.0.usage = TokenUsage::default();
        Ok(())
    }

    pub fn revise(&mut self, summary: String) -> Result<(), NotADraft> {
        if self.0.status != ReviewStatus::Draft {
            return Err(NotADraft);
        }
        self.0.summary = summary;
        Ok(())
    }

    pub fn start_posting(&mut self) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Draft, ReviewStatus::Posting)
    }

    pub fn mark_posted(&mut self, github: GithubIds) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Posting, ReviewStatus::Posted)?;
        self.0.github = Some(github);
        Ok(())
    }

    pub fn mark_stale(&mut self) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Posting, ReviewStatus::Stale)
    }

    pub fn return_to_draft(&mut self, reason: Option<String>) -> Result<(), IllegalTransition> {
        self.advance(ReviewStatus::Posting, ReviewStatus::Draft)?;
        self.0.reason = reason;
        Ok(())
    }

    fn advance(&mut self, from: ReviewStatus, to: ReviewStatus) -> Result<(), IllegalTransition> {
        if self.0.status != from {
            return Err(IllegalTransition {
                from: self.0.status,
                to,
            });
        }
        self.0.status = to;
        self.0.reason = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::ReviewStatus::{Draft, Failed, Posted, Posting, Queued, Running, Stale};
    use super::*;

    type Change = fn(&mut Review) -> Result<(), IllegalTransition>;

    fn review_in(status: ReviewStatus) -> Review {
        let mut state = Review::queued(NewReview {
            id: Uuid::from_u128(1),
            repository_id: Uuid::from_u128(2),
            number: 7,
            title: "Add retries".to_owned(),
            head_sha: "abc123".to_owned(),
            created_at: DateTime::UNIX_EPOCH,
        })
        .0;
        state.status = status;
        Review::restore(state)
    }

    fn spent(input_tokens: u64, output_tokens: u64) -> TokenUsage {
        TokenUsage {
            input_tokens,
            output_tokens,
        }
    }

    fn draft() -> DraftContent {
        DraftContent {
            summary: "One blocker".to_owned(),
            coverage: Coverage {
                files_read: vec!["src/lib.rs".to_owned()],
                ..Coverage::default()
            },
            usage: spent(10, 5),
            served_models: vec!["claude-sonnet-5-5".to_owned()],
        }
    }

    fn github_ids() -> GithubIds {
        GithubIds {
            review_id: 11,
            comment_ids: vec![12, 13],
        }
    }

    #[test]
    fn each_change_is_accepted_from_one_status_only_and_refusals_change_nothing() {
        let changes: [(Change, ReviewStatus, ReviewStatus); 10] = [
            (|r| r.start(), Queued, Running),
            (|r| r.complete(draft()), Running, Draft),
            (|r| r.requeue_after_restart(), Running, Queued),
            (
                |r| r.retry_later("429".into(), spent(1, 1)),
                Running,
                Queued,
            ),
            (|r| r.fail("refusal".into(), spent(1, 1)), Running, Failed),
            (|r| r.review_now(), Failed, Queued),
            (|r| r.start_posting(), Draft, Posting),
            (|r| r.mark_posted(github_ids()), Posting, Posted),
            (|r| r.mark_stale(), Posting, Stale),
            (|r| r.return_to_draft(None), Posting, Draft),
        ];

        for (change, from, to) in changes {
            for status in [Queued, Running, Draft, Posting, Posted, Stale, Failed] {
                let mut review = review_in(status);

                let result = change(&mut review);

                if status == from {
                    assert_eq!((result, review.state().status), (Ok(()), to));
                } else {
                    assert_eq!(result, Err(IllegalTransition { from: status, to }));
                    assert_eq!(review, review_in(status));
                }
            }
        }
    }

    #[test]
    fn the_third_transient_failure_fails_the_review_and_review_now_starts_over() {
        let mut review = review_in(Queued);

        for (attempt, expected) in [(1, Queued), (2, Queued), (3, Failed)] {
            review.start().unwrap();
            review
                .retry_later("overloaded".into(), spent(2, 1))
                .unwrap();

            assert_eq!(
                (review.state().attempts, review.state().status),
                (attempt, expected)
            );
        }
        assert_eq!(review.state().reason.as_deref(), Some("overloaded"));
        assert_eq!(review.state().usage, spent(6, 3));

        review.review_now().unwrap();

        assert_eq!(
            (review.state().attempts, review.state().status),
            (0, Queued)
        );
        assert_eq!(review.state().reason, None);
        assert_eq!(review.state().usage, TokenUsage::default());
    }

    #[test]
    fn a_restart_does_not_count_as_an_attempt() {
        let mut review = review_in(Running);

        review.requeue_after_restart().unwrap();

        assert_eq!(review.state().attempts, 0);
    }

    #[test]
    fn a_posted_review_keeps_its_draft_content_and_github_ids() {
        let mut review = review_in(Running);

        review.complete(draft()).unwrap();
        review.start_posting().unwrap();
        review
            .return_to_draft(Some("line not in diff".into()))
            .unwrap();
        assert_eq!(review.state().reason.as_deref(), Some("line not in diff"));
        review.start_posting().unwrap();
        review.mark_posted(github_ids()).unwrap();

        let state = review.state();
        let expected = draft();
        assert_eq!(state.summary, expected.summary);
        assert_eq!(state.coverage, expected.coverage);
        assert_eq!(state.usage, expected.usage);
        assert_eq!(state.served_models, expected.served_models);
        assert_eq!(state.github, Some(github_ids()));
        assert_eq!(state.reason, None);
    }

    #[test]
    fn a_route_is_kept_for_its_provider_only_and_only_while_running() {
        let mut review = review_in(Running);

        review
            .route(Complexity::High, "big".to_owned(), ProviderKind::Gemini)
            .unwrap();

        assert_eq!(
            review.route_for(ProviderKind::Gemini),
            Some((Complexity::High, "big"))
        );
        assert_eq!(review.route_for(ProviderKind::OpenAi), None);
        review.retry_later("slow".to_owned(), spent(0, 0)).unwrap();
        assert_eq!(
            review.route_for(ProviderKind::Gemini),
            Some((Complexity::High, "big"))
        );
        assert!(
            review
                .route(Complexity::Low, "small".to_owned(), ProviderKind::Gemini)
                .is_err()
        );
        assert!(review.clear_route().is_err());
    }

    #[test]
    fn clearing_a_route_forgets_level_model_and_provider() {
        let mut review = review_in(Running);
        review
            .route(Complexity::Low, "small".to_owned(), ProviderKind::Gemini)
            .unwrap();

        review.clear_route().unwrap();

        let state = review.state();
        assert_eq!(
            (state.complexity, &state.routed_model, state.routed_provider),
            (None, &None, None)
        );
    }
}
