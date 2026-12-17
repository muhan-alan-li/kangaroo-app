//! The metro areas onboarding offers.
//!
//! A metro is a group of place names that read as one job market: the city, its
//! suburbs, and the names that need a country signal because they exist
//! elsewhere ("Richmond" is in BC and in Virginia). The catalog is a starting
//! point, not a limit: onboarding also takes a free-form city, so a user outside
//! these markets is not stuck.
//!
//! A profile copies the metro it chooses. The catalog can change without moving
//! a user's locations, because the profile holds the resolved place, not a key.

use serde::{Deserialize, Serialize};

/// One ranked place in a profile: a metro city group, or a catch-all region.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The tier key the posting rows carry, unique within a profile.
    pub key: String,
    /// What the window shows for this tier.
    pub label: String,
    /// `canada`, `usa`, or empty when the place is not tied to one country.
    pub country: String,
    /// The city, province or state text a job board search should use.
    /// `None` for a tier that never drives a search, such as a catch-all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search_location: Option<String>,
    /// Place names that match on sight.
    #[serde(default)]
    pub cities: Vec<String>,
    /// Place names that need an explicit Canada signal, because the same name
    /// exists outside the country.
    #[serde(default)]
    pub ambiguous_cities: Vec<String>,
}

impl Place {
    /// A free-form city the catalog does not list. The city is exact (no
    /// suburbs), because the user named one place.
    pub fn custom(city: &str, country: &str) -> Self {
        let city = city.trim();
        let (label, search, prefix) = match country {
            "usa" => (format!("{city} area"), city.to_owned(), "us_".to_owned()),
            _ => (format!("{city} area"), city.to_owned(), "ca_".to_owned()),
        };
        Self {
            key: format!("{prefix}{}", slug(city)),
            label,
            country: country.to_owned(),
            search_location: Some(search),
            cities: vec![city.to_lowercase()],
            ambiguous_cities: Vec::new(),
        }
    }
}

/// Lowercase letters and digits, joined by underscores. Used for tier keys that
/// come from free text, so the key is stable and safe in SQLite and JSON.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    out.trim_matches('_').to_owned()
}

/// One metro the onboarding form offers, with its place names already resolved.
pub struct Metro {
    pub key: &'static str,
    pub label: &'static str,
    pub country: &'static str,
    pub search_location: &'static str,
    pub cities: &'static [&'static str],
    pub ambiguous_cities: &'static [&'static str],
}

impl Metro {
    pub fn place(&self) -> Place {
        Place {
            key: self.key.to_owned(),
            label: self.label.to_owned(),
            country: self.country.to_owned(),
            search_location: Some(self.search_location.to_owned()),
            cities: self.cities.iter().map(|c| (*c).to_owned()).collect(),
            ambiguous_cities: self
                .ambiguous_cities
                .iter()
                .map(|c| (*c).to_owned())
                .collect(),
        }
    }
}

