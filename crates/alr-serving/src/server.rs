//! Process wiring: state, readiness and graceful shutdown.

use crate::config::ServeConfig;
use crate::decision::DecisionRuntime;
use crate::knowledge::KnowledgeService;
use crate::security::{HttpSecurityConfig, HttpSecurityState};
use anyhow::{Context, Result};
use serde_json::json;
use std::future::IntoFuture;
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
    /// One transport admission domain per AppState, shared by all routers.
    transport: HttpSecurityState,
    /// Semantic bounds for caller-supplied dynamic criteria (V8.8).
    pub input_limits: crate::limits::InputLimits,
    /// Fixed-cardinality HTTP diagnostics (V8.8).
    pub http: Arc<crate::metrics::HttpMetrics>,
    pub started: Instant,
    requests: AtomicU64,
    ready: AtomicBool,
    shutting_down: AtomicBool,
    writer_locks: Vec<alr_models::writer_lock::DirWriterLock>,
}

impl AppState {
    /// Inspect runtime directory locks without creating files or mutating state.
    pub fn inspect_locks_read_only(
        config: &ServeConfig,
    ) -> std::io::Result<Vec<(String, alr_models::writer_lock::LockInspection)>> {
        let artifact_root = config.artifact_root();
        let learning_root = config
            .learning
            .dir
            .clone()
            .unwrap_or_else(|| config.data_dir.join("learning-root"));
        Ok(vec![
            (
                "data".to_string(),
                alr_models::writer_lock::inspect_directory_lock(&config.data_dir)?,
            ),
            (
                "artifacts".to_string(),
                alr_models::writer_lock::inspect_directory_lock(&artifact_root)?,
            ),
            (
                "learning".to_string(),
                alr_models::writer_lock::inspect_directory_lock(&learning_root)?,
            ),
        ])
    }

    pub fn writer_locks(&self) -> Vec<alr_models::writer_lock::WriterOwnerInfo> {
        self.writer_locks
            .iter()
            .map(|lock| lock.owner_info().clone())
            .collect()
    }

