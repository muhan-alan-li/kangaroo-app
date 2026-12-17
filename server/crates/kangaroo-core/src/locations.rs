//! Normalize the location formats used by job boards using the bundled
//! Canadian and US city catalog and explicit geographic qualifiers.

use crate::gazetteer::{self, Coords};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::OnceLock};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    City,
    Region,
    Country,
    Remote,
    #[default]
    Unknown,
}

impl Confidence {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::City => "city",
            Self::Region => "region",
            Self::Country => "country",
            Self::Remote => "remote",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Normalized {
    pub city: Option<String>,
    /// Canonical province or state name.
    pub region: Option<String>,
    /// ISO country code when exactly one country is identified.
    pub country: Option<String>,
    pub coords: Option<Coords>,
    pub remote: bool,
    pub confidence: Confidence,
    /// The countries covered by the advertised arrangement.
    pub countries: Vec<String>,
    pub multiple: bool,
    pub remote_unrestricted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternatives: Vec<LocationAlternative>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_count: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LocationAlternative {
    pub raw: String,
    pub location: Normalized,
}

pub fn reported_location_count(raw: &str) -> Option<usize> {
    let (count, label) = raw.trim().split_once(char::is_whitespace)?;
    if !label.trim().eq_ignore_ascii_case("locations") {
        return None;
    }
    count.parse::<usize>().ok().filter(|&count| count > 1)
}

impl Normalized {
    pub fn with_legacy_alternatives(mut self, raw: &str) -> Self {
        if let Some(count) = reported_location_count(raw) {
            self.reported_count.get_or_insert(count);
            self.multiple = true;
        } else if self.multiple && self.alternatives.is_empty() {
            self.alternatives = normalize(raw).alternatives;
        }
        self
    }
}

pub fn normalize(raw: &str) -> Normalized {
    normalize_with(raw, None, None)
}

/// Structured country and work arrangement fields take precedence when the
/// source provides them.
pub fn normalize_with(raw: &str, country: Option<&str>, remote: Option<bool>) -> Normalized {
    static ALTERNATIVES: OnceLock<Regex> = OnceLock::new();
    if let Some(count) = reported_location_count(raw) {
        return Normalized {
            multiple: true,
            reported_count: Some(count),
            ..normalize_part(raw, country, remote)
        };
    }
    let alternatives = ALTERNATIVES.get_or_init(|| Regex::new(r"(?i)[|/;]|\s+or\s+").unwrap());
    let locations: Vec<_> = alternatives
        .split(raw)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .flat_map(|part| location_parts(part, country, remote))
        .collect();
    combine(locations, None).unwrap_or_else(|| normalize_part("", country, remote))
}

/// Workday details provide separate location labels and a count in the summary.
pub fn normalize_list<'a>(
    labels: impl IntoIterator<Item = &'a str>,
    reported_count: usize,
) -> Option<Normalized> {
    let locations = labels
        .into_iter()
        .map(str::trim)
        .filter(|label| !label.is_empty())
        .map(|label| (label, normalize_part(label, None, None)))
        .collect();
    combine(locations, Some(reported_count))
}

fn location_parts<'a>(
    raw: &'a str,
    country: Option<&str>,
    remote: Option<bool>,
) -> Vec<(&'a str, Normalized)> {
    let location = normalize_part(raw, country, remote);
    if !location.multiple || location.remote {
        return vec![(raw, location)];
    }
    // Greenhouse can concatenate complete city labels with a comma. Require
    // both halves to identify a city so administrative qualifiers stay attached.
    for (split, _) in raw.match_indices(',') {
        let left = raw[..split].trim();
        let right = raw[split + 1..].trim();
        let first = normalize_part(left, country, remote);
        let second = normalize_part(right, country, remote);
        if left.contains(',') && first.coords.is_some() && second.coords.is_some() {
            return vec![(left, first), (right, second)];
        }
    }
    vec![(raw, location)]
}

