//! One scan run: read the source registry, let the sources work concurrently,
//! collapse and filter, then write the postings, the ledger and the run row.

use crate::EngineEvent;
use crate::boardstate;
use crate::dedupe;
use chrono::{Duration, NaiveDate, SecondsFormat, Utc};
use kangaroo_core::pipeline::{normalize_and_filter, posting_location, sort_key, tier_counts};
use kangaroo_core::posting::{collapse_requisitions, posting_match_key};
use kangaroo_scan::ScanContext;
use kangaroo_scan::sources::{self, Source};
use serde_json::{Value, json};
use serde_yaml::Value as Yaml;
use sqlx::{Row, SqliteConnection, SqlitePool};
use std::{collections::BTreeMap, path::Path, time::Instant};
use tokio::sync::watch;

#[derive(Debug, Default, serde::Serialize)]
pub struct ScanOutcome {
    pub matched: usize,
    pub duplicates: usize,
    pub collected: usize,
    pub per_source: BTreeMap<String, usize>,
    pub source_seconds: BTreeMap<String, f64>,
    pub dropped: BTreeMap<String, usize>,
    pub tier_counts: BTreeMap<String, usize>,
}

struct Found {
    id: String,
    postings: Vec<Value>,
    seconds: f64,
    error: Option<String>,
}

async fn run_source(
    id: String,
    cfg: Yaml,
    source: Box<dyn Source>,
    ctx: ScanContext,
    filters: Yaml,
) -> Found {
    let started = Instant::now();
    match source.fetch(&ctx, &cfg, &filters).await {
        Ok(postings) => Found {
            id,
            postings,
            seconds: started.elapsed().as_secs_f64(),
            error: None,
        },
        Err(error) => {
            eprintln!("[scan] source {id} raised: {error:#}");
            Found {
                id,
                postings: Vec::new(),
                seconds: started.elapsed().as_secs_f64(),
                error: Some(format!("{error:#}")),
            }
        }
    }
}

pub async fn run(
    pool: &SqlitePool,
    mode: &str,
    _events: &flume::Sender<EngineEvent>,
    cancel: &watch::Receiver<bool>,
    only: &[String],
) -> anyhow::Result<ScanOutcome> {
    let started = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let run_id = sqlx::query(
        "INSERT INTO scan_runs(mode,status,started_at,matched,stats_json) VALUES(?, 'running', ?, 0, '{}')",
    )
    .bind(mode)
    .bind(&started)
    .execute(pool)
    .await?
    .last_insert_rowid();

    let result = async {
        let mut signal = cancel.clone();
        let prepared = until_cancelled(&mut signal, prepare_scan(pool, run_id, only))
            .await
            .transpose()?;
        if let Some((filters, kept, outcome)) = prepared {
            store_scan(pool, run_id, &filters, kept, outcome, cancel).await
        } else {
            finish_cancelled(pool, run_id).await
        }
    }
    .await;
    if let Err(error) = &result {
        let message = error.to_string();
        eprintln!("[scan] run {run_id} failed: {message}");
        if let Err(record_error) = sqlx::query(
            "UPDATE scan_runs SET status = 'failed', finished_at = ?, error = ? WHERE id = ?",
        )
        .bind(Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true))
        .bind(&message)
        .bind(run_id)
        .execute(pool)
        .await
        {
            eprintln!("[scan] could not record failure for run {run_id}: {record_error}");
        }
    }
    result
}

async fn wait_for_cancel(signal: &mut watch::Receiver<bool>) {
    if signal.wait_for(|cancelled| *cancelled).await.is_err() {
        std::future::pending::<()>().await;
    }
}

async fn until_cancelled<F: std::future::Future>(
    signal: &mut watch::Receiver<bool>,
    work: F,
) -> Option<F::Output> {
    tokio::select! {
        biased;
        () = wait_for_cancel(signal) => None,
        result = work => Some(result),
    }
}

async fn finish_cancelled(pool: &SqlitePool, run_id: i64) -> anyhow::Result<ScanOutcome> {
    let mut conn = pool.acquire().await?;
    finish_run(
        &mut conn,
        run_id,
        "cancelled",
        0,
        &json!({ "cancelled": true }),
    )
    .await?;
    Ok(ScanOutcome::default())
}

