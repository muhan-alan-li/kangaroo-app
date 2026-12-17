//! The command and event contract shared by the menu-bar server and the desktop app.
//!
//! Both processes serialise these types as one JSON object per line over a Unix
//! socket: the client writes [`Command`], the server writes [`EngineEvent`].

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// The bundled city table the location picker searches.
pub use kangaroo_core::gazetteer::{self as cities_catalog, City, Coords};
/// The user's search profile, re-exported so the app does not depend on the
/// core crate directly.
pub use kangaroo_core::places::{self as places_catalog, Metro, Place};
pub use kangaroo_core::profile::{
    Candidate, CompFloor, Eligibility, Exclusions, Onboarding, PROFILE_DIR, Places, Profile,
    RESUME_FILE, Remote, Targets,
};
/// The role catalog the setup form draws. The profile stores only the keys.
pub use kangaroo_core::roles::{self as roles_catalog, RoleFamily};

/// The socket both processes use unless `KANGAROO_SOCKET_PATH` overrides it.
pub fn default_socket_path() -> PathBuf {
    std::env::var_os(kangaroo_core::paths::ENV_SOCKET_PATH)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            kangaroo_core::paths::root()
                .join(kangaroo_core::paths::STATE_DIR)
                .join("kangaroo.sock")
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanMode {
    Quick,
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub values: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Command {
    PrepareUpdate,
    CancelUpdate,
    ConfirmUpdateReady,
    Scan {
        mode: ScanMode,
    },
    CancelScan,
    /// Ask for one posting's full record: its text, its salary fields, and its
    /// summary. The dashboard lists keep only what the table draws.
    PostingDetail {
        posting_id: String,
    },
    Apply {
        posting_id: String,
    },
    Unapply {
        posting_ids: Vec<String>,
    },
    SaveSettings {
        settings: Settings,
    },
    /// Write the user's profile. When `resume_text` is present the server also
    /// writes the resume file the app reads. The profile is marked complete
    /// when it is saved from setup, so the app stops showing it.
    SaveProfile {
        profile: Box<Profile>,
        #[serde(default)]
        resume_text: Option<String>,
    },
    /// Ask for the resume text, for the profile form's editor.
    LoadResume,
    RefreshConfig,
    /// Re-send the current dashboard snapshot. The event stream keeps no
    /// retained value, so a client that connects after the server's first
    /// emission asks for one with this command.
    Snapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorKind {
    Busy,
    NotImplemented,
    General,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanState {
    #[default]
    Idle,
    Running {
        mode: ScanMode,
    },
    Error(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastScan {
    pub mode: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostingRow {
    pub id: String,
    pub company: String,
    pub title: String,
    pub location: Option<String>,
    pub normalized_location: Option<kangaroo_core::locations::Normalized>,
    pub url: Option<String>,
    pub source: String,
    pub ats: Option<String>,
    pub tier: Option<String>,
    pub score: Option<i64>,
    pub age_days: Option<i64>,
    pub posted: Option<String>,
    pub expires_on: Option<String>,
    pub has_text: bool,
    pub applied_at: Option<String>,
}

/// Employer wording grouped by explicitly identified section.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PostingSummary {
    pub required_qualifications: Vec<String>,
    pub responsibilities: Vec<String>,
    pub preferred_qualifications: Vec<String>,
    pub work_conditions: Vec<String>,
}

/// One posting, in full, for the detail drawer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostingDetail {
    pub row: PostingRow,
    pub raw_id: Option<String>,
    pub salary_raw: Option<String>,
    pub keywords: Vec<String>,
    pub skills_have: Vec<String>,
    pub skills_gap: Vec<String>,
    pub emails: Vec<String>,
    pub level_ii: bool,
    pub requires_us_work_auth: bool,
    pub below_comp_floor: bool,
    pub first_seen_at: Option<String>,
    pub last_seen_at: Option<String>,
    /// The cached posting text, or `None` when the source gave no text.
    pub description: Option<String>,
    pub description_source: Option<String>,
    #[serde(default)]
    pub summary: PostingSummary,
}

/// One row of the location filter: the `location_tiers` key a posting carries
/// in its `tier` field, and the label the window shows for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierOption {
    pub key: String,
    pub label: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DashboardSnapshot {
    pub live_postings: i64,
    pub seen_count: i64,
    pub last_scan: Option<LastScan>,
    pub database_path: String,
    pub has_database: bool,
    pub config_files: usize,
    /// The engine's scan state, so a client that connects after startup reports
    /// `Idle` instead of leaving its panels on a "starting" placeholder.
    pub scan_state: ScanState,
    #[serde(default)]
    pub open: Vec<PostingRow>,
    #[serde(default)]
    pub applied: Vec<PostingRow>,
    #[serde(default)]
    pub board_total: i64,
    #[serde(default)]
    pub board_ok: i64,
    #[serde(default)]
    pub board_failing: i64,
    #[serde(default)]
    pub board_broken: i64,
    /// The stored app settings, so a client reads what it last saved instead of
    /// keeping its own copy of the file.
    #[serde(default)]
    pub settings: serde_json::Value,
    /// The user's search profile, or `None` before setup has run. A profile
    /// that is present but not complete still means "show setup".
    #[serde(default)]
    pub profile: Option<Profile>,
    /// The ranked location tiers from `filters.yaml`, in rank order. The window
    /// labels and filters locations with this list, so it never offers a
    /// location the scan does not rank.
    #[serde(default)]
    pub tiers: Vec<TierOption>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum EngineEvent {
    UpdateReady {},
    Dashboard(DashboardSnapshot),
    PostingDetail(PostingDetail),
    ScanStatus(ScanState),
    /// The resume text, in reply to `Command::LoadResume`.
    Resume {
        text: Option<String>,
    },
    /// The outcome of `Command::SaveProfile`. The window keeps the user's
    /// input and the wizard open until this arrives, so a failed write is not
    /// reported as a success.
    ProfileSaved {
        ok: bool,
        message: String,
    },
    Error {
        kind: ErrorKind,
        message: String,
        source: String,
    },
}

/// One protocol line. Kept as a single enum so a malformed or unknown line is
/// easy to reject without guessing which direction it was meant for.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WireMessage {
    Command { command: Command },
    Event { event: EngineEvent },
}
