//! Structural and cross-stage checks for the three model contracts.
use anyhow::{Result, ensure};
use serde_json::Value;
use std::collections::HashSet;

fn string<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    let s = v.get(key).and_then(Value::as_str).unwrap_or("");
    ensure!(!s.trim().is_empty(), "{key} must be a non-empty string");
    Ok(s)
}
fn array<'a>(v: &'a Value, key: &str) -> Result<&'a Vec<Value>> {
    v.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow::anyhow!("{key} must be an array"))
}
fn strings(v: &Value, key: &str) -> Result<()> {
    ensure!(
        array(v, key)?
            .iter()
            .all(|x| x.as_str().is_some_and(|s| !s.trim().is_empty())),
        "{key} must contain strings"
    );
    Ok(())
}
pub(crate) fn requirements(v: &Value, missing_text: bool) -> Result<()> {
    let groups = array(v, "requirement_groups")?;
    ensure!(
        if missing_text {
            groups.len() == 1
        } else {
            (3..=7).contains(&groups.len())
        },
        "requirement_groups has an invalid count"
    );
    let mut ids = HashSet::new();
    for group in groups {
        ensure!(
            ids.insert(string(group, "id")?),
            "requirement IDs must be unique"
        );
        ensure!(
            matches!(string(group, "kind")?, "must" | "preferred"),
            "invalid requirement kind"
        );
        string(group, "text")?;
        string(group, "evidence_that_would_pass")?;
    }
    strings(v, "gates")?;
    if missing_text {
        string(v, "notes")?;
    }
    Ok(())
}
pub(crate) fn matches(v: &Value, requirements: &Value, resume: &str) -> Result<()> {
    let expected: HashSet<&str> = array(requirements, "requirement_groups")?
        .iter()
        .filter_map(|g| g["id"].as_str())
        .collect();
    let mut actual = HashSet::new();
    for entry in array(v, "matches")? {
        let id = string(entry, "id")?;
        ensure!(
            expected.contains(id) && actual.insert(id),
            "match IDs must correspond uniquely to requirements"
        );
        let status = string(entry, "status")?;
        ensure!(
            matches!(status, "met" | "transferable" | "missing"),
            "invalid match status"
        );
        string(entry, "why")?;
        if status == "missing" {
            ensure!(
                entry.get("evidence") == Some(&Value::Null),
                "missing evidence must be null"
            );
        } else {
            let evidence = string(entry, "evidence")?;
            ensure!(
                resume.contains(evidence),
                "evidence must appear verbatim in the resume"
            );
        }
    }
    ensure!(
        actual == expected,
        "each requirement needs exactly one match"
    );
    Ok(())
}
pub(crate) fn brief(v: &Value, matches: &Value) -> Result<()> {
    string(v, "verdict")?;
    let skills = array(v, "key_skills")?;
    ensure!(
        (3..=5).contains(&skills.len()),
        "key_skills must contain 3–5 entries"
    );
    strings(v, "key_skills")?;
    let tailoring = v
        .get("tailoring")
        .filter(|x| x.is_object())
        .ok_or_else(|| anyhow::anyhow!("tailoring must be an object"))?;
    string(tailoring, "lead_with")?;
    let edits = array(tailoring, "reword")?;
    ensure!(edits.len() <= 3, "at most three edits are allowed");
    let ids: HashSet<&str> = array(matches, "matches")?
        .iter()
        .filter_map(|m| m["id"].as_str())
        .collect();
    for edit in edits {
        ensure!(
            ids.contains(string(edit, "req")?),
            "edit references an unknown requirement"
        );
        for key in ["where", "before", "after"] {
            string(edit, key)?;
        }
    }
    ensure!(
        array(tailoring, "missing")?.len() <= 3,
        "at most three gaps are allowed"
    );
    strings(tailoring, "missing")?;
    ensure!(array(v, "contacts")?.is_empty(), "contacts must be empty");
    string(v, "contact_notes")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn checks_cross_stage_ids_evidence_and_brief_shape() {
        let req = json!({"requirement_groups": [
            {"id":"R1","kind":"must","text":"Rust","evidence_that_would_pass":"Rust project"},
            {"id":"R2","kind":"preferred","text":"SQL","evidence_that_would_pass":"SQL project"},
            {"id":"R3","kind":"must","text":"APIs","evidence_that_would_pass":"API project"}], "gates": []});
        assert!(requirements(&req, false).is_ok());
        let mut matched = json!({"matches":[
            {"id":"R1","status":"met","evidence":"Built a Rust API","why":"Rust"},
            {"id":"R2","status":"missing","evidence":null,"why":"No SQL"},
            {"id":"R3","status":"transferable","evidence":"Built a Rust API","why":"API"}]});
        assert!(matches(&matched, &req, "Built a Rust API").is_ok());
        matched["matches"][0]["evidence"] = json!("invented");
        assert!(matches(&matched, &req, "Built a Rust API").is_err());
        matched["matches"][0]["evidence"] = json!("Built a Rust API");
        matched["matches"][1]["id"] = json!("R1");
        assert!(matches(&matched, &req, "Built a Rust API").is_err());
        assert!(brief(&json!({}), &matched).is_err());
        let written = json!({"verdict":"Apply", "key_skills":["Rust","SQL","APIs"],
            "tailoring":{"lead_with":"The API project", "reword":[], "missing":["SQL"]},
            "contacts":[], "contact_notes":"Research runs separately."});
        assert!(brief(&written, &matched).is_ok());
    }
}
