//! V5 HTTP service hardening middleware (§20).
//!
//! Enforces configurable bounds across REST (`/v1/systemone`, Playground, Learning Lab)
//! and MCP (`/mcp`) endpoints:
//! - Request body size limit (`DefaultBodyLimit`)
//! - Per-second token-window rate limiter (`429 Too Many Requests` + `Retry-After`)
//! - Concurrent in-flight request semaphore (`503 Service Unavailable`)
//! - Bounded handler timeout (`408 Request Timeout`)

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
    /// `0` disables request-rate throttling (explicitly enabled via `ALR_RATE_LIMIT_RPS` or config).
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
}

struct RateWindow {
    window_start: Instant,
    count: u32,
}

#[derive(Clone)]
pub struct HttpSecurityState {
    pub config: HttpSecurityConfig,
    semaphore: Arc<Semaphore>,
    rate_window: Arc<Mutex<RateWindow>>,
}

impl HttpSecurityState {
    pub fn new(config: HttpSecurityConfig) -> Self {
        let permits = config.max_concurrent_requests.max(1);
        Self {
            config,
            semaphore: Arc::new(Semaphore::new(permits)),
            rate_window: Arc::new(Mutex::new(RateWindow {
                window_start: Instant::now(),
                count: 0,
            })),
        }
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
    if !state.check_rate_limit() {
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
        Ok(resp) => resp,
        Err(_) => (
            StatusCode::REQUEST_TIMEOUT,
            Json(json!({
                "error": "request timed out",
                "status": 408
            })),
        )
            .into_response(),
    }
}
