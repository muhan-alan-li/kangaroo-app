//! Provider routing and the active inference connection. Only the Keychain
//! stores credentials; SQLite stores the configuration and an opaque account ID.

use anyhow::{Context, Result, anyhow, ensure};
use chrono::Utc;
use kangaroo_protocol::{InferenceModel, InferenceProvider, InferenceSettings};
use reqwest::{Client, RequestBuilder, StatusCode, Url};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::{collections::BTreeMap, time::Duration};

pub(crate) static CONNECTION_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "com.muhanli.kangaroo.inference";

#[derive(Serialize, Deserialize)]
pub(crate) struct SavedConnection {
    pub settings: InferenceSettings,
    key_account: Option<String>,
}

pub(crate) struct Connection {
    pub settings: InferenceSettings,
    key: Option<String>,
}

impl Connection {
    pub(crate) fn legacy(base_url: String, model: String, key: String) -> Self {
        Self {
            settings: InferenceSettings {
                provider: InferenceProvider::DeepSeek,
                base_url,
                model,
                workspace_id: String::new(),
            },
            key: Some(key),
        }
    }

    pub(crate) fn request(&self, request: RequestBuilder) -> RequestBuilder {
        let mut request = match &self.key {
            Some(key) => request.bearer_auth(key),
            None => request,
        };
        if self.settings.provider == InferenceProvider::Claude {
            request = request.header("anthropic-version", "2023-06-01");
            if !self.settings.workspace_id.is_empty() {
                request = request.header("anthropic-workspace-id", &self.settings.workspace_id);
            }
        }
        request
    }
}

fn normalize(mut settings: InferenceSettings) -> Result<InferenceSettings> {
    let base = match settings.provider {
        InferenceProvider::OpenRouter => "https://openrouter.ai/api/v1",
        InferenceProvider::DeepSeek => super::llm::DEFAULT_BASE,
        InferenceProvider::OpenAi => "https://api.openai.com/v1",
        InferenceProvider::Claude => "https://api.anthropic.com/v1",
        InferenceProvider::Cerebras => "https://api.cerebras.ai/v1",
        InferenceProvider::Custom => settings.base_url.trim(),
    };
    let mut url = Url::parse(base).map_err(|_| anyhow!("Enter a valid API URL."))?;
    ensure!(
        matches!(url.scheme(), "http" | "https")
            && url.host().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Enter an HTTP or HTTPS API URL without credentials, a query, or a fragment."
    );
    if settings.provider == InferenceProvider::Custom {
        // Providers often document the full endpoint. In either case, keep
        // the common prefix used for both discovery and chat completions.
        let path = url.path().trim_end_matches('/');
        if let Some(prefix) = path
            .strip_suffix("/chat/completions")
            .or_else(|| path.strip_suffix("/models"))
        {
            let prefix = prefix.trim_end_matches('/').to_owned();
            url.set_path(&prefix);
        }
    }
    settings.base_url = url.as_str().trim_end_matches('/').into();
    settings.model = settings.model.trim().into();
    settings.workspace_id = if settings.provider == InferenceProvider::Claude {
        settings.workspace_id.trim().into()
    } else {
        String::new()
    };
    Ok(settings)
}

pub(crate) async fn load(pool: &SqlitePool) -> Result<Option<SavedConnection>> {
    let value =
        sqlx::query_scalar::<_, String>("SELECT value_json FROM settings WHERE key = 'inference'")
            .fetch_optional(pool)
            .await?;
    value
        .map(|text| {
            let mut saved: SavedConnection =
                serde_json::from_str(&text).context("Could not read saved inference settings.")?;
            saved.settings = normalize(saved.settings)?;
            Ok(saved)
        })
        .transpose()
}

impl SavedConnection {
    pub(crate) fn is_configured(&self) -> bool {
        !self.settings.model.is_empty()
            && (self.key_account.is_some() || self.settings.provider == InferenceProvider::Custom)
    }

    fn matches(&self, settings: &InferenceSettings) -> bool {
        self.settings.provider == settings.provider && self.settings.base_url == settings.base_url
    }

    fn key(&self) -> Result<Option<String>> {
        self.key_account.as_deref().map(read_key).transpose()
    }

    pub(crate) fn connection(self) -> Result<Connection> {
        let key = self.key()?;
        Ok(Connection {
            settings: self.settings,
            key,
        })
    }
}