fn combine(
    mut locations: Vec<(&str, Normalized)>,
    reported_count: Option<usize>,
) -> Option<Normalized> {
    if reported_count.is_none() && locations.iter().any(|(_, location)| location.remote) {
        locations.retain(|(raw, location)| {
            location.remote
                || !["any location", "global", "worldwide"]
                    .iter()
                    .any(|label| raw.eq_ignore_ascii_case(label))
        });
    }
    let (_, first) = locations.first()?;
    let mut first = first.clone();
    let any_remote = locations.iter().any(|(_, location)| location.remote);
    for (raw, location) in &locations[1..] {
        first.multiple |= location.multiple
            || location.city != first.city
            || location.region != first.region
            || location.country != first.country
            || location.remote != first.remote
            || (location.confidence == Confidence::Unknown
                && !locations[0].0.eq_ignore_ascii_case(raw));
    }
    let has_remote_country = locations
        .iter()
        .any(|(_, loc)| loc.remote && !loc.countries.is_empty());
    // A country-only alternative can qualify an otherwise bare "Remote".
    // A city alongside an explicitly remote location is a separate office.
    let countries: Vec<String> = locations
        .iter()
        .filter(|(_, loc)| !any_remote || loc.remote || loc.confidence == Confidence::Country)
        .flat_map(|(_, loc)| loc.countries.iter().cloned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if any_remote
        && countries.len() == 1
        && locations.iter().all(|(_, loc)| {
            loc.remote
                || (loc.confidence == Confidence::Country
                    && loc.country.as_ref() == countries.first())
        })
    {
        first.multiple = false;
    }
    first.remote = any_remote;
    first.remote_unrestricted = locations.iter().any(|(_, loc)| loc.remote_unrestricted)
        && (has_remote_country || countries.is_empty());
    first.countries = countries;
    first.country = (first.countries.len() == 1).then(|| first.countries[0].clone());
    first.reported_count = reported_count;
    first.multiple |= reported_count.is_some();
    if first.multiple || first.remote {
        first.city = None;
        first.region = None;
        first.coords = None;
        first.confidence = if first.remote {
            Confidence::Remote
        } else if first.country.is_some() {
            Confidence::Country
        } else {
            Confidence::Unknown
        };
    }
    if first.multiple && (locations.len() > 1 || reported_count.is_some()) {
        for (raw, mut location) in locations {
            if location.remote && location.remote_unrestricted && !first.remote_unrestricted {
                location.remote_unrestricted = false;
                location.countries.clone_from(&first.countries);
                location.country.clone_from(&first.country);
            }
            if !first.alternatives.iter().any(|known| {
                known.raw.eq_ignore_ascii_case(raw)
                    || ((location.city.is_some() || location.remote) && known.location == location)
            }) {
                first.alternatives.push(LocationAlternative {
                    raw: raw.to_owned(),
                    location,
                });
            }
        }
    }
    Some(first)
}

fn normalize_part(raw: &str, country_hint: Option<&str>, remote_hint: Option<bool>) -> Normalized {
    static REMOTE: OnceLock<Regex> = OnceLock::new();
    static OFFICE: OnceLock<Regex> = OnceLock::new();
    static DELIMITERS: OnceLock<Regex> = OnceLock::new();
    let remote = REMOTE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:(?:fully\s+)?remote(?:\s+work)?|virtual|distributed|anywhere|wfh|work (?:from home|at home))(?:\s+(?:in|within|across|from|only))?\b").unwrap()
    });
    let office = OFFICE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:non[- ]remote|on[- ]?site|in[- ]office|hybrid)\b").unwrap()
    });
    let delimiters = DELIMITERS.get_or_init(|| Regex::new(r"[,()]|\s+-\s+|\s*[–—]\s*").unwrap());
    let office_label = office.is_match(raw);
    let is_remote = remote_hint.unwrap_or_else(|| remote.is_match(raw) && !office_label);
    let cleaned = office.replace_all(raw, "");
    let cleaned = remote.replace_all(&cleaned, "");
    let mut tokens: Vec<_> = delimiters
        .split(&cleaned)
        .flat_map(location_tokens)
        .filter(|token| !token.is_empty())
        .collect();

    let supplied_country = country_hint.and_then(country_code);
    let has_us = supplied_country == Some("US")
        || tokens
            .iter()
            .any(|token| gazetteer::country_code(token) == Some("US"));
    let has_canadian_region = tokens.iter().any(|token| {
        gazetteer::region(token).is_some_and(|(cc, _)| cc == "CA")
            && (is_remote || gazetteer::resolve_unique(token, Some("CA"), Some("US")).is_none())
    });
    let mut explicit = Vec::new();
    for (i, token) in tokens.iter().enumerate() {
        let california =
            token.eq_ignore_ascii_case("CA") && (has_us || (i > 0 && !has_canadian_region));
        if !california
            && (gazetteer::region(token).is_none() || token.eq_ignore_ascii_case("CA"))
            && let Some(code) = country_code(token)
            && !explicit.contains(&code)
        {
            explicit.push(code);
        }
    }
    if explicit.is_empty()
        && supplied_country.is_none()
        && is_remote
        && tokens
            .iter()
            .any(|token| token.eq_ignore_ascii_case("North America"))
    {
        explicit.extend(["CA", "US"]);
    }
    if supplied_country.is_none() && explicit.len() > 1 {
        return Normalized {
            countries: explicit.into_iter().map(str::to_owned).collect(),
            remote: is_remote,
            confidence: if is_remote {
                Confidence::Remote
            } else {
                Confidence::Unknown
            },
            multiple: true,
            ..Normalized::default()
        };
    }
    let mut country = supplied_country.or_else(|| explicit.first().copied());

    // A trailing administrative marker wins over an identically named city
    // earlier in the string (Ontario, CA and New York, NY).
    let admin = tokens.iter().enumerate().rev().find_map(|(i, token)| {
        let marker = gazetteer::country_code(token);
        let california = token.eq_ignore_ascii_case("CA")
            && (country == Some("US") || (country.is_none() && i > 0));
        if marker.is_some() && !california {
            return None;
        }
        let (cc, code) = gazetteer::region(token)?;
        country
            .is_none_or(|country| country == cc)
            .then_some((i, cc, code))
    });
    let ambiguous_abbreviation = country.is_none()
        && admin.is_some_and(|(i, cc, _)| country_code(tokens[i]).is_some_and(|iso| iso != cc));
    let mut region = admin.map(|(_, _, code)| code);
    country = country.or_else(|| admin.map(|(_, cc, _)| cc));
    if let Some((i, _, _)) = admin {
        tokens.remove(i);
    }
    tokens.retain(|token| {
        (country_code(token) != country || country.is_none()) && !work_label(token)
    });

    let mut found_city = None::<gazetteer::City>;
    let mut other_locality = false;
    for token in &tokens {
        let name = city_alias(token);
        if let Some(found) = gazetteer::resolve_unique(name, region, country) {
            other_locality |= found_city.is_some_and(|prior| prior != found);
            found_city.get_or_insert(found);
        } else if gazetteer::region(token).is_some()
            || gazetteer::resolve_unique(name, None, country).is_some()
        {
            other_locality = true;
        }
    }
    if ambiguous_abbreviation && found_city.is_none() && !tokens.is_empty() && !is_remote {
        // Without a matching city, a code such as "IN" could refer to either
        // a state or a country.
        return Normalized::default();
    }
    let mut city = found_city.map(|found| found.name.to_owned());
    let coords = found_city.map(|found| found.coords);
    if let Some(found) = found_city {
        country = Some(found.country);
        region = Some(found.region_code);
    }
    let multiple = found_city.is_some() && other_locality;
    // Small towns may be absent from cities15000. A single named locality
    // with an explicit province/state still has enough context to retain.
    if city.is_none() && region.is_some() && tokens.len() == 1 && locality_name(tokens[0]) {
        city = Some(tokens[0].to_lowercase());
    }
    let countries = country.map(str::to_owned).into_iter().collect();
    let country = country.map(str::to_owned);
    if is_remote {
        let unqualified = tokens.is_empty()
            || tokens.iter().all(|token| {
                ["global", "worldwide", "any location", "anywhere"]
                    .iter()
                    .any(|name| token.eq_ignore_ascii_case(name))
            });
        return Normalized {
            remote: true,
            remote_unrestricted: country.is_none() && unqualified,
            confidence: Confidence::Remote,
            country,
            countries,
            multiple,
            ..Normalized::default()
        };
    }
    let confidence = if multiple {
        Confidence::Country
    } else if city.is_some() {
        Confidence::City
    } else if region.is_some() {
        Confidence::Region
    } else if country.is_some() {
        Confidence::Country
    } else {
        Confidence::Unknown
    };
    Normalized {
        city: city.filter(|_| !multiple),
        region: region
            .filter(|_| !multiple)
            .and_then(|code| gazetteer::region_name(country.as_deref()?, code))
            .map(str::to_owned),
        coords: coords.filter(|_| !multiple),
        country,
        countries,
        multiple,
        confidence,
        ..Normalized::default()
    }
}

