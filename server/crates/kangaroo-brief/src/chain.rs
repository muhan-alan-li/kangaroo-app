//! Run the three brief stages and persist the result for the dashboard.

use crate::{llm, stages, validate};
use anyhow::{Context, Result};
use chrono::{SecondsFormat, Utc};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use std::{path::Path, time::Instant};

/// Claim an available posting in one database operation. An existing successful
/// brief stays readable while its replacement is generated.
pub async fn claim(pool: &SqlitePool, posting_id: &str, rewrite: bool) -> Result<bool> {
    let result = sqlx::query(
        "INSERT INTO briefs(posting_id, status, started_at, payload_json)
         SELECT id, 'running', ?, '{}' FROM postings WHERE id = ?
         ON CONFLICT(posting_id) DO UPDATE SET
            status = CASE WHEN briefs.status = 'ok' THEN 'ok' ELSE 'running' END,
            started_at = excluded.started_at, error = NULL
         WHERE briefs.started_at IS NULL AND briefs.status != 'running'
            AND (briefs.status != 'ok' OR ?)",
    )
    .bind(now())
    .bind(posting_id)
    .bind(rewrite)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() != 0)
}

/// The helper owns brief execution. Any unfinished claim in the database at
/// startup belonged to an earlier helper.
pub async fn recover_interrupted(pool: &SqlitePool) -> Result<()> {
    sqlx::query(
        "UPDATE briefs SET
            status = CASE WHEN status = 'running' THEN 'failed' ELSE status END,
            error = CASE WHEN status = 'running' THEN ? ELSE error END,
            started_at = NULL
         WHERE started_at IS NOT NULL OR status = 'running'",
    )
    .bind("Brief generation was interrupted. Retry Brief to try again.")
    .execute(pool)
    .await?;
    Ok(())
}

/// Generate an already claimed brief. The error from description hydration is
/// recorded against the posting before any model call can be made.
pub async fn generate(
    pool: &SqlitePool,
    root: &Path,
    posting_id: &str,
    hydration: Result<(), String>,
) -> Result<bool> {
    let started = Instant::now();
    if let Err(error) = hydration {
        record_failure(pool, posting_id, "Posting description", &error, None).await?;
        return Ok(false);
    }

    let result = run_stages(pool, root, posting_id, started).await;
    match result {
        Ok(brief) => {
            save_success(pool, posting_id, brief).await?;
            Ok(true)
        }
        Err(error) => {
            record_failure(
                pool,
                posting_id,
                error.stage,
                &error.message,
                error.source.as_deref(),
            )
            .await?;
            Ok(false)
        }
    }
}

struct WrittenBrief {
    engine: String,
    payload: Value,
    raw: Value,
}

struct StageFailure {
    stage: &'static str,
    message: String,
    source: Option<String>,
}

