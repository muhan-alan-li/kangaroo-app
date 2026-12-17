use kangaroo_brief::{chain, inference};
use kangaroo_protocol::{InferenceProvider, InferenceSettings};
use serde_json::{Value, json};
use sqlx::SqlitePool;
use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

// Keep the fixture bounded even if a stage never reaches the provider.
fn provider(responses: Vec<(u16, Value)>) -> (String, thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("could not start fake provider");
    listener.set_nonblocking(true).unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(15);
        for (status, content) in responses {
            let mut stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e)
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            && Instant::now() < deadline =>
                    {
                        thread::sleep(Duration::from_millis(10))
                    }
                    Err(e) => panic!("waiting for provider request: {e}"),
                }
            };
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut bytes = Vec::new();
            loop {
                let mut buf = [0; 4096];
                let n = stream.read(&mut buf).unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buf[..n]);
                let request = String::from_utf8_lossy(&bytes);
                if let Some((headers, body)) = request.split_once("\r\n\r\n") {
                    let length: usize = headers
                        .lines()
                        .find_map(|line| {
                            line.to_lowercase()
                                .strip_prefix("content-length: ")
                                .and_then(|n| n.parse().ok())
                        })
                        .unwrap();
                    if body.len() >= length {
                        break;
                    }
                }
            }
            requests.push(String::from_utf8(bytes).unwrap());
            let body = if status == 200 {
                json!({"choices":[{"message":{"content":content.to_string()}}]}).to_string()
            } else {
                "{}".into()
            };
            write!(
                stream,
                "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
        requests
    });
    (address, handle)
}

fn settings(url: String) -> InferenceSettings {
    InferenceSettings {
        provider: InferenceProvider::Custom,
        base_url: url,
        model: "fixture-model".into(),
        workspace_id: String::new(),
    }
}
async fn database() -> SqlitePool {
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    kangaroo_core::db::migrate(&pool).await.unwrap();
    sqlx::query("INSERT INTO postings(id,source,company,title,location,url,first_seen_at,last_seen_at) VALUES('p','jobbank','Acme','Software Engineer','Vancouver, BC','https://example.com','2026-01-01','2026-01-01')").execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO descriptions(posting_id,text,source) VALUES('p','Build Rust APIs with SQL.','fixture')").execute(&pool).await.unwrap();
    pool
}
fn workspace_root() -> &'static std::path::Path {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn requirements() -> Value {
    json!({"requirement_groups":[
    {"id":"R1","kind":"must","text":"Rust","evidence_that_would_pass":"Rust project"},
    {"id":"R2","kind":"must","text":"API","evidence_that_would_pass":"API project"},
    {"id":"R3","kind":"preferred","text":"SQL","evidence_that_would_pass":"SQL project"}], "gates":[]})
}
fn matches() -> Value {
    json!({"matches":[
    {"id":"R1","status":"missing","evidence":null,"why":"No evidence"},
    {"id":"R2","status":"missing","evidence":null,"why":"No evidence"},
    {"id":"R3","status":"missing","evidence":null,"why":"No evidence"}]})
}
fn brief() -> Value {
    json!({"verdict":"Do not apply; requirements are missing.","key_skills":["Rust","API","SQL"],"tailoring":{"lead_with":"Relevant projects.","reword":[],"missing":["Rust"]},"contacts":[],"contact_notes":"Research runs separately."})
}

#[tokio::test]
#[ignore = "requires a loopback TCP listener"]
async fn valid_pipeline_stores_success_and_uses_selected_model() {
    let (url, server) = provider(vec![
        (200, json!({"ok": true})),
        (200, requirements()),
        (200, matches()),
        (200, brief()),
    ]);
    let pool = database().await;
    let configured = settings(url);
    inference::check(&pool, configured.clone(), "fixture-key".into())
        .await
        .unwrap();
    inference::save(&pool, configured, "").await.unwrap();
    assert!(chain::claim(&pool, "p", false).await.unwrap());
    assert!(
        chain::generate(&pool, workspace_root(), "p", Ok(()))
            .await
            .unwrap()
    );
    let (status, payload): (String, String) =
        sqlx::query_as("SELECT status,payload_json FROM briefs WHERE posting_id='p'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(status, "ok");
    assert_eq!(
        serde_json::from_str::<Value>(&payload).unwrap()["verdict"],
        brief()["verdict"]
    );
    let requests = server.join().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(
        requests[0]
            .to_lowercase()
            .contains("authorization: bearer fixture-key")
    );
    assert!(
        requests
            .iter()
            .all(|request| request.starts_with("POST /v1/chat/completions ")
                && request.contains("fixture-model"))
    );
}

#[tokio::test]
#[ignore = "requires a loopback TCP listener"]
async fn malformed_stages_retry_and_never_become_successful() {
    for responses in [
        vec![json!({}), json!({}), json!({})],
        vec![
            requirements(),
            json!({"matches":"wrong"}),
            json!({"matches":"wrong"}),
            json!({"matches":"wrong"}),
        ],
        vec![requirements(), matches(), json!({}), json!({}), json!({})],
    ] {
        let expected = responses.len();
        let (url, server) = provider(responses.into_iter().map(|v| (200, v)).collect());
        let pool = database().await;
        inference::save(&pool, settings(url), "").await.unwrap();
        assert!(chain::claim(&pool, "p", false).await.unwrap());
        assert!(
            !chain::generate(&pool, workspace_root(), "p", Ok(()))
                .await
                .unwrap()
        );
        let (status, error): (String, Option<String>) =
            sqlx::query_as("SELECT status,error FROM briefs WHERE posting_id='p'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(status, "failed");
        assert!(error.unwrap().contains("invalid response"));
        assert_eq!(server.join().unwrap().len(), expected);
    }
}

#[tokio::test]
#[ignore = "requires a loopback TCP listener"]
async fn generation_test_reports_rejected_credential_and_missing_stored_key() {
    let (url, server) = provider(vec![(401, json!({}))]);
    let pool = database().await;
    let configured = settings(url);
    let error = inference::check(&pool, configured.clone(), "fake-rejected-key".into())
        .await
        .unwrap_err();
    assert!(format!("{error:#}").contains("rejected the API key"));
    let requests = server.join().unwrap();
    assert!(
        requests[0]
            .to_lowercase()
            .contains("authorization: bearer fake-rejected-key")
    );
    let saved =
        json!({"settings":configured, "key_account":"kangaroo-test-nonexistent-key-00000000"});
    sqlx::query("INSERT INTO settings(key,value_json,updated_at) VALUES('inference',?,'now')")
        .bind(saved.to_string())
        .execute(&pool)
        .await
        .unwrap();
    let saved_settings: InferenceSettings =
        serde_json::from_value(saved["settings"].clone()).unwrap();
    let error = inference::check(&pool, saved_settings, "".into())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("API key"));
}
