//! Process wiring: state, readiness and graceful shutdown.

use crate::config::ServeConfig;
use crate::decision::DecisionRuntime;
use crate::knowledge::KnowledgeService;
use crate::security::HttpSecurityConfig;
use anyhow::{Context, Result};
use serde_json::json;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::net::TcpListener;

/// Shared process state. REST and MCP are two transports over this one value.
pub struct AppState {
    pub config: Arc<ServeConfig>,
    pub auth: crate::auth::Auth,
    pub decision: Arc<DecisionRuntime>,
    pub knowledge: Arc<KnowledgeService>,
    pub artifacts: Arc<crate::artifacts::ArtifactService>,
    /// Read-only canonical view over `artifacts` and `knowledge`. Built after
    /// both services exist; it owns no knowledge of its own.
    pub catalog: Arc<crate::catalog::KnowledgeCatalog>,
    pub teacher: Arc<crate::teacher::TeacherService>,
    pub learning: Arc<crate::learning::LearningService>,
    pub cascade: Arc<crate::cascade::CascadeService>,
    pub limits: HttpSecurityConfig,
    pub started: Instant,
    requests: AtomicU64,
    ready: AtomicBool,
}

impl AppState {
    /// Build the state without binding a port. Used by [`run`] and by tests that
    /// bind an ephemeral port themselves.
    pub fn new(config: ServeConfig) -> Result<Self> {
        let decision = Arc::new(
            DecisionRuntime::new(&config).map_err(|e| anyhow::anyhow!("decision service: {e}"))?,
        );
        let knowledge = Arc::new(
            KnowledgeService::open(&config, decision.clone())
                .map_err(|e| anyhow::anyhow!("knowledge service: {e}"))?,
        );
        let artifacts = Arc::new(
            crate::artifacts::ArtifactService::open(&config, decision.clone())
                .map_err(|e| anyhow::anyhow!("artifact service: {e}"))?,
        );
        let catalog = Arc::new(crate::catalog::KnowledgeCatalog::new(
            artifacts.clone(),
            knowledge.clone(),
            decision.clone(),
            config.tenant.clone(),
        ));
        // Teacher and learning services exist even when disabled: status endpoints
        // must be able to say *why* a tier is unavailable. Neither links an HTTP
        // client or ONNX in the minimal build.
        let teacher = Arc::new(crate::teacher::TeacherService::open(config.teacher.clone()));
        let learning = Arc::new(
            crate::learning::LearningService::open(&config, artifacts.clone(), teacher.clone())
                .map_err(|e| anyhow::anyhow!("learning service: {e}"))?,
        );
        let cascade = Arc::new(
            crate::cascade::CascadeService::new(
                artifacts.clone(),
                decision.clone(),
                config.tenant.clone(),
                config.cascade_enabled,
                config.cascade_confident_prob,
            )
            .with_learning(learning.clone(), config.learning.domain.clone()),
        );
        let limits = HttpSecurityConfig::from_serve_config(&config);
        let auth = crate::auth::Auth::new(&config);
        Ok(Self {
            config: Arc::new(config),
            auth,
            decision,
            knowledge,
            artifacts,
            catalog,
            teacher,
            learning,
            cascade,
            limits,
            started: Instant::now(),
            requests: AtomicU64::new(0),
            ready: AtomicBool::new(false),
        })
    }

    /// Load the persisted knowledge of the default domain and mark the process
    /// ready. Called once at startup, before the port is announced.
    pub fn warm_up(&self) -> Result<()> {
        self.knowledge
            .status(None)
            .map_err(|e| anyhow::anyhow!("knowledge warm-up: {e}"))?;
        self.ready.store(true, Ordering::SeqCst);
        Ok(())
    }

    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    pub fn count_request(&self) {
        self.requests.fetch_add(1, Ordering::Relaxed);
    }

    pub fn requests(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }
}

/// Run the headless runtime until SIGINT/SIGTERM.
pub async fn run(config: ServeConfig) -> Result<()> {
    init_tracing(&config.log_level);
    let state = Arc::new(AppState::new(config)?);
    state.warm_up()?;
    // Bounded background teacher consultation. Compilation and promotion stay
    // explicit governance actions, so this loop can never activate knowledge.
    state.learning.start_worker();

    let addr = state.config.bind_addr();
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot bind {addr}"))?;
    let bound = listener.local_addr()?;
    let app = crate::rest::router(state.clone());

    println!(
        "{}",
        json!({
            "event": "listening",
            "addr": bound.to_string(),
            "service": crate::SERVICE_NAME,
            "version": crate::SERVE_VERSION,
            "profile": state.config.execution_profile.as_str(),
            "tenant": state.config.tenant,
            "auth_required": state.auth.requires_key(),
        })
    );

    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await
        .context("server error")?;

    state.learning.shutdown();
    println!(
        "{}",
        json!({
            "event": "shutdown",
            "service": crate::SERVICE_NAME,
            "learning_shutdown": true,
        })
    );
    Ok(())
}

/// Bind an ephemeral (or configured) port and return the actual address and
/// a handle. Intended for integration tests and benchmarks.
pub async fn spawn(state: Arc<AppState>) -> Result<(SocketAddr, tokio::task::JoinHandle<()>)> {
    let listener = TcpListener::bind(state.config.bind_addr()).await?;
    let addr = listener.local_addr()?;
    let app = crate::rest::router(state);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((addr, handle))
}

fn init_tracing(level: &str) {
    use std::str::FromStr;
    let filter = tracing::Level::from_str(level).unwrap_or(tracing::Level::INFO);
    let _ = tracing_subscriber::fmt()
        .with_max_level(filter)
        .with_target(false)
        .try_init();
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_is_not_ready_before_warm_up() {
        let mut config = ServeConfig::from_lookup(|_| None).expect("config");
        config.data_dir = std::env::temp_dir().join(format!(
            "alr-serve-state-{}-{}",
            std::process::id(),
            Instant::now().elapsed().as_nanos()
        ));
        let state = AppState::new(config).expect("state");
        assert!(!state.is_ready());
        state.warm_up().expect("warm up");
        assert!(state.is_ready());
        assert_eq!(state.requests(), 0);
        state.count_request();
        assert_eq!(state.requests(), 1);
        let _ = std::fs::remove_dir_all(state.knowledge.data_dir());
    }
}
