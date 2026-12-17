//! A small, bundled gazetteer of Canadian and US cities.
//!
//! The rows come from GeoNames `cities15000` (cities with a population over
//! 15,000), filtered to CA and US, supplemented by GeoNames locality records.
//! Data © GeoNames, licensed CC-BY 4.0. There is no network call and no API key: a
//! location name is resolved from this table, so the scan stays deterministic.
//!
//! Lookups are keyed by `(name, country, region)`. The region is what tells
//! Richmond, BC from Richmond, VA, so callers should pass it whenever a posting
//! gives one.

use std::collections::HashMap;
use std::sync::OnceLock;

const CITY_DATA: &str = include_str!("data/na_cities.tsv");
const REGION_DATA: &str = include_str!("data/na_admin1.tsv");

/// Credit for the bundled data, shown in the app.
pub const CREDIT: &str = "City data: GeoNames, CC-BY 4.0";

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Coords {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct City {
    /// Lowercase city name as the gazetteer stores it.
    pub name: &'static str,
    /// ISO country code: `CA` or `US`.
    pub country: &'static str,
    /// GeoNames admin1 code (a number in Canada, a state code in the US).
    pub region_code: &'static str,
    pub coords: Coords,
}

#[derive(Default)]
struct Index {
    cities: Vec<City>,
    by_name: HashMap<String, Vec<usize>>,
    by_country_name: HashMap<String, Vec<usize>>,
    by_key: HashMap<String, Vec<usize>>,
    regions: HashMap<String, (&'static str, &'static str)>,
    region_names: HashMap<(&'static str, &'static str), &'static str>,
}

static INDEX: OnceLock<Index> = OnceLock::new();

fn index() -> &'static Index {
    INDEX.get_or_init(|| {
        let mut idx = Index::default();
        for line in REGION_DATA.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 3 {
                continue;
            }
            let (country, code, name) = (cols[0], cols[1], cols[2]);
            idx.regions.insert(name.to_lowercase(), (country, code));
            idx.regions.insert(code.to_lowercase(), (country, code));
            idx.region_names.insert((country, code), name);
        }
        // Canada's GeoNames codes are numeric; postings use letter abbreviations.
        for (abbr, code) in [
            ("AB", "01"),
            ("BC", "02"),
            ("MB", "03"),
            ("NB", "04"),
            ("NL", "05"),
            ("NS", "07"),
            ("NT", "13"),
            ("NU", "14"),
            ("ON", "08"),
            ("PE", "09"),
            ("QC", "10"),
            ("SK", "11"),
            ("YT", "12"),
        ] {
            idx.regions.insert(abbr.to_lowercase(), ("CA", code));
        }
        for line in CITY_DATA.lines() {
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 6 {
                continue;
            }
            let city = City {
                name: cols[0],
                coords: Coords {
                    lat: cols[2].parse().unwrap_or(0.0),
                    lon: cols[3].parse().unwrap_or(0.0),
                },
                country: cols[4],
                region_code: cols[5],
            };
            let i = idx.cities.len();
            idx.cities.push(city);
            let by_name = &mut idx.by_name;
            by_name.entry(city.name.to_owned()).or_default().push(i);
            idx.by_country_name
                .entry(format!("{}|{}", city.name, city.country))
                .or_default()
                .push(i);
            idx.by_key
                .entry(format!(
                    "{}|{}|{}",
                    city.name, city.country, city.region_code
                ))
                .or_default()
                .push(i);
            if !cols[1].is_empty() && cols[1] != cols[0] {
                by_name.entry(cols[1].to_owned()).or_default().push(i);
                idx.by_country_name
                    .entry(format!("{}|{}", cols[1], city.country))
                    .or_default()
                    .push(i);
                idx.by_key
                    .entry(format!("{}|{}|{}", cols[1], city.country, city.region_code))
                    .or_default()
                    .push(i);
            }
        }
        idx
    })
}

/// Every city in the bundled table, for building a searchable picker.
pub fn cities() -> &'static [City] {
    &index().cities
}

/// The human-readable province/state name for an admin1 code.
pub fn region_name(country: &str, code: &str) -> Option<&'static str> {
    index().region_names.get(&(country, code)).copied()
}