    /// Build the state without binding a port. Used by [`run`] and by tests that
    /// bind an ephemeral port themselves.
    pub fn new(config: ServeConfig) -> Result<Self> {
        let artifact_root = config.artifact_root();
        let learning_root = config
            .learning
            .dir
            .clone()
            .unwrap_or_else(|| config.data_dir.join("learning-root"));
        let writer_locks = alr_models::writer_lock::acquire_writer_locks(
            &[
                ("data", config.data_dir.as_path()),
                ("artifacts", artifact_root.as_path()),
                ("learning", learning_root.as_path()),
            ],
            "alr-serve",
        )
        .map_err(|e| anyhow::anyhow!("writer lock exclusion: {e}"))?;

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
            crate::learning::LearningService::open_with_writer_locks(
                &config,
                artifacts.clone(),
                teacher.clone(),
                &writer_locks,
            )
            .map_err(|e| anyhow::anyhow!("learning service: {e}"))?,
        );
        knowledge.attach_revocation(artifacts.revocation().clone());
        if let Some(active_cand) = learning.store().active_candidate() {
            if let Some(reason) = artifacts.revocation().check_digest_or_id_revoked(
                Some(&active_cand.artifact_id),
                Some(&active_cand.sha256),
            ) {
                artifacts.revocation().flag_quarantine(format!(
                    "restored active learning candidate `{}` invalid: {reason}",
                    active_cand.candidate_id
                ));
            }
        }
        let continual_store = learning.continual_semantic();
        artifacts.revocation().verify_continual_startup(
            continual_store.store_generation(),
            continual_store.has_persisted_state(),
            &continual_store.active_adapters_summary(),
        );
        learning.verify_active_continual_startup();
        artifacts.sync_quarantine_state();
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
        let http = Arc::new(crate::metrics::HttpMetrics::new());
        let transport = HttpSecurityState::new(limits).with_metrics(http.clone());
        let input_limits = crate::limits::InputLimits::from_env();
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
            transport,
            input_limits,
            http,
            started: Instant::now(),
            requests: AtomicU64::new(0),
            ready: AtomicBool::new(false),
            shutting_down: AtomicBool::new(false),
            writer_locks,
        })
    }

    /// Immutable effective limits for this admission domain.
    pub fn limits(&self) -> &HttpSecurityConfig {
        &self.transport.config
    }

    pub(crate) fn transport(&self) -> HttpSecurityState {
        self.transport.clone()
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
            && !self.shutting_down.load(Ordering::SeqCst)
            && !self.artifacts.is_quarantined()
    }

    /// Refuse readiness (and therefore new traffic) as soon as a termination signal
    /// is received, while the drain window is still open.
    pub fn begin_shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
    }

    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::SeqCst)
    }

    pub fn count_request(&self) {
        self.requests.fetch_add(1, Ordering::Relaxed);
    }

    pub fn requests(&self) -> u64 {
        self.requests.load(Ordering::Relaxed)
    }

    /// Stamp shared governance, provenance and authorization fields onto dynamic REST/MCP payloads.
    fn stamp_dynamic_provenance(
        object: &mut serde_json::Map<String, serde_json::Value>,
        primitive: &str,
        repr_mode: &str,
        prov: crate::artifacts::DynamicChoiceArtifactProvenance,
        auth: &crate::artifacts::CapabilityAuthorizationView,
    ) {
        object.insert("action_authorized".to_string(), json!(false));
        object.insert("primitive".to_string(), json!(primitive));
        object.insert("dynamic".to_string(), json!(true));
        object.insert("representation_mode".to_string(), json!(repr_mode));
        object.insert("capability_authorized".to_string(), json!(auth.authorized));
        object.insert("fallback_applied".to_string(), json!(!auth.authorized));
        object.insert("authorization_reason".to_string(), json!(auth.reason));
        object.insert("capability_state".to_string(), json!(auth));
        object.insert("tenant".to_string(), json!(prov.tenant));
        object.insert("generation".to_string(), json!(prov.generation));
        object.insert("commit_epoch".to_string(), json!(prov.commit_epoch));
        object.insert("revocation_seq".to_string(), json!(prov.revocation_seq));
        object.insert(
            "restore_generation".to_string(),
            json!(prov.restore_generation),
        );
        object.insert("consistency".to_string(), json!(prov.consistency));
        if let Some(aid) = prov.artifact_id {
            object.insert("artifact_id".to_string(), json!(aid));
        }
        if let Some(asha) = prov.artifact_sha256 {
            object.insert("artifact_sha256".to_string(), json!(asha));
        }
    }

    /// Canonical dynamic `Choice` entrypoint shared between REST and MCP.
    pub fn evaluate_dynamic_choice(
        &self,
        text: &str,
        question: &alr_models::jev_playground::JevQuestionInput,
        options: &alr_models::dynamic_choice::DynamicChoiceOptions,
        strong: bool,
    ) -> std::result::Result<serde_json::Value, crate::artifacts::ArtifactError> {
        self.evaluate_dynamic_choice_scoped(text, question, options, strong, None, None)
    }

    /// Capability-governed dynamic `Choice` scoped to `(domain, task_profile)`.
    pub fn evaluate_dynamic_choice_scoped(
        &self,
        text: &str,
        question: &alr_models::jev_playground::JevQuestionInput,
        options: &alr_models::dynamic_choice::DynamicChoiceOptions,
        strong: bool,
        domain: Option<&str>,
        task_profile: Option<&str>,
    ) -> std::result::Result<serde_json::Value, crate::artifacts::ArtifactError> {
        let domain = domain.unwrap_or("default");
        let task_profile = task_profile.unwrap_or("default");
        self.artifacts.evaluate_capability_with_consistency(
            "choice",
            domain,
            task_profile,
            strong,
            |repr, auth| {
                if !auth.authorized
                    && auth.fallback_policy == crate::config::CapabilityFallbackPolicy::Abstain
                {
                    return Ok(json!({
                        "choice": serde_json::Value::Null,
                        "abstained": true,
                        "confidence": 0.0,
                        "margin": 0.0,
                        "missing_candidate": false,
                        "ambiguous": false,
                        "reason": format!("capability_unauthorized:{}", auth.reason),
                        "ranking": [],
                    }));
                }
                if let Some(model) = repr {
                    let enc_dig = alr_models::continual_semantic::encoder_digest_of(model);
                    if let Some((bank, snap_cgen)) = self
                        .learning
                        .continual_semantic()
                        .active_bank_snapshot(domain, &enc_dig)
                        .filter(|(bank, _)| bank.task_profile == task_profile)
                    {
                        if let Some(reason) = self
                            .artifacts
                            .revocation()
                            .check_continual_revoked(Some(&bank.adapter_id), Some(&bank.bank_sha256))
                        {
                            return Err(crate::artifacts::ArtifactError::Conflict(reason));
                        }
                        let criteria_val = question.criteria.as_ref().ok_or_else(|| {
                            crate::artifacts::ArtifactError::Invalid(
                                "choice requires `criteria`".to_string(),
                            )
                        })?;
                        let parsed =
                            alr_models::dynamic_choice::candidates_from_criteria(criteria_val)
                                .map_err(|err| {
                                    crate::artifacts::ArtifactError::Invalid(err.to_string())
                                })?;
                        let pairs: Vec<(String, String)> = parsed
                            .iter()
                            .map(|c| (c.label.clone(), c.description.clone()))
                            .collect();
                        let out = self.learning.continual_semantic().score_governed_bank(model, &bank, text, &pairs);
                        if strong
                            && self.learning.continual_semantic().store_generation() != snap_cgen
                        {
                            return Err(crate::artifacts::ArtifactError::Conflict(format!(
                                "continual semantic generation changed from {} to {} while dynamic `choice` was computed; retry against the new generation",
                                snap_cgen,
                                self.learning.continual_semantic().store_generation()
                            )));
                        }
                        let ranking: Vec<serde_json::Value> = out
                            .ranking
                            .iter()
                            .map(|r| {
                                json!({
                                    "label": r.label,
                                    "description_sha256": r.description_sha256,
                                    "alignment": r.compatibility_prob,
                                    "score": r.raw_logit,
                                    "verifier": r.dense_cosine,
                                    "matched": [],
                                })
                            })
                            .collect();
                        return Ok(json!({
                            "choice": out.choice,
                            "abstained": out.abstained,
                            "reason": out.reason,
                            "confidence": out.confidence,
                            "margin": out.margin,
                            "missing_candidate": out.missing_candidate,
                            "ambiguous": out.ambiguous,
                            "ranking": ranking,
                            "order_invariant": true,
                            "identifier_invariant": true,
                            "candidates": pairs.len(),
                            "duplicate_descriptions": Vec::<String>::new(),
                            "adapted": out.adapted,
                            "continual_adapter_id": out.adapter_id,
                            "continual_adapter_generation": out.adapter_generation,
                            "base_choice": out.base_choice,
                            "base_abstained": out.base_abstained,
                            "matched_proto_cos": out.matched_proto_cos,
                            "action_authorized": false,
                        }));
                    }
                }
                let out = self
                    .decision
                    .dynamic_choice_with_representation(text, question, repr, options)
                    .map_err(|err| crate::artifacts::ArtifactError::Invalid(err.to_string()))?;
                Ok(serde_json::to_value(out).unwrap_or(serde_json::Value::Null))
            },
            |mut value, prov, auth| {
                let has_continual = value
                    .get("continual_adapter_id")
                    .and_then(|v| v.as_str())
                    .is_some();
                let repr_mode = if has_continual {
                    "semantic_continual_alrka1"
                } else if prov.semantic_representation_used {
                    "semantic_alrka1"
                } else if !auth.authorized
                    && auth.fallback_policy == crate::config::CapabilityFallbackPolicy::Abstain
                {
                    "abstained_unauthorized"
                } else {
                    "lexical_r0"
                };
                if let Some(object) = value.as_object_mut() {
                    Self::stamp_dynamic_provenance(object, "choice", repr_mode, prov, &auth);
                }
                value
            },
        )
    }

    /// Canonical dynamic `Noul` entrypoint shared between REST and MCP.
    pub fn evaluate_dynamic_noul(
        &self,
        text: &str,
        question: &alr_models::jev_playground::JevQuestionInput,
        strong: bool,
    ) -> std::result::Result<serde_json::Value, crate::artifacts::ArtifactError> {
        self.evaluate_dynamic_noul_scoped(text, question, strong, None, None)
    }

    /// Capability-governed dynamic `Noul` scoped to `(domain, task_profile)`.
    pub fn evaluate_dynamic_noul_scoped(
        &self,
        text: &str,
        question: &alr_models::jev_playground::JevQuestionInput,
        strong: bool,
        domain: Option<&str>,
        task_profile: Option<&str>,
    ) -> std::result::Result<serde_json::Value, crate::artifacts::ArtifactError> {
        let domain = domain.unwrap_or("default");
        let task_profile = task_profile.unwrap_or("default");
        self.artifacts.evaluate_capability_with_consistency(
            "noul",
            domain,
            task_profile,
            strong,
            |repr, auth| {
                if !auth.authorized
                    && auth.fallback_policy == crate::config::CapabilityFallbackPolicy::Abstain
                {
                    return Ok(None);
                }
                Ok(Some(
                    self.decision
                        .dynamic_noul_with_representation(text, question, repr),
                ))
            },
            |maybe_detailed, prov, auth| match maybe_detailed {
                Some(detailed) => {
                    let assessment = &detailed.assessment;
                    let repr_mode = if detailed.v93_reasoning.is_some() {
                        "semantic_alrka1"
                    } else {
                        "evidence_v87"
                    };
                    let mut value = json!({
                        "decision_state": assessment.decision_state(),
                        "p_true": assessment.p_true,
                        "evidence_state": assessment.evidence_state,
                        "strategy": assessment.strategy,
                        "affirmative": assessment.affirmative,
                        "negative": assessment.negative,
                        "target_tokens": assessment.target_tokens,
                        "evidence": detailed.evidence,
                        "v93_reasoning": detailed.v93_reasoning,
                    });
                    if let Some(object) = value.as_object_mut() {
                        Self::stamp_dynamic_provenance(object, "noul", repr_mode, prov, &auth);
                    }
                    value
                }
                None => {
                    let mut value = json!({
                        "decision_state": "UNKNOWN",
                        "p_true": 0.0,
                        "evidence_state": "abstained_unauthorized",
                        "strategy": "capability_governance_abstain",
                        "affirmative": [],
                        "negative": [],
                        "target_tokens": [],
                        "abstained": true,
                        "reason": format!("capability_unauthorized:{}", auth.reason),
                        "v93_reasoning": serde_json::Value::Null,
                    });
                    if let Some(object) = value.as_object_mut() {
                        Self::stamp_dynamic_provenance(
                            object,
                            "noul",
                            "abstained_unauthorized",
                            prov,
                            &auth,
                        );
                    }
                    value
                }
            },
        )
    }

    /// Canonical dynamic `Score` entrypoint shared between REST (`/v1/dynamic/score`) and MCP
    /// (`alr.dynamic.score`).
    pub fn evaluate_dynamic_score(
        &self,
        text: &str,
        criteria: &serde_json::Value,
        strong: bool,
    ) -> std::result::Result<serde_json::Value, crate::artifacts::ArtifactError> {
        self.evaluate_dynamic_score_scoped(text, criteria, strong, None, None, None)
    }

    /// Capability-governed dynamic `Score` scoped to `(domain, task_profile)` with optional
    /// structured `(premise, hypothesis)` pair when `task_profile == Some("sts_pair")`.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_dynamic_score_scoped(
        &self,
        text: &str,
        criteria: &serde_json::Value,
        strong: bool,
        domain: Option<&str>,
        task_profile: Option<&str>,
        sts_pair: Option<(&str, &str)>,
    ) -> std::result::Result<serde_json::Value, crate::artifacts::ArtifactError> {
        let domain = domain.unwrap_or("default");
        let task_profile = task_profile.unwrap_or("default");
        if task_profile == "sts_pair" && sts_pair.is_none() {
            return Err(crate::artifacts::ArtifactError::Invalid(
                "`sts_pair` task_profile requires explicit `premise` and `hypothesis` strings"
                    .to_string(),
            ));
        }
        let is_multi_criteria = criteria
            .get("criteria")
            .and_then(|v| v.as_array())
            .is_some();
        self.artifacts.evaluate_capability_with_consistency(
            "score",
            domain,
            task_profile,
            strong,
            |repr, auth| {
                if !auth.authorized
                    && auth.fallback_policy == crate::config::CapabilityFallbackPolicy::Abstain
                {
                    return Ok(json!({
                        "score": serde_json::Value::Null,
                        "normalized": serde_json::Value::Null,
                        "abstained": true,
                        "confidence": 0.0,
                        "interval_80": [serde_json::Value::Null, serde_json::Value::Null],
                        "reason": format!("capability_unauthorized:{}", auth.reason),
                    }));
                }
                if is_multi_criteria {
                    let mc = self
                        .decision
                        .multi_criteria_score_with_representation(text, criteria, repr)
                        .map_err(|err| crate::artifacts::ArtifactError::Invalid(err.to_string()))?;
                    serde_json::to_value(mc)
                        .map_err(|err| crate::artifacts::ArtifactError::Invalid(err.to_string()))
                } else {
                    let question = alr_models::jev_playground::JevQuestionInput {
                        r#type: "score".to_string(),
                        instructions: None,
                        proposition: None,
                        criteria: Some(criteria.clone()),
                        threshold: None,
                    };
                    let outcome = self
                        .decision
                        .dynamic_score_with_task_profile(
                            text,
                            &question,
                            repr,
                            Some(task_profile),
                            sts_pair,
                        )
                        .map_err(|err| crate::artifacts::ArtifactError::Invalid(err.to_string()))?;
                    serde_json::to_value(outcome)
                        .map_err(|err| crate::artifacts::ArtifactError::Invalid(err.to_string()))
                }
            },
            |mut value, prov, auth| {
                let repr_mode = if prov.semantic_representation_used {
                    "semantic_alrka1_v94"
                } else if !auth.authorized
                    && auth.fallback_policy == crate::config::CapabilityFallbackPolicy::Abstain
                {
                    "abstained_unauthorized"
                } else {
                    "structural_v94_fallback"
                };
                if let Some(object) = value.as_object_mut() {
                    Self::stamp_dynamic_provenance(object, "score", repr_mode, prov, &auth);
                    object.insert("multi_criteria".to_string(), json!(is_multi_criteria));
                    object.insert(
                        "score_capability_declared".to_string(),
                        json!(auth.supported),
                    );
                }
                value
            },
        )
    }
}

