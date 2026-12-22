use sqlx::{Row, SqliteConnection};

use super::integer;
use crate::domain::provider::ProviderKind;
use crate::domain::repository::Settings;
use crate::platform::port::store::StoreError;

pub(super) async fn load(connection: &mut SqliteConnection) -> Result<Settings, StoreError> {
    let row = sqlx::query(
        "SELECT provider, model, token_budget, daily_review_limit FROM settings WHERE id = 1",
    )
    .fetch_optional(connection)
    .await?;
    let Some(row) = row else {
        return Ok(Settings::default());
    };
    let provider: String = row.try_get("provider")?;
    let provider = ProviderKind::parse(&provider)
        .ok_or_else(|| StoreError::Failed(format!("unknown provider {provider:?}")))?;
    Ok(Settings {
        provider,
        model: row.try_get("model")?,
        token_budget: integer(row.try_get::<i64, _>("token_budget")?)?,
        daily_review_limit: integer(row.try_get::<i64, _>("daily_review_limit")?)?,
    })
}

pub(super) async fn save(
    connection: &mut SqliteConnection,
    settings: &Settings,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO settings (id, provider, model, token_budget, daily_review_limit) VALUES (1, ?, ?, ?, ?) \
         ON CONFLICT (id) DO UPDATE SET provider = excluded.provider, model = excluded.model, \
         token_budget = excluded.token_budget, daily_review_limit = excluded.daily_review_limit",
    )
    .bind(settings.provider.id())
    .bind(settings.model.as_str())
    .bind(integer::<_, i64>(settings.token_budget)?)
    .bind(i64::from(settings.daily_review_limit))
    .execute(connection)
    .await?;
    Ok(())
}
