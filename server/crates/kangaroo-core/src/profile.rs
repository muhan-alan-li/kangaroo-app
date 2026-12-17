//! The user's own search: who they are, the roles they want, the places they
//! want them, and the pay they will accept.
//!
//! One file is the source of truth: `data/profile/profile.yaml`. The scan does
//! not read that file directly. It reads the filter document this module builds
//! from it (`Profile::to_filters`), so the title, place and level rules keep one
//! implementation, and the shared YAML shape stays the contract between the
//! profile and the engine.
//!
//! A profile that has never been completed changes nothing: the loader then
//! falls back to the hand-written `data/config/filters.yaml`, which keeps the
//! command line usable before onboarding runs.

use crate::places::{self, Place};
use crate::roles;
use anyhow::{Context, Result};
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use serde_yaml::Value as Yaml;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The folder the app owns. It holds the profile and the resume text.
pub const PROFILE_DIR: &str = "data/profile";
pub const PROFILE_FILE: &str = "profile.yaml";
pub const RESUME_FILE: &str = "resume.md";
/// The header every written profile carries. `serde_yaml` drops comments, so
/// the writer puts one back.
const HEADER: &str = "\
# Kangaroo profile. Written by the app's setup form. Edit by hand if you prefer:
# the app reads this file on every scan and keeps no copy of its own.
#
# `onboarding.completed_at` marks the profile as in use. Remove it to make the
# app show setup again.
";

/// Who the candidate is. The brief engine reads the resume and the name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Candidate {
    pub name: String,
    /// Where the resume text lives, relative to the workspace root.
    pub resume_path: String,
    /// The file the resume text came from, as the candidate picked it. The
    /// profile keeps the extracted text, not the document itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_name: Option<String>,
    /// Links the candidate wants on file: a personal site and a LinkedIn profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal_site: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linkedin: Option<String>,
    /// The skills the candidate claims. A posting's keyword becomes a gap when
    /// nothing here matches it.
    pub skills: Vec<String>,
}

/// The roles the candidate wants and how old a posting may be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Targets {
    /// Free-form titles, on top of the family phrases. Matched as whole phrases.
    pub titles: Vec<String>,
    /// Keys into the role catalog. Stored as strings so the catalog can grow
    /// without a profile rewrite; unknown keys are preserved verbatim.
    pub families: Vec<String>,
    /// Accept new-grad and entry-level postings.
    pub entry: bool,
    /// Accept mid-level postings. With this on, a level-II title is normal, so
    /// the level gate and its score floor switch off.
    pub mid: bool,
    /// Accept senior postings. Off by default: a senior title is not a new-grad
    /// role, and the title excludes follow this flag.
    pub senior: bool,
    /// Accept internships, co-ops and student roles.
    pub internships: bool,
    pub max_age_days: i64,
}

impl Default for Targets {
    fn default() -> Self {
        Self {
            titles: Vec::new(),
            families: Vec::new(),
            entry: false,
            mid: false,
            senior: false,
            internships: false,
            max_age_days: 7,
        }
    }
}

/// Where the candidate will work.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Places {
    /// The city text a job board should search around, such as "Vancouver, BC".
    pub home: String,
    /// One catalogued metro key: where the candidate lives now. This is the
    /// centre the search filters around, rather than a ranked list of choices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_city: Option<String>,
    /// How the candidate wants to work: `remote`, `hybrid` and/or `in_person`.
    #[serde(default)]
    pub arrangements: Vec<String>,
    /// Relocation means location stops being a filter.
    #[serde(default)]
    pub relocate: bool,
    /// The metros, in rank order: first is the strongest match. Kept for
    /// profiles written before the single-current-city question.
    pub metros: Vec<Place>,
    /// A country-wide fallback tier, when one is wanted.
    pub catch_all: Option<Place>,
    pub remote: Remote,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remote {
    pub enabled: bool,
    /// Accept postings that name Canada, or that are open anywhere.
    pub canada: bool,
    /// Accept postings that are US-only. They are kept and flagged.
    pub us: bool,
    /// The tier key for a Canada-eligible remote posting.
    pub canada_key: String,
    /// The tier key for everything else remote.
    pub other_key: String,
}