/// Run the headless runtime until SIGINT/SIGTERM.
///
/// Shutdown is bounded: the readiness flag drops immediately, in-flight requests
/// get `ALR_SHUTDOWN_GRACE_MS` to finish, and the background teacher worker is
/// stopped and awaited within the same window. A drain that exceeds the bound is
/// reported, never silently presented as clean.
pub async fn run(config: ServeConfig) -> Result<()> {
    init_tracing(&config.log_level);
    let startup_started = Instant::now();

    let services_started = Instant::now();
    let state = Arc::new(AppState::new(config)?);
    let services_ms = services_started.elapsed().as_millis() as u64;

    let warm_started = Instant::now();
    state.warm_up()?;
    let warm_up_ms = warm_started.elapsed().as_millis() as u64;
    // Bounded background teacher consultation. Compilation and promotion stay
    // explicit governance actions, so this loop can never activate knowledge.
    state.learning.start_worker();

    let addr = state.config.bind_addr();
    let bind_started = Instant::now();
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("cannot bind {addr}"))?;
    let bind_ms = bind_started.elapsed().as_millis() as u64;
    let bound = listener.local_addr()?;
    let app = crate::rest::router(state.clone());

    println!(
        "{}",
        json!({
            "event": "startup",
            "services_ms": services_ms,
            "warm_up_ms": warm_up_ms,
            "bind_ms": bind_ms,
            "total_ms": startup_started.elapsed().as_millis() as u64,
            "service": crate::SERVICE_NAME,
            "version": crate::SERVE_VERSION,
        })
    );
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

    let grace = shutdown_grace();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let signal_state = state.clone();
    let signal_task = tokio::spawn(async move {
        shutdown_signal().await;
        signal_state.begin_shutdown();
        let _ = shutdown_tx.send(true);
    });

    let mut graceful_rx = shutdown_rx.clone();
    let mut select_rx = shutdown_rx.clone();
    let serve = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = graceful_rx.changed().await;
        })
        .into_future();
    tokio::pin!(serve);

    let mut drain_timed_out = false;
    let outcome = tokio::select! {
        result = &mut serve => result,
        _ = async { let _ = select_rx.changed().await; } => {
            match tokio::time::timeout(grace, &mut serve).await {
                Ok(result) => result,
                Err(_) => {
                    drain_timed_out = true;
                    Ok(())
                }
            }
        }
    };

    let worker_stopped = state.learning.shutdown_and_wait(grace).await;
    signal_task.abort();
    println!(
        "{}",
        json!({
            "event": "shutdown",
            "service": crate::SERVICE_NAME,
            "learning_shutdown": worker_stopped,
            "drain_timed_out": drain_timed_out,
            "grace_ms": grace.as_millis() as u64,
            "uptime_ms": state.started.elapsed().as_millis() as u64,
        })
    );
    outcome.context("server error")?;
    Ok(())
}

