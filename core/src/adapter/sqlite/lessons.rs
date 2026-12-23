use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use super::{SqliteStore, connection, integer, reviews};
use crate::domain::bug_fix::FixAttempt;
use crate::domain::lesson::{
    CommentResults, Evidence, EvidenceSource, Lesson, LessonOrigin, LessonRecord, LessonStatus,
};
use crate::domain::pagination::{Page, PageRequest};
use crate::domain::review::Review;
use crate::platform::port::lesson_store::{Correction, CorrectionKind, LessonStore};
use crate::platform::port::store::{StoreError, Tx};

const SETTLED_COMMENTS: u32 = 50;

#[async_trait]
impl LessonStore for SqliteStore {
    async fn insert_lesson(&self, tx: &mut Tx, lesson: &Lesson) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO lessons \
             (id, repository_id, status, text, path, evidence, origin, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(lesson.id)
        .bind(lesson.repository_id)
        .bind(status_name(lesson.status))
        .bind(lesson.text.as_str())
        .bind(lesson.path.as_deref())
        .bind(encode(&lesson.evidence)?)
        .bind(lesson.origin.map(origin_name))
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

    async fn lesson_records(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
    ) -> Result<HashMap<Uuid, LessonRecord>, StoreError> {
        sqlx::query(
            "SELECT lesson_id, COUNT(*) AS raised, \
             COUNT(*) FILTER (WHERE outcome = 'changed') AS changed, \
             COUNT(*) FILTER (WHERE outcome = 'unchanged') AS unchanged, \
             SUM(removed) AS removed FROM ( \
             SELECT findings.lesson_id, findings.outcome, 0 AS removed FROM findings \
             JOIN reviews ON reviews.id = findings.review_id \
             WHERE reviews.repository_id = ?1 AND reviews.status = 'posted' \
             AND findings.verdict = 'confirmed' \
             UNION ALL \
             SELECT lesson_id, NULL, 1 FROM dismissed_findings WHERE repository_id = ?1) \
             WHERE lesson_id IS NOT NULL GROUP BY lesson_id",
        )
        .bind(repository_id)
        .fetch_all(connection(tx)?)
        .await?
        .iter()
        .map(|row| {
            let record = LessonRecord {
                raised: count(row, "raised")?,
                changed: count(row, "changed")?,
                unchanged: count(row, "unchanged")?,
                removed: count(row, "removed")?,
            };
            Ok((row.try_get("lesson_id")?, record))
        })
        .collect()
    }

    async fn comment_results(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
    ) -> Result<CommentResults, StoreError> {
        let row = sqlx::query(
            "SELECT COUNT(*) FILTER (WHERE result = 'changed') AS changed, \
             COUNT(*) FILTER (WHERE result = 'unchanged') AS unchanged, \
             COUNT(*) FILTER (WHERE result = 'removed') AS removed FROM ( \
             SELECT findings.outcome AS result, findings.outcome_at AS settled_at, findings.id \
             FROM findings JOIN reviews ON reviews.id = findings.review_id \
             WHERE reviews.repository_id = ?1 AND findings.outcome IS NOT NULL \
             UNION ALL \
             SELECT 'removed', dismissed_at, id FROM dismissed_findings \
             WHERE repository_id = ?1 \
             ORDER BY settled_at DESC, id DESC LIMIT ?2)",
        )
        .bind(repository_id)
        .bind(SETTLED_COMMENTS)
        .fetch_one(connection(tx)?)
        .await?;
        Ok(CommentResults {
            changed: count(&row, "changed")?,
            unchanged: count(&row, "unchanged")?,
            removed: count(&row, "removed")?,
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

    async fn corrections(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        page: PageRequest,
    ) -> Result<Page<Correction>, StoreError> {
        const CORRECTIONS: &str = "WITH corrections AS (\
             SELECT dismissed.id, TRUE AS removed, reviews.number, dismissed.path, \
             dismissed.body, dismissed.original_body, dismissed.dismissed_at AS corrected_at \
             FROM dismissed_findings AS dismissed \
             JOIN reviews ON reviews.id = dismissed.review_id \
             WHERE dismissed.repository_id = ?1 \
             UNION ALL \
             SELECT findings.id, FALSE, reviews.number, findings.path, \
             findings.body, findings.original_body, reviews.created_at \
             FROM findings JOIN reviews ON reviews.id = findings.review_id \
             WHERE reviews.repository_id = ?1 AND reviews.status = 'posted' \
             AND findings.original_body <> findings.body)";
        let connection: &mut SqliteConnection = connection(tx)?;
        let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "{CORRECTIONS} SELECT COUNT(*) FROM corrections"
        )))
        .bind(repository_id)
        .fetch_one(&mut *connection)
        .await?;
        let items = sqlx::query(sqlx::AssertSqlSafe(format!(
            "{CORRECTIONS} SELECT * FROM corrections ORDER BY corrected_at, id LIMIT ?2 OFFSET ?3"
        )))
        .bind(repository_id)
        .bind(i64::from(page.per_page()))
        .bind(integer::<_, i64>(page.offset())?)
        .fetch_all(connection)
        .await?
        .iter()
        .map(correction)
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

    async fn fix_attempts(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        numbers: &[u64],
    ) -> Result<Vec<FixAttempt>, StoreError> {
        sqlx::query(
            "SELECT number, attempts, attempted_at FROM fix_attempts \
             WHERE repository_id = ? AND number IN (SELECT value FROM json_each(?))",
        )
        .bind(repository_id)
        .bind(serde_json::json!(numbers).to_string())
        .fetch_all(connection(tx)?)
        .await?
        .iter()
        .map(fix_attempt)
        .collect()
    }

    async fn record_fix_attempt(
        &self,
        tx: &mut Tx,
        repository_id: Uuid,
        number: u64,
        failures: u32,
        at: DateTime<Utc>,
    ) -> Result<(), StoreError> {
        sqlx::query(
            "INSERT INTO fix_attempts (repository_id, number, attempts, attempted_at) \
             VALUES (?, ?, ?, ?) ON CONFLICT (repository_id, number) DO UPDATE SET \
             attempts = attempts + excluded.attempts, attempted_at = excluded.attempted_at",
        )
        .bind(repository_id)
        .bind(integer::<_, i64>(number)?)
        .bind(i64::from(failures))
        .bind(at)
        .execute(connection(tx)?)
        .await?;
        Ok(())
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

fn count(row: &SqliteRow, column: &str) -> Result<u64, StoreError> {
    integer(row.try_get::<i64, _>(column)?)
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
        origin: row
            .try_get::<Option<String>, _>("origin")?
            .and_then(|name| origin(&name)),
        created_at: row.try_get("created_at")?,
    })
}

fn correction(row: &SqliteRow) -> Result<Correction, StoreError> {
    Ok(Correction {
        finding_id: row.try_get("id")?,
        kind: if row.try_get("removed")? {
            CorrectionKind::Removed
        } else {
            CorrectionKind::Edited
        },
        number: integer(row.try_get::<i64, _>("number")?)?,
        path: row.try_get("path")?,
        body: row.try_get("body")?,
        original_body: row.try_get("original_body")?,
    })
}

fn fix_attempt(row: &SqliteRow) -> Result<FixAttempt, StoreError> {
    Ok(FixAttempt {
        number: integer(row.try_get::<i64, _>("number")?)?,
        attempts: integer(row.try_get::<i64, _>("attempts")?)?,
        attempted_at: row.try_get("attempted_at")?,
    })
}

fn origin_name(origin: LessonOrigin) -> &'static str {
    match origin {
        LessonOrigin::Document => "document",
        LessonOrigin::Feedback => "feedback",
        LessonOrigin::Correction => "correction",
        LessonOrigin::Fix => "fix",
    }
}

fn origin(name: &str) -> Option<LessonOrigin> {
    match name {
        "document" => Some(LessonOrigin::Document),
        "feedback" => Some(LessonOrigin::Feedback),
        "correction" => Some(LessonOrigin::Correction),
        "fix" => Some(LessonOrigin::Fix),
        _ => None,
    }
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
