use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Duration, Local, NaiveTime, SecondsFormat, Utc, Weekday};
use serde_json::{Value, json};
use sqlx::{Row, SqlitePool};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::PathBuf,
    thread::{self, JoinHandle},
    time::Duration as StdDuration,
};
use tokio::{sync::watch, task::JoinSet};

mod dedupe;

pub use kangaroo_protocol::{
    BriefDetail, Command, DashboardSnapshot, EngineEvent, ErrorKind, LastScan, PostingDetail,
    PostingRow, Profile, ScanMode, ScanState, Settings, TierOption,
};

mod descriptions;
mod scan;
mod summary;

const MAX_BRIEF_JOBS: usize = 3;

pub use scan::{ScanOutcome, run as run_scan_once};
pub mod boardstate;

pub struct EngineHandle {
    pub commands: flume::Sender<Command>,
    pub events: flume::Receiver<EngineEvent>,
    cancel: watch::Sender<bool>,
    join: Option<JoinHandle<()>>,
}
impl EngineHandle {
    pub fn shutdown(mut self) -> Result<()> {
        let _ = self.cancel.send(true);
        if let Some(join) = self.join.take() {
            join.join()
                .map_err(|_| anyhow::anyhow!("engine thread panicked"))?;
        }
        Ok(())
    }
}
impl Drop for EngineHandle {
    fn drop(&mut self) {
        let _ = self.cancel.send(true);
    }
}

pub struct Engine;
impl Engine {
    pub fn spawn(db_path: PathBuf) -> Result<EngineHandle> {
        let (commands, command_rx) = flume::unbounded();
        let (event_tx, events) = flume::unbounded();
        let (cancel, cancel_rx) = watch::channel(false);
        let thread_cancel = cancel.clone();
        let command_sender = commands.clone();
        let join = thread::Builder::new()
            .name("kangaroo-engine".into())
            .spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build();
                match runtime {
                    Ok(runtime) => runtime.block_on(run_engine(
                        db_path,
                        command_sender,
                        command_rx,
                        event_tx,
                        cancel_rx,
                    )),
                    Err(error) => {
                        let _ = event_tx.send(EngineEvent::Error {
                            kind: ErrorKind::General,
                            message: error.to_string(),
                            source: "runtime".into(),
                        });
                    }
                }
            })
            .context("could not start engine thread")?;
        Ok(EngineHandle {
            commands,
            events,
            cancel: thread_cancel,
            join: Some(join),
        })
    }
}

