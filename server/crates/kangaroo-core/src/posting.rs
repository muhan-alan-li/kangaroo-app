use crate::locations::Normalized;
use chrono::NaiveDate;
use regex::Regex;
use serde_json::{Map, Value};
use sha1::{Digest, Sha1};
use std::sync::OnceLock;

fn patterns() -> &'static [(&'static str, &'static str, &'static str)] {
    &[
        (
            "greenhouse",
            r#"(?i)^https?://(?:job-boards|boards)\.greenhouse\.io/([^/\"'?#]+)/jobs/(\d+)"#,
            "ats|{id}",
        ),
        (
            "ashby",
            r#"(?i)^https?://jobs\.ashbyhq\.com/([^/\"'?#]+)/([0-9a-fA-F-]{16,})"#,
            "ats|{id}",
        ),
        (
            "lever",
            r#"(?i)^https?://jobs\.lever\.co/([^/\"'?#]+)/([0-9a-fA-F-]{16,})"#,
            "ats|{id}",
        ),
        (
            "workday",
            r#"(?i)^https?://[a-z0-9-]+\.wd\d+\.myworkdayjobs\.com/(?:[a-z]{2}-[A-Z]{2}/)?([^/\"'?#]+)/job/(?:.+?/)?([^/\"'?#]+)(?:[?#].*)?$"#,
            "ats|{id}",
        ),
        (
            "workday",
            r#"(?i)^https?://wd\d+\.myworkdaysite\.com/(?:[a-z]{2}-[A-Z]{2}/)?recruiting/[^/\"'?#]+/([^/\"'?#]+)/job/(?:.+?/)?([^/\"'?#]+)(?:[?#].*)?$"#,
            "ats|{id}",
        ),
        (
            "workable",
            r#"(?i)^https?://apply\.workable\.com/([^/\"'?#]+)/j/([0-9A-Fa-f]{6,})"#,
            "ats|workable:{slug}:{id}",
        ),
        (
            "smartrecruiters",
            r#"(?i)^https?://jobs\.smartrecruiters\.com/([^/\"'?#]+)/([0-9]+)"#,
            "ats|smartrecruiters:{slug}:{id}",
        ),
        (
            "rippling",
            r#"(?i)^https?://ats\.rippling\.com/([^/\"'?#]+)/jobs/([0-9a-fA-F-]{16,})"#,
            "ats|rippling:{slug}:{id}",
        ),
        (
            "bamboohr",
            r#"(?i)^https?://([a-z0-9-]+)\.bamboohr\.com/careers/(\d+)"#,
            "ats|bamboohr:{slug}:{id}",
        ),
        (
            "recruitee",
            r#"(?i)^https?://([a-z0-9-]+)\.recruitee\.com/o/([^/\"'?#]+)"#,
            "ats|recruitee:{slug}:{id}",
        ),
        (
            "breezy",
            r#"(?i)^https?://([a-z0-9-]+)\.breezy\.hr/p/([^/\"'?#]+)"#,
            "ats|breezy:{slug}:{id}",
        ),
        (
            "teamtailor",
            r#"(?i)^https?://([a-z0-9-]+)\.teamtailor\.com/jobs/(\d+)"#,
            "ats|teamtailor:{slug}:{id}",
        ),
        (
            "icims",
            r#"(?i)^https?://([a-z0-9-]+)\.icims\.com/jobs/(\d+)"#,
            "ats|icims:{slug}:{id}",
        ),
    ]
}
static REGEXES: OnceLock<Vec<Regex>> = OnceLock::new();
pub fn apply_signature(url: &str) -> Option<(String, String, String, String)> {
    let regs = REGEXES.get_or_init(|| {
        patterns()
            .iter()
            .map(|p| Regex::new(p.1).unwrap())
            .collect()
    });
    for ((vendor, _, template), re) in patterns().iter().zip(regs) {
        if let Some(c) = re.captures(url) {
            let slug = c.get(1)?.as_str().to_owned();
            let id = c.get(2)?.as_str().to_owned();
            let key = template
                .replace("{vendor}", vendor)
                .replace("{slug}", &slug.to_lowercase())
                .replace("{id}", &id);
            return Some(((*vendor).into(), slug, id, key));
        }
    }
    None
}

pub const SOURCE_PREFERENCE: &[(&str, i32)] = &[
    ("ats", 0),
    ("newgrad_json", 1),
    ("startups_gallery", 1),
    ("newgrad_list", 2),
    ("remotive", 2),
    ("jobbank", 2),
    ("linkedin", 3),
];