impl Default for Remote {
    fn default() -> Self {
        Self {
            enabled: true,
            canada: true,
            us: false,
            canada_key: "remote_canada".into(),
            other_key: "remote".into(),
        }
    }
}

/// The annual salary range. The pipeline filters on `amount`, the minimum the
/// candidate will accept; `max_amount` (zero means no ceiling) is carried into
/// the filter document for the brief to read. The currency names both numbers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompFloor {
    pub amount: i64,
    /// The top of the range the candidate asked for. Zero means no ceiling.
    #[serde(default)]
    pub max_amount: i64,
    pub currency: String,
}

impl Default for CompFloor {
    fn default() -> Self {
        Self {
            amount: 0,
            max_amount: 0,
            currency: "CAD".into(),
        }
    }
}

/// Answers about work authorization. Stored for the application answers and
/// shown to the reader; the scan itself does not drop a posting for them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Eligibility {
    /// Authorized to work in Canada. Older profiles called this `work_authorized`.
    #[serde(default, alias = "work_authorized")]
    pub canada_authorized: bool,
    /// Authorized to work in the United States.
    #[serde(default)]
    pub us_authorized: bool,
    /// Needs sponsorship in Canada. Older profiles called this `needs_sponsorship`.
    #[serde(default, alias = "needs_sponsorship")]
    pub canada_needs_sponsorship: bool,
    /// Needs sponsorship in the United States.
    #[serde(default)]
    pub us_needs_sponsorship: bool,
    /// Will move for the job. The onboarding answer now lives in `places`; this
    /// stays so an older profile can still be loaded.
    #[serde(default)]
    pub willing_to_relocate: Option<bool>,
    /// Eligible for the US TN status, for a Canadian or Mexican citizen.
    #[serde(default)]
    pub tn_eligible: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Exclusions {
    /// Company names to drop whatever the posting says.
    pub companies: Vec<String>,
    /// Whole title phrases to drop. The software job's old noise list now lives
    /// here, so a lab or animal-welfare search is not killed by "technician".
    #[serde(default)]
    pub titles: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Onboarding {
    /// Set when setup is finished. Its absence makes the app show setup.
    pub completed_at: Option<String>,
}

/// The whole profile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub version: u32,
    pub onboarding: Onboarding,
    pub candidate: Candidate,
    pub targets: Targets,
    pub places: Places,
    pub comp: CompFloor,
    pub eligibility: Eligibility,
    pub exclude: Exclusions,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            version: 1,
            onboarding: Onboarding::default(),
            candidate: Candidate {
                resume_path: format!("{PROFILE_DIR}/{RESUME_FILE}"),
                ..Candidate::default()
            },
            targets: Targets::default(),
            places: Places::default(),
            comp: CompFloor::default(),
            eligibility: Eligibility::default(),
            exclude: Exclusions::default(),
        }
    }
}

impl Profile {
    /// A finished profile has a role to look for (a catalog family or a typed
    /// title), a place (a metro, remote, or the country-wide catch-all), and a
    /// completed setup. Until then the scan keeps the legacy files.
    pub fn is_complete(&self) -> bool {
        let has_role = !self.targets.families.is_empty() || !self.targets.titles.is_empty();
        let has_place = self.places.current_city.is_some()
            || self.places.relocate
            || !self.places.metros.is_empty()
            || self.places.remote.enabled
            || self.places.catch_all.is_some();
        self.onboarding.completed_at.is_some() && has_role && has_place
    }

