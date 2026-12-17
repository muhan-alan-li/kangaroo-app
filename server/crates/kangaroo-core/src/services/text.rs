//! Shared HTML-to-text helpers used by the scan and the engine.

use regex::Regex;
use std::sync::OnceLock;

/// Remove HTML while retaining employer paragraph and list boundaries.
pub fn description_text(fragment: &str) -> String {
    static BREAKS: OnceLock<Regex> = OnceLock::new();
    let text = BREAKS
        .get_or_init(|| {
            Regex::new(r"(?i)</?(?:p|div|li|ul|ol|h[1-6]|br|section|article|tr)(?:\s[^>]*)?/?>")
                .unwrap()
        })
        .replace_all(fragment, "\n");
    text.lines()
        .map(strip_tags)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Remove tags, decode entities, collapse spaces.
pub fn strip_tags(fragment: &str) -> String {
    static TAGS: OnceLock<Regex> = OnceLock::new();
    static SPACES: OnceLock<Regex> = OnceLock::new();
    let no_tags = TAGS
        .get_or_init(|| Regex::new(r"(?s)<[^>]*>").unwrap())
        .replace_all(fragment, " ");
    let decoded = html_escape::decode_html_entities(&no_tags);
    SPACES
        .get_or_init(|| Regex::new(r"\s+").unwrap())
        .replace_all(decoded.trim(), " ")
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_tags_decodes_entities_and_collapses_spaces() {
        assert_eq!(strip_tags("  <b>Rust</b> &amp; Go  "), "Rust & Go");
    }

    #[test]
    fn description_text_keeps_paragraph_and_list_boundaries() {
        assert_eq!(
            description_text(
                "<h2>Requirements</h2><ul><li>Rust &amp; Go</li><li>2 years</li></ul>"
            ),
            "Requirements\nRust & Go\n2 years"
        );
    }
}
