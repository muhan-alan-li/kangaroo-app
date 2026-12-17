//! The three prompts and their model calls. Each stage receives only what it
//! needs: A never sees the resume, B sees the resume before the requirements,
//! C sees the matrix.

use crate::{contracts, inference::Connection};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::Path;

pub const MAX_POSTING_TEXT: usize = 12000;

/// The possessive form of the candidate's name, for the prompt headers:
/// "Ada Lovelace's resume", or "The candidate's resume" before setup.
fn who(root: &Path) -> String {
    let profile = kangaroo_core::profile::load_profile(root).ok().flatten();
    format!(
        "{}'s",
        kangaroo_core::profile::candidate_name(profile.as_ref())
    )
}

/// The system half of a stage. The templates are written about "the candidate";
/// this puts the name from the setup profile in front of them, so a new search
/// never inherits the workspace owner's identity or job family.
fn system_prompt(root: &Path, name: &str) -> Result<String> {
    let prompt = std::fs::read_to_string(root.join("data/config").join(name))
        .with_context(|| format!("Could not load the brief template {name}"))?;
    ensure!(
        !prompt.trim().is_empty(),
        "The brief template {name} is empty"
    );
    Ok(format!("# Candidate\n\n{}\n\n{prompt}", who(root)))
}

fn cap_text(text: &str) -> String {
    let text = if text.trim().is_empty() {
        "(no posting text was available; say so in notes rather than guessing)"
    } else {
        text
    };
    text.chars().take(MAX_POSTING_TEXT).collect()
}

pub(crate) async fn requirements(
    connection: &Connection,
    root: &Path,
    row: &Value,
    text: &str,
) -> Result<Value> {
    let system = system_prompt(root, "brief_stage_a_system.md")?;
    let user = format!(
        "# The posting\n\n- title: {}\n- company: {}\n- location: {}\n\n## Posting text\n\n```\n{}\n```",
        row.get("title").and_then(Value::as_str).unwrap_or(""),
        row.get("company").and_then(Value::as_str).unwrap_or(""),
        row.get("location").and_then(Value::as_str).unwrap_or(""),
        cap_text(text)
    );
    checked(connection, &system, &user, "requirements", |v| {
        contracts::requirements(v, text.trim().is_empty())
    })
    .await
}

pub(crate) async fn matches(
    connection: &Connection,
    root: &Path,
    requirements: &Value,
    resume: &str,
) -> Result<Value> {
    let system = system_prompt(root, "brief_stage_b_system.md")?;
    let user = format!(
        "# {} resume (the only record of what they actually did)\n\n{}\n\n# The requirement contract extracted from this posting\n\n```json\n{}\n```\n\nFor every requirement group in that contract, produce one match entry. Do not skip any.",
        who(root),
        if resume.trim().is_empty() {
            "(unavailable)"
        } else {
            resume
        },
        serde_json::to_string_pretty(requirements)?
    );
    checked(connection, &system, &user, "matching", |v| {
        contracts::matches(v, requirements, resume)
    })
    .await
}

pub(crate) async fn brief(
    connection: &Connection,
    root: &Path,
    row: &Value,
    text: &str,
    matches: &Value,
    resume: &str,
) -> Result<Value> {
    let system = system_prompt(root, "brief_stage_c_system.md")?;
    let user = format!(
        "# {} resume (the only record of what they actually did)\n\n{}\n\n# The match matrix\n\n```json\n{}\n```\n\n# The posting, for the verdict's context\n\n- title: {}\n- company: {}\n- location: {}\n- url: {}\n\n## Posting text\n\n```\n{}\n```\n\nWrite the brief. Remember: edits ranked by how much they change the match, at most 3, `before` verbatim from the resume, and no skill invented.",
        who(root),
        if resume.trim().is_empty() {
            "(unavailable)"
        } else {
            resume
        },
        serde_json::to_string_pretty(matches)?,
        row.get("title").and_then(Value::as_str).unwrap_or(""),
        row.get("company").and_then(Value::as_str).unwrap_or(""),
        row.get("location").and_then(Value::as_str).unwrap_or(""),
        row.get("url").and_then(Value::as_str).unwrap_or(""),
        cap_text(text)
    );
    checked(connection, &system, &user, "brief", |v| {
        contracts::brief(v, matches)
    })
    .await
}

async fn checked<F>(
    connection: &Connection,
    system: &str,
    user: &str,
    stage: &str,
    validate: F,
) -> Result<Value>
where
    F: Fn(&Value) -> Result<()>,
{
    let mut last = String::new();
    for _ in 0..3 {
        let value = connection
            .chat_json(system, user)
            .await
            .map_err(|e| anyhow::anyhow!("{stage} stage: {e}"))?;
        match validate(&value) {
            Ok(()) => return Ok(value),
            Err(error) => last = error.to_string(),
        }
    }
    anyhow::bail!(
        "{stage} stage returned an invalid response after three attempts: {last}. Try again or choose another model in Settings."
    )
}