fn location_tokens(part: &str) -> Vec<&str> {
    let part = part.trim().trim_matches(['-', ':']).trim();
    let part = if part.to_ascii_lowercase().ends_with(" only") {
        part[..part.len() - " only".len()].trim_end()
    } else {
        part
    };
    let lower = part.to_lowercase();
    for separator in [" and ", " & ", " + "] {
        if let Some((left, right)) = lower.split_once(separator)
            && country_code(left).is_some()
            && country_code(right).is_some()
        {
            // Locate the split in the original string to retain the source spelling.
            if let Some(i) = part.to_ascii_lowercase().find(separator) {
                return vec![&part[..i], &part[i + separator.len()..]];
            }
        }
    }
    // Workday sometimes attaches country and region to a city with hyphens.
    // Split adjacent geography markers and keep hyphens inside place names.
    let pieces: Vec<_> = part.split('-').map(str::trim).collect();
    if pieces.len() > 1
        && [pieces[0], pieces[pieces.len() - 1]].iter().any(|p| {
            (p.len() > 2 || p.bytes().all(|c| c.is_ascii_uppercase()))
                && (country_code(p).is_some() || gazetteer::region(p).is_some())
        })
    {
        return pieces;
    }
    // Some Workday boards use "USA MD Annapolis Junction".
    if let Some((prefix, rest)) = part.split_once(char::is_whitespace)
        && let Some(country) = gazetteer::country_code(prefix)
        && let Some((region, city)) = rest.trim_start().split_once(char::is_whitespace)
        && gazetteer::region_code(region, Some(country)).is_some()
    {
        return vec![prefix, region, city.trim()];
    }
    if country_code(part).is_none() && gazetteer::region(part).is_none() {
        for (index, _) in part.match_indices(' ') {
            let (name, ending) = part.split_at(index);
            let ending = ending.trim();
            if country_code(ending).is_some() || gazetteer::region(ending).is_some() {
                return vec![name.trim(), ending];
            }
        }
    }
    vec![part]
}