/// Drain window for shutdown. Invalid values fall back to the documented default.
fn shutdown_grace() -> std::time::Duration {
    let millis = std::env::var("ALR_SHUTDOWN_GRACE_MS")
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(10_000)
        .clamp(100, 300_000);
    std::time::Duration::from_millis(millis)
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

/// Bind and serve with an explicit shutdown future so callers/tests can drain
/// connections cleanly and release directory writer locks deterministically.
pub async fn spawn_with_shutdown<F>(
    state: Arc<AppState>,
    shutdown: F,
) -> Result<(SocketAddr, tokio::task::JoinHandle<()>)>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind(state.config.bind_addr()).await?;
    let addr = listener.local_addr()?;
    let app = crate::rest::router(state);
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app)
            .with_graceful_shutdown(shutdown)
            .await;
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

    // Windows service managers and console hosts can also stop the process with
    // CTRL_BREAK or a console close. Treating only CTRL_C as termination would
    // leave the drain path unreachable in those deployments.
    #[cfg(windows)]
    let console_stop = async {
        use tokio::signal::windows;
        let mut ctrl_break = windows::ctrl_break().ok();
        let mut ctrl_close = windows::ctrl_close().ok();
        match (&mut ctrl_break, &mut ctrl_close) {
            (Some(ctrl_break), Some(ctrl_close)) => {
                tokio::select! {
                    _ = ctrl_break.recv() => {},
                    _ = ctrl_close.recv() => {},
                }
            }
            (Some(ctrl_break), None) => {
                ctrl_break.recv().await;
            }
            (None, Some(ctrl_close)) => {
                ctrl_close.recv().await;
            }
            (None, None) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(windows))]
    let console_stop = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
        _ = console_stop => {},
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