    /// Mark setup as finished now.
    pub fn complete(mut self) -> Self {
        if self.onboarding.completed_at.is_none() {
            self.onboarding.completed_at =
                Some(Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true));
        }
        self
    }

    /// The skills, lowercased, for the keyword gap test.
    pub fn skills_lower(&self) -> HashSet<String> {
        self.candidate
            .skills
            .iter()
            .map(|skill| skill.trim().to_lowercase())
            .filter(|skill| !skill.is_empty())
            .collect()
    }

    /// The city a job board should search around: the profile's home text, or
    /// the first metro that names one.
    pub fn search_location(&self) -> Option<&str> {
        let home = self.places.home.trim();
        if !home.is_empty() {
            return Some(home);
        }
        self.places
            .metros
            .iter()
            .find_map(|metro| metro.search_location.as_deref())
    }

    /// The search strings a keyword-based board needs. A candidate's own titles
    /// go first so a job-board cap can never push them out in favour of catalog
    /// defaults; then the catalog's query nouns, then its entry-level phrasings
    /// when the target accepts entry roles.
    pub fn search_strings(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push = |text: &str| {
            let text = text.trim().to_lowercase();
            if !text.is_empty() && !out.contains(&text) {
                out.push(text);
            }
        };
        for title in &self.targets.titles {
            push(title);
        }
        for key in &self.targets.families {
            if let Some(family) = roles::family(key) {
                for noun in family.search_nouns {
                    push(noun);
                }
            } else {
                // A hand-written profile may name a family this catalog does not
                // know. Keep the key as a search term rather than dropping it.
                push(key);
            }
        }
        if self.targets.entry {
            for key in &self.targets.families {
                if let Some(family) = roles::family(key) {
                    for phrase in family.entry_phrases {
                        push(phrase);
                    }
                }
            }
        }
        out.truncate(12);
        out
    }

    /// The filter document the scan and the dashboard read. This is the one
    /// place the profile turns into rules; `filters.rs` and `pipeline.rs` keep
    /// reading the same YAML shape that `filters.yaml` has always had.
    pub fn to_filters(&self) -> Yaml {
        let mut include: Vec<String> = Vec::new();
        let mut role_words: Vec<String> = Vec::new();
        let mut tech_words: Vec<String> = Vec::new();
        let mut level_gate = false;
        for key in &self.targets.families {
            match roles::family(key) {
                Some(family) => {
                    for title in family.titles {
                        push_unique(&mut include, title);
                    }
                    for word in family.role_words {
                        push_unique(&mut role_words, word);
                    }
                    for word in family.modifier_words {
                        push_unique(&mut tech_words, word);
                    }
                    level_gate |= family.level_gate;
                }
                // Keep an unknown key as a phrase instead of losing the user's
                // choice. It will not broaden, but it can still match a title.
                None => push_unique(&mut include, key),
            }
        }
        for title in &self.targets.titles {
            push_unique(&mut include, title);
        }

        let mut tiers: Vec<TierOut> = self
            .places
            .metros
            .iter()
            .map(|metro| TierOut {
                name: metro.key.clone(),
                label: metro.label.clone(),
                country: metro.country.clone(),
                cities: metro.cities.clone(),
                ambiguous_cities: metro.ambiguous_cities.clone(),
            })
            .collect();
        // Remote sits below the named metros and above the catch-all, so every
        // posting lands in at most one tier and the order reads as preference.
        if self.places.remote.enabled {
            if self.places.remote.canada {
                tiers.push(TierOut {
                    name: self.places.remote.canada_key.clone(),
                    label: "Remote Canada".into(),
                    country: "canada".into(),
                    cities: Vec::new(),
                    ambiguous_cities: Vec::new(),
                });
            }
            if self.places.remote.us {
                tiers.push(TierOut {
                    name: self.places.remote.other_key.clone(),
                    label: "Remote US / anywhere".into(),
                    country: "unknown".into(),
                    cities: Vec::new(),
                    ambiguous_cities: Vec::new(),
                });
            }
        }
        let catch_all = self.places.catch_all.clone();
        if let Some(catch_all) = &catch_all {
            tiers.push(TierOut {
                name: catch_all.key.clone(),
                label: catch_all.label.clone(),
                country: catch_all.country.clone(),
                cities: catch_all.cities.clone(),
                ambiguous_cities: catch_all.ambiguous_cities.clone(),
            });
        }

        let doc = FilterDocument {
            titles_include: include,
            titles_role_words: role_words,
            titles_tech_words: tech_words,
            titles_exclude: self.title_excludes(),
            location_tiers: tiers,
            accept_any_location: self.places.relocate,
            remote: RemoteOut {
                enabled: self.places.remote.enabled,
                accept_countries: if self.places.remote.canada {
                    vec!["canada".into(), "can".into()]
                } else {
                    Vec::new()
                },
                accept_unspecified: self.places.remote.canada,
                accept_us: self.places.remote.us,
                tier_canada: self.places.remote.canada_key.clone(),
                tier_us: self.places.remote.other_key.clone(),
                tier_unspecified: self.places.remote.other_key.clone(),
            },
            rest_of_canada_tier: catch_all
                .as_ref()
                .filter(|place| place.country == "canada")
                .map(|place| place.key.clone()),
            max_age_days: self.targets.max_age_days,
            comp_floor_cad: self.comp.amount,
            comp_ceiling_cad: self.comp.max_amount,
            comp_floor_currency: self.comp.currency.clone(),
            company_exclude: self.exclude.companies.clone(),
            level_ii: LevelIiOut {
                // A level-II title is a software-ladder special case. It applies
                // only to an entry-level search made of families that declare
                // the gate; lab and research families never carry it.
                enabled: self.targets.entry && !self.targets.mid && level_gate,
                // A title that spans a range starting at level I is a level-I
                // posting, so the range is exempted before the patterns run.
                patterns: ["ii", "iii", "l3", "l4", "level 2", "level ii", "2 "]
                    .iter()
                    .map(|word| (*word).to_owned())
                    .collect(),
                level_i_range_pattern: "(?i)\\b(?:i|1)\\s*(?:-|–|—|/|to)\\s*(?:ii|iii|2|3)\\b"
                    .into(),
                min_score: 50,
            },
            seniority_bonus: if self.targets.entry {
                [
                    "new grad",
                    "graduate",
                    "entry level",
                    "junior",
                    "jr.",
                    "i ",
                    " 1",
                ]
                .iter()
                .map(|word| (*word).to_owned())
                .collect()
            } else {
                Vec::new()
            },
        };
        serde_yaml::to_value(doc).unwrap_or(Yaml::Null)
    }

    /// The hard kills on a title. A senior target removes the level words; an
    /// entry-only target also removes the internship words and keeps the
    /// years-of-experience gates, because those read as a mid-level role.
    fn title_excludes(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let level = [
            "senior",
            "sr.",
            "staff",
            "principal",
            "lead",
            "leader",
            "manager",
            "director",
            "head of",
            "vp",
            "vice president",
            "chief",
            "architect",
            "distinguished",
            "fellow",
        ];
        if !self.targets.senior {
            for word in level {
                push_unique(&mut out, word);
            }
        }
        if !self.targets.internships {
            for word in [
                "intern",
                "internship",
                "co-op",
                "coop",
                "student",
                "apprentice",
            ] {
                push_unique(&mut out, word);
            }
        }
        if !self.targets.mid && !self.targets.senior {
            for word in ["5+ years", "6+ years", "7+ years"] {
                push_unique(&mut out, word);
            }
        }
        if !self.targets.senior {
            for word in ["8+ years", "10+ years"] {
                push_unique(&mut out, word);
            }
        }
        // The old hand-written workspace excluded whole professions from every
        // search, including "technician". That is now the candidate's choice:
        // an empty list by default, so a lab-tech search is not killed by its
        // own role name.
        for word in &self.exclude.titles {
            push_unique(&mut out, word);
        }
        out
    }
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    let value = value.trim().to_lowercase();
    if !value.is_empty() && !list.contains(&value) {
        list.push(value);
    }
}

