use kangaroo_protocol::PostingSummary;

#[derive(Clone, Copy)]
enum Section {
    Required,
    Responsibilities,
    Preferred,
    Conditions,
    General,
}

fn heading(line: &str) -> Option<Section> {
    let lower = line.trim().trim_end_matches(':').trim().to_lowercase();
    let lower = lower
        .strip_suffix(" (required skills/experience)")
        .or_else(|| lower.strip_suffix(" (desired skills/experience)"))
        .unwrap_or(&lower);
    match lower {
        "qualifications" => Some(Section::General),
        "requirements"
        | "required qualifications"
        | "minimum qualifications"
        | "basic qualifications"
        | "required skills"
        | "what you need"
        | "what you’ll need"
        | "what you'll need" => Some(Section::Required),
        "responsibilities"
        | "your responsibilities"
        | "what you'll do"
        | "what you’ll do"
        | "what you will do"
        | "duties"
        | "tasks"
        | "job responsibilities" => Some(Section::Responsibilities),
        "preferred qualifications"
        | "preferred skills"
        | "preferred skills and experience"
        | "nice to have"
        | "nice-to-have"
        | "bonus qualifications"
        | "bonus points"
        | "desired qualifications" => Some(Section::Preferred),
        "work conditions"
        | "working conditions"
        | "work environment"
        | "employment conditions"
        | "work schedule"
        | "work arrangement"
        | "location and work arrangements" => Some(Section::Conditions),
        _ => None,
    }
}

