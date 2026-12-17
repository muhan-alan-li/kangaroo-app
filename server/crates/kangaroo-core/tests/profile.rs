//! The profile's filter document, end to end: a profile built by the setup form
//! must keep the postings the old hand-written rules kept, and drop the ones
//! they dropped.

use kangaroo_core::pipeline::normalize_and_filter;
use kangaroo_core::places;
use kangaroo_core::profile::Profile;
use serde_json::json;

/// A profile close to the one the workspace shipped with by hand: four metros,
/// remote Canada, rest of Canada, entry-level roles, an 80k floor.
fn sample() -> Profile {
    let mut profile = Profile::default();
    profile.targets.families = vec!["software".into()];
    profile.targets.entry = true;
    profile.targets.titles = vec!["full stack developer".into()];
    profile.places.metros = vec![
        places::metro("vancouver").unwrap().place(),
        places::metro("seattle").unwrap().place(),
        places::metro("toronto").unwrap().place(),
        places::metro("sf_bay_area").unwrap().place(),
    ];
    profile.places.catch_all = Some(places::Place {
        key: "rest_of_canada".into(),
        label: "Rest of Canada".into(),
        country: "canada".into(),
        ..Default::default()
    });
    profile.comp.amount = 80_000;
    profile.complete()
}

fn posting(id: &str, title: &str, location: &str, age: i64) -> serde_json::Value {
    json!({
        "id": id,
        "title": title,
        "company": format!("Company {id}"),
        "location": location,
        "age_days": age,
        "url": format!("https://example.com/{id}"),
        "source": "jobbank",
    })
}

#[test]
fn the_profile_keeps_the_matching_posting_and_drops_the_rest() {
    let filters = sample().to_filters();
    let postings = vec![
        posting("a", "Software Engineer I", "Vancouver, BC", 1),
        posting("b", "Senior Software Engineer", "Vancouver, BC", 1),
        posting("c", "Software Developer", "Burnaby, BC", 2),
        posting("d", "Software Engineer", "Remote - Canada", 1),
        posting("e", "Software Engineer", "London, UK", 1),
        posting("f", "Marketing Manager", "Vancouver, BC", 1),
        posting("g", "Software Engineer", "Calgary, AB", 1),
        posting("h", "Software Engineer", "Vancouver, BC", 30),
        posting("i", "Full Stack Developer", "Toronto, ON", 1),
    ];
    let (kept, dropped) = normalize_and_filter(postings, &filters);
    let ids: Vec<&str> = kept
        .iter()
        .filter_map(|p| p.get("id").and_then(|id| id.as_str()))
        .collect();
    assert_eq!(ids, vec!["a", "c", "d", "g", "i"]);
    assert_eq!(dropped.get("excluded:senior"), Some(&1));
    assert_eq!(dropped.get("excluded:manager"), Some(&1));
    assert_eq!(dropped.get("location-rejected"), Some(&1));
    assert_eq!(dropped.get("too-old"), Some(&1));
}

#[test]
fn each_kept_posting_carries_its_ranked_tier() {
    let filters = sample().to_filters();
    let (kept, _) = normalize_and_filter(
        vec![
            posting("a", "Software Engineer", "Vancouver, BC", 1),
            posting("b", "Software Engineer", "Toronto, ON", 1),
            posting("c", "Software Engineer", "Remote - Canada", 1),
            posting("d", "Software Engineer", "Regina, SK", 1),
        ],
        &filters,
    );
    let tiers: Vec<(&str, i64)> = kept
        .iter()
        .map(|p| {
            (
                p.get("tier").and_then(|tier| tier.as_str()).unwrap_or(""),
                p.get("tier_rank")
                    .and_then(|rank| rank.as_i64())
                    .unwrap_or(-1),
            )
        })
        .collect();
    assert!(tiers.contains(&("vancouver", 0)));
    assert!(tiers.contains(&("toronto", 2)));
    assert!(tiers.contains(&("remote_canada", 4)));
    // A Canada city with no metro falls to the catch-all, not to a drop.
    assert!(tiers.contains(&("rest_of_canada", 5)));
}

#[test]
fn each_alternative_is_eligible_independently_and_the_best_tier_wins() {
    let (kept, _) = normalize_and_filter(
        vec![
            posting(
                "a",
                "Software Engineer",
                "Toronto, ON | Seattle, WA | Vancouver, BC",
                1,
            ),
            posting(
                "b",
                "Software Engineer",
                "Seattle, WA | Remote in the UK",
                1,
            ),
            posting("c", "Software Engineer", "London, UK | Berlin, Germany", 1),
        ],
        &sample().to_filters(),
    );
    assert_eq!(kept.len(), 2);
    assert_eq!(kept[0]["tier"], "vancouver");
    assert_eq!(kept[1]["tier"], "seattle");
}

