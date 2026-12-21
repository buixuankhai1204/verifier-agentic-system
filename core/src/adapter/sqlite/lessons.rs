use std::collections::HashSet;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use super::{SqliteStore, connection, integer, reviews};
use crate::domain::lesson::{Evidence, EvidenceSource, Lesson, LessonStatus};
use crate::domain::pagination::{Page, PageRequest};
use crate::domain::review::Review;
use crate::platform::port::lesson_store::LessonStore;
use crate::platform::port::store::{StoreError, Tx};

#[async_trait]
impl LessonStore for SqliteStore {
    async fn insert_lesson(&self, tx: &mut Tx, lesson: &Lesson) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO lessons (id, repository_id, status, text, path, evidence, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(lesson.id)
        .bind(lesson.repository_id)
        .bind(status_name(lesson.status))
        .bind(lesson.text.as_str())
        .bind(lesson.path.as_deref())
        .bind(encode(&lesson.evidence)?)
        .bind(lesson.created_at)
        .execute(connection(tx)?)
        .await?;
        Ok(())
    }

    async fn update_lesson(&self, tx: &mut Tx, lesson: &Lesson) -> Result<(), StoreError> {
        let updated = sqlx::query("UPDATE lessons SET status = ?, text = ?, path = ? WHERE id = ?")
            .bind(status_name(lesson.status))
            .bind(lesson.text.as_str())
            .bind(lesson.path.as_deref())
            .bind(lesson.id)
            .execute(connection(tx)?)
            .await?;
        found(updated.rows_affected())
    }

    async fn delete_lesson(&self, tx: &mut Tx, id: Uuid) -> Result<(), StoreError> {
        let deleted = sqlx::query("DELETE FROM lessons WHERE id = ?")
            .bind(id)
            .execute(connection(tx)?)
            .await?;
        found(deleted.rows_affected())
    }

    async fn lesson(&self, tx: &mut Tx, id: Uuid) -> Result<Option<Lesson>, StoreError> {
        sqlx::query("SELECT * FROM lessons WHERE id = ?")
            .bind(id)
            .fetch_optional(connection(tx)?)
            .await?
            .as_ref()
            .map(read)
            .transpose()
    }

    async fn lessons(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        status: Option<LessonStatus>,
        page: PageRequest,
    ) -> Result<Page<Lesson>, StoreError> {
        let connection: &mut SqliteConnection = connection(tx)?;
        let status = status.map(status_name);
        let total: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM lessons \
             WHERE repository_id = ?1 AND (?2 IS NULL OR status = ?2)",
        )
        .bind(repository_id)
        .bind(status)
        .fetch_one(&mut *connection)
        .await?;
        let items = sqlx::query(
            "SELECT * FROM lessons WHERE repository_id = ?1 AND (?2 IS NULL OR status = ?2) \
             ORDER BY created_at DESC, id LIMIT ?3 OFFSET ?4",
        )
        .bind(repository_id)
        .bind(status)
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

    async fn posted_reviews(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        page: PageRequest,
    ) -> Result<Page<Review>, StoreError> {
        const POSTED: &str = "FROM reviews WHERE repository_id = ?1 AND status = 'posted' \
             AND number NOT IN \
             (SELECT number FROM reviews WHERE repository_id = ?1 AND status = 'posting')";
        let connection: &mut SqliteConnection = connection(tx)?;
        let total: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) {POSTED}")))
                .bind(repository_id)
                .fetch_one(&mut *connection)
                .await?;
        let items = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT * {POSTED} ORDER BY created_at DESC, id LIMIT ?2 OFFSET ?3"
        )))
        .bind(repository_id)
        .bind(i64::from(page.per_page()))
        .bind(integer::<_, i64>(page.offset())?)
        .fetch_all(connection)
        .await?
        .iter()
        .map(reviews::read)
        .collect::<Result<_, _>>()?;
        Ok(Page {
            items,
            total: integer(total)?,
            request: page,
        })
    }

    async fn learned_feedback(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        keys: &[String],
    ) -> Result<HashSet<String>, StoreError> {
        let found: Vec<String> = sqlx::query_scalar(
            "SELECT key FROM learned_feedback \
             WHERE repository_id = ? AND key IN (SELECT value FROM json_each(?))",
        )
        .bind(repository_id)
        .bind(serde_json::json!(keys).to_string())
        .fetch_all(connection(tx)?)
        .await?;
        Ok(found.into_iter().collect())
    }

    async fn record_feedback(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        key: &str,
    ) -> Result<bool, StoreError> {
        let inserted = sqlx::query(
            "INSERT INTO learned_feedback (repository_id, key) VALUES (?, ?) \
             ON CONFLICT DO NOTHING",
        )
        .bind(repository_id)
        .bind(key)
        .execute(connection(tx)?)
        .await?;
        Ok(inserted.rows_affected() == 1)
    }

    async fn move_feedback_mark(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        mark: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "UPDATE repositories SET feedback_mark = ?1 \
             WHERE id = ?2 AND (feedback_mark IS NULL OR feedback_mark < ?1)",
        )
        .bind(mark)
        .bind(repository_id)
        .execute(connection(tx)?)
        .await?;
        Ok(())
    }
}