/// The metro areas the form lists, in no particular order: the profile's own
/// order is the rank.
pub const METROS: &[Metro] = &[
    Metro {
        key: "vancouver",
        label: "Greater Vancouver",
        country: "canada",
        search_location: "Vancouver, BC",
        cities: &[
            "vancouver",
            "burnaby",
            "north vancouver",
            "west vancouver",
            "new westminster",
            "coquitlam",
            "port coquitlam",
            "port moody",
            "maple ridge",
            "pitt meadows",
            "ubc",
            "sfu",
            "metrotown",
            "brentwood",
        ],
        ambiguous_cities: &[
            "richmond",
            "surrey",
            "delta",
            "langley",
            "white rock",
            "tsawwassen",
            "ladner",
        ],
    },
    Metro {
        key: "seattle",
        label: "Greater Seattle",
        country: "usa",
        search_location: "Seattle, WA",
        cities: &[
            "seattle",
            "bellevue",
            "redmond",
            "kirkland",
            "bothell",
            "renton",
            "tacoma",
            "everett",
            "lynnwood",
            "issaquah",
            "woodinville",
        ],
        ambiguous_cities: &[],
    },
    Metro {
        key: "toronto",
        label: "Greater Toronto",
        country: "canada",
        search_location: "Toronto, ON",
        cities: &[
            "toronto",
            "mississauga",
            "brampton",
            "markham",
            "vaughan",
            "richmond hill",
            "oakville",
            "waterloo",
            "kitchener",
            "guelph",
            "barrie",
            "scarborough",
            "etobicoke",
        ],
        ambiguous_cities: &["london", "hamilton", "kingston", "windsor"],
    },
    Metro {
        key: "sf_bay_area",
        label: "SF Bay Area",
        country: "usa",
        search_location: "San Francisco, CA",
        cities: &[
            "san francisco",
            "south san francisco",
            "sf bay area",
            "oakland",
            "berkeley",
            "san jose",
            "sunnyvale",
            "santa clara",
            "mountain view",
            "palo alto",
            "menlo park",
            "redwood city",
            "san mateo",
            "fremont",
            "cupertino",
            "silicon valley",
        ],
        ambiguous_cities: &[],
    },
    Metro {
        key: "montreal",
        label: "Greater Montreal",
        country: "canada",
        search_location: "Montreal, QC",
        cities: &[
            "montreal",
            "montréal",
            "laval",
            "longueuil",
            "brossard",
            "saint-laurent",
            "verdun",
            "pointe-claire",
        ],
        ambiguous_cities: &[],
    },
    Metro {
        key: "ottawa",
        label: "Ottawa–Gatineau",
        country: "canada",
        search_location: "Ottawa, ON",
        cities: &[
            "ottawa", "gatineau", "kanata", "nepean", "orleans", "orléans", "hull",
        ],
        ambiguous_cities: &[],
    },
    Metro {
        key: "calgary",
        label: "Calgary",
        country: "canada",
        search_location: "Calgary, AB",
        cities: &["calgary", "airdrie", "cochrane", "okotoks"],
        ambiguous_cities: &[],
    },
    Metro {
        key: "edmonton",
        label: "Edmonton",
        country: "canada",
        search_location: "Edmonton, AB",
        cities: &["edmonton", "st. albert", "sherwood park", "leduc"],
        ambiguous_cities: &[],
    },
    Metro {
        key: "new_york",
        label: "New York City",
        country: "usa",
        search_location: "New York, NY",
        cities: &[
            "new york",
            "nyc",
            "manhattan",
            "brooklyn",
            "queens",
            "jersey city",
            "hoboken",
            "newark",
        ],
        ambiguous_cities: &[],
    },
    Metro {
        key: "boston",
        label: "Greater Boston",
        country: "usa",
        search_location: "Boston, MA",
        cities: &[
            "boston",
            "cambridge",
            "somerville",
            "waltham",
            "burlington",
            "quincy",
            "brookline",
        ],
        ambiguous_cities: &[],
    },
    Metro {
        key: "austin",
        label: "Austin",
        country: "usa",
        search_location: "Austin, TX",
        cities: &["austin", "round rock", "cedar park", "pflugerville"],
        ambiguous_cities: &[],
    },
    Metro {
        key: "los_angeles",
        label: "Greater Los Angeles",
        country: "usa",
        search_location: "Los Angeles, CA",
        cities: &[
            "los angeles",
            "santa monica",
            "culver city",
            "pasadena",
            "long beach",
            "irvine",
            "el segundo",
            "burbank",
        ],
        ambiguous_cities: &[],
    },
    Metro {
        key: "chicago",
        label: "Greater Chicago",
        country: "usa",
        search_location: "Chicago, IL",
        cities: &[
            "chicago",
            "evanston",
            "naperville",
            "schaumburg",
            "oak brook",
            "cicero",
        ],
        ambiguous_cities: &[],
    },
    Metro {
        key: "denver",
        label: "Greater Denver",
        country: "usa",
        search_location: "Denver, CO",
        cities: &[
            "denver",
            "boulder",
            "aurora",
            "lakewood",
            "centennial",
            "westminster",
        ],
        ambiguous_cities: &[],
    },
];

/// The metro with this key, when the catalog has one.
pub fn metro(key: &str) -> Option<&'static Metro> {
    METROS.iter().find(|metro| metro.key == key)
}

/// The country label the form shows.
pub fn country_label(country: &str) -> &'static str {
    match country {
        "usa" => "United States",
        "canada" => "Canada",
        _ => "Anywhere",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_metro_resolves_to_a_place() {
        for metro in METROS {
            let place = metro.place();
            assert_eq!(place.key, metro.key);
            assert!(!place.cities.is_empty());
            assert_eq!(
                place.search_location.as_deref(),
                Some(metro.search_location)
            );
            assert!(matches!(place.country.as_str(), "canada" | "usa"));
        }
    }

    #[test]
    fn keys_are_unique() {
        let mut keys: Vec<&str> = METROS.iter().map(|m| m.key).collect();
        keys.sort_unstable();
        let count = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }

    #[test]
    fn a_custom_city_becomes_an_exact_place() {
        let place = Place::custom("Kelowna, BC", "canada");
        assert_eq!(place.key, "ca_kelowna_bc");
        assert_eq!(place.cities, vec!["kelowna, bc"]);
        assert_eq!(place.search_location.as_deref(), Some("Kelowna, BC"));
    }

    #[test]
    fn slug_collapses_separators() {
        assert_eq!(slug("St. John's"), "st_john_s");
        assert_eq!(slug("  "), "");
    }
}