async fn run_stages(
    pool: &SqlitePool,
    root: &Path,
    posting_id: &str,
    started: Instant,
) -> Result<WrittenBrief, StageFailure> {
    let fail = |stage, message: String| StageFailure {
        stage,
        message,
        source: None,
    };
    let row: (String, String, Option<String>, Option<String>) =
        sqlx::query_as("SELECT company, title, location, url FROM postings WHERE id = ?")
            .bind(posting_id)
            .fetch_optional(pool)
            .await
            .map_err(|_| {
                fail(
                    "Posting data",
                    "Could not read the posting from the database.".into(),
                )
            })?
            .ok_or_else(|| {
                fail(
                    "Posting data",
                    "This posting is no longer available.".into(),
                )
            })?;
    let row = json!({
        "company": row.0, "title": row.1, "location": row.2, "url": row.3
    });
    let (text, source): (String, String) = sqlx::query_as(
        "SELECT text, COALESCE(source, 'cache') FROM descriptions WHERE posting_id = ? AND trim(text) != ''",
    )
    .bind(posting_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| {
        fail(
            "Posting description",
            "Could not read the saved posting text.".into(),
        )
    })?
    .ok_or_else(|| {
        fail(
            "Posting description",
            "Posting text is unavailable. Retry Brief to check again.".into(),
        )
    })?;
    let stage_error = |stage, error: anyhow::Error| StageFailure {
        stage,
        message: format!("{error:#}"),
        source: Some(source.clone()),
    };

    let profile = kangaroo_core::profile::load_profile(root).ok().flatten();
    let resume = kangaroo_core::profile::resume_text(root, profile.as_ref());
    let connection = llm::connection(pool)
        .await
        .map_err(|error| stage_error("Inference connection", error))?;
    let engine = serde_json::to_value(connection.settings.provider)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| "inference".into());
    let requirements = stages::requirements(&connection, root, &row, &text)
        .await
        .map_err(|error| stage_error("Requirements extraction", error))?;
    let matches = stages::matches(&connection, root, &requirements, &resume)
        .await
        .map_err(|error| stage_error("Evidence matching", error))?;
    let mut payload = stages::brief(&connection, root, &row, &text, &matches, &resume)
        .await
        .map_err(|error| stage_error("Final brief", error))?;

    let rewords = payload["tailoring"]["reword"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let (kept, dropped, flags) = validate::check_rewords(rewords, &resume, &text);
    payload["tailoring"]["reword"] = json!(kept);
    if !dropped.is_empty() {
        payload["reword_dropped"] = json!(dropped);
    }
    if !flags.is_empty() {
        payload["reword_flags"] = json!(flags);
    }
    payload["status"] = json!("ok");
    payload["description_source"] = json!(source);
    payload["elapsed_s"] = json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0);
    payload["company"] = row["company"].clone();
    payload["title"] = row["title"].clone();
    payload["url"] = row["url"].clone();
    payload["generated_at"] = json!(now());
    Ok(WrittenBrief {
        engine,
        payload,
        raw: json!({ "stage_a": requirements, "stage_b": matches }),
    })
}

async fn save_success(pool: &SqlitePool, posting_id: &str, brief: WrittenBrief) -> Result<()> {
    let stamp = now();
    let mut tx = pool.begin().await?;
    let result = sqlx::query(
        "UPDATE briefs SET status = 'ok', engine = ?, generated_at = ?,
            started_at = NULL, payload_json = ?, error = NULL
         WHERE posting_id = ? AND started_at IS NOT NULL",
    )
    .bind(brief.engine)
    .bind(&stamp)
    .bind(brief.payload.to_string())
    .bind(posting_id)
    .execute(&mut *tx)
    .await?;
    anyhow::ensure!(
        result.rows_affected() == 1,
        "Brief job was no longer active."
    );
    sqlx::query(
        "INSERT INTO brief_artifacts(posting_id, kind, payload_json, created_at) VALUES(?, 'raw', ?, ?)
         ON CONFLICT(posting_id, kind) DO UPDATE SET
            payload_json = excluded.payload_json, created_at = excluded.created_at",
    )
    .bind(posting_id)
    .bind(brief.raw.to_string())
    .bind(stamp)
    .execute(&mut *tx)
    .await?;
    tx.commit()
        .await
        .context("Could not save the finished brief.")
}

pub async fn record_failure(
    pool: &SqlitePool,
    posting_id: &str,
    stage: &str,
    error: &str,
    source: Option<&str>,
) -> Result<()> {
    let stamp = now();
    let error = format!("{stage}: {error}");
    let payload = json!({
        "status": "failed",
        "error": error,
        "stage": stage,
        "description_source": source.unwrap_or("none"),
        "generated_at": stamp,
    });
    let result = sqlx::query(
        "UPDATE briefs SET
            payload_json = CASE WHEN status = 'ok' THEN payload_json ELSE ? END,
            generated_at = CASE WHEN status = 'ok' THEN generated_at ELSE ? END,
            status = CASE WHEN status = 'ok' THEN 'ok' ELSE 'failed' END,
            started_at = NULL, error = ?
         WHERE posting_id = ? AND started_at IS NOT NULL",
    )
    .bind(payload.to_string())
    .bind(stamp)
    .bind(error)
    .bind(posting_id)
    .execute(pool)
    .await?;
    anyhow::ensure!(
        result.rows_affected() == 1,
        "Brief job was no longer active."
    );
    Ok(())
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}