fn found(rows: u64) -> Result<(), StoreError> {
    if rows == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct StoredEvidence {
    source: String,
    reference: String,
    author: Option<String>,
    excerpt: String,
}

fn encode(evidence: &[Evidence]) -> Result<String, StoreError> {
    let stored: Vec<StoredEvidence> = evidence
        .iter()
        .map(|evidence| StoredEvidence {
            source: source_name(evidence.source).to_owned(),
            reference: evidence.reference.clone(),
            author: evidence.author.clone(),
            excerpt: evidence.excerpt.clone(),
        })
        .collect();
    serde_json::to_string(&stored).map_err(|error| StoreError::Failed(error.to_string()))
}

fn read(row: &SqliteRow) -> Result<Lesson, StoreError> {
    let evidence: String = row.try_get("evidence")?;
    let stored: Vec<StoredEvidence> =
        serde_json::from_str(&evidence).map_err(|error| StoreError::Failed(error.to_string()))?;
    Ok(Lesson {
        id: row.try_get("id")?,
        repository_id: row.try_get("repository_id")?,
        status: status(row.try_get("status")?)?,
        text: row.try_get("text")?,
        path: row.try_get("path")?,
        evidence: stored
            .into_iter()
            .map(|stored| {
                Ok(Evidence {
                    source: source(&stored.source)?,
                    reference: stored.reference,
                    author: stored.author,
                    excerpt: stored.excerpt,
                })
            })
            .collect::<Result<_, StoreError>>()?,
        created_at: row.try_get("created_at")?,
    })
}

fn status_name(status: LessonStatus) -> &'static str {
    match status {
        LessonStatus::Proposed => "proposed",
        LessonStatus::Accepted => "accepted",
        LessonStatus::Retired => "retired",
    }
}

fn status(name: &str) -> Result<LessonStatus, StoreError> {
    match name {
        "proposed" => Ok(LessonStatus::Proposed),
        "accepted" => Ok(LessonStatus::Accepted),
        "retired" => Ok(LessonStatus::Retired),
        other => Err(StoreError::Failed(format!("unknown lesson status {other}"))),
    }
}

fn source_name(source: EvidenceSource) -> &'static str {
    match source {
        EvidenceSource::File => "file",
        EvidenceSource::ReviewComment => "review_comment",
        EvidenceSource::IssueComment => "issue_comment",
        EvidenceSource::Review => "review",
        EvidenceSource::Reaction => "reaction",
        EvidenceSource::Commit => "commit",
    }
}

fn source(name: &str) -> Result<EvidenceSource, StoreError> {
    match name {
        "file" => Ok(EvidenceSource::File),
        "review_comment" => Ok(EvidenceSource::ReviewComment),
        "issue_comment" => Ok(EvidenceSource::IssueComment),
        "review" => Ok(EvidenceSource::Review),
        "reaction" => Ok(EvidenceSource::Reaction),
        "commit" => Ok(EvidenceSource::Commit),
        other => Err(StoreError::Failed(format!(
            "unknown evidence source {other}"
        ))),
    }
}