#[derive(Serialize)]
struct FilterDocument {
    titles_include: Vec<String>,
    titles_role_words: Vec<String>,
    titles_tech_words: Vec<String>,
    titles_exclude: Vec<String>,
    location_tiers: Vec<TierOut>,
    /// Relocation was declared: location is no longer a reason to drop a job.
    accept_any_location: bool,
    remote: RemoteOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    rest_of_canada_tier: Option<String>,
    max_age_days: i64,
    level_ii: LevelIiOut,
    comp_floor_cad: i64,
    /// Zero means the candidate gave no ceiling.
    comp_ceiling_cad: i64,
    comp_floor_currency: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    company_exclude: Vec<String>,
    seniority_bonus: Vec<String>,
}

#[derive(Serialize)]
struct TierOut {
    name: String,
    label: String,
    country: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cities: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ambiguous_cities: Vec<String>,
}

#[derive(Serialize)]
struct RemoteOut {
    enabled: bool,
    accept_countries: Vec<String>,
    accept_unspecified: bool,
    accept_us: bool,
    tier_canada: String,
    tier_us: String,
    tier_unspecified: String,
}

#[derive(Serialize)]
struct LevelIiOut {
    enabled: bool,
    patterns: Vec<String>,
    level_i_range_pattern: String,
    min_score: i64,
}

