//! HTTP hardening middleware shared by every serving surface.
//!
//! Enforces configurable bounds across REST (`/v1/systemone`, `/api/v1/decisions`,
//! knowledge management) and MCP (`/mcp`) endpoints:
//! - request body size limit (`DefaultBodyLimit`, `413`)
//! - per-second token-window rate limiter (`429` + `Retry-After`)
//! - concurrent in-flight request semaphore (`503`)
//! - bounded handler timeout (`408`)
//!
//! This module lives in `alr-serving` so the full runtime and the headless
//! runtime share one implementation; `alr_cli::http_security` re-exports it.

use axum::{
    extract::{Request, State},
    http::{header::HeaderName, HeaderValue, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpSecurityConfig {
    pub max_body_bytes: usize,
    pub max_concurrent_requests: usize,
    /// `0` disables request-rate throttling (explicitly enabled via `ALR_RATE_LIMIT_RPS`).
    pub rate_limit_rps: u32,
    pub request_timeout_ms: u64,
}

impl Default for HttpSecurityConfig {
    fn default() -> Self {
        Self {
            max_body_bytes: 1024 * 1024, // 1 MiB
            max_concurrent_requests: 256,
            rate_limit_rps: 0,
            request_timeout_ms: 25_000,
        }
    }
}

impl HttpSecurityConfig {
    /// Lenient reader kept for the full runtime, which has always tolerated
    /// partially configured environments.
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(v) = std::env::var("ALR_MAX_BODY_BYTES") {
            if let Ok(parsed) = v.trim().parse::<usize>() {
                cfg.max_body_bytes = parsed.clamp(1024, 16 * 1024 * 1024);
            }
        }
        if let Ok(v) = std::env::var("ALR_MAX_CONCURRENT_REQUESTS") {
            if let Ok(parsed) = v.trim().parse::<usize>() {
                cfg.max_concurrent_requests = parsed.clamp(1, 16_384);
            }
        }
        if let Ok(v) = std::env::var("ALR_RATE_LIMIT_RPS") {
            if let Ok(parsed) = v.trim().parse::<u32>() {
                cfg.rate_limit_rps = parsed;
            }
        }
        if let Ok(v) = std::env::var("ALR_REQUEST_TIMEOUT_MS") {
            if let Ok(parsed) = v.trim().parse::<u64>() {
                cfg.request_timeout_ms = parsed.clamp(50, 120_000);
            }
        }
        cfg
    }

    /// Strict reader used by the headless runtime: an unparsable value is an
    /// error, never a silent default.
    pub fn from_env_checked() -> Result<Self, String> {
        let mut cfg = Self::default();
        if let Ok(v) = std::env::var("ALR_MAX_BODY_BYTES") {
            let parsed = v
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("ALR_MAX_BODY_BYTES: `{v}` is not an integer"))?;
            cfg.max_body_bytes = parsed;
        }
        if let Ok(v) = std::env::var("ALR_MAX_CONCURRENT_REQUESTS") {
            let parsed = v
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("ALR_MAX_CONCURRENT_REQUESTS: `{v}` is not an integer"))?;
            cfg.max_concurrent_requests = parsed;
        }
        if let Ok(v) = std::env::var("ALR_RATE_LIMIT_RPS") {
            cfg.rate_limit_rps = v
                .trim()
                .parse::<u32>()
                .map_err(|_| format!("ALR_RATE_LIMIT_RPS: `{v}` is not an integer"))?;
        }
        if let Ok(v) = std::env::var("ALR_REQUEST_TIMEOUT_MS") {
            cfg.request_timeout_ms = v
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("ALR_REQUEST_TIMEOUT_MS: `{v}` is not an integer"))?;
        }
        if cfg.max_concurrent_requests == 0 {
            return Err("ALR_MAX_CONCURRENT_REQUESTS must be >= 1".to_string());
        }
        if cfg.max_body_bytes < 1024 {
            return Err("ALR_MAX_BODY_BYTES must be >= 1024".to_string());
        }
        Ok(cfg)
    }

    /// Derive the transport limits from an already validated [`crate::ServeConfig`].
    pub fn from_serve_config(config: &crate::ServeConfig) -> Self {
        let rate_limit_rps = std::env::var("ALR_RATE_LIMIT_RPS")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
            .unwrap_or(0);
        Self {
            max_body_bytes: config.max_body_bytes,
            max_concurrent_requests: config.max_concurrent_requests,
            rate_limit_rps,
            request_timeout_ms: config.request_timeout.as_millis() as u64,
        }
    }
}

struct RateWindow {
    window_start: Instant,
    count: u32,
}