async fn prepare_scan(
    pool: &SqlitePool,
    run_id: i64,
    only: &[String],
) -> anyhow::Result<(Yaml, Vec<Value>, ScanOutcome)> {
    let root = std::env::var_os("KANGAROO_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| ".".into()));
    let config = root.join("data").join("config");
    // The profile is the source of truth once setup is done. The loaders fall
    // back to the hand-written files, so a workspace without a profile scans
    // exactly as it did before.
    let filters = kangaroo_core::profile::filters_document(&root);
    let sources_doc = kangaroo_core::profile::sources_document(&root);
    let http = kangaroo_scan::HttpClient::from_sources_file(&config.join("sources.yaml"))?;
    let mut ctx = ScanContext::with_root(http, &root);
    let max_cache_hours = sources_doc
        .get("sources")
        .and_then(Yaml::as_sequence)
        .into_iter()
        .flatten()
        .find(|cfg| cfg.get("kind").and_then(Yaml::as_str) == Some("ats"))
        .and_then(|cfg| cfg.get("workday"))
        .and_then(|workday| workday.get("max_cache_age_hours"))
        .and_then(Yaml::as_f64)
        .unwrap_or(30.0);
    if let Ok(Some(cached)) = boardstate::read_sweep(pool, max_cache_hours).await {
        ctx.workday_cache = Some(std::sync::Arc::new(cached));
    }
    let mut jobs: Vec<(String, Yaml, Box<dyn Source>)> = Vec::new();
    for cfg in sources_doc
        .get("sources")
        .and_then(Yaml::as_sequence)
        .into_iter()
        .flatten()
    {
        if cfg.get("enabled").and_then(Yaml::as_bool) != Some(true) {
            continue;
        }
        let Some(id) = cfg.get("id").and_then(Yaml::as_str) else {
            continue;
        };
        if !only.is_empty() && !only.iter().any(|wanted| wanted == id) {
            continue;
        }
        let Some(kind) = cfg.get("kind").and_then(Yaml::as_str) else {
            continue;
        };
        match sources::build(kind) {
            Some(source) => jobs.push((id.to_owned(), cfg.clone(), source)),
            None => eprintln!("[scan] unknown source kind {kind:?}"),
        }
    }

    let mut set = tokio::task::JoinSet::new();
    for (id, cfg, source) in jobs {
        let ctx = ctx.clone();
        let filters = filters.clone();
        set.spawn(async move { run_source(id, cfg, source, ctx, filters).await });
    }
    let mut results: Vec<Found> = Vec::new();
    while let Some(result) = set.join_next().await {
        match result {
            Ok(found) => results.push(found),
            Err(error) => eprintln!("[scan] source task failed: {error}"),
        }
    }

    let mut outcome = ScanOutcome::default();
    for found in &results {
        *outcome.per_source.entry(found.id.clone()).or_default() += found.postings.len();
        outcome
            .source_seconds
            .insert(found.id.clone(), (found.seconds * 100.0).round() / 100.0);
        sqlx::query(
            "INSERT INTO source_runs(scan_run_id,source,found,kept,seconds,error) VALUES(?,?,?,0,?,?)",
        )
        .bind(run_id)
        .bind(&found.id)
        .bind(found.postings.len() as i64)
        .bind(found.seconds)
        .bind(found.error.as_deref())
        .execute(pool)
        .await?;
    }
    let mut collected: Vec<Value> = Vec::new();
    for found in results {
        for mut posting in found.postings {
            posting["_scan_source"] = Value::String(found.id.clone());
            collected.push(posting);
        }
    }
    outcome.collected = collected.len();

    let notes = ctx.take_boards();
    let harvested = ctx.take_harvested();
    if !harvested.is_empty() {
        let stamp = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
        for board in harvested {
            let (Some(ats), Some(slug)) = (
                board.get("ats").and_then(Value::as_str),
                board.get("slug").and_then(Value::as_str),
            ) else {
                continue;
            };
            let _ = sqlx::query(
                "INSERT INTO harvested_boards(key,source,payload_json,first_seen_at,last_seen_at)
                 VALUES(?, 'startups_gallery', ?, ?, ?)
                 ON CONFLICT(key) DO UPDATE SET last_seen_at=excluded.last_seen_at,
                    payload_json=excluded.payload_json",
            )
            .bind(format!("{ats}|{slug}"))
            .bind(board.to_string())
            .bind(&stamp)
            .bind(&stamp)
            .execute(pool)
            .await;
        }
    }
    if !notes.is_empty() {
        let (trusted, reason) = boardstate::sweep_verdict(&notes, 0);
        if trusted {
            boardstate::write_notes(pool, &notes).await?;
            eprintln!("[scan] {}", boardstate::line(pool).await?);
        } else {
            eprintln!("[scan] not recording this run's board state: {reason}");
        }
    }
    ctx.http.guard.log_line_if_used();
    report_unprobed(pool, &root).await;

    results_order(&mut collected);
    let mut collected = collapse_requisitions(collected);
    outcome.duplicates = outcome.collected - collected.len();
    crate::descriptions::harvest_workday_locations(pool, &ctx, &mut collected, &filters).await?;
    let (kept, dropped) = normalize_and_filter(collected, &filters);
    outcome.dropped = dropped;

    // Sort before writing so the database's insertion order matches the page's
    // ordering for a first paint.
    let mut kept = kept;
    kept.sort_by_key(sort_key);
    crate::descriptions::harvest(pool, &ctx, &mut kept, crate::descriptions::DESC_BUDGET).await?;
    let claimed = kangaroo_core::keywords::profile_skills(&root);
    for posting in &mut kept {
        let text = posting
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let title = posting
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let company = posting
            .get("company")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let (keywords, have, gap) = kangaroo_core::keywords::extract_keywords(
            &format!("{title} {company} {text}"),
            &claimed,
            24,
        );
        let emails = kangaroo_core::keywords::extract_emails(&text);
        if let Some(object) = posting.as_object_mut() {
            object.insert("keywords".into(), json!(keywords));
            object.insert("skills_have".into(), json!(have));
            object.insert("skills_gap".into(), json!(gap));
            object.insert("emails".into(), json!(emails));
            object.insert("verified_emails".into(), json!([]));
        }
    }
    Ok((filters, kept, outcome))
}

async fn store_scan(
    pool: &SqlitePool,
    run_id: i64,
    filters: &Yaml,
    kept: Vec<Value>,
    mut outcome: ScanOutcome,
    cancel: &watch::Receiver<bool>,
) -> anyhow::Result<ScanOutcome> {
    let now = Utc::now();
    let now_text = now.to_rfc3339_opts(SecondsFormat::Secs, true);
    let today = now.date_naive();
    let today_text = today.format("%Y-%m-%d").to_string();
    let window = filters
        .get("max_age_days")
        .and_then(Yaml::as_i64)
        .unwrap_or(7);
    let mut tx = pool.begin().await?;
    for posting in &kept {
        let Some(id) = posting.get("id").and_then(Value::as_str) else {
            continue;
        };
        let source = posting.get("source").and_then(Value::as_str).unwrap_or("");
        let existing = sqlx::query(
            "SELECT first_seen_at, retired_at, retirement_reason, expires_on FROM postings WHERE id = ?",
        )
                .bind(id)
                .fetch_optional(&mut *tx)
                .await?;
        if existing.as_ref().is_some_and(|row| {
            let retired_at: Option<&str> = row.get("retired_at");
            let reason: Option<&str> = row.get("retirement_reason");
            let expires: Option<&str> = row.get("expires_on");
            retired_at.is_some()
                && (reason.is_some_and(|reason| reason != "profile")
                    || expires.is_some_and(|date| date <= today_text.as_str())
                    || (reason.is_none() && expires.is_none()))
        }) {
            // Expired and otherwise terminal rows never come back.
            continue;
        }
        let first_seen = existing
            .and_then(|row| row.get("first_seen_at"))
            .unwrap_or_else(|| now_text.clone());
        let posted = posting
            .get("posted")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let derived = posted.is_none().then(|| {
            posting
                .get("age_days")
                .and_then(Value::as_i64)
                .map(|age| (today - Duration::days(age)).format("%Y-%m-%d").to_string())
        });
        let derived = derived.flatten();
        let expires = expiry(
            posted.as_deref().or(derived.as_deref()),
            &first_seen,
            window,
            today,
        );
        let Some(expires) = expires else {
            continue;
        };
        if expires <= today {
            retire(&mut tx, id, source, posting, &now_text, expires).await?;
            continue;
        }
        let salary_annual_min = posting.get("salary_annual_min").and_then(Value::as_i64);
        let salary_annual_max = posting.get("salary_annual_max").and_then(Value::as_i64);
        let flags = |key: &str| posting.get(key).and_then(Value::as_bool).unwrap_or(false) as i64;
        let description = posting.get("description").and_then(Value::as_str);
        let has_text = description.is_some_and(|text| !text.trim().is_empty()) as i64;
        let keywords = posting
            .get("keywords")
            .cloned()
            .unwrap_or(json!([]))
            .to_string();
        let skills_have = posting
            .get("skills_have")
            .cloned()
            .unwrap_or(json!([]))
            .to_string();
        let skills_gap = posting
            .get("skills_gap")
            .cloned()
            .unwrap_or(json!([]))
            .to_string();
        let emails = posting
            .get("emails")
            .cloned()
            .unwrap_or(json!([]))
            .to_string();
        let verified = posting
            .get("verified_emails")
            .cloned()
            .unwrap_or(json!([]))
            .to_string();
        let normalized = posting_location(posting);
        let location_json = serde_json::to_string(&normalized)?;
        let key = posting_match_key(
            posting["company"].as_str().unwrap_or(""),
            posting["title"].as_str().unwrap_or(""),
            dedupe::match_date(
                posting["ats"].as_str(),
                posted.as_deref(),
                posting["age_days"].as_i64(),
                today,
            ),
            &normalized,
        );

        sqlx::query(
            "INSERT INTO postings (id, source, ats, raw_id, company, title, location, url, salary_raw,
                salary_annual_min, salary_annual_max, salary_estimated, below_comp_floor, posted,
                posted_derived, age_days, scanned_at, tier, score, level_ii, requires_us_work_auth,
                keywords_json, skills_have_json, skills_gap_json, emails_json, verified_emails_json,
                has_text, first_seen_at, last_seen_at, expires_on, retired_at,
                norm_city, norm_region, norm_country, norm_lat, norm_lon, norm_remote, norm_confidence,
                posting_match_key, normalized_location_json)
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
             ON CONFLICT(id) DO UPDATE SET
                source=excluded.source, ats=excluded.ats, raw_id=excluded.raw_id,
                company=excluded.company, title=excluded.title, location=excluded.location,
                url=excluded.url, salary_raw=excluded.salary_raw,
                salary_annual_min=excluded.salary_annual_min,
                salary_annual_max=excluded.salary_annual_max,
                salary_estimated=excluded.salary_estimated, below_comp_floor=excluded.below_comp_floor,
                posted=excluded.posted, posted_derived=excluded.posted_derived,
                age_days=excluded.age_days, scanned_at=excluded.scanned_at, tier=excluded.tier,
                score=excluded.score, level_ii=excluded.level_ii,
                requires_us_work_auth=excluded.requires_us_work_auth,
                has_text=MAX(postings.has_text, excluded.has_text),
                keywords_json=CASE WHEN excluded.has_text=1 THEN excluded.keywords_json ELSE postings.keywords_json END,
                skills_have_json=CASE WHEN excluded.has_text=1 THEN excluded.skills_have_json ELSE postings.skills_have_json END,
                skills_gap_json=CASE WHEN excluded.has_text=1 THEN excluded.skills_gap_json ELSE postings.skills_gap_json END,
                emails_json=CASE WHEN excluded.has_text=1 THEN excluded.emails_json ELSE postings.emails_json END,
                verified_emails_json=CASE WHEN excluded.has_text=1 THEN excluded.verified_emails_json ELSE postings.verified_emails_json END,
                last_seen_at=excluded.last_seen_at, expires_on=excluded.expires_on,
                retired_at=NULL, retirement_reason=NULL,
                norm_city=excluded.norm_city, norm_region=excluded.norm_region,
                norm_country=excluded.norm_country, norm_lat=excluded.norm_lat,
                norm_lon=excluded.norm_lon, norm_remote=excluded.norm_remote,
                norm_confidence=excluded.norm_confidence,
                posting_match_key=excluded.posting_match_key,
                normalized_location_json=excluded.normalized_location_json",
        )
        .bind(id)
        .bind(source)
        .bind(posting.get("ats").and_then(Value::as_str))
        .bind(posting.get("raw_id").and_then(Value::as_str))
        .bind(posting.get("company").and_then(Value::as_str).unwrap_or(""))
        .bind(posting.get("title").and_then(Value::as_str).unwrap_or(""))
        .bind(posting.get("location").and_then(Value::as_str))
        .bind(posting.get("url").and_then(Value::as_str))
        .bind(posting.get("salary").and_then(Value::as_str))
        .bind(salary_annual_min)
        .bind(salary_annual_max)
        .bind(flags("salary_estimated"))
        .bind(flags("below_comp_floor"))
        .bind(posted.as_deref())
        .bind(derived.is_some() as i64)
        .bind(posting.get("age_days").and_then(Value::as_i64))
        .bind(&now_text)
        .bind(posting.get("tier").and_then(Value::as_str))
        .bind(posting.get("score").and_then(Value::as_i64))
        .bind(flags("level_ii"))
        .bind(flags("requires_us_work_auth"))
        .bind(&keywords)
        .bind(&skills_have)
        .bind(&skills_gap)
        .bind(&emails)
        .bind(&verified)
        .bind(has_text)
        .bind(&first_seen)
        .bind(&now_text)
        .bind(expires.format("%Y-%m-%d").to_string())
        .bind(Option::<String>::None)
        .bind(normalized.city)
        .bind(normalized.region)
        .bind(normalized.country)
        .bind(normalized.coords.map(|c| c.lat))
        .bind(normalized.coords.map(|c| c.lon))
        .bind(normalized.remote as i64)
        .bind(normalized.confidence.as_str())
        .bind(key)
        .bind(location_json)
        .execute(&mut *tx)
        .await?;

        sqlx::query(
            "INSERT INTO seen(id, reported, first_seen_at, last_seen_at) VALUES(?, 0, ?, ?)
             ON CONFLICT(id) DO UPDATE SET last_seen_at=excluded.last_seen_at",
        )
        .bind(id)
        .bind(&first_seen)
        .bind(&now_text)
        .execute(&mut *tx)
        .await?;

        if let Some(text) = description.filter(|text| !text.trim().is_empty()) {
            sqlx::query(
                "INSERT INTO descriptions(posting_id, text, source, fetched_at) VALUES(?,?,?,?)
                 ON CONFLICT(posting_id) DO UPDATE SET text=excluded.text, source=excluded.source,
                    fetched_at=excluded.fetched_at",
            )
            .bind(id)
            .bind(text)
            .bind(posting["description_source"].as_str().unwrap_or(source))
            .bind(&now_text)
            .execute(&mut *tx)
            .await?;
        }
    }

    // Retire rows that were live yesterday and are past their expiry today.
    sqlx::query(
        "UPDATE postings SET retired_at = COALESCE(retired_at, ?), retirement_reason = 'expired'
         WHERE (retired_at IS NULL OR retirement_reason = 'profile') AND expires_on IS NOT NULL AND expires_on <= ?",
    )
    .bind(&now_text)
    .bind(&today_text)
    .execute(&mut *tx)
    .await?;

    let aliases = dedupe::reconcile(&mut tx).await?;
    let filtered = kept.len();
    let mut canonical = BTreeMap::new();
    for posting in kept {
        let Some(id) = posting["id"].as_str() else {
            continue;
        };
        if let Some(target) = aliases.get(id) {
            canonical.entry(target.clone()).or_insert(posting);
        } else {
            // Prefer the representative's fields when this scan found it too.
            canonical.insert(id.to_owned(), posting);
        }
    }
    let kept: Vec<_> = canonical.into_values().collect();
    outcome.matched = kept.len();
    outcome.duplicates += filtered - outcome.matched;
    outcome.tier_counts = tier_counts(&kept, filters);
    let mut kept_per_source: BTreeMap<&str, i64> = BTreeMap::new();
    for posting in &kept {
        if let Some(source) = posting["_scan_source"].as_str() {
            *kept_per_source.entry(source).or_default() += 1;
        }
    }
    for (source, kept_count) in kept_per_source {
        sqlx::query("UPDATE source_runs SET kept = ? WHERE scan_run_id = ? AND source = ?")
            .bind(kept_count)
            .bind(run_id)
            .bind(source)
            .execute(&mut *tx)
            .await?;
    }
    let stats = json!({
        "sources": outcome.per_source,
        "source_seconds": outcome.source_seconds,
        "collected": outcome.collected,
        "matched_filters": filtered,
        "duplicates": outcome.duplicates,
        "dropped": outcome.dropped,
        "tier_counts": outcome.tier_counts,
        "ran_at": now_text,
    });
    finish_run(&mut tx, run_id, "ok", outcome.matched as i64, &stats).await?;
    if *cancel.borrow() {
        tx.rollback().await?;
        return finish_cancelled(pool, run_id).await;
    }
    tx.commit().await?;
    Ok(outcome)
}

