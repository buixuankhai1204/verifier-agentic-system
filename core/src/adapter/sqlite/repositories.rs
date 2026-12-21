use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use super::integer;
use crate::domain::pagination::{Page, PageRequest};
use crate::domain::repository::Repository;
use crate::platform::port::store::StoreError;

pub(super) async fn insert(
    connection: &mut SqliteConnection,
    repository: &Repository,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO repositories (id, owner, name, branch_pattern, auto_post, feedback_mark) \
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(repository.id)
    .bind(repository.owner.as_str())
    .bind(repository.name.as_str())
    .bind(repository.branch_pattern.as_str())
    .bind(repository.auto_post)
    .bind(repository.feedback_mark)
    .execute(connection)
    .await?;
    Ok(())
}

pub(super) async fn update(
    connection: &mut SqliteConnection,
    repository: &Repository,
) -> Result<(), StoreError> {
    let updated = sqlx::query(
        "UPDATE repositories SET branch_pattern = ?, auto_post = ?, feedback_mark = ? \
         WHERE id = ?",
    )
    .bind(repository.branch_pattern.as_str())
    .bind(repository.auto_post)
    .bind(repository.feedback_mark)
    .bind(repository.id)
    .execute(connection)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

pub(super) async fn find(
    connection: &mut SqliteConnection,
    id: Uuid,
) -> Result<Option<Repository>, StoreError> {
    sqlx::query(
        "SELECT id, owner, name, branch_pattern, auto_post, feedback_mark FROM repositories \
         WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(connection)
    .await?
    .as_ref()
    .map(read)
    .transpose()
}

pub(super) async fn list(
    connection: &mut SqliteConnection,
    page: PageRequest,
) -> Result<Page<Repository>, StoreError> {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM repositories")
        .fetch_one(&mut *connection)
        .await?;
    let items = sqlx::query(
        "SELECT id, owner, name, branch_pattern, auto_post, feedback_mark FROM repositories \
         ORDER BY owner, name LIMIT ? OFFSET ?",
    )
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

fn read(row: &SqliteRow) -> Result<Repository, StoreError> {
    Ok(Repository {
        id: row.try_get("id")?,
        owner: row.try_get("owner")?,
        name: row.try_get("name")?,
        branch_pattern: row.try_get("branch_pattern")?,
        auto_post: row.try_get("auto_post")?,
        feedback_mark: row.try_get("feedback_mark")?,
    })
}
