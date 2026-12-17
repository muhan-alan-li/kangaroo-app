//! Text completions for the brief generator.

use crate::inference::{self, Connection};
use anyhow::{Result, anyhow};
use kangaroo_protocol::{InferenceProvider, InferenceSettings};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use std::{path::PathBuf, time::Duration};

pub const DEFAULT_BASE: &str = "https://api.deepseek.com/v1";
pub const DEFAULT_MODEL: &str = "deepseek-flash";

#[derive(Debug)]
pub struct LLMError(pub String);

impl std::fmt::Display for LLMError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}
impl std::error::Error for LLMError {}

pub async fn dashboard_connection(pool: Option<&SqlitePool>) -> (Option<InferenceSettings>, bool) {
    if let Some(pool) = pool {
        return match inference::load(pool).await {
            Ok(Some(saved)) => {
                // A dashboard snapshot must not unlock the Keychain. Read the
                // actual key only when the user requests inference.
                let configured = saved.is_configured();
                (Some(saved.settings), configured)
            }
            Ok(None) => (None, legacy_configured()),
            Err(_) => (None, false),
        };
    }
    (None, legacy_configured())
}

pub(crate) async fn connection(pool: &SqlitePool) -> Result<Connection> {
    {
        let _guard = inference::CONNECTION_LOCK.lock().await;
        if let Some(saved) = inference::load(pool).await? {
            return saved.connection();
        }
    }
    let (key, base) = credential()?;
    let model = std::env::var("DEEPSEEK_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into());
    Ok(Connection::legacy(base, model, key))
}

fn credential() -> Result<(String, String)> {
    let base = std::env::var("DEEPSEEK_BASE_URL").ok();
    if let Some(key) = env_key().or_else(keychain_key) {
        return Ok((
            key,
            base.unwrap_or_else(|| DEFAULT_BASE.into())
                .trim_end_matches('/')
                .to_owned(),
        ));
    }
    hermes_credential(base)
}

fn legacy_configured() -> bool {
    env_key().is_some() || has_legacy_keychain_item() || hermes_credential(None).is_ok()
}

fn env_key() -> Option<String> {
    std::env::var("DEEPSEEK_API_KEY")
        .ok()
        .filter(|key| !key.is_empty())
}

fn hermes_credential(base: Option<String>) -> Result<(String, String)> {
    let auth = PathBuf::from(std::env::var("HOME").unwrap_or_default())
        .join(".hermes")
        .join("auth.json");
    let text = std::fs::read_to_string(&auth)
        .map_err(|error| LLMError(format!("could not read a DeepSeek credential: {error}")))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| LLMError(format!("could not read a DeepSeek credential: {error}")))?;
    let entry = value
        .get("credential_pool")
        .and_then(|pool| pool.get("deepseek"))
        .and_then(Value::as_array)
        .and_then(|pool| pool.first())
        .cloned()
        .unwrap_or(Value::Null);
    let Some(key) = entry.get("access_token").and_then(Value::as_str) else {
        return Err(LLMError(
            "Choose an inference provider in Settings to generate briefs.".into(),
        )
        .into());
    };
    let base = base
        .or_else(|| {
            entry
                .get("base_url")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| DEFAULT_BASE.into());
    Ok((key.to_owned(), base.trim_end_matches('/').to_owned()))
}

const KEYCHAIN_SERVICE: &str = "com.muhanli.kangaroo.deepseek";
#[cfg(target_os = "macos")]
const KEYCHAIN_ACCOUNT: &str = "kangaroo";

#[cfg(target_os = "macos")]
fn has_legacy_keychain_item() -> bool {
    use security_framework::item::{ItemClass, ItemSearchOptions};

    ItemSearchOptions::new()
        .class(ItemClass::generic_password())
        .service(KEYCHAIN_SERVICE)
        .load_attributes(true)
        .skip_authenticated_items(true)
        .search()
        .is_ok_and(|items| !items.is_empty())
}

#[cfg(not(target_os = "macos"))]
fn has_legacy_keychain_item() -> bool {
    false
}

pub fn save_deepseek_key(key: &str) -> Result<()> {
    let key = key.trim();
    anyhow::ensure!(!key.is_empty(), "Enter a DeepSeek API key.");
    #[cfg(target_os = "macos")]
    {
        security_framework::passwords::set_generic_password(
            KEYCHAIN_SERVICE,
            KEYCHAIN_ACCOUNT,
            key.as_bytes(),
        )?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    anyhow::bail!("Saving a key requires macOS Keychain.")
}

fn keychain_key() -> Option<String> {
    #[cfg(target_os = "macos")]
    if let Ok(bytes) =
        security_framework::passwords::get_generic_password(KEYCHAIN_SERVICE, KEYCHAIN_ACCOUNT)
        && let Ok(key) = String::from_utf8(bytes)
        && !key.trim().is_empty()
    {
        return Some(key.trim().to_owned());
    }

    let output = std::process::Command::new("security")
        .args(["find-generic-password", "-s", KEYCHAIN_SERVICE, "-w"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let key = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!key.is_empty()).then_some(key)
}

impl Connection {
    /// Validate JSON locally so providers only need to return text.
    pub(crate) async fn chat_json(&self, system: &str, user: &str) -> Result<Value> {
        let provider = self.settings.provider;
        let model = &self.settings.model;
        let (path, payload) = if provider == InferenceProvider::Claude {
            (
                "messages",
                json!({
                    "model": model, "system": system, "max_tokens": 6000,
                    "messages": [{"role": "user", "content": user}],
                }),
            )
        } else {
            let mut payload = json!({
                "model": model,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": user},
                ],
            });
            if provider == InferenceProvider::DeepSeek {
                payload["max_tokens"] = json!(6000);
                payload["temperature"] = json!(0.2);
                payload["response_format"] = json!({"type": "json_object"});
            }
            ("chat/completions", payload)
        };
        let client = inference::client(Duration::from_secs(180))?;
        let url = format!("{}/{path}", self.settings.base_url);
        let mut last = anyhow!("The model did not return JSON.");
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(2 * attempt)).await;
            }
            let request = self.request(
                client
                    .post(&url)
                    .header("Content-Type", "application/json")
                    .body(payload.to_string()),
            );
            let response = match request.send().await {
                Ok(response) => response,
                Err(error) if error.is_builder() => return Err(inference::request_error(error)),
                Err(error) => {
                    last = inference::request_error(error);
                    continue;
                }
            };
            let status = response.status();
            if !status.is_success() {
                last = anyhow!(inference::status_error(status));
                if status.as_u16() == 429 || status.is_server_error() {
                    continue;
                }
                return Err(last);
            }
            let body = response.bytes().await.map_err(inference::request_error)?;
            let value: Value = serde_json::from_slice(&body)
                .map_err(|_| anyhow!("The provider returned an unreadable completion."))?;
            let content = if provider == InferenceProvider::Claude {
                value["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|block| block["type"] == "text")
                    .filter_map(|block| block["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                value["choices"][0]["message"]["content"]
                    .as_str()
                    .unwrap_or("")
                    .to_owned()
            };
            match parse_json(&content) {
                Ok(value) => return Ok(value),
                Err(error) => last = error,
            }
        }
        Err(last)
    }
}

/// Tolerate a fence, prose, and trailing content: return the first JSON object.
pub fn parse_json(content: &str) -> Result<Value> {
    let mut text = content.trim();
    if text.starts_with("```") {
        let parts: Vec<&str> = text.split("```").collect();
        if parts.len() >= 3 {
            text = parts[1].trim_start();
            if text.to_lowercase().starts_with("json") {
                text = &text[4..];
            }
        }
    }
    let text = text.trim();
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return object(value);
    }
    let start = text
        .find('{')
        .ok_or_else(|| LLMError("the model did not return JSON".into()))?;
    let mut stream = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
    match stream.next() {
        Some(Ok(value)) => object(value),
        _ => Err(LLMError("the model returned invalid JSON".into()).into()),
    }
}

fn object(value: Value) -> Result<Value> {
    if value.is_object() {
        Ok(value)
    } else {
        Err(LLMError("the model's JSON was not an object".into()).into())
    }
}