#[derive(Clone)]
pub struct HttpSecurityState {
    pub config: HttpSecurityConfig,
    metrics: Arc<crate::metrics::HttpMetrics>,
    semaphore: Arc<Semaphore>,
    rate_window: Arc<Mutex<RateWindow>>,
}

impl HttpSecurityState {
    pub fn new(config: HttpSecurityConfig) -> Self {
        let permits = config.max_concurrent_requests.max(1);
        Self {
            config,
            metrics: Arc::new(crate::metrics::HttpMetrics::new()),
            semaphore: Arc::new(Semaphore::new(permits)),
            rate_window: Arc::new(Mutex::new(RateWindow {
                window_start: Instant::now(),
                count: 0,
            })),
        }
    }

    /// Share the process-level metrics so `/v1/diagnostics` sees transport work.
    pub fn with_metrics(mut self, metrics: Arc<crate::metrics::HttpMetrics>) -> Self {
        self.metrics = metrics;
        self
    }

    fn check_rate_limit(&self) -> bool {
        if self.config.rate_limit_rps == 0 {
            return true;
        }
        let mut guard = self.rate_window.lock();
        if guard.window_start.elapsed() >= Duration::from_secs(1) {
            guard.window_start = Instant::now();
            guard.count = 0;
        }
        if guard.count >= self.config.rate_limit_rps {
            return false;
        }
        guard.count += 1;
        true
    }
}

/// Enforces rate limit, bounded concurrency, and request timeout cleanly.
pub async fn enforce_limits(
    State(state): State<HttpSecurityState>,
    req: Request,
    next: Next,
) -> Response {
    let started = Instant::now();
    if !state.check_rate_limit() {
        state.metrics.reject_rate_limit();
        state
            .metrics
            .observe(429, started.elapsed().as_micros() as u64);
        let mut resp = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({
                "error": "rate limit exceeded",
                "status": 429
            })),
        )
            .into_response();
        resp.headers_mut().insert(
            HeaderName::from_static("retry-after"),
            HeaderValue::from_static("1"),
        );
        return resp;
    }

    let Ok(_permit) = state.semaphore.clone().try_acquire_owned() else {
        state.metrics.reject_overload();
        state
            .metrics
            .observe(503, started.elapsed().as_micros() as u64);
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "error": "max concurrent requests reached",
                "status": 503
            })),
        )
            .into_response();
    };

    let timeout = Duration::from_millis(state.config.request_timeout_ms.max(10));
    match tokio::time::timeout(timeout, next.run(req)).await {
        Ok(resp) => {
            state
                .metrics
                .observe(resp.status().as_u16(), started.elapsed().as_micros() as u64);
            resp
        }
        Err(_) => {
            state.metrics.record_timeout();
            state
                .metrics
                .observe(408, started.elapsed().as_micros() as u64);
            (
                StatusCode::REQUEST_TIMEOUT,
                Json(json!({
                    "error": "request timed out",
                    "status": 408
                })),
            )
                .into_response()
        }
    }
}

/// Adds defensive security headers to every response.
pub async fn add_security_headers(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        HeaderName::from_static("x-frame-options"),
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        HeaderName::from_static("referrer-policy"),
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        HeaderName::from_static("cache-control"),
        HeaderValue::from_static("no-store"),
    );
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_handler_over_budget_returns_408_and_releases_the_permit() {
        use axum::{routing::get, Router};
        use tower::ServiceExt;

        let state = HttpSecurityState::new(HttpSecurityConfig {
            request_timeout_ms: 10,
            max_concurrent_requests: 1,
            ..Default::default()
        });
        let app = Router::new()
            .route(
                "/slow",
                get(|| async {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    "late"
                }),
            )
            .with_state(state.clone())
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                enforce_limits,
            ));
        let response = app
            .oneshot(
                axum::http::Request::builder()
                    .uri("/slow")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
        assert_eq!(state.semaphore.available_permits(), 1);
    }

    #[test]
    fn limits_come_from_the_serve_config() {
        let cfg = crate::ServeConfig::from_lookup(|key| match key {
            "ALR_MAX_BODY_BYTES" => Some("4096".to_string()),
            "ALR_MAX_CONCURRENT_REQUESTS" => Some("7".to_string()),
            "ALR_REQUEST_TIMEOUT" => Some("900".to_string()),
            _ => None,
        })
        .expect("config");
        let limits = HttpSecurityConfig::from_serve_config(&cfg);
        assert_eq!(limits.max_body_bytes, 4096);
        assert_eq!(limits.max_concurrent_requests, 7);
        assert_eq!(limits.request_timeout_ms, 900);
    }
}
