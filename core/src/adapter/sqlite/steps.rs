use async_trait::async_trait;
use sqlx::Row;
use sqlx::sqlite::SqliteRow;
use uuid::Uuid;

use super::{SqliteStore, connection, integer};
use crate::domain::pagination::PageRequest;
use crate::domain::review_step::{MAX_STEPS_PER_REVIEW, NewStep, ReviewStep, StepInsert, StepPage};
use crate::platform::port::step_log::StepLog;
use crate::platform::port::store::{StoreError, Tx};

#[async_trait]
impl StepLog for SqliteStore {
    async fn insert_step(&self, tx: &mut Tx, step: &NewStep) -> Result<StepInsert, StoreError> {
        let connection = connection(tx)?;
        let stored: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM review_steps WHERE review_id = ?1")
                .bind(step.review_id)
                .fetch_one(&mut *connection)
                .await?;
        let position: u32 = integer(stored + 1)?;
        if position > MAX_STEPS_PER_REVIEW {
            sqlx::query("INSERT OR IGNORE INTO review_steps_dropped (review_id) VALUES (?1)")
                .bind(step.review_id)
                .execute(connection)
                .await?;
            return Ok(StepInsert::Dropped);
        }
        sqlx::query(
            "INSERT INTO review_steps (id, review_id, position, tool, target, outcome) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )
        .bind(step.id)
        .bind(step.review_id)
        .bind(i64::from(position))
        .bind(&step.tool)
        .bind(&step.target)
        .bind(&step.outcome)
        .execute(connection)
        .await?;
        Ok(StepInsert::Stored { position })
    }

    async fn steps(
        &self,
        tx: &mut Tx,
        review_id: Uuid,
        page: PageRequest,
    ) -> Result<StepPage, StoreError> {
        let connection = connection(tx)?;
        let total: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM review_steps WHERE review_id = ?1")
                .bind(review_id)
                .fetch_one(&mut *connection)
                .await?;
        let dropped: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM review_steps_dropped WHERE review_id = ?1")
                .bind(review_id)
                .fetch_one(&mut *connection)
                .await?;
        let items = sqlx::query(
            "SELECT * FROM review_steps WHERE review_id = ?1 \
             ORDER BY position LIMIT ?2 OFFSET ?3",
        )
        .bind(review_id)
        .bind(i64::from(page.per_page()))
        .bind(integer::<_, i64>(page.offset())?)
        .fetch_all(connection)
        .await?
        .iter()
        .map(read)
        .collect::<Result<_, _>>()?;
        Ok(StepPage {
            items,
            total: integer(total)?,
            request: page,
            truncated: dropped > 0,
        })
    }

    async fn delete_steps(&self, tx: &mut Tx, review_id: Uuid) -> Result<(), StoreError> {
        let connection = connection(tx)?;
        sqlx::query("DELETE FROM review_steps WHERE review_id = ?1")
            .bind(review_id)
            .execute(&mut *connection)
            .await?;
        sqlx::query("DELETE FROM review_steps_dropped WHERE review_id = ?1")
            .bind(review_id)
            .execute(connection)
            .await?;
        Ok(())
    }
}

fn read(row: &SqliteRow) -> Result<ReviewStep, StoreError> {
    Ok(ReviewStep {
        id: row.try_get("id")?,
        review_id: row.try_get("review_id")?,
        position: integer(row.try_get::<i64, _>("position")?)?,
        tool: row.try_get("tool")?,
        target: row.try_get("target")?,
        outcome: row.try_get("outcome")?,
    })
}
