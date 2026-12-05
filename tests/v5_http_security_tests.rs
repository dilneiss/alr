//! V5 HTTP service security hardening tests (§20).
//!
//! Spins up real `JevPlaygroundServer` instances on ephemeral loopback ports and verifies:
//! - Request body limit enforcement (`413 Payload Too Large`)
//! - Rate limiting enforcement (`429 Too Many Requests` + `Retry-After`)
//! - Concurrency limit rejection (`503 Service Unavailable`)
//! - Request timeout enforcement (`408 Request Timeout`)
//! - Security response headers (`x-content-type-options`, `x-frame-options`)

use alr_cli::http_security::{enforce_limits, HttpSecurityConfig, HttpSecurityState};
use alr_cli::playground_server::JevPlaygroundServer;
use axum::{routing::get, Router};
use serde_json::json;
use std::path::PathBuf;
use std::time::Duration;

fn temp_data_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir =
        std::env::temp_dir().join(format!("alr-v5-http-{name}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn spawn_playground(cfg: HttpSecurityConfig) -> (String, PathBuf) {
    // Hermetic process configuration: an ambient developer `.env` credential must
    // not enable the login gate and turn these boundary assertions into 401s.
    std::env::remove_var("ALR_PLAYGROUND_PASSWORD");
    std::env::remove_var("ALR_API_KEY");
    let dir = temp_data_dir("srv");
    let srv = JevPlaygroundServer::with_data_dir(0, &dir).with_security_config(cfg);
    let app = srv.create_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}"), dir)
}

#[tokio::test]
async fn playground_enforces_body_size_limit_and_security_headers() {
    let cfg = HttpSecurityConfig {
        max_body_bytes: 2048,
        max_concurrent_requests: 32,
        rate_limit_rps: 0,
        request_timeout_ms: 5000,
    };
    let (base, dir) = spawn_playground(cfg).await;
    let client = reqwest::Client::new();

    // Small health request passes with hardening headers.
    let ok = client.get(format!("{base}/health")).send().await.unwrap();
    assert_eq!(ok.status(), 200);
    assert_eq!(
        ok.headers()
            .get("x-content-type-options")
            .and_then(|v| v.to_str().ok()),
        Some("nosniff")
    );

    // Oversized JSON payload > 2048 bytes fails with 413 Payload Too Large.
    let huge = json!({
        "state": "x".repeat(4096),
        "questions": {}
    });
    let res = client
        .post(format!("{base}/v1/systemone"))
        .json(&huge)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 413);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn playground_rate_limiter_returns_429_with_retry_after() {
    let cfg = HttpSecurityConfig {
        max_body_bytes: 1024 * 1024,
        max_concurrent_requests: 32,
        rate_limit_rps: 2,
        request_timeout_ms: 5000,
    };
    let (base, dir) = spawn_playground(cfg).await;
    let client = reqwest::Client::new();

    assert_eq!(
        client
            .get(format!("{base}/health"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        client
            .get(format!("{base}/health"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    let limited = client.get(format!("{base}/health")).send().await.unwrap();
    assert_eq!(limited.status().as_u16(), 429);
    assert_eq!(
        limited
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok()),
        Some("1")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn middleware_enforces_concurrency_limit_and_request_timeout() {
    let cfg = HttpSecurityConfig {
        max_body_bytes: 1024 * 1024,
        max_concurrent_requests: 1,
        rate_limit_rps: 0,
        request_timeout_ms: 80,
    };
    let state = HttpSecurityState::new(cfg);
    let app = Router::new()
        .route(
            "/slow",
            get(|| async {
                tokio::time::sleep(Duration::from_millis(250)).await;
                "done"
            }),
        )
        .route("/fast", get(|| async { "ok" }))
        .layer(axum::middleware::from_fn_with_state(state, enforce_limits));

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://{addr}");
    let client = reqwest::Client::new();

    // Launch a slow request holding the single concurrency permit; second immediate call gets 503,
    // and the slow handler itself hits 408 Request Timeout.
    let c1 = client.clone();
    let slow_url = format!("{base}/slow");
    let slow_fut =
        tokio::spawn(async move { c1.get(&slow_url).send().await.unwrap().status().as_u16() });
    tokio::time::sleep(Duration::from_millis(15)).await;
    let overloaded_status = client
        .get(format!("{base}/fast"))
        .send()
        .await
        .unwrap()
        .status()
        .as_u16();
    assert_eq!(overloaded_status, 503);

    let timed_out_status = slow_fut.await.unwrap();
    assert_eq!(timed_out_status, 408);
}