fn country_code(name: &str) -> Option<&'static str> {
    static COUNTRIES: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
    let name = name.trim();
    if let Some(code) = gazetteer::country_code(name) {
        return Some(code);
    }
    let lower = name.to_lowercase();
    match lower.as_str() {
        "uk" | "united kingdom" | "great britain" | "england" | "wales" | "scotland"
        | "northern ireland" => {
            return Some("GB");
        }
        "south korea" => return Some("KR"),
        "czechia" => return Some("CZ"),
        _ => (),
    }
    let countries = COUNTRIES.get_or_init(|| {
        include_str!("data/iso3166.tab")
            .lines()
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('\t'))
            .flat_map(|(code, name)| [(code.to_owned(), code), (name.to_lowercase(), code)])
            .collect()
    });
    countries
        .get(name)
        .or_else(|| countries.get(&lower))
        .copied()
}

fn city_alias(name: &str) -> &str {
    match name.to_ascii_lowercase().as_str() {
        "nyc" | "new york" => "new york city",
        _ => name,
    }
}

fn work_label(token: &str) -> bool {
    matches!(
        token.to_ascii_lowercase().as_str(),
        "hq" | "headquarters" | "office" | "only"
    )
}

fn locality_name(token: &str) -> bool {
    let low = token.to_lowercase();
    token.chars().any(char::is_alphabetic)
        && token
            .chars()
            .all(|c| c.is_alphabetic() || " .-'’".contains(c))
        && !low.ends_with(" area")
        && !low.starts_with("greater ")
}