/// The workspace root: `KANGAROO_ROOT` when set, else the current directory.
pub fn root() -> PathBuf {
    std::env::var_os("KANGAROO_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| ".".into()))
}

pub fn profile_path(root: &Path) -> PathBuf {
    root.join(PROFILE_DIR).join(PROFILE_FILE)
}

/// Read the profile. `Ok(None)` when no file exists; a broken file is an error
/// so a typo does not silently reset the search.
pub fn load_profile(root: &Path) -> Result<Option<Profile>> {
    let path = profile_path(root);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    let profile =
        serde_yaml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
    Ok(Some(profile))
}

/// Write the profile, with the fixed header. Returns the path it wrote.
pub fn save_profile(root: &Path, profile: &Profile) -> Result<PathBuf> {
    let path = profile_path(root);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let body = serde_yaml::to_string(profile).context("serialise the profile")?;
    std::fs::write(&path, format!("{HEADER}\n{body}"))
        .with_context(|| format!("write {}", path.display()))?;
    Ok(path)
}

/// Write the resume text the brief engine reads.
pub fn save_resume(root: &Path, text: &str) -> Result<PathBuf> {
    let path = root.join(PROFILE_DIR).join(RESUME_FILE);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    std::fs::write(&path, text).with_context(|| format!("write {}", path.display()))?;
    Ok(path)
}

/// Read the configured resume path or the app's default resume file.
pub fn resume_text(root: &Path, profile: Option<&Profile>) -> String {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(profile) = profile
        && !profile.candidate.resume_path.trim().is_empty()
    {
        candidates.push(root.join(profile.candidate.resume_path.trim()));
    }
    candidates.push(root.join(PROFILE_DIR).join(RESUME_FILE));
    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(&path)
            && !text.trim().is_empty()
        {
            return text;
        }
    }
    "(resume text is unavailable)".into()
}

/// The name the brief prompts use for the resume. Falls back to a neutral
/// phrase so a new user without a name still gets a sensible prompt.
pub fn candidate_name(profile: Option<&Profile>) -> String {
    profile
        .map(|profile| profile.candidate.name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "The candidate".into())
}

fn read_yaml(path: &Path) -> Option<Yaml> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_yaml::from_str(&text).ok()
}

/// The filter document the scan uses. A profile file is authoritative, even
/// before setup is finished: an unfinished profile has no places, so the scan
/// matches nothing rather than quietly using someone else's rules. Only a
/// workspace with no profile at all falls back to the hand-written file.
pub fn filters_document(root: &Path) -> Yaml {
    match load_profile(root) {
        Ok(Some(profile)) => profile.to_filters(),
        _ => read_yaml(&root.join("data/config/filters.yaml")).unwrap_or(Yaml::Null),
    }
}