pub async fn save(pool: &SqlitePool, settings: InferenceSettings, key: &str) -> Result<()> {
    let settings = normalize(settings)?;
    ensure!(
        !settings.model.is_empty(),
        "Choose a model or enter its ID."
    );
    let _guard = CONNECTION_LOCK.lock().await;
    let existing = load(pool).await?;
    let previous = existing
        .as_ref()
        .and_then(|saved| saved.key_account.as_deref());
    let reusable = existing.as_ref().filter(|saved| saved.matches(&settings));
    let key = key.trim();
    let mut saved = SavedConnection {
        settings,
        key_account: None,
    };
    let new_account = if key.is_empty() {
        let reusable_key = reusable.map(SavedConnection::key).transpose()?.flatten();
        ensure!(
            reusable_key.is_some() || saved.settings.provider == InferenceProvider::Custom,
            "Enter an API key."
        );
        saved.key_account = reusable.and_then(|saved| saved.key_account.clone());
        None
    } else {
        let account = uuid::Uuid::new_v4().to_string();
        write_key(&account, key)?;
        saved.key_account = Some(account.clone());
        Some(account)
    };
    let result = sqlx::query(
        "INSERT INTO settings(key,value_json,updated_at) VALUES('inference',?,?)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json, updated_at=excluded.updated_at",
    )
    .bind(serde_json::to_string(&saved)?)
    .bind(Utc::now().to_rfc3339())
    .execute(pool)
    .await;
    if result.is_err() {
        if let Some(account) = new_account.as_deref() {
            remove_key(account);
        }
    } else if previous != saved.key_account.as_deref()
        && let Some(account) = previous
    {
        remove_key(account);
    }
    result.context("Could not save inference settings.")?;
    Ok(())
}

/// Exercise the same completion endpoint, selected model and credential as a brief.
pub async fn check(pool: &SqlitePool, settings: InferenceSettings, key: String) -> Result<()> {
    let settings = normalize(settings)?;
    ensure!(!settings.model.is_empty(), "Choose a model first.");
    let key = if key.trim().is_empty() {
        let _guard = CONNECTION_LOCK.lock().await;
        match load(pool).await?.filter(|saved| saved.matches(&settings)) {
            Some(saved) => saved.key()?,
            None => None,
        }
    } else {
        Some(key.trim().into())
    };
    ensure!(
        key.is_some() || settings.provider == InferenceProvider::Custom,
        "Enter an API key."
    );
    let connection = Connection { settings, key };
    let value = connection
        .chat_json("Reply with one JSON object.", "Return {\"ok\":true}.")
        .await?;
    ensure!(
        value["ok"] == true,
        "The selected model did not follow the test instruction. Try another model."
    );
    Ok(())
}

pub async fn list_models(
    pool: &SqlitePool,
    settings: InferenceSettings,
    key: String,
) -> Result<Vec<InferenceModel>> {
    let settings = normalize(settings)?;
    let key = if key.trim().is_empty() {
        let _guard = CONNECTION_LOCK.lock().await;
        match load(pool).await?.filter(|saved| saved.matches(&settings)) {
            Some(saved) => saved.key()?,
            None => None,
        }
    } else {
        Some(key.trim().into())
    };
    ensure!(
        key.is_some() || settings.provider == InferenceProvider::Custom,
        "Enter an API key."
    );
    let connection = Connection { settings, key };
    let client = client(Duration::from_secs(20))?;
    let provider = connection.settings.provider;
    let path = if provider == InferenceProvider::OpenRouter {
        "models/user"
    } else {
        "models"
    };
    let url = format!("{}/{path}", connection.settings.base_url);
    let mut models = BTreeMap::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut request = client.get(&url);
        if provider == InferenceProvider::Claude {
            request = request.query(&[("limit", "100")]);
            if let Some(cursor) = cursor.as_deref() {
                request = request.query(&[("after_id", cursor)]);
            }
        }
        let response = connection
            .request(request)
            .send()
            .await
            .map_err(request_error)?;
        ensure!(
            response.status().is_success(),
            "{}",
            status_error(response.status())
        );
        let page: ModelPage =
            serde_json::from_slice(&response.bytes().await.map_err(request_error)?)
                .context("The provider returned an unreadable model list.")?;
        for model in page.data {
            let name = model
                .display_name
                .or(model.name)
                .filter(|name| !name.is_empty());
            if !model.id.is_empty() {
                models.insert(model.id.clone(), name.unwrap_or(model.id));
            }
        }
        if provider != InferenceProvider::Claude || !page.has_more {
            break;
        }
        ensure!(
            page.last_id.is_some() && page.last_id != cursor,
            "The provider returned an invalid model cursor."
        );
        cursor = page.last_id;
    }
    let mut models: Vec<_> = models
        .into_iter()
        .map(|(id, name)| InferenceModel { id, name })
        .collect();
    models.sort_by_cached_key(|model| (model.name.to_lowercase(), model.id.clone()));
    Ok(models)
}

