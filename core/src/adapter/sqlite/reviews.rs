use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, SqliteConnection};
use uuid::Uuid;

use super::integer;
use crate::domain::complexity::Complexity;
use crate::domain::pagination::{Page, PageRequest};
use crate::domain::provider::ProviderKind;
use crate::domain::review::{
    Coverage, GithubIds, NewReview, Review, ReviewState, ReviewStatus, TokenUsage,
};
use crate::platform::port::store::StoreError;

#[derive(Serialize, Deserialize)]
#[serde(remote = "Coverage")]
struct CoverageColumn {
    #[serde(default)]
    files_read: Vec<String>,
    #[serde(default)]
    files_skipped: Vec<String>,
    #[serde(default)]
    related_skipped: Vec<String>,
    #[serde(default)]
    checks_applied: Vec<String>,
    #[serde(default)]
    notes: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredCoverage(#[serde(with = "CoverageColumn")] Coverage);

pub(super) async fn insert(
    connection: &mut SqliteConnection,
    review: &NewReview,
) -> Result<bool, StoreError> {
    let inserted = sqlx::query(
        "INSERT INTO reviews (id, repository_id, number, title, head_sha, created_at, status, \
         attempts, summary, coverage, input_tokens, output_tokens, served_models) \
         VALUES (?, ?, ?, ?, ?, ?, ?, 0, '', '{}', 0, 0, '[]') \
         ON CONFLICT (repository_id, number, head_sha) DO NOTHING",
    )
    .bind(review.id)
    .bind(review.repository_id)
    .bind(integer::<_, i64>(review.number)?)
    .bind(review.title.as_str())
    .bind(review.head_sha.as_str())
    .bind(review.created_at)
    .bind(status_name(ReviewStatus::Queued))
    .execute(connection)
    .await?;
    Ok(inserted.rows_affected() == 1)
}

pub(super) async fn update(
    connection: &mut SqliteConnection,
    review: &Review,
) -> Result<(), StoreError> {
    let state = review.state();
    let comment_ids = state
        .github
        .as_ref()
        .map(|github| encode(&github.comment_ids))
        .transpose()?;
    let review_id = state
        .github
        .as_ref()
        .map(|github| integer::<_, i64>(github.review_id))
        .transpose()?;
    let updated = sqlx::query(
        "UPDATE reviews SET status = ?, attempts = ?, reason = ?, summary = ?, coverage = ?, \
         input_tokens = ?, output_tokens = ?, served_models = ?, github_review_id = ?, \
         github_comment_ids = ?, complexity = ?, routed_model = ?, routed_provider = ? WHERE id = ?",
    )
    .bind(status_name(state.status))
    .bind(state.attempts)
    .bind(state.reason.as_deref())
    .bind(state.summary.as_str())
    .bind(encode(&StoredCoverage(state.coverage.clone()))?)
    .bind(integer::<_, i64>(state.usage.input_tokens)?)
    .bind(integer::<_, i64>(state.usage.output_tokens)?)
    .bind(encode(&state.served_models)?)
    .bind(review_id)
    .bind(comment_ids)
    .bind(state.complexity.map(Complexity::id))
    .bind(state.routed_model.as_deref())
    .bind(state.routed_provider.map(ProviderKind::id))
    .bind(state.id)
    .execute(connection)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

pub(super) async fn claim_queued(
    connection: &mut SqliteConnection,
    skipping: &[Uuid],
) -> Result<Option<Review>, StoreError> {
    let mut query = QueryBuilder::new("SELECT * FROM reviews WHERE status = ");
    query.push_bind(status_name(ReviewStatus::Queued));
    for id in skipping {
        query.push(" AND id != ").push_bind(*id);
    }
    query.push(" ORDER BY created_at, id LIMIT 1");
    let oldest = query.build().fetch_optional(&mut *connection).await?;
    let Some(mut review) = oldest.as_ref().map(read).transpose()? else {
        return Ok(None);
    };
    review
        .start()
        .map_err(|error| StoreError::Failed(error.to_string()))?;
    update(connection, &review).await?;
    Ok(Some(review))
}

pub(super) async fn find(
    connection: &mut SqliteConnection,
    id: Uuid,
) -> Result<Option<Review>, StoreError> {
    sqlx::query("SELECT * FROM reviews WHERE id = ?")
        .bind(id)
        .fetch_optional(connection)
        .await?
        .as_ref()
        .map(read)
        .transpose()
}

pub(super) async fn created_since(
    connection: &mut SqliteConnection,
    repository_id: Uuid,
    since: DateTime<Utc>,
) -> Result<u64, StoreError> {
    let count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM reviews WHERE repository_id = ? AND created_at >= ?",
    )
    .bind(repository_id)
    .bind(since)
    .fetch_one(connection)
    .await?;
    integer(count)
}

pub(super) async fn list(
    connection: &mut SqliteConnection,
    page: PageRequest,
) -> Result<Page<Review>, StoreError> {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM reviews")
        .fetch_one(&mut *connection)
        .await?;
    let items = sqlx::query("SELECT * FROM reviews ORDER BY created_at DESC, id LIMIT ? OFFSET ?")
        .bind(i64::from(page.per_page()))
        .bind(integer::<_, i64>(page.offset())?)
        .fetch_all(connection)
        .await?
        .iter()
        .map(read)
        .collect::<Result<_, _>>()?;
    Ok(Page {
        items,
        total: integer(total)?,
        request: page,
    })
}

pub(super) async fn list_with_status(
    connection: &mut SqliteConnection,
    status: ReviewStatus,
    page: PageRequest,
) -> Result<Page<Review>, StoreError> {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM reviews WHERE status = ?")
        .bind(status_name(status))
        .fetch_one(&mut *connection)
        .await?;
    let items = sqlx::query(
        "SELECT * FROM reviews WHERE status = ? ORDER BY created_at DESC, id LIMIT ? OFFSET ?",
    )
    .bind(status_name(status))
    .bind(i64::from(page.per_page()))
    .bind(integer::<_, i64>(page.offset())?)
    .fetch_all(connection)
    .await?
    .iter()
    .map(read)
    .collect::<Result<_, _>>()?;
    Ok(Page {
        items,
        total: integer(total)?,
        request: page,
    })
}

pub(super) async fn unsettled_posted(
    connection: &mut SqliteConnection,
    repository_id: Uuid,
    limit: u32,
) -> Result<Vec<Review>, StoreError> {
    sqlx::query(
        "SELECT * FROM reviews WHERE repository_id = ? AND status = ? \
         AND outcome_settled_at IS NULL ORDER BY outcome_checked_at, created_at, id LIMIT ?",
    )
    .bind(repository_id)
    .bind(status_name(ReviewStatus::Posted))
    .bind(limit)
    .fetch_all(connection)
    .await?
    .iter()
    .map(read)
    .collect()
}

pub(super) async fn mark_outcome_checked(
    connection: &mut SqliteConnection,
    id: Uuid,
    at: DateTime<Utc>,
) -> Result<(), StoreError> {
    sqlx::query("UPDATE reviews SET outcome_checked_at = ? WHERE id = ?")
        .bind(at)
        .bind(id)
        .execute(connection)
        .await?;
    Ok(())
}

pub(super) async fn settle_outcomes(
    connection: &mut SqliteConnection,
    id: Uuid,
    at: DateTime<Utc>,
) -> Result<(), StoreError> {
    sqlx::query("UPDATE reviews SET outcome_settled_at = ? WHERE id = ?")
        .bind(at)
        .bind(id)
        .execute(connection)
        .await?;
    Ok(())
}

pub(super) fn read(row: &SqliteRow) -> Result<Review, StoreError> {
    let coverage: String = row.try_get("coverage")?;
    let served_models: String = row.try_get("served_models")?;
    let github = match row.try_get::<Option<i64>, _>("github_review_id")? {
        Some(review_id) => Some(GithubIds {
            review_id: integer(review_id)?,
            comment_ids: decode(&row.try_get::<String, _>("github_comment_ids")?)?,
        }),
        None => None,
    };
    let complexity = row
        .try_get::<Option<String>, _>("complexity")?
        .map(|id| {
            Complexity::parse(&id)
                .ok_or_else(|| StoreError::Failed(format!("unknown complexity {id:?}")))
        })
        .transpose()?;
    let routed_provider = row
        .try_get::<Option<String>, _>("routed_provider")?
        .map(|id| {
            ProviderKind::parse(&id)
                .ok_or_else(|| StoreError::Failed(format!("unknown provider {id:?}")))
        })
        .transpose()?;
    Ok(Review::restore(ReviewState {
        id: row.try_get("id")?,
        repository_id: row.try_get("repository_id")?,
        number: integer(row.try_get::<i64, _>("number")?)?,
        title: row.try_get("title")?,
        head_sha: row.try_get("head_sha")?,
        created_at: row.try_get("created_at")?,
        status: status(row.try_get("status")?)?,
        attempts: row.try_get("attempts")?,
        reason: row.try_get("reason")?,
        summary: row.try_get("summary")?,
        coverage: decode::<StoredCoverage>(&coverage)?.0,
        usage: TokenUsage {
            input_tokens: integer(row.try_get::<i64, _>("input_tokens")?)?,
            output_tokens: integer(row.try_get::<i64, _>("output_tokens")?)?,
        },
        served_models: decode(&served_models)?,
        github,
        complexity,
        routed_model: row.try_get("routed_model")?,
        routed_provider,
    }))
}

fn encode<T: Serialize>(value: &T) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|error| StoreError::Failed(error.to_string()))
}

fn decode<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T, StoreError> {
    serde_json::from_str(text).map_err(|error| StoreError::Failed(error.to_string()))
}

fn status_name(status: ReviewStatus) -> &'static str {
    match status {
        ReviewStatus::Queued => "queued",
        ReviewStatus::Running => "running",
        ReviewStatus::Draft => "draft",
        ReviewStatus::Posting => "posting",
        ReviewStatus::Posted => "posted",
        ReviewStatus::Stale => "stale",
        ReviewStatus::Failed => "failed",
    }
}

fn status(name: &str) -> Result<ReviewStatus, StoreError> {
    match name {
        "queued" => Ok(ReviewStatus::Queued),
        "running" => Ok(ReviewStatus::Running),
        "draft" => Ok(ReviewStatus::Draft),
        "posting" => Ok(ReviewStatus::Posting),
        "posted" => Ok(ReviewStatus::Posted),
        "stale" => Ok(ReviewStatus::Stale),
        "failed" => Ok(ReviewStatus::Failed),
        other => Err(StoreError::Failed(format!("unknown review status {other}"))),
    }
}
