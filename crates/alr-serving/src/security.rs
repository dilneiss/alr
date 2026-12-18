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
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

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

/// A request's transport admission remains owned by its blocking inference
/// until that computation exits, even if the HTTP future is cancelled.
#[derive(Clone)]
pub struct CpuAdmission {
    permit: Arc<OwnedSemaphorePermit>,
    deadline: tokio::time::Instant,
    metrics: Arc<crate::metrics::HttpMetrics>,
}

#[derive(Debug)]
pub(crate) enum CpuWorkError {
    Expired,
    WorkerFailed,
}

struct CancelCpuOnDrop {
    abort: tokio::task::AbortHandle,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
}

impl Drop for CancelCpuOnDrop {
    fn drop(&mut self) {
        self.cancelled
            .store(true, std::sync::atomic::Ordering::Release);
        // Tokio can abort a queued blocking job, not a running one.
        self.abort.abort();
    }
}

impl CpuAdmission {
    /// Only for synchronous inference, never administrative mutations.
    pub(crate) async fn run<T: Send + 'static>(
        self,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, CpuWorkError> {
        use std::sync::atomic::{AtomicBool, Ordering};
        if tokio::time::Instant::now() >= self.deadline {
            return Err(CpuWorkError::Expired);
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        let deadline = self.deadline;
        let token = cancelled.clone();
        let mut job = self.metrics.submit_cpu();
        let handle = tokio::task::spawn_blocking(move || {
            let _permit = self.permit;
            if token.load(Ordering::Acquire) || tokio::time::Instant::now() >= self.deadline {
                return Err(CpuWorkError::Expired);
            }
            job.start();
            let output = work();
            // Account before releasing admission, including on normal return.
            drop(job);
            Ok(output)
        });
        let _cancel = CancelCpuOnDrop {
            abort: handle.abort_handle(),
            cancelled,
        };
        let output = handle.await.map_err(|_| CpuWorkError::WorkerFailed)?;
        if tokio::time::Instant::now() >= deadline {
            return Err(CpuWorkError::Expired);
        }
        output
    }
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

/// Bounded multi-step evaluations (the Kit JEV works smoke test starts and
/// probes every interactive app) need a longer deadline than routine requests.
const LONG_RUNNING_ROUTE_TIMEOUT_MS: u64 = 120_000;

fn request_timeout_ms_for_path(config: &HttpSecurityConfig, path: &str) -> u64 {
    let base = config.request_timeout_ms.max(10);
    if path.trim_end_matches('/') == "/api/v1/kit/test-all-works" {
        base.max(LONG_RUNNING_ROUTE_TIMEOUT_MS)
    } else {
        base
    }
}

/// Enforces rate limit, bounded concurrency, and request timeout cleanly.
pub async fn enforce_limits(
    State(state): State<HttpSecurityState>,
    mut req: Request,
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

    let Ok(permit) = state.semaphore.clone().try_acquire_owned() else {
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

    let timeout =
        Duration::from_millis(request_timeout_ms_for_path(&state.config, req.uri().path()));
    let deadline = tokio::time::Instant::now() + timeout;
    let permit = Arc::new(permit);
    req.extensions_mut().insert(CpuAdmission {
        permit: permit.clone(),
        deadline,
        metrics: state.metrics.clone(),
    });
    let _permit = permit;
    match tokio::time::timeout_at(deadline, next.run(req)).await {
        Ok(resp) => {
            if resp.status() == StatusCode::REQUEST_TIMEOUT {
                state.metrics.record_timeout();
            }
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
    async fn c84_rate_window_is_shared_across_router_clones_not_independent_states() {
        use axum::{routing::get, Router};
        use tower::ServiceExt;
        let config = HttpSecurityConfig {
            rate_limit_rps: 2,
            ..Default::default()
        };
        let shared = HttpSecurityState::new(config.clone());
        let make_router = |state: HttpSecurityState| {
            Router::new()
                .route("/", get(|| async { "ok" }))
                .layer(axum::middleware::from_fn_with_state(state, enforce_limits))
        };
        let a = make_router(shared.clone());
        let b = make_router(shared.clone());
        let independent = make_router(HttpSecurityState::new(config));
        let request = || {
            axum::http::Request::builder()
                .uri("/")
                .body(axum::body::Body::empty())
                .unwrap()
        };
        assert_eq!(
            a.clone().oneshot(request()).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(
            b.clone().oneshot(request()).await.unwrap().status(),
            StatusCode::OK
        );
        let denied = a.clone().oneshot(request()).await.unwrap();
        assert_eq!(denied.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(denied.headers()["retry-after"], "1");
        assert_eq!(
            b.clone().oneshot(request()).await.unwrap().status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        assert_eq!(
            independent.oneshot(request()).await.unwrap().status(),
            StatusCode::OK
        );
        assert_eq!(shared.metrics.snapshot()["rejected"]["rate_limit"], 2);
        // Move the shared window beyond its boundary deterministically.
        shared.rate_window.lock().window_start = Instant::now() - Duration::from_secs(2);
        assert_eq!(b.oneshot(request()).await.unwrap().status(), StatusCode::OK);
        assert_eq!(a.oneshot(request()).await.unwrap().status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn c82_running_cpu_job_keeps_admission_after_timeout_or_client_cancel() {
        use axum::{routing::get, Extension, Router};
        use tower::ServiceExt;
        for disconnect in [false, true] {
            let state = HttpSecurityState::new(HttpSecurityConfig {
                request_timeout_ms: if disconnect { 5000 } else { 100 },
                max_concurrent_requests: 1,
                ..Default::default()
            });
            let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let channels = Arc::new(Mutex::new(Some((entered_tx, release_rx))));
            let app = Router::new()
                .route(
                    "/cpu",
                    get(move |Extension(cpu): Extension<CpuAdmission>| {
                        let (entered, release) = channels.lock().take().unwrap();
                        async move {
                            match cpu
                                .run(move || {
                                    let _ = entered.send(());
                                    let _ = release.recv_timeout(Duration::from_secs(5));
                                })
                                .await
                            {
                                Ok(()) => StatusCode::OK,
                                Err(CpuWorkError::Expired) => StatusCode::REQUEST_TIMEOUT,
                                Err(CpuWorkError::WorkerFailed) => {
                                    StatusCode::INTERNAL_SERVER_ERROR
                                }
                            }
                        }
                    }),
                )
                .route("/fast", get(|| async { "ok" }))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    enforce_limits,
                ));
            let request = |uri: &str| {
                axum::http::Request::builder()
                    .uri(uri)
                    .body(axum::body::Body::empty())
                    .unwrap()
            };
            let slow = tokio::spawn(app.clone().oneshot(request("/cpu")));
            tokio::time::timeout(Duration::from_secs(2), entered_rx)
                .await
                .unwrap()
                .unwrap();
            if disconnect {
                slow.abort();
                assert!(slow.await.unwrap_err().is_cancelled());
            } else {
                assert_eq!(
                    slow.await.unwrap().unwrap().status(),
                    StatusCode::REQUEST_TIMEOUT
                );
            }
            assert_eq!(state.semaphore.available_permits(), 0);
            assert_eq!(state.metrics.snapshot()["cpu_jobs"]["running"], 1);
            assert_eq!(
                app.clone()
                    .oneshot(request("/fast"))
                    .await
                    .unwrap()
                    .status(),
                StatusCode::SERVICE_UNAVAILABLE
            );
            release_tx.send(()).unwrap();
            tokio::time::timeout(Duration::from_secs(2), async {
                while state.semaphore.available_permits() != 1 {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(
                app.oneshot(request("/fast")).await.unwrap().status(),
                StatusCode::OK
            );
            let snapshot = state.metrics.snapshot();
            assert_eq!(
                snapshot["cpu_jobs"],
                json!({"submitted":1,"queued":0,"running":0,"completed":1,"cancelled_before_start":0,"panicked":0})
            );
            assert_eq!(snapshot["rejected"]["overload"], 1);
            assert_eq!(
                snapshot["rejected"]["timeout"],
                if disconnect { 0 } else { 1 }
            );
        }
    }

    #[test]
    fn c82_queued_cpu_job_is_discarded_without_execution_after_deadline() {
        use axum::{routing::get, Extension, Router};
        use std::sync::atomic::{AtomicBool, Ordering};
        use tower::ServiceExt;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let blocker = tokio::task::spawn_blocking(move || { let _ = entered_tx.send(()); let _ = release_rx.recv_timeout(Duration::from_secs(5)); });
            entered_rx.await.unwrap();
            let state = HttpSecurityState::new(HttpSecurityConfig { request_timeout_ms: 50, max_concurrent_requests: 1, ..Default::default() });
            let executed = Arc::new(AtomicBool::new(false));
            let flag = executed.clone();
            let app = Router::new().route("/", get(move |Extension(cpu): Extension<CpuAdmission>| { let flag=flag.clone(); async move { let _=cpu.run(move || flag.store(true, Ordering::SeqCst)).await; StatusCode::OK } })).layer(axum::middleware::from_fn_with_state(state.clone(), enforce_limits));
            let resp = app.oneshot(axum::http::Request::builder().uri("/").body(axum::body::Body::empty()).unwrap()).await.unwrap();
            assert_eq!(resp.status(), StatusCode::REQUEST_TIMEOUT);
            release_tx.send(()).unwrap(); blocker.await.unwrap();
            tokio::time::timeout(Duration::from_secs(2), async { loop { let jobs=state.metrics.snapshot()["cpu_jobs"].clone(); if jobs["cancelled_before_start"]==1 && state.semaphore.available_permits()==1 { break; } tokio::time::sleep(Duration::from_millis(1)).await; } }).await.unwrap();
            assert!(!executed.load(Ordering::SeqCst));
            assert_eq!(state.metrics.snapshot()["cpu_jobs"], json!({"submitted":1,"queued":0,"running":0,"completed":0,"cancelled_before_start":1,"panicked":0}));
        });
    }

    #[tokio::test]
    async fn c82_worker_panic_releases_capacity_and_is_counted() {
        use axum::{routing::get, Extension, Router};
        use tower::ServiceExt;
        let state = HttpSecurityState::new(HttpSecurityConfig {
            max_concurrent_requests: 1,
            ..Default::default()
        });
        let app = Router::new()
            .route(
                "/",
                get(|Extension(cpu): Extension<CpuAdmission>| async move {
                    assert!(matches!(
                        cpu.run(|| panic!("fixture panic")).await,
                        Err(CpuWorkError::WorkerFailed)
                    ));
                    StatusCode::INTERNAL_SERVER_ERROR
                }),
            )
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                enforce_limits,
            ));
        assert_eq!(
            app.oneshot(
                axum::http::Request::builder()
                    .uri("/")
                    .body(axum::body::Body::empty())
                    .unwrap()
            )
            .await
            .unwrap()
            .status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(state.semaphore.available_permits(), 1);
        assert_eq!(
            state.metrics.snapshot()["cpu_jobs"],
            json!({"submitted":1,"queued":0,"running":0,"completed":0,"cancelled_before_start":0,"panicked":1})
        );
    }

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
    fn kit_test_all_works_gets_an_extended_deadline() {
        let cfg = HttpSecurityConfig::default();
        assert_eq!(
            request_timeout_ms_for_path(&cfg, "/api/v1/kit/test-all-works/"),
            LONG_RUNNING_ROUTE_TIMEOUT_MS
        );
        assert_eq!(
            request_timeout_ms_for_path(&cfg, "/v1/decide"),
            cfg.request_timeout_ms
        );
        let configured = HttpSecurityConfig {
            request_timeout_ms: 300_000,
            ..Default::default()
        };
        assert_eq!(
            request_timeout_ms_for_path(&configured, "/api/v1/kit/test-all-works"),
            300_000
        );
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