#[test]
fn a_senior_target_opens_senior_titles() {
    let mut profile = sample();
    profile.targets.senior = true;
    let filters = profile.to_filters();
    let (kept, _) = normalize_and_filter(
        vec![posting("a", "Senior Software Engineer", "Vancouver, BC", 1)],
        &filters,
    );
    assert_eq!(kept.len(), 1);
}

#[test]
fn an_entry_only_profile_gates_a_level_ii_title_on_score() {
    let filters = sample().to_filters();
    // Level II is tagged, not dropped, when the rest of the fit is strong.
    let (kept, _) = normalize_and_filter(
        vec![posting("a", "Software Engineer II", "Vancouver, BC", 1)],
        &filters,
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(
        kept[0].get("level_ii").and_then(|level| level.as_bool()),
        Some(true)
    );
}

#[test]
fn a_mid_level_target_treats_level_ii_as_ordinary() {
    let mut profile = sample();
    profile.targets.mid = true;
    let filters = profile.to_filters();
    let (kept, _) = normalize_and_filter(
        vec![posting("a", "Software Engineer II", "Vancouver, BC", 1)],
        &filters,
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].get("level_ii"), None);
}

/// A lab / animal-welfare search built only from catalog families, with no
/// software family and no typed title.
fn lab_sample() -> Profile {
    let mut profile = Profile::default();
    profile.targets.families = vec![
        "laboratory".into(),
        "biology".into(),
        "research".into(),
        "animal_welfare".into(),
    ];
    profile.targets.entry = true;
    profile.places.metros = vec![places::metro("vancouver").unwrap().place()];
    profile.complete()
}

#[test]
fn a_lab_search_keeps_lab_technician_titles() {
    let filters = lab_sample().to_filters();
    let (kept, dropped) = normalize_and_filter(
        vec![
            posting("a", "Lab Technician II", "Vancouver, BC", 1),
            posting(
                "b",
                "Research Assistant, Animal Welfare",
                "Vancouver, BC",
                1,
            ),
            posting("c", "Software Engineer", "Vancouver, BC", 1),
        ],
        &filters,
    );
    let ids: Vec<&str> = kept
        .iter()
        .filter_map(|p| p.get("id").and_then(|id| id.as_str()))
        .collect();
    assert_eq!(ids, vec!["a", "b"]);
    assert_eq!(dropped.get("no-title-match"), Some(&1));
    // The software "level II" gate must not follow a lab title around.
    assert_eq!(kept[0].get("level_ii"), None);
}

#[test]
fn a_lab_search_uses_non_tech_job_board_terms() {
    let strings = lab_sample().search_strings();
    assert!(strings.contains(&"lab technician".to_string()));
    assert!(strings.contains(&"animal welfare".to_string()));
    assert!(strings.contains(&"entry level lab technician".to_string()));
    assert!(!strings.iter().any(|s| s.contains("software")));
}

#[test]
fn a_candidate_can_finish_setup_with_typed_titles_only() {
    let mut profile = Profile::default();
    profile.targets.titles = vec!["field research assistant".into()];
    profile.places.metros = vec![places::metro("vancouver").unwrap().place()];
    assert!(!profile.is_complete());
    assert!(profile.complete().is_complete());
}

#[test]
fn a_remote_only_search_is_complete_without_a_metro() {
    let mut profile = Profile::default();
    profile.targets.titles = vec!["lab technician".into()];
    profile.places.remote.enabled = true;
    assert!(profile.complete().is_complete());
}

#[test]
fn profession_excludes_are_the_candidates_choice() {
    let mut profile = lab_sample();
    profile.exclude.titles = vec!["volunteer".into()];
    let filters = profile.to_filters();
    let (kept, dropped) = normalize_and_filter(
        vec![posting("a", "Volunteer Lab Assistant", "Vancouver, BC", 1)],
        &filters,
    );
    assert!(kept.is_empty());
    assert_eq!(dropped.get("excluded:volunteer"), Some(&1));
}

#[test]
fn a_us_metro_posting_is_flagged_for_work_authorization() {
    let filters = sample().to_filters();
    let (kept, _) = normalize_and_filter(
        vec![posting("a", "Software Engineer", "Bellevue, WA", 1)],
        &filters,
    );
    assert_eq!(kept.len(), 1);
    assert_eq!(
        kept[0]
            .get("requires_us_work_auth")
            .and_then(|flag| flag.as_bool()),
        Some(true)
    );
}
