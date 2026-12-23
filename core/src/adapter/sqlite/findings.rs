use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqliteConnection};
use uuid::Uuid;

use super::integer;
use crate::domain::finding::{
    DiffSide, Finding, Location, Placement, Severity, TrailRole, TrailStep, Verdict,
};
use crate::domain::pagination::{Page, PageRequest};
use crate::platform::port::store::{CommentOutcome, StoreError};

#[derive(Serialize, Deserialize)]
struct StoredStep {
    role: String,
    path: String,
    line: u32,
    side: String,
    checked: bool,
}

pub(super) async fn insert(
    connection: &mut SqliteConnection,
    findings: &[Finding],
) -> Result<(), StoreError> {
    for finding in findings {
        let (verdict, rejection_reason) = match &finding.verdict {
            Verdict::Confirmed => ("confirmed", None),
            Verdict::Rejected { reason } => ("rejected", Some(reason.as_str())),
        };
        let location = finding.location.as_ref();
        sqlx::query(
            "INSERT INTO findings (id, review_id, severity, verdict, rejection_reason, path, \
             line, side, placement, scenario, body, trail, lesson_id) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(finding.id)
        .bind(finding.review_id)
        .bind(severity_name(finding.severity))
        .bind(verdict)
        .bind(rejection_reason)
        .bind(location.map(|found| found.path.as_str()))
        .bind(location.map(|found| found.line))
        .bind(location.map(|found| side_name(found.side)))
        .bind(placement_name(finding.placement))
        .bind(finding.scenario.as_deref())
        .bind(finding.body.as_str())
        .bind(stored_trail(&finding.trail)?)
        .bind(finding.lesson_id)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

pub(super) async fn list(
    connection: &mut SqliteConnection,
    review_id: Uuid,
    page: PageRequest,
) -> Result<Page<Finding>, StoreError> {
    let total: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM findings WHERE review_id = ?")
        .bind(review_id)
        .fetch_one(&mut *connection)
        .await?;
    let items =
        sqlx::query("SELECT * FROM findings WHERE review_id = ? ORDER BY rowid LIMIT ? OFFSET ?")
            .bind(review_id)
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

pub(super) async fn find(
    connection: &mut SqliteConnection,
    id: Uuid,
) -> Result<Option<Finding>, StoreError> {
    sqlx::query("SELECT * FROM findings WHERE id = ?")
        .bind(id)
        .fetch_optional(connection)
        .await?
        .as_ref()
        .map(read)
        .transpose()
}

pub(super) async fn update_body(
    connection: &mut SqliteConnection,
    id: Uuid,
    body: &str,
) -> Result<(), StoreError> {
    let updated = sqlx::query(
        "UPDATE findings SET original_body = COALESCE(original_body, CASE WHEN body <> ?1 THEN body END), \
         body = ?1 WHERE id = ?2",
    )
    .bind(body)
    .bind(id)
    .execute(connection)
    .await?;
    changed(updated.rows_affected())
}

pub(super) async fn dismiss(
    connection: &mut SqliteConnection,
    id: Uuid,
    at: DateTime<Utc>,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO dismissed_findings (id, repository_id, review_id, severity, path, line, \
         body, original_body, lesson_id, dismissed_at) \
         SELECT findings.id, reviews.repository_id, findings.review_id, findings.severity, \
         findings.path, findings.line, findings.body, findings.original_body, \
         findings.lesson_id, ?2 FROM findings JOIN reviews ON reviews.id = findings.review_id \
         WHERE findings.id = ?1",
    )
    .bind(id)
    .bind(at)
    .execute(&mut *connection)
    .await?;
    let deleted = sqlx::query("DELETE FROM findings WHERE id = ?")
        .bind(id)
        .execute(connection)
        .await?;
    changed(deleted.rows_affected())
}

pub(super) async fn record_outcome(
    connection: &mut SqliteConnection,
    id: Uuid,
    outcome: CommentOutcome,
    at: DateTime<Utc>,
) -> Result<(), StoreError> {
    let outcome = match outcome {
        CommentOutcome::Changed => "changed",
        CommentOutcome::Unchanged => "unchanged",
    };
    sqlx::query("UPDATE findings SET outcome = ?, outcome_at = ? WHERE id = ? AND outcome IS NULL")
        .bind(outcome)
        .bind(at)
        .bind(id)
        .execute(connection)
        .await?;
    Ok(())
}

fn changed(rows: u64) -> Result<(), StoreError> {
    if rows == 0 {
        return Err(StoreError::NotFound);
    }
    Ok(())
}

fn read(row: &SqliteRow) -> Result<Finding, StoreError> {
    let verdict = match row.try_get("verdict")? {
        "confirmed" => Verdict::Confirmed,
        "rejected" => Verdict::Rejected {
            reason: row.try_get("rejection_reason")?,
        },
        other => return Err(unknown("verdict", other)),
    };
    let location = match row.try_get::<Option<String>, _>("path")? {
        Some(path) => Some(Location {
            path,
            line: row.try_get("line")?,
            side: side(row.try_get("side")?)?,
        }),
        None => None,
    };
    Ok(Finding {
        id: row.try_get("id")?,
        review_id: row.try_get("review_id")?,
        severity: severity(row.try_get("severity")?)?,
        verdict,
        location,
        placement: placement(row.try_get("placement")?)?,
        scenario: row.try_get("scenario")?,
        body: row.try_get("body")?,
        trail: trail(row.try_get("trail")?)?,
        lesson_id: row.try_get("lesson_id")?,
    })
}

fn stored_trail(trail: &[TrailStep]) -> Result<String, StoreError> {
    let steps: Vec<StoredStep> = trail
        .iter()
        .map(|step| StoredStep {
            role: role_name(step.role).to_owned(),
            path: step.path.clone(),
            line: step.line,
            side: side_name(step.side).to_owned(),
            checked: step.checked,
        })
        .collect();
    serde_json::to_string(&steps).map_err(|error| StoreError::Failed(error.to_string()))
}

fn trail(stored: Option<String>) -> Result<Vec<TrailStep>, StoreError> {
    let Some(stored) = stored else {
        return Ok(Vec::new());
    };
    let steps: Vec<StoredStep> = serde_json::from_str(&stored)
        .map_err(|_| StoreError::Failed("unreadable finding trail".to_owned()))?;
    steps
        .into_iter()
        .map(|step| {
            Ok(TrailStep {
                role: role(&step.role)?,
                path: step.path,
                line: step.line,
                side: side(&step.side)?,
                checked: step.checked,
            })
        })
        .collect()
}

fn role_name(role: TrailRole) -> &'static str {
    match role {
        TrailRole::Cause => "cause",
        TrailRole::Through => "through",
        TrailRole::Breaks => "breaks",
        TrailRole::Fix => "fix",
    }
}

fn role(name: &str) -> Result<TrailRole, StoreError> {
    match name {
        "cause" => Ok(TrailRole::Cause),
        "through" => Ok(TrailRole::Through),
        "breaks" => Ok(TrailRole::Breaks),
        "fix" => Ok(TrailRole::Fix),
        other => Err(unknown("trail role", other)),
    }
}

fn severity_name(severity: Severity) -> &'static str {
    match severity {
        Severity::Blocker => "blocker",
        Severity::ShouldFix => "should_fix",
        Severity::Nit => "nit",
        Severity::Question => "question",
    }
}

fn severity(name: &str) -> Result<Severity, StoreError> {
    match name {
        "blocker" => Ok(Severity::Blocker),
        "should_fix" => Ok(Severity::ShouldFix),
        "nit" => Ok(Severity::Nit),
        "question" => Ok(Severity::Question),
        other => Err(unknown("severity", other)),
    }
}

fn side_name(side: DiffSide) -> &'static str {
    match side {
        DiffSide::Left => "left",
        DiffSide::Right => "right",
    }
}

fn side(name: &str) -> Result<DiffSide, StoreError> {
    match name {
        "left" => Ok(DiffSide::Left),
        "right" => Ok(DiffSide::Right),
        other => Err(unknown("diff side", other)),
    }
}

fn placement_name(placement: Placement) -> &'static str {
    match placement {
        Placement::Line => "line",
        Placement::Summary => "summary",
    }
}

fn placement(name: &str) -> Result<Placement, StoreError> {
    match name {
        "line" => Ok(Placement::Line),
        "summary" => Ok(Placement::Summary),
        other => Err(unknown("placement", other)),
    }
}

fn unknown(column: &str, value: &str) -> StoreError {
    StoreError::Failed(format!("unknown {column} {value}"))
}