async fn run_engine(
    db_path: PathBuf,
    command_sender: flume::Sender<Command>,
    commands: flume::Receiver<Command>,
    events: flume::Sender<EngineEvent>,
    mut shutdown: watch::Receiver<bool>,
) {
    let mut pool: Option<SqlitePool> = None;
    let mut scan_state = ScanState::Idle;
    let config_files = read_config_files();
    match open_database(&db_path).await {
        Ok(p) => {
            if let Err(error) = kangaroo_brief::chain::recover_interrupted(&p).await {
                emit_error(
                    &events,
                    ErrorKind::General,
                    error.to_string(),
                    "brief recovery",
                );
            }
            pool = Some(p);
        }
        Err(e) => emit_error(&events, ErrorKind::General, format!("{e:#}"), "database"),
    }
    emit_dashboard(
        &events,
        snapshot(&pool, &db_path, read_config_files(), scan_state.clone()).await,
    );
    let mut updating = false;
    let mut scanning = false;
    let mut scan_cancel: Option<watch::Sender<bool>> = None;
    let mut next = next_slot(Local::now());
    let (done_tx, done_rx) = flume::unbounded::<ScanState>();
    let mut brief_queue: VecDeque<(String, bool)> = VecDeque::new();
    let mut pending_briefs = HashSet::new();
    let mut brief_tasks = JoinSet::new();
    let mut brief_task_ids = HashMap::new();
    loop {
        if updating && !scanning && brief_queue.is_empty() && brief_tasks.is_empty() {
            break;
        }
        let mut brief_started = false;
        while brief_tasks.len() < MAX_BRIEF_JOBS {
            let Some((posting_id, rewrite)) = brief_queue.pop_front() else {
                break;
            };
            let claim = match pool.as_ref() {
                Some(pool) => kangaroo_brief::chain::claim(pool, &posting_id, rewrite).await,
                None => Err(anyhow::anyhow!("The database is unavailable.")),
            };
            match claim {
                Ok(true) => {
                    let task = brief_tasks.spawn(run_brief(
                        pool.as_ref()
                            .expect("a claim requires an open database")
                            .clone(),
                        posting_id.clone(),
                    ));
                    brief_task_ids.insert(task.id(), posting_id);
                    brief_started = true;
                }
                result => {
                    pending_briefs.remove(&posting_id);
                    let state = if let Err(error) = result {
                        emit_error(&events, ErrorKind::General, error.to_string(), "brief");
                        "failed"
                    } else {
                        "skipped"
                    };
                    let _ = events.send(EngineEvent::BriefUpdated {
                        posting_id,
                        state: state.into(),
                    });
                }
            }
        }
        if brief_started {
            emit_dashboard(
                &events,
                snapshot(&pool, &db_path, config_files, scan_state.clone()).await,
            );
        }
        let wait = next
            .signed_duration_since(Local::now())
            .to_std()
            .unwrap_or(StdDuration::ZERO);
        tokio::select! {
            changed = shutdown.changed() => { if changed.is_err() || *shutdown.borrow() { if let Some(tx) = &scan_cancel { let _ = tx.send(true); } break; } }
            _ = tokio::time::sleep(wait) => {
                next = next_slot(Local::now());
                // A scheduled run needs a finished profile. During setup the
                // window is showing the form, and a run under half a profile
                // would only fill the table with the wrong postings.
                let ready = kangaroo_core::profile::active_profile(
                    &kangaroo_core::profile::root(),
                )
                .is_some();
                if !updating && !scanning && ready {
                    let _ = command_sender.send(Command::Scan { mode: ScanMode::Quick });
                }
            }
            final_state = done_rx.recv_async(), if scanning => {
                scanning = false;
                scan_cancel = None;
                if let Ok(state) = final_state {
                    scan_state = state.clone();
                    emit_dashboard(&events, snapshot(&pool, &db_path, config_files, scan_state.clone()).await);
                    let _ = events.send(EngineEvent::ScanStatus(state));
                }
            }
            result = brief_tasks.join_next_with_id(), if !brief_tasks.is_empty() => {
                if let Some(result) = result {
                    let (task_id, result) = match result {
                        Ok((task_id, result)) => (task_id, result),
                        Err(error) => (error.id(), Err(error.into())),
                    };
                    if let Some(posting_id) = brief_task_ids.remove(&task_id) {
                        pending_briefs.remove(&posting_id);
                        let state = match result {
                            Ok(true) => "ok",
                            Ok(false) => "failed",
                            Err(error) => {
                                let message = "The brief could not be saved. Retry Brief to try again.";
                                eprintln!("[brief] {posting_id}: {error:#}");
                                if let Some(pool) = &pool
                                    && let Err(error) = kangaroo_brief::chain::record_failure(
                                        pool, &posting_id, "Brief job", message, None,
                                    ).await
                                {
                                    eprintln!("[brief] could not release {posting_id}: {error:#}");
                                }
                                emit_error(&events, ErrorKind::General, message.into(), "brief");
                                "failed"
                            }
                        };
                        let _ = events.send(EngineEvent::BriefUpdated { posting_id, state: state.into() });
                        emit_dashboard(&events, snapshot(&pool, &db_path, config_files, scan_state.clone()).await);
                    }
                }
            }
            command = commands.recv_async() => match command {
                Ok(Command::PrepareUpdate) => { updating = true; }
                Ok(Command::CancelUpdate) => { updating = false; }
                Ok(Command::ConfirmUpdateReady) => {}
                Ok(_) if updating => { emit_error(&events, ErrorKind::Busy, "The app is preparing an update.".into(), "update"); }
                Ok(Command::Scan { mode }) => {
                    if scanning { emit_error(&events, ErrorKind::Busy, "a scan is already running".into(), "scan"); continue; }
                    match acquire_scan_lock(&db_path) {
                        Ok(lock) => {
                            scanning = true;
                            scan_state = ScanState::Running { mode };
                            let (cancel_tx, cancel_rx) = watch::channel(false);
                            scan_cancel = Some(cancel_tx);
                            let p = pool.clone(); let tx = events.clone(); let done = done_tx.clone();
                            let path = db_path.clone();
                            let _ = events.send(EngineEvent::ScanStatus(scan_state.clone()));
                            tokio::spawn(async move { run_scan(ScanJob { pool: p, db_path: path, mode, lock, events: tx, done, cancel: cancel_rx }).await; });
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => emit_error(&events, ErrorKind::Busy, "another process holds the scan lock".into(), "scan"),
                        Err(e) => emit_error(&events, ErrorKind::General, e.to_string(), "scan"),
                    }
                }
                Ok(Command::CancelScan) => { if let Some(tx) = &scan_cancel { let _ = tx.send(true); } }
                Ok(Command::RefreshConfig) => {
                    let count = read_config_files();
                    emit_dashboard(&events, snapshot(&pool, &db_path, count, scan_state.clone()).await);
                }
                Ok(Command::Snapshot) => {
                    let count = read_config_files();
                    emit_dashboard(&events, snapshot(&pool, &db_path, count, scan_state.clone()).await);
                }
                Ok(Command::MakeBrief { posting_id }) => {
                    if pending_briefs.insert(posting_id.clone()) {
                        brief_queue.push_back((posting_id, true));
                    }
                }
                Ok(Command::PostingDetail { posting_id }) => {
                    if let Some(pool) = &pool
                        && let Some(detail) = posting_detail(pool, &posting_id).await
                    {
                        let _ = events.send(EngineEvent::PostingDetail(detail));
                    }
                }
                Ok(Command::MakeBriefs { posting_ids }) => {
                    for posting_id in posting_ids {
                        if pending_briefs.insert(posting_id.clone()) {
                            brief_queue.push_back((posting_id, false));
                        }
                    }
                }
                Ok(Command::Apply { posting_id }) => {
                    if let Some(pool) = &pool {
                        apply(pool, &posting_id).await;
                        emit_dashboard(
                            &events,
                            snapshot(&Some(pool.clone()), &db_path, config_files, scan_state.clone())
                                .await,
                        );
                    }
                }
                Ok(Command::Unapply { posting_ids }) => {
                    if let Some(pool) = &pool {
                        unapply(pool, &posting_ids).await;
                        emit_dashboard(
                            &events,
                            snapshot(&Some(pool.clone()), &db_path, config_files, scan_state.clone())
                                .await,
                        );
                    }
                }
                Ok(Command::SaveProfile {
                    profile,
                    resume_text,
                }) => {
                    let root = kangaroo_core::profile::root();
                    let profile = (*profile).complete();
                    let mut failures: Vec<String> = Vec::new();
                    if let Some(text) = resume_text.as_deref()
                        && let Err(error) = kangaroo_core::profile::save_resume(&root, text)
                    {
                        let message = format!("{error:#}");
                        emit_error(&events, ErrorKind::General, message.clone(), "profile");
                        failures.push(message);
                    }
                    match kangaroo_core::profile::save_profile(&root, &profile) {
                        Ok(path) => {
                            eprintln!("[profile] wrote {}", path.display());
                            // Discard results still being prepared against the
                            // previous search before re-filtering stored rows.
                            if let Some(tx) = &scan_cancel {
                                let _ = tx.send(true);
                            }
                            if let Some(pool) = &pool
                                && let Err(error) = refilter(
                                    pool, &kangaroo_core::profile::filters_document(&root),
                                ).await
                            {
                                failures.push(format!("Could not refresh stored postings: {error}"));
                            }
                        }
                        Err(error) => {
                            let message = format!("{error:#}");
                            emit_error(&events, ErrorKind::General, message.clone(), "profile");
                            failures.push(message);
                        }
                    }
                    emit_dashboard(
                        &events,
                        snapshot(&pool, &db_path, config_files, scan_state.clone()).await,
                    );
                    let ok = failures.is_empty();
                    let message = if ok {
                        "Profile saved. The next scan uses it.".to_owned()
                    } else {
                        format!("Could not save. {}", failures.join(" "))
                    };
                    let _ = events.send(EngineEvent::ProfileSaved { ok, message });
                }
                Ok(Command::LoadResume) => {
                    let root = kangaroo_core::profile::root();
                    let profile = kangaroo_core::profile::load_profile(&root).ok().flatten();
                    let text = kangaroo_core::profile::resume_text(&root, profile.as_ref());
                    let _ = events.send(EngineEvent::Resume {
                        text: Some(text).filter(|text| !text.starts_with("(resume")),
                    });
                }
                Ok(Command::SaveDeepSeekKey { key }) => {
                    let ok = kangaroo_brief::llm::save_deepseek_key(&key).is_ok();
                    if ok {
                        emit_dashboard(
                            &events,
                            snapshot(&pool, &db_path, config_files, scan_state.clone()).await,
                        );
                    }
                    let _ = events.send(EngineEvent::DeepSeekKeySaved { ok });
                }
                Ok(Command::ListInferenceModels { request_id, settings, key }) => {
                    let pool = pool.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        let result = match pool {
                            Some(pool) => tokio::time::timeout(
                                StdDuration::from_secs(30),
                                kangaroo_brief::inference::list_models(&pool, settings, key),
                            )
                            .await
                            .map_err(|_| anyhow::anyhow!("Loading the models timed out."))
                            .and_then(|result| result),
                            None => Err(anyhow::anyhow!("The database is unavailable.")),
                        };
                        let (models, error) = match result {
                            Ok(models) => (models, None),
                            Err(error) => (Vec::new(), Some(error.to_string())),
                        };
                        let _ = events.send(EngineEvent::InferenceModels { request_id, models, error });
                    });
                }
                Ok(Command::CheckInference { request_id, settings, key }) => {
                    let pool = pool.clone();
                    let events = events.clone();
                    tokio::spawn(async move {
                        let result = match pool {
                            Some(pool) => tokio::time::timeout(
                                StdDuration::from_secs(30),
                                kangaroo_brief::inference::check(&pool, settings, key),
                            ).await.map_err(|_| anyhow::anyhow!("Generation test timed out. Check the endpoint and try again."))
                             .and_then(|result| result),
                            None => Err(anyhow::anyhow!("The database is unavailable.")),
                        };
                        let error = result.err().map(|error| format!("{error:#}"));
                        let _ = events.send(EngineEvent::InferenceChecked { request_id, error });
                    });
                }
                Ok(Command::SaveInference { request_id, settings, key }) => {
                    let result = match &pool {
                        Some(pool) => kangaroo_brief::inference::save(pool, settings, &key).await,
                        None => Err(anyhow::anyhow!("The database is unavailable.")),
                    };
                    if result.is_ok() {
                        emit_dashboard(
                            &events,
                            snapshot(&pool, &db_path, config_files, scan_state.clone()).await,
                        );
                    }
                    let error = result.err().map(|error| error.to_string());
                    let _ = events.send(EngineEvent::InferenceSaved { request_id, error });
                }
                Ok(Command::SaveSettings { settings }) => {
                    if let Some(pool) = &pool {
                        let mut values = settings.values;
                        if let Some(object) = values.as_object_mut() {
                            // Older clients may still submit the key with Settings.
                            if let Some(key) = object.remove("deepseek_api_key")
                                && let Some(key) = key.as_str().filter(|key| !key.is_empty())
                                && kangaroo_brief::llm::save_deepseek_key(key).is_err()
                            {
                                emit_error(
                                    &events,
                                    ErrorKind::General,
                                    "could not store the model key in the Keychain".into(),
                                    "settings",
                                );
                            }
                        }
                        let stamp = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
                        let _ = sqlx::query(
                            "INSERT INTO settings(key,value_json,updated_at) VALUES('app',?,?)
                             ON CONFLICT(key) DO UPDATE SET value_json=json_patch(settings.value_json, excluded.value_json),
                                updated_at=excluded.updated_at",
                        )
                        .bind(values.to_string())
                        .bind(stamp)
                        .execute(pool)
                        .await;
                        emit_dashboard(
                            &events,
                            snapshot(&Some(pool.clone()), &db_path, config_files, scan_state.clone())
                                .await,
                        );
                    }
                }
                Err(_) => break,
            },
        }
    }
    brief_tasks.shutdown().await;
    if scanning {
        if let Some(tx) = scan_cancel {
            let _ = tx.send(true);
        }
        let _ = done_rx.recv_async().await;
    }
    if let Some(pool) = pool {
        pool.close().await;
    }
    if updating {
        let _ = events.send(EngineEvent::UpdateReady {});
    }
}