fn results_order(collected: &mut [Value]) {
    collected.sort_by(|a, b| {
        (
            a["id"].as_str(),
            a["_scan_source"].as_str(),
            a["url"].as_str(),
        )
            .cmp(&(
                b["id"].as_str(),
                b["_scan_source"].as_str(),
                b["url"].as_str(),
            ))
    });
}

fn expiry(
    posted: Option<&str>,
    first_seen: &str,
    window: i64,
    today: NaiveDate,
) -> Option<NaiveDate> {
    let base = posted
        .and_then(|text| NaiveDate::parse_from_str(&text[..10.min(text.len())], "%Y-%m-%d").ok())
        .or_else(|| {
            first_seen
                .get(..10)
                .and_then(|text| NaiveDate::parse_from_str(text, "%Y-%m-%d").ok())
        })
        .unwrap_or(today);
    Some(base + Duration::days(window))
}

async fn retire(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    id: &str,
    source: &str,
    posting: &Value,
    now: &str,
    expires: NaiveDate,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO postings (id, source, company, title, location, url,
            first_seen_at, last_seen_at, expires_on, retired_at, retirement_reason)
         VALUES (?,?,?,?,?,?,?,?,?,?,'expired')",
    )
    .bind(id)
    .bind(source)
    .bind(posting.get("company").and_then(Value::as_str).unwrap_or(""))
    .bind(posting.get("title").and_then(Value::as_str).unwrap_or(""))
    .bind(posting.get("location").and_then(Value::as_str))
    .bind(posting.get("url").and_then(Value::as_str))
    .bind(now)
    .bind(now)
    .bind(expires.format("%Y-%m-%d").to_string())
    .bind(now)
    .execute(&mut **tx)
    .await?;
    sqlx::query("UPDATE postings SET retired_at = COALESCE(retired_at, ?), retirement_reason = 'expired' WHERE id = ? AND (retired_at IS NULL OR retirement_reason = 'profile')")
        .bind(now)
        .bind(id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

async fn finish_run(
    conn: &mut SqliteConnection,
    run_id: i64,
    status: &str,
    matched: i64,
    stats: &Value,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE scan_runs SET status = ?, finished_at = ?, matched = ?, stats_json = ? WHERE id = ?",
    )
    .bind(status)
    .bind(Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true))
    .bind(matched)
    .bind(stats.to_string())
    .bind(run_id)
    .execute(conn)
    .await?;
    Ok(())
}