/// The ISO country code a posting's text implies, if it names one.
pub fn country_code(text: &str) -> Option<&'static str> {
    match text.trim().to_lowercase().as_str() {
        "ca" | "can" | "canada" => Some("CA"),
        "us" | "usa" | "u.s" | "u.s." | "u.s.a." | "united states" | "united states of america" => {
            Some("US")
        }
        _ => None,
    }
}

/// The GeoNames admin1 code for a province/state name or abbreviation.
pub fn region_code(text: &str, country: Option<&str>) -> Option<&'static str> {
    let (found_country, code) = region(text)?;
    if country.is_some_and(|c| c != found_country) {
        return None;
    }
    Some(code)
}

pub fn region(text: &str) -> Option<(&'static str, &'static str)> {
    match text.trim().to_lowercase().as_str() {
        "québec" | "pq" => Some(("CA", "10")),
        "nwt" => Some(("CA", "13")),
        name => index().regions.get(name).copied(),
    }
}

fn normalize_name(name: &str) -> String {
    let mut out = name.trim().to_lowercase();
    while out.ends_with('.') || out.ends_with(',') {
        out.pop();
    }
    if let Some(stripped) = out.strip_prefix("greater ") {
        out = stripped
            .strip_suffix(" area")
            .unwrap_or(stripped)
            .trim()
            .to_owned();
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A city match for postings must respect all supplied geography. Ambiguous
/// names require enough context to identify a single state or province.
pub fn resolve_unique(name: &str, region: Option<&str>, country: Option<&str>) -> Option<City> {
    let name = normalize_name(name);
    let idx = index();
    let mut cities = idx
        .by_name
        .get(&name)?
        .iter()
        .map(|&i| idx.cities[i])
        .filter(|c| {
            country.is_none_or(|cc| cc == c.country) && region.is_none_or(|rc| rc == c.region_code)
        });
    let first = cities.next()?;
    cities
        .all(|c| (c.country, c.region_code) == (first.country, first.region_code))
        .then_some(first)
}

fn pick(indices: &[usize], region: Option<&str>, idx: &Index) -> Option<City> {
    if let Some(code) = region
        && let Some(&i) = indices.iter().find(|&&i| idx.cities[i].region_code == code)
    {
        return Some(idx.cities[i]);
    }
    indices.first().map(|&i| idx.cities[i])
}

/// Resolve a city name to a coordinate, narrowing by country and region when
/// they are known. An ambiguous name with no region resolves to its first row;
/// callers should pass a region whenever they have one.
pub fn resolve(name: &str, region: Option<&str>, country: Option<&str>) -> Option<City> {
    let name = normalize_name(name);
    if name.is_empty() {
        return None;
    }
    let idx = index();
    let country = country.and_then(country_code);
    let region = region.and_then(|text| region_code(text, country));

    if let (Some(cc), Some(rc)) = (country, region)
        && let Some(all) = idx.by_key.get(&format!("{name}|{cc}|{rc}"))
        && let Some(city) = pick(all, Some(rc), idx)
    {
        return Some(city);
    }
    if let Some(cc) = country
        && let Some(all) = idx.by_country_name.get(&format!("{name}|{cc}"))
        && let Some(city) = pick(all, region, idx)
    {
        return Some(city);
    }
    idx.by_name
        .get(&name)
        .and_then(|all| pick(all, region, idx))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_burnaby_to_canada() {
        let city = resolve("Burnaby", Some("BC"), Some("Canada")).unwrap();
        assert_eq!(city.country, "CA");
        assert!((city.coords.lat - 49.26636).abs() < 0.01);
    }

    #[test]
    fn region_disambiguates_richmond() {
        let bc = resolve("Richmond", Some("BC"), Some("CA")).unwrap();
        let va = resolve("Richmond", Some("VA"), Some("US")).unwrap();
        assert_ne!(bc.coords, va.coords);
        assert_eq!(bc.country, "CA");
        assert_eq!(va.country, "US");
    }

    #[test]
    fn resolves_a_us_state_abbreviation() {
        let city = resolve("Bellevue", Some("WA"), Some("US")).unwrap();
        assert_eq!(city.country, "US");
        assert!((city.coords.lat - 47.61038).abs() < 0.01);
    }

    #[test]
    fn unknown_city_has_no_coordinates() {
        assert!(resolve("Wakanda", None, Some("Canada")).is_none());
    }
}