struct ScanJob {
    pool: Option<SqlitePool>,
    db_path: PathBuf,
    mode: ScanMode,
    lock: std::fs::File,
    events: flume::Sender<EngineEvent>,
    done: flume::Sender<ScanState>,
    cancel: watch::Receiver<bool>,
}
async fn run_scan(job: ScanJob) {
    let ScanJob {
        pool,
        db_path,
        mode,
        lock,
        events,
        done,
        cancel,
    } = job;
    let result = async {
        let pool = match pool {
            Some(pool) => pool,
            None => open_database(&db_path).await?,
        };
        let mode = match mode {
            ScanMode::Quick => "quick",
            ScanMode::Full => "full",
        };
        scan::run(&pool, mode, &events, &cancel, &[]).await
    }
    .await;
    drop(lock);
    match result {
        Ok(_) => {
            let _ = done.send(ScanState::Idle);
        }
        Err(error) => {
            let message = error.to_string();
            emit_error(&events, ErrorKind::General, message.clone(), "scan");
            let _ = done.send(ScanState::Error(message));
        }
    }
}

/// Opens the engine's database, creating the file and any missing parent
/// directory, then runs the migrations. A missing database is not an error:
/// the engine creates it the first time it starts.
async fn open_database(path: &std::path::Path) -> Result<SqlitePool> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
    }
    let path = path
        .to_str()
        .with_context(|| format!("database path is not UTF-8: {}", path.display()))?;
    let pool = kangaroo_core::db::connect(path).await?;
    kangaroo_core::db::migrate(&pool).await?;
    Ok(pool)
}
async fn snapshot(
    pool: &Option<SqlitePool>,
    path: &std::path::Path,
    config_files: usize,
    scan_state: ScanState,
) -> DashboardSnapshot {
    let (inference, briefs_enabled) =
        kangaroo_brief::llm::dashboard_connection(pool.as_ref()).await;
    let mut out = DashboardSnapshot {
        live_postings: 0,
        seen_count: 0,
        last_scan: None,
        database_path: path.display().to_string(),
        has_database: pool.is_some(),
        config_files,
        scan_state,
        open: Vec::new(),
        shortlisted: Vec::new(),
        applied: Vec::new(),
        briefs_enabled,
        inference,
        supports_inference: true,
        board_total: 0,
        board_ok: 0,
        board_failing: 0,
        board_broken: 0,
        settings: serde_json::Value::Null,
        profile: kangaroo_core::profile::load_profile(&kangaroo_core::profile::root())
            .ok()
            .flatten(),
        tiers: tier_options(),
    };
    if let Some(pool) = pool {
        out.live_postings = sqlx::query(
            "SELECT COUNT(*) AS n FROM postings WHERE retired_at IS NULL AND duplicate_of IS NULL",
        )
        .fetch_one(pool)
        .await
        .ok()
        .and_then(|r| r.try_get("n").ok())
        .unwrap_or(0);
        out.seen_count = sqlx::query("SELECT COUNT(*) AS n FROM seen")
            .fetch_one(pool)
            .await
            .ok()
            .and_then(|r| r.try_get("n").ok())
            .unwrap_or(0);
        out.settings = sqlx::query("SELECT value_json FROM settings WHERE key = 'app'")
            .fetch_optional(pool)
            .await
            .ok()
            .flatten()
            .and_then(|row| row.try_get::<String, _>("value_json").ok())
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(serde_json::Value::Null);
        out.last_scan = sqlx::query(
            "SELECT mode,status,started_at,finished_at FROM scan_runs ORDER BY id DESC LIMIT 1",
        )
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|r| LastScan {
            mode: r.get("mode"),
            status: r.get("status"),
            started_at: r.get("started_at"),
            finished_at: r.get("finished_at"),
        });

        let open = sqlx::query(
            "SELECT p.id,p.company,p.title,p.location,p.url,p.source,p.ats,p.tier,p.score,
                p.age_days,p.posted,p.expires_on,p.has_text,p.normalized_location_json,
                CASE WHEN b.started_at IS NOT NULL THEN 'running' ELSE b.status END AS brief_status
             FROM postings p LEFT JOIN briefs b ON b.posting_id = p.id
             WHERE p.retired_at IS NULL
               AND p.duplicate_of IS NULL
               AND (b.status IS NULL OR b.status IN ('failed', 'running'))
               AND NOT EXISTS (SELECT 1 FROM applied a WHERE a.posting_id = p.id)
             ORDER BY (p.score IS NULL), p.score DESC, (p.age_days IS NULL), p.age_days ASC",
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default();
        out.open = open.iter().map(posting_row).collect();

        let shortlisted = sqlx::query(
            "SELECT p.id,p.company,p.title,p.location,p.url,p.source,p.ats,p.tier,p.score,
                p.age_days,p.posted,p.expires_on,p.has_text,p.normalized_location_json,
                CASE WHEN b.started_at IS NOT NULL THEN 'running' ELSE b.status END AS brief_status
             FROM postings p JOIN briefs b ON b.posting_id = p.id
             WHERE b.status = 'ok'
               AND p.duplicate_of IS NULL
               AND NOT EXISTS (SELECT 1 FROM applied a WHERE a.posting_id = p.id)
             ORDER BY (b.started_at IS NOT NULL) DESC, (p.score IS NULL), p.score DESC",
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default();
        out.shortlisted = shortlisted.iter().map(posting_row).collect();

        let applied = sqlx::query(
            "SELECT a.posting_id,a.applied_at,a.snapshot_json,p.normalized_location_json
             FROM applied a LEFT JOIN postings p ON p.id = a.posting_id ORDER BY a.applied_at DESC",
        )
        .fetch_all(pool)
        .await
        .unwrap_or_default();
        out.applied = applied.iter().filter_map(applied_row).collect();

        for row in sqlx::query("SELECT status, COUNT(*) AS n FROM board_health GROUP BY status")
            .fetch_all(pool)
            .await
            .unwrap_or_default()
        {
            let n: i64 = row.get("n");
            out.board_total += n;
            match row.get::<Option<String>, _>("status").as_deref() {
                Some("ok") => out.board_ok += n,
                Some("broken") => out.board_broken += n,
                _ => out.board_failing += n,
            }
        }
    }
    out
}

fn posting_row(row: &sqlx::sqlite::SqliteRow) -> PostingRow {
    let age_days: Option<i64> = row.get("age_days");
    let posted: Option<String> = row.get::<Option<String>, _>("posted").or_else(|| {
        age_days.map(|age| {
            (Utc::now().date_naive() - Duration::days(age))
                .format("%Y-%m-%d")
                .to_string()
        })
    });
    let location: Option<String> = row.get("location");
    PostingRow {
        id: row.get("id"),
        company: row.get("company"),
        title: row.get("title"),
        normalized_location: normalized_location(row, location.as_deref()),
        location,
        url: row.get("url"),
        source: row.get("source"),
        ats: row.get("ats"),
        tier: row.get("tier"),
        score: row.get("score"),
        age_days,
        posted,
        expires_on: row.get("expires_on"),
        brief_status: row.get("brief_status"),
        has_text: row.get::<i64, _>("has_text") != 0,
        applied_at: None,
    }
}

fn applied_row(row: &sqlx::sqlite::SqliteRow) -> Option<PostingRow> {
    let snapshot: Value =
        serde_json::from_str(row.get::<String, _>("snapshot_json").as_str()).ok()?;
    let text = |key: &str| snapshot.get(key).and_then(Value::as_str).map(str::to_owned);
    let location = text("location");
    Some(PostingRow {
        id: text("id").or_else(|| Some(row.get::<String, _>("posting_id")))?,
        company: text("company").unwrap_or_default(),
        title: text("title").unwrap_or_default(),
        normalized_location: normalized_location(row, location.as_deref()),
        location,
        url: text("url"),
        source: text("source").unwrap_or_default(),
        ats: text("ats"),
        tier: text("tier"),
        score: snapshot.get("score").and_then(Value::as_i64),
        age_days: snapshot.get("age_days").and_then(Value::as_i64),
        posted: text("posted"),
        expires_on: text("expires_on"),
        brief_status: text("brief_status"),
        has_text: snapshot
            .get("has_text")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        applied_at: Some(row.get::<String, _>("applied_at")),
    })
}

fn normalized_location(
    row: &sqlx::sqlite::SqliteRow,
    raw: Option<&str>,
) -> Option<kangaroo_core::locations::Normalized> {
    row.get::<Option<String>, _>("normalized_location_json")
        .and_then(|text| serde_json::from_str::<kangaroo_core::locations::Normalized>(&text).ok())
        .map(|location| location.with_legacy_alternatives(raw.unwrap_or("")))
        .or_else(|| raw.map(kangaroo_core::locations::normalize))
}

/// One posting with everything the drawer draws: the table's columns, the
/// cached text, and the brief when one exists.
async fn posting_detail(pool: &SqlitePool, posting_id: &str) -> Option<PostingDetail> {
    let row = sqlx::query(
        "SELECT p.id,p.company,p.title,p.location,p.url,p.source,p.ats,p.tier,p.score,
            p.age_days,p.posted,p.expires_on,p.has_text,p.normalized_location_json,
            CASE WHEN b.started_at IS NOT NULL THEN 'running' ELSE b.status END AS brief_status,
            p.raw_id,p.salary_raw,p.keywords_json,p.skills_have_json,p.skills_gap_json,
            p.emails_json,p.level_ii,p.requires_us_work_auth,p.below_comp_floor,
            p.first_seen_at,p.last_seen_at
         FROM postings p LEFT JOIN briefs b ON b.posting_id = p.id
         WHERE p.id = ?",
    )
    .bind(posting_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten();
    let Some(row) = row else {
        // Applied entries retain a snapshot even after their live posting is retired.
        let archived = sqlx::query(
            "SELECT a.posting_id,a.applied_at,a.snapshot_json,p.normalized_location_json
             FROM applied a LEFT JOIN postings p ON p.id = a.posting_id WHERE a.posting_id = ?",
        )
        .bind(posting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()?;
        let posting = applied_row(&archived)?;
        let description = sqlx::query("SELECT text,source FROM descriptions WHERE posting_id = ?")
            .bind(posting_id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
        let text: Option<String> = description.as_ref().and_then(|row| row.get("text"));
        let summary = summary::extract(text.as_deref().unwrap_or_default());
        return Some(PostingDetail {
            row: posting,
            raw_id: None,
            salary_raw: None,
            keywords: vec![],
            skills_have: vec![],
            skills_gap: vec![],
            emails: vec![],
            level_ii: false,
            requires_us_work_auth: false,
            below_comp_floor: false,
            first_seen_at: None,
            last_seen_at: None,
            description: text,
            description_source: description.as_ref().and_then(|row| row.get("source")),
            summary,
            brief: None,
        });
    };

    let description = sqlx::query("SELECT text, source FROM descriptions WHERE posting_id = ?")
        .bind(posting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten();
    let text = description
        .as_ref()
        .and_then(|row| row.get::<Option<String>, _>("text"))
        .filter(|text| !text.trim().is_empty());

    let brief = sqlx::query(
        "SELECT status,engine,generated_at,payload_json,error FROM briefs WHERE posting_id = ?",
    )
    .bind(posting_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .map(|row| BriefDetail {
        status: row.get("status"),
        engine: row.get("engine"),
        generated_at: row.get("generated_at"),
        error: row.get("error"),
        payload: row
            .get::<Option<String>, _>("payload_json")
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or(Value::Null),
    });

    let applied_at: Option<String> =
        sqlx::query_scalar("SELECT applied_at FROM applied WHERE posting_id = ?")
            .bind(posting_id)
            .fetch_optional(pool)
            .await
            .ok()
            .flatten();
    let mut posting = posting_row(&row);
    posting.applied_at = applied_at;
    let summary = summary::extract(text.as_deref().unwrap_or_default());
    Some(PostingDetail {
        row: posting,
        raw_id: row.get("raw_id"),
        salary_raw: row.get("salary_raw"),
        keywords: string_list(row.get("keywords_json")),
        skills_have: string_list(row.get("skills_have_json")),
        skills_gap: string_list(row.get("skills_gap_json")),
        emails: string_list(row.get("emails_json")),
        level_ii: row.get::<i64, _>("level_ii") != 0,
        requires_us_work_auth: row.get::<i64, _>("requires_us_work_auth") != 0,
        below_comp_floor: row.get::<i64, _>("below_comp_floor") != 0,
        first_seen_at: row.get("first_seen_at"),
        last_seen_at: row.get("last_seen_at"),
        description: text,
        description_source: description.as_ref().and_then(|row| row.get("source")),
        summary,
        brief,
    })
}

/// A `JSON` text column that holds a list of strings.
fn string_list(raw: Option<String>) -> Vec<String> {
    raw.and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn emit_dashboard(tx: &flume::Sender<EngineEvent>, snapshot: DashboardSnapshot) {
    let _ = tx.send(EngineEvent::Dashboard(snapshot));
}
fn emit_error(tx: &flume::Sender<EngineEvent>, kind: ErrorKind, message: String, source: &str) {
    let _ = tx.send(EngineEvent::Error {
        kind,
        message,
        source: source.into(),
    });
}

async fn run_brief(pool: SqlitePool, posting_id: String) -> Result<bool> {
    let root = kangaroo_core::profile::root();
    let hydration = match descriptions::hydrate(&pool, &root, &posting_id).await {
        Ok(descriptions::Hydration::Ready) => Ok(()),
        Ok(descriptions::Hydration::Unavailable(reason)) => Err(reason),
        Err(error) => {
            eprintln!("[brief] description for {posting_id}: {error:#}");
            Err("Could not load the posting description. Retry Brief to try again.".into())
        }
    };
    kangaroo_brief::generate(&pool, &root, &posting_id, hydration).await
}

/// Re-run the stored rows through the new search. A posting that no longer
/// matches is retired, not deleted, so the history and any brief survive a
/// change of mind. A row that survives takes its new tier, score and level tag.
///
/// The age is recomputed from the publish date when one is stored; otherwise the
/// age written by the last scan is used, because the sources give nothing else.
async fn refilter(pool: &SqlitePool, filters: &serde_yaml::Value) -> Result<()> {
    use kangaroo_core::pipeline::normalize_and_filter;
    let mut tx = pool.begin().await?;
    let rows = sqlx::query(
        "SELECT id,source,ats,company,title,location,url,salary_raw,posted,age_days,
                normalized_location_json
         FROM postings WHERE retired_at IS NULL OR retirement_reason = 'profile'",
    )
    .fetch_all(&mut *tx)
    .await?;
    let today = Utc::now().date_naive();
    let posts: Vec<Value> = rows
        .iter()
        .map(|row| {
            let posted: Option<String> = row.get("posted");
            let stored_age: Option<i64> = row.get("age_days");
            let age = posted
                .as_deref()
                .and_then(|posted| age_from_posted(posted, today))
                .or(stored_age);
            let normalized: Option<String> = row.get("normalized_location_json");
            json!({
                "id": row.get::<String, _>("id"),
                "source": row.get::<String, _>("source"),
                "ats": row.get::<Option<String>, _>("ats"),
                "company": row.get::<String, _>("company"),
                "title": row.get::<String, _>("title"),
                "location": row.get::<Option<String>, _>("location"),
                "url": row.get::<Option<String>, _>("url"),
                "salary": row.get::<Option<String>, _>("salary_raw"),
                "posted": posted,
                "age_days": age,
                "_normalized_location": normalized.and_then(|text| serde_json::from_str::<Value>(&text).ok()),
            })
        })
        .collect();
    let (kept, dropped) = normalize_and_filter(posts, filters);
    let by_id: std::collections::HashMap<String, &Value> = kept
        .iter()
        .filter_map(|posting| {
            let id = posting.get("id")?.as_str()?.to_owned();
            Some((id, posting))
        })
        .collect();
    let stamp = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let mut retired = 0;
    for row in &rows {
        let id: String = row.get("id");
        let Some(kept) = by_id.get(&id) else {
            let result = sqlx::query(
                "UPDATE postings SET retired_at = ?, retirement_reason = 'profile' WHERE id = ? AND retired_at IS NULL",
            )
            .bind(&stamp)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
            retired += result.rows_affected();
            continue;
        };
        let tier = kept.get("tier").and_then(Value::as_str).map(str::to_owned);
        let score = kept.get("score").and_then(Value::as_i64).unwrap_or(0);
        let level_ii = kept
            .get("level_ii")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let us_auth = kept
            .get("requires_us_work_auth")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let below = kept
            .get("below_comp_floor")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let age = kept.get("age_days").and_then(Value::as_i64);
        sqlx::query(
            "UPDATE postings SET tier = ?, score = ?, level_ii = ?,
                requires_us_work_auth = ?, below_comp_floor = ?, age_days = ?,
                retired_at = NULL, retirement_reason = NULL
             WHERE id = ? AND (expires_on IS NULL OR expires_on > date('now'))",
        )
        .bind(tier)
        .bind(score)
        .bind(level_ii as i64)
        .bind(us_auth as i64)
        .bind(below as i64)
        .bind(age)
        .bind(&id)
        .execute(&mut *tx)
        .await?;
    }
    dedupe::reconcile(&mut tx).await?;
    tx.commit().await?;
    eprintln!(
        "[profile] re-filtered {} postings: {} kept, {} retired, {} dropped by rule",
        rows.len(),
        by_id.len(),
        retired,
        dropped.values().sum::<usize>()
    );
    Ok(())
}

/// Days since a publish date, for a re-filter that must not trust an old age.
fn age_from_posted(posted: &str, today: chrono::NaiveDate) -> Option<i64> {
    let posted = posted.trim();
    let date = chrono::NaiveDate::parse_from_str(posted, "%Y-%m-%d")
        .ok()
        .or_else(|| {
            chrono::DateTime::parse_from_rfc3339(posted)
                .ok()
                .map(|time| time.date_naive())
        })?;
    Some((today - date).num_days().max(0))
}

async fn apply(pool: &SqlitePool, posting_id: &str) {
    let Ok(mut tx) = pool.begin().await else {
        return;
    };
    let Ok(Some(row)) = sqlx::query(
        "SELECT id,source,ats,company,title,location,url,posted,age_days,tier,score
         FROM postings WHERE id = ?",
    )
    .bind(posting_id)
    .fetch_optional(&mut *tx)
    .await
    else {
        return;
    };
    let stamp = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let snapshot = json!({
        "id": row.get::<String, _>("id"),
        "source": row.get::<String, _>("source"),
        "ats": row.get::<Option<String>, _>("ats"),
        "company": row.get::<String, _>("company"),
        "title": row.get::<String, _>("title"),
        "location": row.get::<Option<String>, _>("location"),
        "url": row.get::<Option<String>, _>("url"),
        "posted": row.get::<Option<String>, _>("posted"),
        "age_days": row.get::<Option<i64>, _>("age_days"),
        "tier": row.get::<Option<String>, _>("tier"),
        "score": row.get::<Option<i64>, _>("score"),
        "applied_at": stamp,
    });
    let saved = sqlx::query(
        "INSERT INTO applied(posting_id,applied_at,snapshot_json) VALUES(?,?,?)
         ON CONFLICT(posting_id) DO UPDATE SET applied_at=excluded.applied_at,
            snapshot_json=excluded.snapshot_json",
    )
    .bind(posting_id)
    .bind(&stamp)
    .bind(snapshot.to_string())
    .execute(&mut *tx)
    .await;
    if saved.is_ok()
        && let Err(error) = dedupe::reconcile(&mut tx).await
    {
        eprintln!("[apply] could not reconcile duplicate postings: {error}");
        return;
    }
    if saved.is_ok() {
        let _ = tx.commit().await;
    }
}

async fn unapply(pool: &SqlitePool, posting_ids: &[String]) {
    let Ok(mut tx) = pool.begin().await else {
        return;
    };
    for posting_id in posting_ids {
        let _ = sqlx::query("DELETE FROM applied WHERE posting_id = ?")
            .bind(posting_id)
            .execute(&mut *tx)
            .await;
    }
    if let Err(error) = dedupe::reconcile(&mut tx).await {
        eprintln!("[unapply] could not reconcile duplicate postings: {error}");
        return;
    }
    let _ = tx.commit().await;
}
/// The ranked location tiers the scan will use, in rank order: the profile's
/// own tiers when setup is done, else the hand-written filters file. The window
/// labels and filters locations with this list, so it never offers a location
/// the scan does not rank. A missing or broken config yields an empty list.
fn tier_options() -> Vec<TierOption> {
    let root = kangaroo_core::profile::root();
    kangaroo_core::profile::tier_options(&root)
        .into_iter()
        .map(|(key, label)| TierOption { key, label })
        .collect()
}
fn read_config_files() -> usize {
    let root = kangaroo_core::paths::root();
    let profile = kangaroo_core::profile::load_profile(&root)
        .ok()
        .flatten()
        .is_some() as usize;
    let configs = fs::read_dir(kangaroo_core::paths::config_dir(&root))
        .map(|it| {
            it.flatten()
                .filter(|e| {
                    e.path()
                        .extension()
                        .is_some_and(|x| x == "yaml" || x == "yml")
                })
                .filter_map(|e| fs::read(e.path()).ok())
                .count()
        })
        .unwrap_or(0);
    configs + profile
}
fn acquire_scan_lock(db_path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    let name = db_path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("kangaroo.db");
    let path = db_path.with_file_name(format!(".{name}.scan.lock"));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    // SAFETY: flock uses the valid file descriptor and does not retain pointers.
    let result = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if result == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(file)
}

pub fn next_slot(now: DateTime<Local>) -> DateTime<Local> {
    let slots = [
        NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
        NaiveTime::from_hms_opt(13, 0, 0).unwrap(),
        NaiveTime::from_hms_opt(17, 0, 0).unwrap(),
    ];
    for day_offset in 0..8 {
        let date = now.date_naive() + Duration::days(day_offset);
        let weekday = date.weekday();
        if matches!(weekday, Weekday::Sat | Weekday::Sun) {
            continue;
        }
        for slot in slots {
            let local = date.and_time(slot).and_local_timezone(Local).single();
            if let Some(candidate) = local.filter(|candidate| *candidate > now) {
                return candidate;
            }
        }
    }
    let fallback = now.date_naive() + Duration::days(7);
    fallback
        .and_hms_opt(9, 0, 0)
        .unwrap()
        .and_local_timezone(Local)
        .single()
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;
    static SCAN_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn temp_path(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "kangaroo-engine-{prefix}-{}.sqlite",
            std::process::id()
        ))
    }
    fn remove_database(path: &std::path::Path) {
        let _ = fs::remove_file(path);
        for suffix in ["-wal", "-shm"] {
            let _ = fs::remove_file(format!("{}{suffix}", path.display()));
        }
        if let (Some(parent), Some(name)) = (
            path.parent(),
            path.file_name().and_then(|name| name.to_str()),
        ) {
            let _ = fs::remove_file(parent.join(format!(".{name}.scan.lock")));
        }
    }
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }
    /// The next save acknowledgement, skipping the dashboard that is emitted
    /// alongside it. Panics on timeout.
    fn next_profile_saved(rx: &flume::Receiver<EngineEvent>) -> (bool, String) {
        loop {
            if let EngineEvent::ProfileSaved { ok, message } =
                rx.recv_timeout(StdDuration::from_secs(5)).unwrap()
            {
                return (ok, message);
            }
        }
    }

    /// The next dashboard event, skipping the others. Panics on timeout.
    fn next_dashboard(rx: &flume::Receiver<EngineEvent>) -> DashboardSnapshot {
        loop {
            match rx.recv_timeout(StdDuration::from_secs(5)).unwrap() {
                EngineEvent::Dashboard(snapshot) => return snapshot,
                _ => continue,
            }
        }
    }
    fn scan_runs(path: &std::path::Path) -> Vec<(String, String)> {
        block_on(async {
            let pool = open_database(path).await.unwrap();
            let rows = sqlx::query("SELECT mode, status FROM scan_runs ORDER BY id")
                .fetch_all(&pool)
                .await
                .unwrap()
                .into_iter()
                .map(|r| (r.get("mode"), r.get("status")))
                .collect();
            pool.close().await;
            rows
        })
    }

    fn at(day: i64, h: u32, m: u32) -> DateTime<Local> {
        let date = chrono::NaiveDate::from_ymd_opt(2026, 11, day as u32).unwrap();
        date.and_hms_opt(h, m, 0)
            .unwrap()
            .and_local_timezone(Local)
            .single()
            .unwrap()
    }
    #[test]
    fn next_slot_before_nine() {
        assert_eq!(next_slot(at(16, 8, 0)).hour(), 9);
    }
    #[test]
    fn next_slot_between_slots() {
        assert_eq!(next_slot(at(16, 10, 0)).hour(), 13);
    }
    #[test]
    fn next_slot_after_seventeen() {
        assert_eq!(next_slot(at(16, 18, 0)).day(), 17);
    }
    #[test]
    fn next_slot_friday_evening() {
        assert_eq!(next_slot(at(13, 18, 0)).day(), 16);
    }
    #[test]
    fn next_slot_saturday() {
        assert_eq!(next_slot(at(14, 10, 0)).weekday(), Weekday::Mon);
    }
    #[test]
    fn command_round_trip() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("round-trip");
        remove_database(&path);
        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        let _ = rx.recv_timeout(StdDuration::from_secs(5)).unwrap();
        handle
            .commands
            .send(Command::Scan {
                mode: ScanMode::Quick,
            })
            .unwrap();
        assert!(matches!(
            rx.recv_timeout(StdDuration::from_secs(5)).unwrap(),
            EngineEvent::ScanStatus(ScanState::Running { .. })
        ));
        assert!(matches!(
            rx.recv_timeout(StdDuration::from_secs(5)).unwrap(),
            EngineEvent::Dashboard(_)
        ));
        assert!(matches!(
            rx.recv_timeout(StdDuration::from_secs(5)).unwrap(),
            EngineEvent::ScanStatus(ScanState::Idle)
        ));
        let rows = scan_runs(&path);
        assert_eq!(rows.len(), 1);
        handle.shutdown().unwrap();
        remove_database(&path);
    }
    #[test]
    fn busy_lock() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("busy");
        remove_database(&path);
        let file = acquire_scan_lock(&path).unwrap();
        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        assert!(matches!(
            rx.recv_timeout(StdDuration::from_secs(5)).unwrap(),
            EngineEvent::Dashboard(_)
        ));
        handle
            .commands
            .send(Command::Scan {
                mode: ScanMode::Quick,
            })
            .unwrap();
        assert!(matches!(
            rx.recv_timeout(StdDuration::from_secs(5)).unwrap(),
            EngineEvent::Error {
                kind: ErrorKind::Busy,
                ..
            }
        ));
        handle.shutdown().unwrap();
        drop(file);
        remove_database(&path);
    }
    /// A first start with no `data/state` directory must create the file, run
    /// the migrations, and answer a `Snapshot` with a fresh `Dashboard`.
    #[test]
    fn engine_creates_missing_database() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let root = std::env::temp_dir().join(format!(
            "kangaroo-engine-missing-parent-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let path = root.join("data").join("state").join("kangaroo.db");
        assert!(!path.exists());
        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        // The engine's own startup snapshot; the file is open by then.
        let startup = next_dashboard(&rx);
        assert!(startup.has_database, "startup snapshot: {startup:?}");
        assert!(path.exists(), "engine did not create {}", path.display());
        // Ask for a fresh snapshot the way the view does on open.
        handle.commands.send(Command::Snapshot).unwrap();
        let snapshot = next_dashboard(&rx);
        assert!(snapshot.has_database, "snapshot: {snapshot:?}");
        assert_eq!(snapshot.database_path, path.display().to_string());
        let migrations: i64 = block_on(async {
            let pool = open_database(&path).await.unwrap();
            let applied = sqlx::query("SELECT COUNT(*) FROM _sqlx_migrations")
                .fetch_one(&pool)
                .await
                .unwrap()
                .get(0);
            pool.close().await;
            applied
        });
        assert!(migrations > 0, "migrations did not run");
        handle.shutdown().unwrap();
        let _ = fs::remove_dir_all(&root);
    }
    /// Opening the window asks for a snapshot, and the answer must describe a
    /// running engine: a database that exists and an idle scan state.
    #[test]
    fn first_dashboard_reports_idle() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("first-dashboard");
        remove_database(&path);
        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        handle.commands.send(Command::Snapshot).unwrap();
        let first = match rx.recv_timeout(StdDuration::from_secs(5)).unwrap() {
            EngineEvent::Dashboard(snapshot) => snapshot,
            other => panic!("first event was {other:?}, not a dashboard"),
        };
        assert!(
            matches!(first.scan_state, ScanState::Idle),
            "state was {:?}",
            first.scan_state
        );
        assert!(first.has_database, "snapshot: {first:?}");
        // The engine's own startup snapshot and the answer to `Snapshot` are
        // both dashboards; the second proves the command path works.
        let second = next_dashboard(&rx);
        assert!(matches!(second.scan_state, ScanState::Idle));
        handle.shutdown().unwrap();
        remove_database(&path);
    }
    /// `Scan now` on a fresh database writes one row, marks it `ok`, and puts
    /// the engine back to idle.
    #[test]
    fn scan_writes_one_run_and_returns_to_idle() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("scan-run");
        remove_database(&path);
        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        let _ = next_dashboard(&rx);
        handle
            .commands
            .send(Command::Scan {
                mode: ScanMode::Quick,
            })
            .unwrap();
        let mut idle = false;
        let mut snapshots = Vec::new();
        while let Ok(event) = rx.recv_timeout(StdDuration::from_secs(5)) {
            match event {
                EngineEvent::ScanStatus(ScanState::Idle) => {
                    idle = true;
                    break;
                }
                EngineEvent::Dashboard(snapshot) => snapshots.push(snapshot),
                _ => {}
            }
        }
        assert!(idle, "the engine never returned to idle");
        let after_scan = snapshots.last().expect("a dashboard after the scan");
        assert!(matches!(after_scan.scan_state, ScanState::Idle));
        assert_eq!(
            after_scan.last_scan.as_ref().map(|s| s.status.as_str()),
            Some("ok")
        );
        let rows = scan_runs(&path);
        assert_eq!(rows, vec![("quick".to_string(), "ok".to_string())]);
        handle.shutdown().unwrap();
        remove_database(&path);
    }

    #[test]
    fn update_handoff_drains_queued_briefs_and_rejects_new_work() {
        let path = temp_path("update-drain");
        remove_database(&path);
        seed_posting(&path, "before-update", "Acme", "Engineer");
        let engine = Engine::spawn(path.clone()).unwrap();
        next_dashboard(&engine.events);
        engine
            .commands
            .send(Command::MakeBrief {
                posting_id: "before-update".into(),
            })
            .unwrap();
        engine.commands.send(Command::PrepareUpdate).unwrap();
        engine
            .commands
            .send(Command::MakeBrief {
                posting_id: "after-update".into(),
            })
            .unwrap();
        let mut completed = false;
        loop {
            match engine
                .events
                .recv_timeout(StdDuration::from_secs(10))
                .unwrap()
            {
                EngineEvent::BriefUpdated { posting_id, .. } => {
                    assert_ne!(posting_id, "after-update");
                    completed |= posting_id == "before-update";
                }
                EngineEvent::UpdateReady {} => {
                    assert!(completed);
                    break;
                }
                _ => {}
            }
        }
        engine.shutdown().unwrap();
        remove_database(&path);
    }

    #[test]
    #[ignore = "requires a loopback TCP listener"]
    fn a_brief_completion_keeps_a_delayed_scan_running_until_cancelled() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let root = temp_path("delayed-scan-workspace");
        let config = root.join("data/config");
        fs::create_dir_all(&config).unwrap();
        fs::write(
            config.join("sources.yaml"),
            format!("sources:\n  - id: fixture\n    kind: simplify_json\n    enabled: true\n    url: http://{address}/listings.json\n"),
        )
        .unwrap();
        let _root = RootGuard::set(&root);
        let path = root.join("state.sqlite");
        remove_database(&path);
        seed_posting(&path, "missing-text", "Acme", "Engineer");
        let engine = Engine::spawn(path.clone()).unwrap();
        let rx = &engine.events;
        next_dashboard(rx);
        engine
            .commands
            .send(Command::Scan {
                mode: ScanMode::Quick,
            })
            .unwrap();
        let until = std::time::Instant::now() + StdDuration::from_secs(5);
        let connection = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        std::time::Instant::now() < until,
                        "The fixture request never started"
                    );
                    thread::sleep(StdDuration::from_millis(10));
                }
                Err(error) => panic!("The fixture listener failed: {error}"),
            }
        };
        engine
            .commands
            .send(Command::MakeBrief {
                posting_id: "missing-text".into(),
            })
            .unwrap();
        loop {
            if let EngineEvent::BriefUpdated { state, .. } =
                rx.recv_timeout(StdDuration::from_secs(5)).unwrap()
            {
                assert_eq!(state, "failed");
                break;
            }
        }
        let during_scan = next_dashboard(rx);
        assert_eq!(
            during_scan.scan_state,
            ScanState::Running {
                mode: ScanMode::Quick
            }
        );
        assert!(during_scan.shortlisted.is_empty());
        engine.commands.send(Command::CancelScan).unwrap();
        let cancelled = next_dashboard(rx);
        assert_eq!(cancelled.scan_state, ScanState::Idle);
        assert_eq!(cancelled.last_scan.unwrap().status, "cancelled");
        drop(connection);
        engine.shutdown().unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    fn seed_posting(path: &std::path::Path, id: &str, company: &str, title: &str) {
        block_on(async {
            let pool = open_database(path).await.unwrap();
            sqlx::query(
                "INSERT INTO postings(id,source,company,title,location,url,first_seen_at,last_seen_at)
                 VALUES(?, 'jobbank', ?, ?, 'Vancouver, BC', 'https://example.com', '2026-11-13T00:00:00Z', '2026-11-13T00:00:00Z')",
            )
            .bind(id)
            .bind(company)
            .bind(title)
            .execute(&pool)
            .await
            .unwrap();
            pool.close().await;
        });
    }

    #[test]
    fn brief_recovers_claims_and_keeps_prior_success_on_failed_rewrite() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("brief-recovery");
        remove_database(&path);
        seed_posting(&path, "stale", "Acme", "Engineer");
        seed_posting(&path, "rewrite", "Acme", "Engineer");

        block_on(async {
            let pool = open_database(&path).await.unwrap();
            use kangaroo_brief::chain::{claim, recover_interrupted};
            let (first, duplicate) =
                tokio::join!(claim(&pool, "stale", false), claim(&pool, "stale", true),);
            assert_ne!(first.unwrap(), duplicate.unwrap());
            sqlx::query(
                "INSERT INTO briefs(posting_id,status,payload_json,generated_at)
                 VALUES('rewrite','ok','{\"verdict\":\"Apply\"}','previous')",
            )
            .execute(&pool)
            .await
            .unwrap();
            assert!(!claim(&pool, "rewrite", false).await.unwrap());
            assert!(claim(&pool, "rewrite", true).await.unwrap());
            let (failed, failed_rewrite) = tokio::join!(
                run_brief(pool.clone(), "stale".into()),
                run_brief(pool.clone(), "rewrite".into()),
            );
            assert!(!failed.unwrap());
            assert!(!failed_rewrite.unwrap());
            let stale = posting_detail(&pool, "stale").await.unwrap().brief.unwrap();
            assert_eq!(stale.status, "failed");
            assert_eq!(stale.payload["stage"], "Posting description");
            let preserved = posting_detail(&pool, "rewrite")
                .await
                .unwrap()
                .brief
                .unwrap();
            assert_eq!(preserved.status, "ok");
            assert_eq!(preserved.payload["verdict"], "Apply");
            assert!(preserved.error.is_some());

            assert!(claim(&pool, "stale", false).await.unwrap());
            assert!(claim(&pool, "rewrite", true).await.unwrap());
            recover_interrupted(&pool).await.unwrap();
            assert!(claim(&pool, "stale", false).await.unwrap());
            assert!(claim(&pool, "rewrite", true).await.unwrap());
            pool.close().await;
        });
        remove_database(&path);
    }

    /// The app reads the stored settings back from the dashboard, so a tint
    /// chosen once has to survive a restart without a second command.
    #[test]
    fn the_dashboard_carries_the_stored_settings() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("settings");
        remove_database(&path);
        block_on(async {
            let pool = open_database(&path).await.unwrap();
            sqlx::query(
                "INSERT INTO settings(key,value_json,updated_at)
                 VALUES('app','{\"tint\":\"dark\"}','2026-11-13T00:00:00Z')",
            )
            .execute(&pool)
            .await
            .unwrap();
            pool.close().await;
        });

        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        handle.commands.send(Command::Snapshot).unwrap();
        let snapshot = loop {
            if let EngineEvent::Dashboard(snapshot) =
                rx.recv_timeout(StdDuration::from_secs(5)).unwrap()
            {
                break snapshot;
            }
        };
        assert_eq!(snapshot.settings["tint"], "dark");
        handle.shutdown().unwrap();
    }

    #[test]
    fn dashboard_splits_the_three_stages() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("stages");
        remove_database(&path);
        seed_posting(&path, "aaaaaaaaaaaaaaaa", "Open Co", "Junior Engineer");
        seed_posting(&path, "bbbbbbbbbbbbbbbb", "Brief Co", "Junior Engineer");
        seed_posting(&path, "cccccccccccccccc", "Failed Co", "Junior Engineer");
        seed_posting(&path, "dddddddddddddddd", "Applied Co", "Junior Engineer");
        block_on(async {
            let pool = open_database(&path).await.unwrap();
            sqlx::query("UPDATE postings SET normalized_location_json = ? WHERE id = ?")
                .bind(
                    serde_json::to_string(&kangaroo_core::locations::normalize("Remote in Canada"))
                        .unwrap(),
                )
                .bind("aaaaaaaaaaaaaaaa")
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query(
                "INSERT INTO briefs(posting_id,status,engine,payload_json)
                 VALUES('bbbbbbbbbbbbbbbb','ok','deepseek','{}'),
                        ('cccccccccccccccc','failed','deepseek','{}')",
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO applied(posting_id,applied_at,snapshot_json)
                 VALUES('dddddddddddddddd','2026-11-13T00:00:00Z',
                        '{\"id\":\"dddddddddddddddd\",\"company\":\"Applied Co\",\"title\":\"Junior Engineer\",\"source\":\"jobbank\"}')",
            )
            .execute(&pool)
            .await
            .unwrap();
            pool.close().await;
        });

        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        handle.commands.send(Command::Snapshot).unwrap();
        let snapshot = loop {
            if let EngineEvent::Dashboard(snapshot) =
                rx.recv_timeout(StdDuration::from_secs(5)).unwrap()
            {
                break snapshot;
            }
        };
        assert_eq!(
            snapshot
                .open
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["aaaaaaaaaaaaaaaa", "cccccccccccccccc"]
        );
        assert_eq!(
            snapshot
                .shortlisted
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["bbbbbbbbbbbbbbbb"]
        );
        assert_eq!(
            snapshot
                .applied
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["dddddddddddddddd"]
        );
        let open = &snapshot.open[0];
        assert_eq!(open.location.as_deref(), Some("Vancouver, BC"));
        let normalized = open.normalized_location.as_ref().unwrap();
        assert!(normalized.remote);
        assert_eq!(normalized.country.as_deref(), Some("CA"));
        assert!(normalized.city.is_none());
        assert_eq!(
            snapshot.shortlisted[0]
                .normalized_location
                .as_ref()
                .and_then(|location| location.region.as_deref()),
            Some("British Columbia")
        );
        handle.shutdown().unwrap();
        remove_database(&path);
    }

    #[test]
    fn apply_and_unapply_move_a_posting() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("apply");
        remove_database(&path);
        seed_posting(&path, "eeeeeeeeeeeeeeee", "Apply Co", "Junior Engineer");
        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        let _ = next_dashboard(&rx);
        handle
            .commands
            .send(Command::Apply {
                posting_id: "eeeeeeeeeeeeeeee".into(),
            })
            .unwrap();
        let after_apply = next_dashboard(&rx);
        assert_eq!(after_apply.applied.len(), 1);
        assert!(after_apply.open.is_empty());
        handle
            .commands
            .send(Command::Unapply {
                posting_ids: vec!["eeeeeeeeeeeeeeee".into()],
            })
            .unwrap();
        let after_unapply = next_dashboard(&rx);
        assert!(after_unapply.applied.is_empty());
        assert_eq!(after_unapply.open.len(), 1);
        handle.shutdown().unwrap();
        remove_database(&path);
    }

    /// The drawer asks for one posting and gets its cached text and, when one
    /// exists, the brief's payload. A posting with neither still answers, so the
    /// panel can say so instead of spinning.
    /// Points `KANGAROO_ROOT` at a temporary workspace for one test, and puts
    /// the old value back on drop, so a panic cannot leak it to other tests.
    struct RootGuard(Option<std::ffi::OsString>);

    impl RootGuard {
        fn set(path: &std::path::Path) -> Self {
            let old = std::env::var_os("KANGAROO_ROOT");
            // SAFETY: every test that reads the root holds SCAN_TEST_LOCK.
            unsafe { std::env::set_var("KANGAROO_ROOT", path) };
            Self(old)
        }
    }

    impl Drop for RootGuard {
        fn drop(&mut self) {
            match self.0.take() {
                // SAFETY: as above; the lock is held for the whole test.
                Some(value) => unsafe { std::env::set_var("KANGAROO_ROOT", value) },
                None => unsafe { std::env::remove_var("KANGAROO_ROOT") },
            }
        }
    }

    /// A profile save must reach the rows already in the table: a Toronto
    /// posting that no longer ranks is retired, and the dashboard reflects it
    /// without waiting for the next scan.
    #[test]
    fn saving_a_profile_refilters_the_stored_rows() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let root =
            std::env::temp_dir().join(format!("kangaroo-profile-engine-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("data/config")).unwrap();
        let _root = RootGuard::set(&root);

        let path = temp_path("profile-refilter");
        remove_database(&path);
        seed_posting(&path, "aaaaaaaaaaaaaaaa", "Home Co", "Software Engineer");
        block_on(async {
            let pool = open_database(&path).await.unwrap();
            sqlx::query(
                "INSERT INTO postings(id,source,company,title,location,url,posted,age_days,first_seen_at,last_seen_at)
                 VALUES('bbbbbbbbbbbbbbbb','jobbank','Away Co','Software Engineer','Toronto, ON','https://example.com/b','2026-11-18',1,'2026-11-18T00:00:00Z','2026-11-18T00:00:00Z')",
            )
            .execute(&pool)
            .await
            .unwrap();
            pool.close().await;
        });

        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        let _ = next_dashboard(&rx);

        let mut profile = Profile::default();
        profile.candidate.name = "Test User".into();
        profile.targets.titles = vec!["software engineer".into()];
        profile.places.metros = vec![kangaroo_core::places::metro("vancouver").unwrap().place()];
        handle
            .commands
            .send(Command::SaveProfile {
                profile: Box::new(profile),
                resume_text: None,
            })
            .unwrap();
        let saved = next_dashboard(&rx);
        let (ok, message) = next_profile_saved(&rx);
        assert!(
            ok,
            "a successful write must be acknowledged as such: {message}"
        );
        assert_eq!(message, "Profile saved. The next scan uses it.");
        assert!(
            saved
                .profile
                .as_ref()
                .is_some_and(|profile| profile.onboarding.completed_at.is_some())
        );
        assert_eq!(
            saved.tiers.first().map(|tier| tier.key.as_str()),
            Some("vancouver")
        );
        let ids: Vec<&str> = saved.open.iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, vec!["aaaaaaaaaaaaaaaa"]);
        handle.shutdown().unwrap();
        remove_database(&path);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn profile_exclusion_is_reversible_without_losing_history() {
        block_on(async {
            let pool = sqlx::sqlite::SqlitePoolOptions::new()
                .max_connections(1)
                .connect("sqlite::memory:")
                .await
                .unwrap();
            kangaroo_core::db::migrate(&pool).await.unwrap();
            sqlx::query("INSERT INTO postings(id,source,company,title,location,url,first_seen_at,last_seen_at,expires_on) VALUES('p','jobbank','Acme','Software Engineer','Toronto, ON','https://example.com/p','2020-01-01','2020-01-02',date('now','+5 days'))")
                .execute(&pool).await.unwrap();
            sqlx::query(
                "INSERT INTO descriptions(posting_id,text) VALUES('p','saved description')",
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query("INSERT INTO briefs(posting_id,status,payload_json) VALUES('p','ok','{}')")
                .execute(&pool)
                .await
                .unwrap();
            sqlx::query("INSERT INTO applied(posting_id,applied_at,snapshot_json) VALUES('p','2020-01-03','{}')").execute(&pool).await.unwrap();
            let mut profile = Profile::default();
            profile.targets.titles = vec!["software engineer".into()];
            profile.places.metros =
                vec![kangaroo_core::places::metro("vancouver").unwrap().place()];
            refilter(&pool, &profile.to_filters()).await.unwrap();
            let reason: Option<String> =
                sqlx::query_scalar("SELECT retirement_reason FROM postings WHERE id='p'")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(reason.as_deref(), Some("profile"));
            profile
                .places
                .metros
                .push(kangaroo_core::places::metro("toronto").unwrap().place());
            refilter(&pool, &profile.to_filters()).await.unwrap();
            let row: (Option<String>, String) =
                sqlx::query_as("SELECT retired_at,first_seen_at FROM postings WHERE id='p'")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert_eq!(row, (None, "2020-01-01".into()));
            for table in ["descriptions", "briefs", "applied"] {
                let count: i64 = sqlx::query_scalar(&format!(
                    "SELECT COUNT(*) FROM {table} WHERE posting_id='p'"
                ))
                .fetch_one(&pool)
                .await
                .unwrap();
                assert_eq!(count, 1);
            }
            sqlx::query("UPDATE postings SET retired_at='2020-01-01', retirement_reason='profile', expires_on=date('now','-1 day') WHERE id='p'").execute(&pool).await.unwrap();
            refilter(&pool, &profile.to_filters()).await.unwrap();
            let retired: Option<String> =
                sqlx::query_scalar("SELECT retired_at FROM postings WHERE id='p'")
                    .fetch_one(&pool)
                    .await
                    .unwrap();
            assert!(retired.is_some());
        });
    }

    #[test]
    fn a_publish_date_recomputes_the_age() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 20).unwrap();
        assert_eq!(age_from_posted("2026-11-18", today), Some(2));
        assert_eq!(age_from_posted("2026-11-18T15:00:00Z", today), Some(2));
        assert_eq!(age_from_posted("yesterday", today), None);
        // A future date never produces a negative age.
        assert_eq!(age_from_posted("2026-11-25", today), Some(0));
    }

    #[test]
    fn posting_detail_carries_the_text_and_the_brief() {
        let _serial = SCAN_TEST_LOCK.lock().unwrap();
        let path = temp_path("detail");
        remove_database(&path);
        seed_posting(&path, "1111111111111111", "Detail Co", "Junior Engineer");
        block_on(async {
            let pool = open_database(&path).await.unwrap();
            sqlx::query(
                "INSERT INTO descriptions(posting_id,text,source)
                 VALUES('1111111111111111','Build reliable systems.','cache')",
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO briefs(posting_id,status,engine,generated_at,payload_json)
                 VALUES('1111111111111111','ok','deepseek','2026-11-13T12:00:00Z',
                        '{\"verdict\":\"Apply.\",\"key_skills\":[\"Rust\"]}')",
            )
            .execute(&pool)
            .await
            .unwrap();
            sqlx::query("INSERT INTO applied(posting_id,applied_at,snapshot_json) VALUES('1111111111111111','2026-11-14T12:00:00Z','{}')")
                .execute(&pool).await.unwrap();
            pool.close().await;
        });

        let handle = Engine::spawn(path.clone()).unwrap();
        let rx = handle.events.clone();
        let _ = next_dashboard(&rx);
        handle
            .commands
            .send(Command::PostingDetail {
                posting_id: "1111111111111111".into(),
            })
            .unwrap();
        let detail = loop {
            match rx.recv_timeout(StdDuration::from_secs(5)).unwrap() {
                EngineEvent::PostingDetail(detail) => break detail,
                _ => continue,
            }
        };
        assert_eq!(detail.row.company, "Detail Co");
        assert_eq!(
            detail.row.applied_at.as_deref(),
            Some("2026-11-14T12:00:00Z")
        );
        assert_eq!(
            detail.description.as_deref(),
            Some("Build reliable systems.")
        );
        assert_eq!(detail.description_source.as_deref(), Some("cache"));
        let brief = detail.brief.expect("the brief row was not in the detail");
        assert_eq!(brief.status, "ok");
        assert_eq!(brief.payload["verdict"], "Apply.");

        // An id the database does not know answers with nothing at all, so the
        // app never waits on a detail that cannot arrive.
        handle
            .commands
            .send(Command::PostingDetail {
                posting_id: "nothing".into(),
            })
            .unwrap();
        handle.commands.send(Command::Snapshot).unwrap();
        assert!(matches!(
            rx.recv_timeout(StdDuration::from_secs(5)).unwrap(),
            EngineEvent::Dashboard(_)
        ));
        handle.shutdown().unwrap();
        remove_database(&path);
    }
}