fn read_yaml(path: &Path) -> Option<Yaml> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_yaml::from_str(&text).ok()
}

/// A feed that hands over employer boards is half-used until the probe runs.
/// Say so every scan, because nothing in the feed's own output reveals it.
async fn report_unprobed(pool: &SqlitePool, root: &Path) {
    let probe_kinds = ["greenhouse", "ashby", "lever", "workable"];
    let config = read_yaml(&root.join("data/config/ats_boards.yaml")).unwrap_or(Yaml::Null);
    let mut known = std::collections::HashSet::new();
    if let Some(map) = config.as_mapping() {
        for (key, rows) in map {
            let Some(key) = key.as_str().filter(|key| key.starts_with("boards_")) else {
                continue;
            };
            let default_ats = &key["boards_".len()..];
            for row in rows.as_sequence().into_iter().flatten() {
                let ats = row.get("ats").and_then(Yaml::as_str).unwrap_or(default_ats);
                if let Some(slug) = row.get("slug").and_then(Yaml::as_str) {
                    known.insert(format!("{ats}|{slug}"));
                }
            }
        }
    }
    let Ok(rows) = sqlx::query("SELECT key FROM harvested_boards")
        .fetch_all(pool)
        .await
    else {
        return;
    };
    let mut gap = Vec::new();
    for row in rows {
        let key: String = row.get("key");
        let Some((ats, slug)) = key.split_once('|') else {
            continue;
        };
        if probe_kinds.contains(&ats) && !known.contains(&key) {
            gap.push(format!("{ats}/{slug}"));
        }
    }
    if !gap.is_empty() {
        let shown = gap.iter().take(10).cloned().collect::<Vec<_>>().join(", ");
        let more = if gap.len() > 10 {
            format!(" (+{} more)", gap.len() - 10)
        } else {
            String::new()
        };
        eprintln!(
            "[scan] {} harvested boards are not in ats_boards.yaml -- run `jh probe-ats`: {shown}{more}",
            gap.len()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    #[tokio::test]
    async fn cancellation_interrupts_pending_enrichment() {
        let (cancel, mut signal) = watch::channel(false);
        let (started, enrichment_started) = tokio::sync::oneshot::channel();
        let enrichment = async {
            started.send(()).unwrap();
            std::future::pending::<()>().await;
        };
        let request_cancel = async {
            enrichment_started.await.unwrap();
            cancel.send(true).unwrap();
        };
        let (result, ()) = tokio::join!(until_cancelled(&mut signal, enrichment), request_cancel);
        assert_eq!(result, None);
    }

    #[tokio::test]
    async fn cancelled_storage_rolls_back_postings_and_records_cancellation() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        kangaroo_db::migrate(&pool).await.unwrap();
        let run_id = sqlx::query(
            "INSERT INTO scan_runs(mode,status,started_at) VALUES('quick','running','fixture')",
        )
        .execute(&pool)
        .await
        .unwrap()
        .last_insert_rowid();
        let today = Utc::now().date_naive();
        let kept = vec![json!({
            "id": "new", "source": "jobbank", "company": "Acme", "title": "Engineer",
            "posted": today.to_string(), "description": "Build and maintain APIs."
        })];
        let (_, cancel) = watch::channel(true);
        store_scan(
            &pool,
            run_id,
            &Yaml::Null,
            kept,
            ScanOutcome::default(),
            &cancel,
        )
        .await
        .unwrap();
        let status: String = sqlx::query_scalar("SELECT status FROM scan_runs WHERE id = ?")
            .bind(run_id)
            .fetch_one(&pool)
            .await
            .unwrap();
        let postings: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM postings")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(status, "cancelled");
        assert_eq!(postings, 0);
    }

    #[tokio::test]
    async fn scan_restores_current_profile_and_legacy_rows_but_not_expired_rows() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        kangaroo_db::migrate(&pool).await.unwrap();
        for (id, reason, expiry) in [
            ("profile", Some("profile"), "+5 days"),
            ("legacy", None, "+5 days"),
            ("expired", Some("expired"), "+5 days"),
            ("old", Some("profile"), "-1 day"),
            ("unknown", None, "-1 day"),
        ] {
            sqlx::query("INSERT INTO postings(id,source,company,title,location,url,first_seen_at,last_seen_at,expires_on,retired_at,retirement_reason) VALUES(?,'jobbank','Acme','Software Engineer','Vancouver, BC',?,'2020-01-01','2020-01-02',date('now',?),'2020-01-03',?)")
                .bind(id).bind(format!("https://example.com/{id}")).bind(expiry).bind(reason).execute(&pool).await.unwrap();
        }
        let filters =
            serde_yaml::from_str(include_str!("../../../../data/config/filters.yaml")).unwrap();
        let posts = ["profile", "legacy", "expired", "old", "unknown"].into_iter().map(|id| json!({
            "id":id, "source":"jobbank", "company":"Acme", "title":"Software Engineer", "location":"Vancouver, BC", "url":format!("https://example.com/{id}"), "posted":Utc::now().date_naive().to_string(), "age_days":0
        })).collect();
        let (kept, _) = normalize_and_filter(posts, &filters);
        let run_id = sqlx::query(
            "INSERT INTO scan_runs(mode,status,started_at) VALUES('quick','running','fixture')",
        )
        .execute(&pool)
        .await
        .unwrap()
        .last_insert_rowid();
        let (_sender, cancel) = watch::channel(false);
        store_scan(
            &pool,
            run_id,
            &filters,
            kept,
            ScanOutcome::default(),
            &cancel,
        )
        .await
        .unwrap();
        for (id, restored) in [
            ("profile", true),
            ("legacy", true),
            ("expired", false),
            ("old", false),
            ("unknown", false),
        ] {
            let row: (Option<String>, String) =
                sqlx::query_as("SELECT retired_at,first_seen_at FROM postings WHERE id=?")
                    .bind(id)
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(row.0.is_none(), restored, "{id}");
            assert_eq!(row.1, "2020-01-01");
        }
    }

    #[tokio::test]
    async fn scans_group_dated_copies_and_keep_application_history() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        kangaroo_db::migrate(&pool).await.unwrap();
        let filters =
            serde_yaml::from_str(include_str!("../../../../data/config/filters.yaml")).unwrap();
        let today = Utc::now().date_naive();
        let yesterday = today - Duration::days(1);
        let posting = |id: &str, source: &str, title: &str, location: &str, date: NaiveDate| {
            json!({
                "id": id, "source": source, "_scan_source": source, "company": "Acme",
                "title": title, "location": location, "posted": date.to_string(),
                "url": format!("https://example.org/{id}"), "age_days": (today - date).num_days(),
            })
        };
        let new_run = || async {
            sqlx::query("INSERT INTO scan_runs (mode,status,started_at) VALUES ('quick','running','fixture')")
                .execute(&pool).await.unwrap().last_insert_rowid()
        };
        let mut applied = posting(
            "applied",
            "linkedin",
            "Software Engineer",
            "Seattle, WA",
            today,
        );
        applied["description"] = json!("A saved description");
        let (kept, _) = normalize_and_filter(vec![applied], &filters);
        store_scan(
            &pool,
            new_run().await,
            &filters,
            kept,
            ScanOutcome::default(),
            &watch::channel(false).1,
        )
        .await
        .unwrap();
        crate::apply(&pool, "applied").await;

        let collected = vec![
            posting(
                "ats-copy",
                "ats",
                "SOFTWARE ENGINEER",
                "Seattle, Washington, USA",
                today,
            ),
            posting(
                "feed-copy",
                "newgrad_json",
                "Software Engineer",
                "Seattle WA",
                today,
            ),
            posting(
                "yesterday",
                "newgrad_json",
                "Software Engineer",
                "Seattle, WA",
                yesterday,
            ),
            posting(
                "other-city",
                "linkedin",
                "Software Engineer",
                "Vancouver, BC",
                today,
            ),
            posting(
                "req1",
                "ats",
                "Backend Software Engineer",
                "Seattle, WA",
                today,
            ),
            posting(
                "req2",
                "ats",
                "Backend Software Engineer",
                "Seattle, WA",
                today,
            ),
            posting(
                "remote",
                "ats",
                "Software Engineer",
                "Remote within Canada",
                today,
            ),
            posting(
                "remote-copy",
                "newgrad_json",
                "Software Engineer",
                "Canada (Remote)",
                today,
            ),
        ];
        let (kept, _) = normalize_and_filter(collected, &filters);
        assert_eq!(kept.len(), 8);
        let outcome = store_scan(
            &pool,
            new_run().await,
            &filters,
            kept,
            ScanOutcome::default(),
            &watch::channel(false).1,
        )
        .await
        .unwrap();
        assert_eq!((outcome.matched, outcome.duplicates), (6, 2));

        let aliases: Vec<(String, String)> = sqlx::query_as(
            "SELECT id,duplicate_of FROM postings WHERE duplicate_of IS NOT NULL ORDER BY id",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(
            aliases,
            vec![
                ("ats-copy".into(), "applied".into()),
                ("feed-copy".into(), "applied".into()),
                ("remote-copy".into(), "remote".into()),
            ]
        );
        let location: (Option<String>, Option<String>, String, bool, String) = sqlx::query_as(
            "SELECT norm_city,norm_region,norm_country,norm_remote,tier FROM postings WHERE id='remote'",
        ).fetch_one(&pool).await.unwrap();
        assert_eq!(
            location,
            (None, None, "CA".into(), true, "remote_canada".into())
        );
        let description: String =
            sqlx::query_scalar("SELECT text FROM descriptions WHERE posting_id = 'applied'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(description, "A saved description");

        let dashboard = crate::snapshot(
            &Some(pool.clone()),
            Path::new("fixture"),
            0,
            crate::ScanState::Idle,
        )
        .await;
        assert_eq!(dashboard.applied[0].id, "applied");
        assert_eq!(dashboard.open.len(), 5);
        assert!(dashboard.open.iter().all(|row| !row.id.ends_with("copy")));

        crate::unapply(&pool, &["applied".into()]).await;
        let dashboard =
            crate::snapshot(&Some(pool), Path::new("fixture"), 0, crate::ScanState::Idle).await;
        assert_eq!(dashboard.open.len(), 6);
        assert!(dashboard.open.iter().any(|row| row.id == "ats-copy"));
    }

    #[tokio::test]
    async fn failed_scan_records_error_and_rolls_back_posting_changes() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        kangaroo_db::migrate(&pool).await.unwrap();
        sqlx::query(
            "INSERT INTO postings(id, source, company, title, expires_on, first_seen_at, last_seen_at)
             VALUES ('expired', 'fixture', 'Company', 'Engineer', '2000-01-01', '1999-12-25', '1999-12-25')",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "CREATE TRIGGER fail_scan BEFORE UPDATE OF status ON scan_runs
             WHEN NEW.status = 'ok' BEGIN SELECT RAISE(ABORT, 'fixture write failure'); END",
        )
        .execute(&pool)
        .await
        .unwrap();
        let (events, _receiver) = flume::unbounded();
        let (_sender, cancel) = watch::channel(false);
        let only = ["no-fixture-source".into()];

        let error = run(&pool, "quick", &events, &cancel, &only)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("fixture write failure"));
        let (status, finished_at, message): (String, Option<String>, Option<String>) =
            sqlx::query_as("SELECT status, finished_at, error FROM scan_runs")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(status, "failed");
        assert!(finished_at.is_some());
        assert_eq!(message.as_deref(), Some(error.to_string().as_str()));
        let retired_at: Option<String> =
            sqlx::query_scalar("SELECT retired_at FROM postings WHERE id = 'expired'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(retired_at.is_none());
    }
}
