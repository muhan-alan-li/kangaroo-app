use anyhow::Result;
use sqlx::{FromRow, SqlitePool, sqlite::SqlitePoolOptions};

#[derive(Debug, Clone, FromRow)]
pub struct PostingRow {
    pub id: String,
    pub source: String,
    pub raw_id: Option<String>,
    pub company: String,
    pub title: String,
    pub location: Option<String>,
    pub url: Option<String>,
    pub posted: Option<String>,
    pub age_days: Option<i64>,
    pub tier: Option<String>,
    pub score: Option<i64>,
}

pub async fn posting(pool: &SqlitePool, id: &str) -> Result<Option<PostingRow>> {
    Ok(sqlx::query_as::<_, PostingRow>("SELECT id, source, raw_id, company, title, location, url, posted, age_days, tier, score FROM postings WHERE id = ?")
        .bind(id).fetch_optional(pool).await?)
}

pub async fn connect(path: &str) -> Result<SqlitePool> {
    let url = format!("sqlite://{}?mode=rwc", path);
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await?;
    for pragma in [
        "PRAGMA journal_mode=WAL",
        "PRAGMA synchronous=NORMAL",
        "PRAGMA foreign_keys=ON",
        "PRAGMA busy_timeout=5000",
    ] {
        sqlx::query(pragma).execute(&pool).await?;
    }
    Ok(pool)
}

pub async fn migrate(pool: &SqlitePool) -> Result<()> {
    MIGRATIONS.run(pool).await?;
    Ok(())
}

static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations");

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::migrate::Migrate;

    #[tokio::test]
    async fn upgrades_existing_postings_with_normalized_location_columns() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        {
            let mut conn = pool.acquire().await.unwrap();
            conn.ensure_migrations_table().await.unwrap();
            for migration in MIGRATIONS.iter().filter(|m| m.version <= 3) {
                conn.apply(migration).await.unwrap();
            }
            sqlx::query(
                "INSERT INTO postings(id, source, company, title, location, first_seen_at, last_seen_at)
                 VALUES ('existing', 'fixture', 'Company', 'Engineer', 'Vancouver, BC', '2026-11-24', '2026-11-24')",
            )
            .execute(&mut *conn)
            .await
            .unwrap();
        }
        migrate(&pool).await.unwrap();
        migrate(&pool).await.unwrap();

        let posting: (String, Option<String>, i64, String) = sqlx::query_as(
            "SELECT location, norm_city, norm_remote, norm_confidence FROM postings WHERE id = 'existing'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(posting, ("Vancouver, BC".into(), None, 0, "unknown".into()));
    }
}