/// The source registry, with the profile's own search applied to the job board.
/// Other sources take their feed or board list and need no per-user text.
pub fn sources_document(root: &Path) -> Yaml {
    let mut doc = match read_yaml(&root.join("data/config/sources.yaml")) {
        Some(doc) => doc,
        None => return Yaml::Null,
    };
    let profile = match load_profile(root) {
        Ok(Some(profile)) => profile,
        _ => return doc,
    };
    let Some(sources) = doc.get_mut("sources").and_then(Yaml::as_sequence_mut) else {
        return doc;
    };
    let strings = profile.search_strings();
    for source in sources {
        let Some(id) = source.get("id").and_then(Yaml::as_str) else {
            continue;
        };
        match id {
            "jobbank" => {
                if let Some(location) = profile.search_location() {
                    source["location"] = Yaml::String(location.to_owned());
                }
                if !strings.is_empty() {
                    source["search_strings"] = serde_yaml::to_value(&strings).unwrap_or(Yaml::Null);
                }
            }
            "linkedin" => {
                if !strings.is_empty() {
                    source["keywords"] = serde_yaml::to_value(&strings).unwrap_or(Yaml::Null);
                }
            }
            // These big fleets narrow server-side with engineering words in the
            // hand-written config. Without this override a lab search would still
            // spend its whole budget on software postings.
            "ats_boards" if !strings.is_empty() => {
                let value = serde_yaml::to_value(&strings).unwrap_or(Yaml::Null);
                if let Some(icims) = source.get_mut("icims").and_then(Yaml::as_mapping_mut) {
                    icims.insert("keywords".into(), value.clone());
                }
                if let Some(jsonboards) =
                    source.get_mut("jsonboards").and_then(Yaml::as_mapping_mut)
                {
                    jsonboards.insert("title_words".into(), value.clone());
                }
                if let Some(workday) = source.get_mut("workday").and_then(Yaml::as_mapping_mut) {
                    workday.insert("title_words".into(), value);
                    if let Some(first) = strings.first() {
                        workday.insert("search_text".into(), Yaml::String(first.clone()));
                    }
                }
            }
            _ => {}
        }
    }
    doc
}