#[derive(Deserialize)]
struct ModelPage {
    data: Vec<ModelEntry>,
    #[serde(default)]
    has_more: bool,
    last_id: Option<String>,
}

#[derive(Deserialize)]
struct ModelEntry {
    id: String,
    name: Option<String>,
    display_name: Option<String>,
}

pub(crate) fn client(timeout: Duration) -> Result<Client> {
    Ok(Client::builder()
        .timeout(timeout)
        // A redirect must never forward a provider credential to another URL.
        .redirect_policy(reqwest::redirect::Policy::none())
        .build()?)
}

pub(crate) fn request_error(error: reqwest::Error) -> anyhow::Error {
    if error.is_timeout() {
        anyhow!("The inference provider timed out.")
    } else if error.is_builder() {
        anyhow!("Could not build the request. Check the API URL and credential.")
    } else {
        anyhow!("Could not reach the inference provider.")
    }
}

pub(crate) fn status_error(status: StatusCode) -> String {
    match status.as_u16() {
        401 => "The provider rejected the API key (HTTP 401). Update it in Settings.".into(),
        403 => "The provider denied access (HTTP 403). Check the key's permissions and model access.".into(),
        404 => "The model or endpoint was not found (HTTP 404). Check the model ID and API URL.".into(),
        429 => "The provider rate limit was reached (HTTP 429). Wait before retrying and check your quota.".into(),
        _ => format!("The inference provider returned HTTP {status}."),
    }
}

#[cfg(target_os = "macos")]
fn read_key(account: &str) -> Result<String> {
    let bytes = security_framework::passwords::get_generic_password(KEYCHAIN_SERVICE, account)
        .context("Could not read the API key from Keychain.")?;
    String::from_utf8(bytes).context("The saved API key is invalid.")
}

#[cfg(target_os = "macos")]
fn write_key(account: &str, key: &str) -> Result<()> {
    security_framework::passwords::set_generic_password(KEYCHAIN_SERVICE, account, key.as_bytes())
        .context("Could not save the API key to Keychain.")
}

#[cfg(target_os = "macos")]
fn remove_key(account: &str) {
    let _ = security_framework::passwords::delete_generic_password(KEYCHAIN_SERVICE, account);
}

#[cfg(not(target_os = "macos"))]
fn read_key(_: &str) -> Result<String> {
    anyhow::bail!("Reading a saved API key requires macOS Keychain.")
}

#[cfg(not(target_os = "macos"))]
fn write_key(_: &str, _: &str) -> Result<()> {
    anyhow::bail!("Saving an API key requires macOS Keychain.")
}

#[cfg(not(target_os = "macos"))]
fn remove_key(_: &str) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn dashboard_reports_saved_inference_without_reading_its_key() {
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::query("CREATE TABLE settings (key TEXT PRIMARY KEY, value_json TEXT)")
            .execute(&pool)
            .await
            .unwrap();
        let saved = SavedConnection {
            settings: InferenceSettings {
                provider: InferenceProvider::DeepSeek,
                base_url: super::super::llm::DEFAULT_BASE.into(),
                model: "test-model".into(),
                workspace_id: String::new(),
            },
            key_account: Some(uuid::Uuid::new_v4().to_string()),
        };
        sqlx::query("INSERT INTO settings VALUES ('inference', ?)")
            .bind(serde_json::to_string(&saved).unwrap())
            .execute(&pool)
            .await
            .unwrap();

        let (settings, configured) = super::super::llm::dashboard_connection(Some(&pool)).await;
        assert!(configured);
        assert_eq!(settings, Some(saved.settings));
    }

    #[test]
    fn custom_api_urls_keep_the_prefix_shared_by_models_and_completions() {
        for (input, expected) in [
            ("https://example.com/v1", "https://example.com/v1"),
            (
                "https://example.com/gateway/v1/models/",
                "https://example.com/gateway/v1",
            ),
            (
                "https://example.com/gateway/v1/chat/completions",
                "https://example.com/gateway/v1",
            ),
            (
                "https://example.com/shop%20east/v1/models",
                "https://example.com/shop%20east/v1",
            ),
            ("http://models:8080/", "http://models:8080"),
            ("https://example.com/models", "https://example.com"),
        ] {
            let settings = normalize(InferenceSettings {
                provider: InferenceProvider::Custom,
                base_url: input.into(),
                model: String::new(),
                workspace_id: String::new(),
            })
            .unwrap();
            assert_eq!(settings.base_url, expected);
        }
    }
}
