use sqlx::{Row, SqliteConnection};

use super::integer;
use crate::domain::provider::ProviderKind;
use crate::domain::repository::Settings;
use crate::platform::port::store::StoreError;

pub(super) async fn load(connection: &mut SqliteConnection) -> Result<Settings, StoreError> {
    let row = sqlx::query(
        "SELECT provider, model, token_budget, daily_review_limit, \
         scan_interval_minutes, auto_scan, smart_routing, model_low, model_high FROM settings WHERE id = 1",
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
        scan_interval_minutes: integer(row.try_get::<i64, _>("scan_interval_minutes")?)?,
        auto_scan: row.try_get("auto_scan")?,
        smart_routing: row.try_get("smart_routing")?,
        model_low: row.try_get("model_low")?,
        model_high: row.try_get("model_high")?,
    })
}

pub(super) async fn save(
    connection: &mut SqliteConnection,
    settings: &Settings,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO settings (id, provider, model, token_budget, daily_review_limit, \
         scan_interval_minutes, auto_scan, smart_routing, model_low, model_high) \
         VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (id) DO UPDATE SET provider = excluded.provider, model = excluded.model, \
         token_budget = excluded.token_budget, daily_review_limit = excluded.daily_review_limit, \
         scan_interval_minutes = excluded.scan_interval_minutes, auto_scan = excluded.auto_scan, \
         smart_routing = excluded.smart_routing, model_low = excluded.model_low, \
         model_high = excluded.model_high",
    )
    .bind(settings.provider.id())
    .bind(settings.model.as_str())
    .bind(integer::<_, i64>(settings.token_budget)?)
    .bind(i64::from(settings.daily_review_limit))
    .bind(i64::from(settings.scan_interval_minutes))
    .bind(settings.auto_scan)
    .bind(settings.smart_routing)
    .bind(settings.model_low.as_str())
    .bind(settings.model_high.as_str())
    .execute(connection)
    .await?;
    Ok(())
}
