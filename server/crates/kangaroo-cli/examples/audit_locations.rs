// Audit the stored location tiers: recompute every posting's tier with the
// current data/config/filters.yaml and print the rows that disagree, plus the
// rows that no longer match a location at all. A clean run reports zero on the
// last line.
//
//   cargo run --example audit_locations -- data/state/kangaroo.db
use kangaroo_core::config::{as_value, load_filters};
use kangaroo_core::filters::location_matches;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let db = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "data/state/kangaroo.db".into());
    let filters = as_value(&load_filters("data/config/filters.yaml")?)?;
    let pool = kangaroo_core::db::connect(&db).await?;

    let rows = sqlx::query(
        "SELECT id, source, company, title, location, tier, score, scanned_at, first_seen_at
         FROM postings ORDER BY company, title",
    )
    .fetch_all(&pool)
    .await?;

    let mut null_tier = 0;
    let mut mismatch = 0;
    let mut rejected = 0;

    for r in &rows {
        use sqlx::Row;
        let id: String = r.get("id");
        let location: Option<String> = r.get("location");
        let stored: Option<String> = r.get("tier");
        let (ok, kind, computed) = location_matches(location.as_deref(), &filters);
        let stored_s = stored.clone().unwrap_or_else(|| "-".into());
        let computed_s = match (&computed, ok) {
            (Some(t), _) => t.clone(),
            (None, true) => format!("<none:{kind}>"),
            (None, false) => format!("<rejected:{kind}>"),
        };
        if !ok {
            rejected += 1;
            if stored.is_some() {
                println!(
                    "REJECTED   {id} stored={stored_s} now={computed_s} loc={:?} {} | {}",
                    location.unwrap_or_default(),
                    r.get::<String, _>("company"),
                    r.get::<String, _>("title")
                );
            }
            continue;
        }
        if stored.is_none() {
            null_tier += 1;
        } else if stored_s != computed_s {
            mismatch += 1;
        }
        if stored.as_deref() != Some(computed_s.as_str()) {
            println!(
                "STALE      {id} stored={stored_s} now={computed_s} loc={:?} score={:?} scanned_at={:?} {} | {}",
                location.unwrap_or_default(),
                r.get::<Option<i64>, _>("score"),
                r.get::<Option<String>, _>("scanned_at"),
                r.get::<String, _>("company"),
                r.get::<String, _>("title")
            );
        }
    }

    println!(
        "\nrows={} stored_tier_null={} tier_mismatch={} no_longer_matches={}",
        rows.len(),
        null_tier,
        mismatch,
        rejected
    );
    Ok(())
}