pub fn extract(text: &str) -> PostingSummary {
    let mut result = PostingSummary::default();
    let mut section = None;
    // Some older source records stored HTML rather than rendered text.
    let text = if text.contains("<p")
        || text.contains("<ul")
        || text.contains("<li")
        || text.contains("<h2")
    {
        kangaroo_scan::sources::description_text(text)
    } else {
        text.to_owned()
    };
    let text = text.as_str();
    // Older caches lost line breaks. Recover only explicit colon-terminated headings;
    // keep each intervening passage intact rather than inventing list boundaries.
    let restored = {
        use std::sync::OnceLock;
        static HEADINGS: OnceLock<regex::Regex> = OnceLock::new();
        let re = HEADINGS.get_or_init(|| regex::Regex::new(
            r"(?i)(?:^|\s)((?:required qualifications|minimum qualifications|basic qualifications(?: \(required skills/experience\))?|required skills|qualifications|requirements|responsibilities|your responsibilities|job responsibilities|duties|tasks|what you['’]ll do|what you will do|what you['’]ll need|what you need|preferred qualifications(?: \(desired skills/experience\))?|preferred skills and experience|preferred skills|nice[ -]to[ -]have|bonus qualifications|desired qualifications|working conditions|work conditions|work environment|employment conditions|work schedule|work arrangement|location and work arrangements|benefits|about us|equal opportunity|compensation|salary):)\s*"
        ).unwrap());
        let mut out = String::new();
        let mut cursor = 0;
        for cap in re.captures_iter(text) {
            let whole = cap.get(0).unwrap();
            let label = cap.get(1).unwrap();
            let generic = matches!(
                label.as_str().to_ascii_lowercase().as_str(),
                "requirements:" | "qualifications:" | "responsibilities:" | "duties:" | "tasks:"
            );
            let prefix = &text[..label.start()];
            let before = prefix.trim_end_matches([' ', '\t']);
            let previous_word = before
                .split_whitespace()
                .last()
                .unwrap_or("")
                .to_ascii_lowercase();
            // Generic lower-case wording within prose is not a section heading.
            if generic
                && !before.is_empty()
                && !before.ends_with(['.', '!', '?', '\n', '•', '●', '▪'])
                && (label
                    .as_str()
                    .chars()
                    .next()
                    .is_some_and(char::is_lowercase)
                    || matches!(
                        previous_word.as_str(),
                        "legal" | "regulatory" | "business" | "technical"
                    ))
            {
                continue;
            }
            out.push_str(&text[cursor..whole.start()]);
            out.push('\n');
            out.push_str(label.as_str());
            out.push('\n');
            cursor = whole.end();
        }
        out.push_str(&text[cursor..]);
        static TERMINAL: OnceLock<regex::Regex> = OnceLock::new();
        let terminal = TERMINAL.get_or_init(|| regex::Regex::new(r"(?i)(?:^|[.!?]\s+|\n)(?:we are an equal opportunity employer|we are committed to (?:diversity|providing equal)|equal opportunity employer)\b").unwrap());
        if let Some(end) = terminal.find(&out) {
            out.truncate(end.start());
        }
        out
    };
    use std::sync::OnceLock;
    static HYPHEN_ITEM: OnceLock<regex::Regex> = OnceLock::new();
    let hyphen_item = HYPHEN_ITEM.get_or_init(|| regex::Regex::new(r"\s+-\s+([A-Za-z])").unwrap());
    let mut split_lists = String::new();
    for line in restored.lines() {
        if line.trim_start().starts_with("- ") {
            split_lists.push_str(&hyphen_item.replace_all(line, "\n$1"));
        } else {
            split_lists.push_str(line);
        }
        split_lists.push('\n');
    }
    for raw in split_lists.split(['\n', '•', '●', '▪']) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(next) = heading(line) {
            section = Some(next);
            continue;
        }
        // A new, unrecognized heading ends the previous section.
        if line.ends_with(':') && line.len() < 100 {
            section = None;
            continue;
        }
        let item = line
            .trim_start_matches(['•', '●', '▪', '-', '*', ' '])
            .trim();
        if item.is_empty() {
            continue;
        }
        let lower = item.to_lowercase();
        if lower.starts_with("equal opportunity employer")
            || lower.starts_with("we are an equal opportunity")
            || lower.starts_with("we are an equal opportunity employer")
            || lower.starts_with("we are committed to diversity")
            || lower.starts_with("we are committed to providing equal")
        {
            section = None;
            continue;
        }
        let optional = [
            "preferred",
            "nice to have",
            "nice-to-have",
            "a plus",
            "an asset",
            "bonus",
            "optional",
        ]
        .iter()
        .any(|phrase| lower.contains(phrase));
        let negated_requirement = [
            "not required",
            "no degree required",
            "no experience required",
            "no degree is required",
            "no experience is required",
        ]
        .iter()
        .any(|phrase| lower.contains(phrase));
        let explicit_required =
            lower.contains("must ") || (lower.contains("required") && !negated_requirement);
        // A flattened passage can contain both mandatory and optional statements;
        // without item boundaries there is no safe way to assign either one.
        let is_qualification = matches!(
            section,
            Some(Section::General | Section::Required | Section::Preferred)
        );
        if is_qualification && optional && explicit_required {
            continue;
        }
        if is_qualification && negated_requirement && !optional {
            continue;
        }
        let target = match section {
            Some(Section::General) if optional => &mut result.preferred_qualifications,
            Some(Section::General) if explicit_required => &mut result.required_qualifications,
            Some(Section::General) => continue,
            Some(Section::Required) if optional => &mut result.preferred_qualifications,
            Some(Section::Required) => &mut result.required_qualifications,
            Some(Section::Responsibilities) => &mut result.responsibilities,
            Some(Section::Preferred) => &mut result.preferred_qualifications,
            Some(Section::Conditions) => &mut result.work_conditions,
            None => continue,
        };
        if !target.iter().any(|existing| existing == item) {
            target.push(item.to_owned());
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_employer_items_and_never_makes_optional_items_required() {
        let summary = extract(
            "Requirements:\n• 2 years of Rust or equivalent experience\n• Python is a plus\nResponsibilities:\n- Build APIs\nBenefits:\nFree lunch\nPreferred qualifications:\nCloud experience",
        );
        assert_eq!(
            summary.required_qualifications,
            ["2 years of Rust or equivalent experience"]
        );
        assert_eq!(
            summary.preferred_qualifications,
            ["Python is a plus", "Cloud experience"]
        );
        assert_eq!(summary.responsibilities, ["Build APIs"]);
    }
    #[test]
    fn flattened_description_is_not_guessed() {
        let result =
            extract("Requirements: Rust Responsibilities: Build APIs Benefits: Free lunch");
        assert_eq!(result.required_qualifications, ["Rust"]);
        assert_eq!(result.responsibilities, ["Build APIs"]);
        assert!(result.work_conditions.is_empty());
    }
    #[test]
    fn avoids_negation_mixed_passages_and_prose_headings() {
        let result = extract(
            "Qualifications:\nNo degree required\nMust know Rust and Python is a plus\nMust know Go\nPreferred but not required: Java",
        );
        assert_eq!(result.required_qualifications, ["Must know Go"]);
        assert_eq!(
            result.preferred_qualifications,
            ["Preferred but not required: Java"]
        );
        let result = extract("We comply with legal requirements: Background checks may apply.");
        assert_eq!(result, PostingSummary::default());
        let result = extract(
            "Basic Qualifications: Must know Rust and Python is a plus Preferred Qualifications: Go",
        );
        assert!(result.required_qualifications.is_empty());
        assert_eq!(result.preferred_qualifications, ["Go"]);
    }

    #[test]
    fn terminal_statement_ends_flattened_section() {
        let result = extract(
            "Basic Qualifications: Rust. We are an equal opportunity employer and welcome everyone.",
        );
        assert_eq!(result.required_qualifications, ["Rust"]);
    }

    #[test]
    fn qualification_cues_do_not_filter_duties_or_work_conditions() {
        let result = extract(
            "What you’ll do: Build and maintain optional plugins required by our customers. Work schedule: Overtime is not required.",
        );
        assert_eq!(
            result.responsibilities,
            ["Build and maintain optional plugins required by our customers."]
        );
        assert_eq!(result.work_conditions, ["Overtime is not required."]);
    }
    #[test]
    fn recovers_real_legacy_headings_html_and_hyphen_lists() {
        let result = extract(
            "Basic Qualifications (Required Skills/Experience): Rust or Go Preferred Qualifications (Desired Skills/Experience): - Cloud - 1 - 2 years of AWS",
        );
        assert_eq!(result.required_qualifications, ["Rust or Go"]);
        // Numeric ranges are kept intact, including the employer's hyphen.
        assert_eq!(
            result.preferred_qualifications,
            ["Cloud - 1 - 2 years of AWS"]
        );
        let result = extract("PREFERRED SKILLS AND EXPERIENCE: - Rust or Go - Cloud");
        assert_eq!(result.preferred_qualifications, ["Rust or Go", "Cloud"]);
        let result = extract(
            "<p><strong>Basic qualifications</strong></p><ul><li>Rust or Go</li><li>Cloud</li></ul>",
        );
        assert_eq!(result.required_qualifications, ["Rust or Go", "Cloud"]);
    }
}