/// Great-circle distance in kilometres.
pub fn distance_km(a: Coords, b: Coords) -> f64 {
    const EARTH_KM: f64 = 6371.0088;
    let lat1 = a.lat.to_radians();
    let lat2 = b.lat.to_radians();
    let dlat = lat2 - lat1;
    let dlon = (b.lon - a.lon).to_radians();
    let h = (dlat / 2.0).sin().powi(2) + lat1.cos() * lat2.cos() * (dlon / 2.0).sin().powi(2);
    2.0 * EARTH_KM * h.sqrt().asin()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_canadian_city_resolves_with_coordinates() {
        let found = normalize("Vancouver, British Columbia, Canada");
        assert_eq!(found.confidence, Confidence::City);
        assert_eq!(found.city.as_deref(), Some("vancouver"));
        assert_eq!(found.country.as_deref(), Some("CA"));
        assert!(found.coords.is_some());
    }

    #[test]
    fn a_suburb_resolves_on_its_own() {
        let found = normalize("Burnaby, BC");
        assert_eq!(found.confidence, Confidence::City);
        assert_eq!(found.city.as_deref(), Some("burnaby"));
        assert_eq!(found.country.as_deref(), Some("CA"));
    }

    #[test]
    fn the_region_disambiguates_a_duplicate_name() {
        let bc = normalize("Richmond, BC, Canada");
        let va = normalize("Richmond, VA, United States");
        assert_eq!(bc.country.as_deref(), Some("CA"));
        assert_eq!(va.country.as_deref(), Some("US"));
        assert!(distance_km(bc.coords.unwrap(), va.coords.unwrap()) > 1000.0);
    }

    #[test]
    fn remote_is_recorded_without_a_city() {
        let found = normalize("Remote - Canada");
        assert!(found.remote);
        assert_eq!(found.confidence, Confidence::Remote);
        assert!(found.coords.is_none());
    }

    #[test]
    fn normalizes_board_location_formats_to_the_same_city() {
        let expected = normalize("Vancouver, British Columbia, Canada");
        for raw in [
            "Vancouver BC",
            "Vancouver (BC)",
            "CA-BC-Vancouver",
            "Vancouver, BC, CA",
        ] {
            assert_eq!(normalize(raw), expected, "{raw}");
        }
        for (raw, city, region, country) in [
            ("New York, NY", "new york city", "New York", "US"),
            ("Ontario, CA", "ontario", "California", "US"),
            ("Seattle", "seattle", "Washington", "US"),
            (
                "Berkeley Heights, NJ",
                "berkeley heights",
                "New Jersey",
                "US",
            ),
            (
                "Saint-Roch-de-l'Achigan (QC)",
                "saint-roch-de-l'achigan",
                "Quebec",
                "CA",
            ),
        ] {
            let normalized = normalize(raw);
            assert_eq!(normalized.city.as_deref(), Some(city), "{raw}");
            assert_eq!(normalized.region.as_deref(), Some(region), "{raw}");
            assert_eq!(normalized.country.as_deref(), Some(country), "{raw}");
        }
    }

    #[test]
    fn resolves_postal_localities_and_country_first_labels() {
        let expected = normalize("Annapolis Junction, Maryland, United States");
        assert_eq!(expected.city.as_deref(), Some("annapolis junction"));
        assert_eq!(expected.country.as_deref(), Some("US"));
        for raw in ["Annapolis Junction, MD", "USA MD Annapolis Junction"] {
            assert_eq!(normalize(raw), expected, "{raw}");
        }
        assert_eq!(
            normalize("USA VA Herndon"),
            normalize("Herndon, Virginia, United States")
        );
        assert!(normalize("Hyderabad - TS - IN").country.is_none());
        let multiple = normalize("2 Locations");
        assert!(multiple.multiple && multiple.city.is_none() && multiple.country.is_none());
        assert!(!normalize_with("2 Locations", None, Some(true)).remote_unrestricted);
    }

    #[test]
    fn remote_country_variants_omit_office_fields() {
        for (raw, country) in [
            ("Remote in Canada", "CA"),
            ("Remote / Canada", "CA"),
            ("Remote within the US", "US"),
            ("Remote (US only)", "US"),
            ("USA - IL (Remote)", "US"),
            ("San Francisco, CA (Remote)", "US"),
            ("United States Work at Home", "US"),
            ("Remote - Ireland", "IE"),
        ] {
            let normalized = normalize(raw);
            assert!(normalized.remote && !normalized.multiple, "{raw}");
            assert_eq!(normalized.country.as_deref(), Some(country), "{raw}");
            assert!(
                normalized.city.is_none() && normalized.region.is_none(),
                "{raw}"
            );
            assert!(normalized.coords.is_none(), "{raw}");
        }
        let dual = normalize("Remote in US and Canada");
        assert_eq!(dual.countries, ["CA", "US"]);
        assert!(dual.remote && dual.multiple && dual.country.is_none());
        assert!(normalize("Remote, Global").remote_unrestricted);
        assert!(!normalize("Any Location / Remote").multiple);
        assert!(!normalize("Remote, EMEA").remote_unrestricted);
    }

    #[test]
    fn avoids_inventing_a_city_and_honors_structured_fields() {
        assert!(normalize("Richmond").city.is_none());
        let london = normalize("London, England");
        assert_eq!(london.country.as_deref(), Some("GB"));
        assert!(london.coords.is_none());
        assert!(normalize("Bengaluru, IN").country.is_none());
        let multiple = normalize("Vancouver, BC | Toronto, ON");
        assert!(multiple.multiple && multiple.city.is_none());
        let comma_separated = normalize("Vancouver, BC, Toronto, ON");
        assert!(comma_separated.multiple && comma_separated.city.is_none());
        for parsed in [
            multiple,
            comma_separated,
            normalize("Vancouver, British Columbia, Canada, Toronto, Ontario, Canada"),
        ] {
            let cities: Vec<_> = parsed
                .alternatives
                .iter()
                .map(|item| item.location.city.as_deref().unwrap())
                .collect();
            assert_eq!(cities, ["vancouver", "toronto"]);
        }
        let legacy = Normalized::default().with_legacy_alternatives("2 Locations");
        assert_eq!(legacy.reported_count, Some(2));
        assert!(legacy.multiple && legacy.alternatives.is_empty());
        let remote = normalize_with("Toronto, Ontario", Some("CA"), Some(true));
        assert!(remote.remote && remote.city.is_none());
        assert_eq!(remote.country.as_deref(), Some("CA"));
        assert!(!normalize("Toronto, ON (Hybrid remote)").remote);
        assert!(!normalize_with("Toronto, ON (Remote)", None, Some(false)).remote);
    }

    #[test]
    fn a_region_only_posting_is_not_a_city() {
        let found = normalize("Ontario, Canada");
        assert_eq!(found.confidence, Confidence::Region);
        assert!(found.coords.is_none());
    }

    #[test]
    fn distance_to_a_nearby_suburb_is_small() {
        let vancouver = normalize("Vancouver, BC").coords.unwrap();
        let burnaby = normalize("Burnaby, BC").coords.unwrap();
        let km = distance_km(vancouver, burnaby);
        assert!((5.0..25.0).contains(&km), "unexpected distance {km}");
    }
}
