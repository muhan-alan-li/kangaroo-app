//! Reconcile copies across scans while keeping source IDs and their history.

use chrono::{Days, NaiveDate};
use kangaroo_core::{
    locations,
    posting::{apply_signature, posting_match_key, source_preference},
};
use sqlx::{Sqlite, Transaction};
use std::collections::HashMap;

fn date_prefix(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()
}

pub(crate) fn match_date(
    ats: Option<&str>,
    posted: Option<&str>,
    age: Option<i64>,
    observed: NaiveDate,
) -> Option<NaiveDate> {
    posted.and_then(date_prefix).or_else(|| {
        // A fresh Workday listing gives the publish day relative to its scan.
        // Longer ranges such as "30+ days" are not a usable match date.
        let age = age.filter(|age| (0..30).contains(age))?;
        (ats == Some("workday")).then_some(())?;
        observed.checked_sub_days(Days::new(age as u64))
    })
}

#[derive(sqlx::FromRow)]
struct LegacyPosting {
    id: String,
    company: String,
    title: String,
    location: Option<String>,
    ats: Option<String>,
    posted: Option<String>,
    age_days: Option<i64>,
    scanned_at: Option<String>,
}

async fn backfill(tx: &mut Transaction<'_, Sqlite>) -> anyhow::Result<()> {
    let rows = sqlx::query_as::<_, LegacyPosting>(
        "SELECT id, company, title, location, ats, posted, age_days, scanned_at
         FROM postings WHERE normalized_location_json IS NULL
           AND (retired_at IS NULL OR id IN (SELECT posting_id FROM applied)
                OR id IN (SELECT posting_id FROM briefs WHERE status IN ('ok', 'running')))",
    )
    .fetch_all(&mut **tx)
    .await?;
    for row in rows {
        let normalized = locations::normalize(row.location.as_deref().unwrap_or(""));
        let posted = row.posted.as_deref().and_then(date_prefix).or_else(|| {
            let observed = row.scanned_at.as_deref().and_then(date_prefix)?;
            match_date(row.ats.as_deref(), None, row.age_days, observed)
        });
        let key = posting_match_key(&row.company, &row.title, posted, &normalized);
        let location_json = serde_json::to_string(&normalized)?;
        sqlx::query(
            "UPDATE postings SET norm_city = ?, norm_region = ?, norm_country = ?, norm_lat = ?,
               norm_lon = ?, norm_remote = ?, norm_confidence = ?, posting_match_key = ?,
               normalized_location_json = ? WHERE id = ?",
        )
        .bind(normalized.city)
        .bind(normalized.region)
        .bind(normalized.country)
        .bind(normalized.coords.map(|c| c.lat))
        .bind(normalized.coords.map(|c| c.lon))
        .bind(normalized.remote)
        .bind(normalized.confidence.as_str())
        .bind(key)
        .bind(location_json)
        .bind(row.id)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Candidate {
    id: String,
    source: String,
    url: Option<String>,
    posting_match_key: Option<String>,
    duplicate_of: Option<String>,
    first_seen_at: String,
    has_text: bool,
    applied: bool,
    shortlisted: bool,
}

impl Candidate {
    fn rank(&self) -> (bool, bool, bool, i32, bool, bool, &str, &str) {
        (
            !self.applied,
            !self.shortlisted,
            self.url.is_none(),
            source_preference(&self.source),
            self.duplicate_of.is_some(),
            !self.has_text,
            &self.first_seen_at,
            &self.id,
        )
    }
}

/// Return the aliases and their canonical IDs after reconciling current rows.
/// Exact apply signatures can always merge. Matching metadata is weaker, so
/// preserve the group when it contains distinct employer requisitions.
pub(crate) async fn reconcile(
    tx: &mut Transaction<'_, Sqlite>,
) -> anyhow::Result<HashMap<String, String>> {
    backfill(tx).await?;
    let rows = sqlx::query_as::<_, Candidate>(
        "SELECT p.id, p.source, p.url, p.posting_match_key, p.duplicate_of, p.first_seen_at, p.has_text,
                a.posting_id IS NOT NULL AS applied, b.posting_id IS NOT NULL AS shortlisted
         FROM postings p LEFT JOIN applied a ON a.posting_id = p.id
            LEFT JOIN briefs b ON b.posting_id = p.id AND b.status IN ('ok', 'running')
         WHERE p.retired_at IS NULL OR a.posting_id IS NOT NULL OR b.posting_id IS NOT NULL",
    )
    .fetch_all(&mut **tx)
    .await?;

    let mut exact: HashMap<(String, bool), Vec<&Candidate>> = HashMap::new();
    for row in &rows {
        let key = row
            .url
            .as_deref()
            .and_then(apply_signature)
            .map(|(_, _, _, signature)| (signature, true))
            .unwrap_or_else(|| (row.id.clone(), row.source == "ats"));
        exact.entry(key).or_default().push(row);
    }

    let mut aliases = HashMap::new();
    let mut by_metadata: HashMap<&str, Vec<(&Candidate, bool)>> = HashMap::new();
    for ((_, direct), mut group) in exact {
        group.sort_by(|a, b| a.rank().cmp(&b.rank()));
        let canonical = group[0];
        let metadata = group
            .iter()
            .find_map(|row| row.posting_match_key.as_deref());
        if let Some(key) = metadata {
            by_metadata
                .entry(key)
                .or_default()
                .push((canonical, direct));
        }
        for alias in &group[1..] {
            aliases.insert(alias.id.as_str(), canonical.id.as_str());
        }
    }
    for mut group in by_metadata.into_values() {
        if group.iter().filter(|(_, direct)| *direct).take(2).count() == 2 {
            continue;
        }
        group.sort_by(|(a, _), (b, _)| a.rank().cmp(&b.rank()));
        for (alias, _) in &group[1..] {
            aliases.insert(alias.id.as_str(), group[0].0.id.as_str());
        }
    }

    let canonical: HashMap<_, _> = aliases
        .iter()
        .map(|(&alias, &target)| (alias, aliases.get(target).copied().unwrap_or(target)))
        .collect();
    for row in &rows {
        let target = canonical.get(row.id.as_str()).copied();
        if row.duplicate_of.as_deref() == target {
            continue;
        }
        sqlx::query("UPDATE postings SET duplicate_of = ? WHERE id = ?")
            .bind(target)
            .bind(&row.id)
            .execute(&mut **tx)
            .await?;
    }
    Ok(canonical
        .into_iter()
        .map(|(alias, target)| (alias.to_owned(), target.to_owned()))
        .collect())
}