pub fn source_preference(source: &str) -> i32 {
    SOURCE_PREFERENCE
        .iter()
        .find(|(name, _)| *name == source)
        .map_or(5, |(_, rank)| *rank)
}

/// A second way to identify cross-posts, whose URLs and vendor IDs can differ.
/// Only compare dated postings from a named employer with a specific location.
pub fn posting_match_key(
    company: &str,
    title: &str,
    posted: Option<NaiveDate>,
    location: &Normalized,
) -> Option<String> {
    let posted = posted?;
    let country = location.country.as_deref()?;
    if location.multiple || !matches!(country, "CA" | "US") {
        return None;
    }
    let company = matching_words(company);
    let title = matching_words(title);
    if company.is_empty() || company == "unknown" || title.is_empty() {
        return None;
    }
    let place = if location.remote {
        ("remote", "", country)
    } else {
        (
            location.city.as_deref()?,
            location.region.as_deref()?,
            country,
        )
    };
    Some(serde_json::json!([company, title, posted.to_string(), place]).to_string())
}

fn matching_words(value: &str) -> String {
    let lower = value.to_lowercase();
    lower
        .split(|c: char| !c.is_alphanumeric() && !matches!(c, '+' | '#' | '/' | '&'))
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Copy the richer description only between copies of the same requisition.
fn preserve_description(kept: &mut Value, other: &Value) {
    let Some(text) = other
        .get("description")
        .and_then(Value::as_str)
        .filter(|s| {
            !s.trim().is_empty()
                && !s
                    .trim()
                    .eq_ignore_ascii_case(other["title"].as_str().unwrap_or("").trim())
        })
    else {
        return;
    };
    let current = kept
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let current_is_title = current
        .trim()
        .eq_ignore_ascii_case(kept["title"].as_str().unwrap_or("").trim());
    if current_is_title || text.trim().chars().count() > current.trim().chars().count() {
        kept["description"] = Value::String(text.to_owned());
        kept["description_source"] = other
            .get("description_source")
            .or_else(|| other.get("source"))
            .cloned()
            .unwrap_or(Value::Null);
    }
}

pub fn collapse_requisitions(postings: Vec<Value>) -> Vec<Value> {
    let mut order: Vec<String> = Vec::new();
    let mut kept: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    let mut keys: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for mut p in postings {
        let id = p.get("id").and_then(Value::as_str).unwrap_or("").to_owned();
        let key = p
            .get("url")
            .and_then(Value::as_str)
            .and_then(apply_signature)
            .map(|x| x.3);
        let Some(key) = key else {
            match kept.entry(id.clone()) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    order.push(id);
                    let _ = entry.insert(p);
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    preserve_description(entry.get_mut(), &p);
                }
            }
            continue;
        };
        if let Some(prior_id) = keys.get(&key).cloned() {
            let src = p.get("source").and_then(Value::as_str).unwrap_or("");
            let old = kept
                .get(&prior_id)
                .and_then(|v| v.get("source"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if source_preference(src) < source_preference(old) {
                if let Some(previous) = kept.remove(&prior_id) {
                    preserve_description(&mut p, &previous);
                }
                order.retain(|existing| existing != &prior_id);
                if !kept.contains_key(&id) {
                    order.push(id.clone());
                }
                let _ = kept.insert(id.clone(), p);
                let _ = keys.insert(key, id);
            } else if let Some(previous) = kept.get_mut(&prior_id) {
                preserve_description(previous, &p);
            }
        } else {
            let _ = keys.insert(key, id.clone());
            if !kept.contains_key(&id) {
                order.push(id.clone());
            }
            match kept.entry(id) {
                std::collections::hash_map::Entry::Vacant(entry) => {
                    entry.insert(p);
                }
                std::collections::hash_map::Entry::Occupied(mut entry) => {
                    // A recognized URL may follow the same ID without one, but
                    // do not join two distinct recognized requisitions.
                    if entry
                        .get()
                        .get("url")
                        .and_then(Value::as_str)
                        .and_then(apply_signature)
                        .is_none()
                    {
                        preserve_description(entry.get_mut(), &p);
                    }
                }
            }
        }
    }
    order
        .into_iter()
        .filter_map(|id| kept.remove(&id))
        .collect()
}
// Mirrors Python's make_posting fixture contract, whose fields are independent inputs.
#[allow(clippy::too_many_arguments)]
pub fn make_posting(
    source: &str,
    company: &str,
    title: &str,
    location: &str,
    url: Option<&str>,
    posted: Option<&str>,
    age_days: Option<i64>,
    salary: Option<&str>,
    ats: Option<&str>,
    raw_id: Option<&str>,
    extra: Option<&Value>,
    dedupe_key: Option<&str>,
) -> Value {
    let key = dedupe_key
        .filter(|key| !key.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            raw_id
                .filter(|id| !id.is_empty())
                .map(|id| format!("{source}|{id}"))
        })
        .unwrap_or_else(|| format!("{company}|{title}|{location}").to_lowercase());
    let id = format!("{:x}", Sha1::digest(key.as_bytes()));
    let mut m = Map::new();
    let _ = m.insert("id".into(), Value::String(id[..16].into()));
    let _ = m.insert("source".into(), source.into());
    let _ = m.insert("company".into(), company.trim().into());
    let _ = m.insert("title".into(), title.trim().into());
    let _ = m.insert("location".into(), location.trim().into());
    for (k, v) in [
        ("url", url),
        ("salary", salary),
        ("ats", ats),
        ("posted", posted),
        ("raw_id", raw_id),
    ] {
        let _ = m.insert(k.into(), v.map_or(Value::Null, |x| x.into()));
    }
    let _ = m.insert(
        "age_days".into(),
        age_days.map_or(Value::Null, |x| x.into()),
    );
    let mut result = Value::Object(m);
    if let (Some(extra), Some(out)) = (extra.and_then(Value::as_object), result.as_object_mut()) {
        for (key, value) in extra {
            let _ = out.insert(key.clone(), value.clone());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locations::normalize;

    #[test]
    fn exact_requisition_merge_keeps_richer_description_in_either_order() {
        let rich = serde_json::json!({"id":"rich", "source":"newgrad_json", "url":"https://boards.greenhouse.io/acme/jobs/123", "description":"Responsibilities and requirements", "description_source":"feed"});
        let preferred = serde_json::json!({"id":"preferred", "source":"ats", "url":"https://boards.greenhouse.io/acme/jobs/123", "description":"Detailed description"});
        for inputs in [
            vec![rich.clone(), preferred.clone()],
            vec![preferred.clone(), rich.clone()],
        ] {
            let result = collapse_requisitions(inputs);
            assert_eq!(result.len(), 1);
            assert_eq!(result[0]["id"], "preferred");
            assert_eq!(
                result[0]["description"],
                "Responsibilities and requirements"
            );
            assert_eq!(result[0]["description_source"], "feed");
        }
        let unrelated = serde_json::json!({"id":"other", "source":"ats", "url":"https://boards.greenhouse.io/acme/jobs/124", "description":"Different role"});
        assert_eq!(collapse_requisitions(vec![preferred, unrelated]).len(), 2);
    }

    #[test]
    fn same_id_without_signature_preserves_description() {
        let first = serde_json::json!({"id":"p", "source":"feed", "url":"https://example.com/p", "description":""});
        let second = serde_json::json!({"id":"p", "source":"board", "url":"https://example.com/p", "description":"Build software with Rust"});
        let result = collapse_requisitions(vec![first, second]);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0]["description"], "Build software with Rust");
        assert_eq!(result[0]["description_source"], "board");
    }

    #[test]
    fn matching_keys_require_employer_day_and_specific_location() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let role = "Full-Stack Engineer";
        let key = |company: &str, date, raw: &str| {
            posting_match_key(company, role, date, &normalize(raw))
        };
        let vancouver = key("Acme", Some(day), "Vancouver, BC");
        assert_eq!(
            vancouver,
            posting_match_key(
                "ACME",
                "Full Stack Engineer",
                Some(day),
                &normalize("Vancouver BC")
            )
        );
        assert_ne!(
            vancouver,
            key("Another Employer", Some(day), "Vancouver, BC")
        );
        assert_ne!(vancouver, key("Acme", day.pred_opt(), "Vancouver, BC"));
        assert_ne!(vancouver, key("Acme", Some(day), "Vancouver, WA"));
        assert_ne!(
            key("Acme", Some(day), "Remote CA"),
            key("Acme", Some(day), "Remote US")
        );
        assert_eq!(key("Unknown", Some(day), "Vancouver, BC"), None);
        assert_eq!(key("Acme", None, "Vancouver, BC"), None);
        assert_eq!(key("Acme", Some(day), "Remote"), None);
        assert_eq!(key("Acme", Some(day), "Vancouver, BC | Seattle, WA"), None);
    }
}
