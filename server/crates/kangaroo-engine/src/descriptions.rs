//! Posting text for the brief engine. The dashboard never fetches; the scan
//! fills this cache, bounded per run, and reuses it forever.

use anyhow::Result;
use futures::stream::{self, StreamExt};
use kangaroo_core::posting::apply_signature;
use kangaroo_core::{
    filters::title_matches,
    locations::{Normalized, normalize_list, reported_location_count},
};
use kangaroo_scan::ScanContext;
use regex::Regex;
use serde_json::Value;
use sqlx::{Row, SqlitePool};
use std::{collections::HashMap, sync::OnceLock, time::Duration};

pub const DESC_LIMIT: usize = 6000;
pub const DESC_BUDGET: usize = 250;
const FETCH_WORKERS: usize = 8;
const WORKDAY_LOCATION_BUDGET: usize = 80;

/// Resolve count-only Workday listings before matching their geography. Use
/// the same response to fill the description so the scan fetches it once.
pub async fn harvest_workday_locations(
    pool: &SqlitePool,
    ctx: &ScanContext,
    postings: &mut [Value],
    filters: &serde_yaml::Value,
) -> Result<()> {
    let mut todo = Vec::new();
    for (index, posting) in postings.iter().enumerate() {
        if fetcher(posting) == Some("workday")
            && let Some(count) = posting["location"]
                .as_str()
                .and_then(reported_location_count)
            && posting["title"]
                .as_str()
                .is_some_and(|title| title_matches(title, filters).0)
        {
            todo.push((index, count));
        }
    }
    if todo.is_empty() {
        return Ok(());
    }
    let cached: HashMap<String, Normalized> = sqlx::query_as::<_, (String, String)>(
        "SELECT id, normalized_location_json FROM postings
         WHERE ats = 'workday' AND json_type(normalized_location_json, '$.alternatives') = 'array'",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .filter_map(|(id, data)| Some((id, serde_json::from_str(&data).ok()?)))
    .collect();
    for &(index, count) in &todo {
        let posting = &mut postings[index];
        if let Some(location) = posting["id"].as_str().and_then(|id| cached.get(id))
            && location.reported_count == Some(count)
        {
            posting["_normalized_location"] = serde_json::json!(location);
        }
    }
    todo.sort_by_key(|&(index, count)| {
        postings[index]["_normalized_location"]["alternatives"]
            .as_array()
            .is_some_and(|previous| previous.len() >= count)
    });
    todo.truncate(WORKDAY_LOCATION_BUDGET);
    let results: Vec<_> = stream::iter(todo.into_iter().map(|(index, count)| {
        let posting = &postings[index];
        async move { (index, count, workday_info(ctx, posting).await) }
    }))
    .buffer_unordered(FETCH_WORKERS)
    .collect()
    .await;
    for (index, count, info) in results {
        let posting = &mut postings[index];
        posting["_workday_detail_attempted"] = Value::Bool(true);
        let Some(info) = info else { continue };
        if let Some(location) = workday_locations(&info, count)
            && posting["_normalized_location"]["alternatives"]
                .as_array()
                .is_none_or(|previous| location.alternatives.len() >= previous.len())
        {
            posting["_normalized_location"] = serde_json::json!(location);
        }
        if let Some(text) = info["jobDescription"].as_str().and_then(clean) {
            posting["description"] = Value::String(text);
            posting["description_source"] = Value::String("workday".into());
        }
    }
    Ok(())
}

fn workday_locations(info: &Value, count: usize) -> Option<Normalized> {
    let additional = info["additionalLocations"].as_array().into_iter().flatten();
    let primary = info["location"]
        .as_str()
        .filter(|name| !name.trim().is_empty() && reported_location_count(name).is_none())
        .or_else(|| info["jobRequisitionLocation"]["descriptor"].as_str());
    normalize_list(
        primary
            .into_iter()
            .chain(additional.filter_map(Value::as_str)),
        count,
    )
}

pub async fn harvest(
    pool: &SqlitePool,
    ctx: &ScanContext,
    postings: &mut [Value],
    budget: usize,
) -> Result<()> {
    let cached: HashMap<String, (String, String)> = sqlx::query_as::<_, (String, String, String)>(
        "SELECT posting_id, text, COALESCE(source, 'cache') FROM descriptions",
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|(id, text, source)| (id, (text, source)))
    .collect();

    let mut todo = Vec::new();
    for (index, posting) in postings.iter_mut().enumerate() {
        let Some(id) = posting.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        let title = posting["title"].as_str().unwrap_or_default();
        if let Some((text, source)) = cached.get(&id).filter(|(text, _)| usable(text, title)) {
            let incoming = posting
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("");
            // Retain the structured version when only one copy has line boundaries.
            if !usable(incoming, title)
                || (text.contains('\n') && !incoming.contains('\n'))
                || (text.trim().len() > incoming.trim().len() && !incoming.contains('\n'))
            {
                posting["description"] = Value::String(text.clone());
                posting["description_source"] = Value::String(source.clone());
            }
            continue;
        }
        if posting
            .get("description")
            .and_then(Value::as_str)
            .is_some_and(|text| usable(text, title))
        {
            continue;
        }
        if posting["_workday_detail_attempted"] != true && fetcher(posting).is_some() {
            todo.push(index);
        }
    }
    todo.truncate(budget);
    if todo.is_empty() {
        return Ok(());
    }

    let results: Vec<(usize, Option<String>)> = stream::iter(todo.into_iter().map(|index| {
        let ctx = ctx.clone();
        let posting = postings[index].clone();
        async move {
            let text = fetch(&ctx, &posting).await;
            (index, text)
        }
    }))
    .buffer_unordered(FETCH_WORKERS)
    .collect()
    .await;

    let mut fetched = 0;
    for (index, text) in results {
        if let Some(text) =
            text.filter(|text| usable(text, postings[index]["title"].as_str().unwrap_or_default()))
        {
            if let Some(source) = fetcher(&postings[index]) {
                postings[index]["description_source"] = Value::String(source.into());
            }
            postings[index]["description"] = Value::String(text);
            fetched += 1;
        }
    }
    eprintln!(
        "[scan] descriptions: {fetched} fetched, {} skipped by the budget",
        postings
            .iter()
            .filter(|posting| {
                posting
                    .get("description")
                    .and_then(Value::as_str)
                    .is_none_or(|text| text.trim().is_empty())
            })
            .count()
    );
    Ok(())
}

/// A brief may only run when there is actual posting text to read.
#[derive(Debug, PartialEq, Eq)]
pub enum Hydration {
    Ready,
    Unavailable(String),
}

fn usable(text: &str, title: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && !text.eq_ignore_ascii_case(title.trim())
}

/// Resolve one cache miss using only the source-specific, guarded detail APIs.
/// A failed lookup remains retryable on the next brief request.
pub async fn hydrate(
    pool: &SqlitePool,
    root: &std::path::Path,
    posting_id: &str,
) -> Result<Hydration> {
    hydrate_with(pool, posting_id, |posting| async move {
        let http = kangaroo_scan::HttpClient::from_sources_file(
            &kangaroo_core::paths::config_dir(root).join("sources.yaml"),
        )?;
        let ctx = ScanContext::with_root(http, root);
        Ok(fetch(&ctx, &posting).await)
    })
    .await
}

async fn hydrate_with<F, Fut>(
    pool: &SqlitePool,
    posting_id: &str,
    fetch_detail: F,
) -> Result<Hydration>
where
    F: FnOnce(Value) -> Fut,
    Fut: std::future::Future<Output = Result<Option<String>>>,
{
    let Some(row) = sqlx::query("SELECT p.title, p.url, p.ats, d.text FROM postings p LEFT JOIN descriptions d ON d.posting_id = p.id WHERE p.id = ?")
        .bind(posting_id).fetch_optional(pool).await? else {
        return Ok(Hydration::Unavailable("Posting no longer exists.".into()));
    };
    let title: String = row.try_get("title")?;
    let cached: Option<String> = row.try_get("text")?;
    if cached.is_some_and(|text| usable(&text, &title)) {
        return Ok(Hydration::Ready);
    }
    let url: Option<String> = row.try_get("url")?;
    let ats: Option<String> = row.try_get("ats")?;
    let inferred = url
        .as_deref()
        .and_then(apply_signature)
        .map(|signature| signature.0);
    let posting = serde_json::json!({"url": url, "ats": ats.or(inferred)});
    let Some(source) = fetcher(&posting) else {
        return Ok(Hydration::Unavailable(
            "This source does not support fetching posting details. Open the posting to read it."
                .into(),
        ));
    };
    let text = match tokio::time::timeout(Duration::from_secs(20), fetch_detail(posting)).await {
        Ok(result) => result?,
        Err(_) => None,
    };
    let Some(text) = text.filter(|text| usable(text, &title)) else {
        return Ok(Hydration::Unavailable(
            "Posting text could not be fetched. Try again or open the posting.".into(),
        ));
    };
    let mut tx = pool.begin().await?;
    sqlx::query("INSERT INTO descriptions(posting_id, text, source, fetched_at) VALUES(?, ?, ?, ?) ON CONFLICT(posting_id) DO UPDATE SET text=excluded.text, source=excluded.source, fetched_at=excluded.fetched_at")
        .bind(posting_id).bind(&text).bind(source).bind(chrono::Utc::now().to_rfc3339()).execute(&mut *tx).await?;
    sqlx::query("UPDATE postings SET has_text = 1 WHERE id = ?")
        .bind(posting_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(Hydration::Ready)
}

fn fetcher(posting: &Value) -> Option<&'static str> {
    match posting.get("ats").and_then(Value::as_str) {
        Some("workday") => Some("workday"),
        Some("greenhouse") => Some("greenhouse"),
        Some("lever") => Some("lever"),
        Some("ashby") => Some("ashby"),
        _ => None,
    }
}

async fn fetch(ctx: &ScanContext, posting: &Value) -> Option<String> {
    match fetcher(posting)? {
        "workday" => fetch_workday(ctx, posting).await,
        "greenhouse" => fetch_greenhouse(ctx, posting).await,
        "lever" => fetch_lever(ctx, posting).await,
        "ashby" => fetch_ashby(ctx, posting).await,
        _ => None,
    }
}

fn clean(text: &str) -> Option<String> {
    let text = kangaroo_core::services::text::description_text(text);
    let text: String = text.trim().chars().take(DESC_LIMIT).collect();
    (!text.is_empty()).then_some(text)
}

async fn fetch_workday(ctx: &ScanContext, posting: &Value) -> Option<String> {
    let info = workday_info(ctx, posting).await?;
    info["jobDescription"].as_str().and_then(clean)
}

async fn workday_info(ctx: &ScanContext, posting: &Value) -> Option<Value> {
    static WORKDAY: OnceLock<Regex> = OnceLock::new();
    let url = posting.get("url").and_then(Value::as_str)?;
    let capture = WORKDAY
        .get_or_init(|| {
            Regex::new(
                r"(?i)^https?://([a-z0-9-]+)\.(wd\d+)\.myworkdayjobs\.com/(?:[a-z]{2}-[A-Z]{2}/)?([^/?#]+)(/.*)$",
            )
            .unwrap()
        })
        .captures(url)?;
    let host = format!("{}.{}.myworkdayjobs.com", &capture[1], &capture[2]);
    let tenant = &capture[1];
    let site = &capture[3];
    let path = capture[4].trim_end_matches('/');
    let raw = ctx
        .http
        .get_text_with_timeout(
            &format!("https://{host}/wday/cxs/{tenant}/{site}{path}"),
            &[],
            Duration::from_secs(25),
            1,
        )
        .await?;
    let mut value: Value = serde_json::from_str(&raw).ok()?;
    value.as_object_mut()?.remove("jobPostingInfo")
}

async fn fetch_greenhouse(ctx: &ScanContext, posting: &Value) -> Option<String> {
    let url = posting.get("url").and_then(Value::as_str)?;
    let (vendor, slug, job_id, _) = apply_signature(url)?;
    if vendor != "greenhouse" {
        return None;
    }
    let raw = ctx
        .http
        .get_text_with_timeout(
            &format!(
                "https://boards-api.greenhouse.io/v1/boards/{slug}/jobs/{job_id}?content=true"
            ),
            &[],
            Duration::from_secs(25),
            1,
        )
        .await?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    clean(value.get("content").and_then(Value::as_str).unwrap_or(""))
}

async fn fetch_lever(ctx: &ScanContext, posting: &Value) -> Option<String> {
    let url = posting.get("url").and_then(Value::as_str)?;
    let (vendor, slug, job_id, _) = apply_signature(url)?;
    if vendor != "lever" {
        return None;
    }
    let raw = ctx
        .http
        .get_text_with_timeout(
            &format!("https://api.lever.co/v0/postings/{slug}/{job_id}?mode=json"),
            &[],
            Duration::from_secs(25),
            1,
        )
        .await?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    clean(
        value
            .get("descriptionPlain")
            .or_else(|| value.get("description"))
            .and_then(Value::as_str)
            .unwrap_or(""),
    )
}

async fn fetch_ashby(ctx: &ScanContext, posting: &Value) -> Option<String> {
    let url = posting.get("url").and_then(Value::as_str)?;
    let (vendor, slug, job_id, _) = apply_signature(url)?;
    if vendor != "ashby" {
        return None;
    }
    let raw = ctx
        .http
        .get_text_with_timeout(
            &format!("https://api.ashbyhq.com/posting-api/job-board/{slug}"),
            &[],
            Duration::from_secs(30),
            1,
        )
        .await?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    for job in value.get("jobs").and_then(Value::as_array)? {
        let id = job
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| {
                job.get("id")
                    .and_then(Value::as_i64)
                    .map(|id| id.to_string())
            });
        if id.as_deref() == Some(job_id.as_str()) {
            return clean(
                job.get("descriptionPlain")
                    .or_else(|| job.get("descriptionHtml"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            );
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hydration_uses_cached_text_and_reports_unsupported_sources() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE postings (id TEXT PRIMARY KEY, title TEXT, url TEXT, ats TEXT, has_text INTEGER)").execute(&pool).await.unwrap();
        sqlx::query("CREATE TABLE descriptions (posting_id TEXT PRIMARY KEY, text TEXT, source TEXT, fetched_at TEXT)").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO postings VALUES ('cached', 'Engineer', NULL, NULL, 1), ('missing', 'Engineer', 'https://example.com/job', NULL, 0)").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO descriptions VALUES ('cached', 'Build systems in Rust', 'feed', NULL), ('missing', 'Engineer', 'feed', NULL)").execute(&pool).await.unwrap();
        assert_eq!(
            hydrate(&pool, std::path::Path::new("."), "cached")
                .await
                .unwrap(),
            Hydration::Ready
        );
        assert!(
            matches!(hydrate(&pool, std::path::Path::new("."), "missing").await.unwrap(), Hydration::Unavailable(reason) if reason.contains("does not support"))
        );
    }

    #[tokio::test]
    async fn budget_skipped_text_is_fetched_on_demand_and_cached_with_provenance() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE postings (id TEXT PRIMARY KEY, title TEXT, url TEXT, ats TEXT, has_text INTEGER)").execute(&pool).await.unwrap();
        sqlx::query("CREATE TABLE descriptions (posting_id TEXT PRIMARY KEY, text TEXT, source TEXT, fetched_at TEXT)").execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO postings VALUES ('p', 'Engineer', 'https://boards.greenhouse.io/acme/jobs/123', 'greenhouse', 0)").execute(&pool).await.unwrap();
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let http = kangaroo_scan::HttpClient::from_sources_file(
            &kangaroo_core::paths::config_dir(&root).join("sources.yaml"),
        )
        .unwrap();
        let ctx = ScanContext::with_root(http, root);
        let mut postings = vec![
            serde_json::json!({"id":"p", "title":"Engineer", "url":"https://boards.greenhouse.io/acme/jobs/123", "ats":"greenhouse"}),
        ];
        harvest(&pool, &ctx, &mut postings, 0).await.unwrap();
        assert!(postings[0].get("description").is_none());
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM descriptions")
                .fetch_one(&pool)
                .await
                .unwrap(),
            0
        );
        let outcome = hydrate_with(&pool, "p", |posting| async move {
            assert_eq!(posting["ats"], "greenhouse");
            assert_eq!(posting["url"], "https://boards.greenhouse.io/acme/jobs/123");
            Ok(Some("Build reliable Rust services".to_owned()))
        })
        .await
        .unwrap();
        assert_eq!(outcome, Hydration::Ready);
        let cached: (String, String, Option<String>) = sqlx::query_as(
            "SELECT text, source, fetched_at FROM descriptions WHERE posting_id='p'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(cached.0, "Build reliable Rust services");
        assert_eq!(cached.1, "greenhouse");
        assert!(cached.2.is_some());
        assert_eq!(
            sqlx::query_scalar::<_, i64>("SELECT has_text FROM postings WHERE id='p'")
                .fetch_one(&pool)
                .await
                .unwrap(),
            1
        );
        assert_eq!(
            hydrate_with(&pool, "p", |_| async {
                panic!("cache must avoid a second fetch");
                #[allow(unreachable_code)]
                Ok(None)
            })
            .await
            .unwrap(),
            Hydration::Ready
        );
    }

    #[test]
    fn clean_preserves_html_and_plain_text_boundaries() {
        assert_eq!(
            clean("<h2>Requirements</h2><ul><li>Rust &amp; Go</li><li>2 years</li></ul>")
                .as_deref(),
            Some("Requirements\nRust & Go\n2 years")
        );
        assert_eq!(
            clean("Requirements\nRust").as_deref(),
            Some("Requirements\nRust")
        );
    }

    #[test]
    fn workday_detail_retains_each_advertised_office() {
        let info = serde_json::json!({
            "location": "USA - Seal Beach, CA",
            "additionalLocations": ["USA - Aurora, CO", "USA - Mesa, AZ"],
        });
        let location = workday_locations(&info, 3).unwrap();
        assert_eq!(location.reported_count, Some(3));
        assert!(location.multiple && location.city.is_none());
        let cities: Vec<_> = location
            .alternatives
            .iter()
            .map(|item| item.location.city.as_deref().unwrap())
            .collect();
        assert_eq!(cities, ["seal beach", "aurora", "mesa"]);
    }
}