/// The ranked location tiers the window offers, read from the same document
/// the scan uses, so the filter never names a tier the scan does not rank.
pub fn tier_options(root: &Path) -> Vec<(String, String)> {
    filters_document(root)
        .get("location_tiers")
        .and_then(Yaml::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(|tier| {
            let key = tier.get("name")?.as_str()?.to_owned();
            let label = tier
                .get("label")
                .and_then(Yaml::as_str)
                .unwrap_or(&key)
                .to_owned();
            Some((key, label))
        })
        .collect()
}

/// The profile the scan should use, when setup is done.
pub fn active_profile(root: &Path) -> Option<Profile> {
    load_profile(root)
        .ok()
        .flatten()
        .filter(Profile::is_complete)
}

/// The place a profile starts from, for the form's default selection.
pub fn default_metropolis(country: &str) -> Option<Place> {
    places::METROS
        .iter()
        .find(|metro| metro.country == country)
        .map(|metro| metro.place())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Profile {
        let mut profile = Profile::default();
        profile.candidate.name = "Ada Lovelace".into();
        profile.candidate.skills = vec!["Rust".into(), "SQL".into()];
        profile.targets.titles = vec!["Backend Developer".into()];
        profile.targets.families = vec!["software".into(), "backend".into()];
        profile.targets.entry = true;
        profile.places.home = "Vancouver, BC".into();
        profile.places.metros = vec![
            places::metro("vancouver").unwrap().place(),
            places::metro("seattle").unwrap().place(),
        ];
        profile.places.catch_all = Some(Place {
            key: "rest_of_canada".into(),
            label: "Rest of Canada".into(),
            country: "canada".into(),
            ..Place::default()
        });
        profile.comp.amount = 80_000;
        profile.complete()
    }

    #[test]
    fn a_finished_profile_is_complete() {
        assert!(sample().is_complete());
        assert!(!Profile::default().is_complete());
    }

    #[test]
    fn relocation_accepts_a_location_outside_the_catalog() {
        let mut profile = sample();
        profile.places.metros.clear();
        profile.places.current_city = None;
        profile.places.relocate = true;
        let filters = serde_yaml::to_value(profile.to_filters()).unwrap();
        assert_eq!(
            filters.get("accept_any_location").and_then(Yaml::as_bool),
            Some(true)
        );
    }

    #[test]
    fn titles_come_from_families_and_free_text() {
        let filters = sample().to_filters();
        let titles: Vec<String> = filters
            .get("titles_include")
            .and_then(Yaml::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Yaml::as_str)
            .map(str::to_owned)
            .collect();
        assert!(titles.contains(&"software engineer".to_string()));
        assert!(titles.contains(&"backend engineer".to_string()));
        assert!(titles.contains(&"backend developer".to_string()));
        let count = titles.len();
        let mut deduped = titles.clone();
        deduped.sort();
        deduped.dedup();
        assert_eq!(deduped.len(), count, "no duplicate titles");
    }

    #[test]
    fn tiers_are_metros_then_remote_then_catch_all() {
        let filters = sample().to_filters();
        let names: Vec<String> = filters
            .get("location_tiers")
            .and_then(Yaml::as_sequence)
            .unwrap()
            .iter()
            .filter_map(|tier| tier.get("name")?.as_str().map(str::to_owned))
            .collect();
        assert_eq!(
            names,
            vec!["vancouver", "seattle", "remote_canada", "rest_of_canada"]
        );
        assert_eq!(
            filters.get("rest_of_canada_tier").and_then(Yaml::as_str),
            Some("rest_of_canada")
        );
    }

    #[test]
    fn a_senior_target_stops_excluding_senior_titles() {
        let mut profile = sample();
        profile.targets.senior = true;
        let filters = profile.to_filters();
        let excludes: Vec<&str> = filters
            .get("titles_exclude")
            .and_then(Yaml::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Yaml::as_str)
            .collect();
        assert!(!excludes.contains(&"senior"));
        assert!(!excludes.contains(&"staff"));
        assert!(excludes.contains(&"intern"));
        assert!(!excludes.contains(&"5+ years"));
    }

    #[test]
    fn an_entry_only_target_keeps_the_level_gate() {
        let filters = sample().to_filters();
        assert_eq!(
            filters
                .get("level_ii")
                .and_then(|l| l.get("enabled"))
                .and_then(Yaml::as_bool),
            Some(true)
        );
        let mut mid = sample();
        mid.targets.mid = true;
        assert_eq!(
            mid.to_filters()
                .get("level_ii")
                .and_then(|l| l.get("enabled"))
                .and_then(Yaml::as_bool),
            Some(false)
        );
    }

    #[test]
    fn search_strings_lead_with_titles_and_add_entry_phrases() {
        let strings = sample().search_strings();
        assert_eq!(strings[0], "backend developer", "typed titles lead");
        assert!(strings.contains(&"software".to_string()));
        assert!(strings.contains(&"junior software".to_string()));
        assert!(strings.contains(&"new grad software".to_string()));
        assert!(strings.len() <= 12);
    }

    #[test]
    fn a_profile_round_trips_through_yaml() {
        let profile = sample();
        let text = serde_yaml::to_string(&profile).unwrap();
        let back: Profile = serde_yaml::from_str(&text).unwrap();
        assert_eq!(profile, back);
    }

    #[test]
    fn a_partial_file_fills_the_defaults() {
        let profile: Profile = serde_yaml::from_str("candidate:\n  name: Ada\n").unwrap();
        assert_eq!(profile.candidate.name, "Ada");
        assert!(profile.targets.families.is_empty(), "neutral default");
        assert!(!profile.targets.entry);
        assert_eq!(profile.places.remote.canada_key, "remote_canada");
    }

    fn temp_root(tag: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("kangaroo-profile-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn save_and_load_round_trip_the_file() {
        let root = temp_root("roundtrip");
        let profile = sample();
        save_profile(&root, &profile).unwrap();
        let written = std::fs::read_to_string(profile_path(&root)).unwrap();
        assert!(written.starts_with("# Kangaroo profile"));
        assert_eq!(load_profile(&root).unwrap().unwrap(), profile);
        // A finished profile replaces the hand-written filter document.
        let filters = filters_document(&root);
        assert_eq!(filters.get("max_age_days").and_then(Yaml::as_i64), Some(7));
        assert_eq!(
            filters.get("comp_floor_cad").and_then(Yaml::as_i64),
            Some(80_000)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn web_candidate_files_do_not_supply_desktop_skills_or_resume() {
        let root = temp_root("standalone");
        let web = root.join("data/candidate");
        std::fs::create_dir_all(&web).unwrap();
        std::fs::write(
            web.join("candidate_profile.yaml"),
            "skills:\n  languages: [Python]\n",
        )
        .unwrap();
        std::fs::write(web.join("resume-text.md"), "Web resume").unwrap();

        assert!(crate::keywords::profile_skills(&root).is_empty());
        assert_eq!(resume_text(&root, None), "(resume text is unavailable)");

        let profile = sample();
        save_profile(&root, &profile).unwrap();
        save_resume(&root, "Desktop resume").unwrap();

        assert_eq!(resume_text(&root, Some(&profile)), "Desktop resume");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_workspace_without_a_profile_falls_back_to_the_hand_written_file() {
        let root = temp_root("legacy");
        std::fs::create_dir_all(root.join("data/config")).unwrap();
        std::fs::write(root.join("data/config/filters.yaml"), "max_age_days: 3\n").unwrap();
        assert_eq!(
            filters_document(&root)
                .get("max_age_days")
                .and_then(Yaml::as_i64),
            Some(3)
        );
        // An unfinished profile is still authoritative, so it never mixes with
        // the file above.
        let mut profile = sample();
        profile.onboarding.completed_at = None;
        save_profile(&root, &profile).unwrap();
        assert_eq!(
            filters_document(&root)
                .get("max_age_days")
                .and_then(Yaml::as_i64),
            Some(7)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_job_board_takes_the_profile_search() {
        let root = temp_root("sources");
        std::fs::create_dir_all(root.join("data/config")).unwrap();
        std::fs::write(
            root.join("data/config/sources.yaml"),
            "sources:\n  - id: jobbank\n    enabled: true\n    kind: jobbank\n    location: \"Ottawa, ON\"\n    search_strings: [old]\n  - id: linkedin\n    enabled: true\n    keywords: [old]\n  - id: ats_boards\n    enabled: true\n    workday:\n      search_text: engineer\n      title_words: [engineer]\n    jsonboards:\n      title_words: [engineer]\n    icims:\n      keywords: [engineer]\n  - id: other\n    enabled: true\n",
        )
        .unwrap();
        save_profile(&root, &sample()).unwrap();
        let doc = sources_document(&root);
        let sources = doc.get("sources").and_then(Yaml::as_sequence).unwrap();
        let jobbank = sources
            .iter()
            .find(|source| source.get("id").and_then(Yaml::as_str) == Some("jobbank"))
            .unwrap();
        assert_eq!(
            jobbank.get("location").and_then(Yaml::as_str),
            Some("Vancouver, BC")
        );
        let strings: Vec<&str> = jobbank
            .get("search_strings")
            .and_then(Yaml::as_sequence)
            .unwrap()
            .iter()
            .filter_map(Yaml::as_str)
            .collect();
        assert!(strings.contains(&"software"));
        assert!(strings.contains(&"backend developer"));
        assert!(!strings.contains(&"old"));
        fn words<'a>(value: &'a Yaml, key: &str) -> Vec<&'a str> {
            value
                .get(key)
                .and_then(Yaml::as_sequence)
                .unwrap()
                .iter()
                .filter_map(Yaml::as_str)
                .collect()
        }
        let linkedin = sources
            .iter()
            .find(|source| source.get("id").and_then(Yaml::as_str) == Some("linkedin"))
            .unwrap();
        assert!(words(linkedin, "keywords").contains(&"software"));
        let ats = sources
            .iter()
            .find(|source| source.get("id").and_then(Yaml::as_str) == Some("ats_boards"))
            .unwrap();
        for section in ["workday", "jsonboards", "icims"] {
            let key = if section == "icims" {
                "keywords"
            } else {
                "title_words"
            };
            assert!(
                words(ats.get(section).unwrap(), key).contains(&"software"),
                "{section} kept its engineering query words"
            );
        }
        assert_eq!(
            ats.get("workday")
                .unwrap()
                .get("search_text")
                .and_then(Yaml::as_str),
            Some("backend developer")
        );
        // A source with nothing per-user is left alone.
        assert_eq!(sources.len(), 4);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_search_location_prefers_home() {
        let mut profile = sample();
        assert_eq!(profile.search_location(), Some("Vancouver, BC"));
        profile.places.home = "  ".into();
        assert_eq!(profile.search_location(), Some("Vancouver, BC"));
    }
}
