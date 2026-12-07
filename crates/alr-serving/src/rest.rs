//! REST transport over the shared decision and knowledge services.
//!
//! Wire compatibility is preserved for the documented endpoints:
//! * `POST /v1/systemone` and `POST /api/v1/systemone`
//! * `POST /api/v1/decisions` and `POST /api/decision`
//! * `POST /v1/chat/completions`
//! * `GET /health`
//!
//! Knowledge management is additive and never unauthenticated:
//! * `GET  /v1/knowledge/status`
//! * `POST /v1/knowledge/proposals`
//! * `POST /v1/knowledge/validate`
//! * `POST /v1/knowledge/promote`
//! * `POST /v1/knowledge/rollback`
//! * `POST /v1/knowledge/revoke`
//! * `POST /v1/skills/decide`

use crate::auth::AuthError;
use crate::knowledge::KnowledgeError;
use crate::security::{CpuAdmission, CpuWorkError};
use crate::server::AppState;
use alr_models::jev_playground::JevDecisionRequest;
use alr_models::systemone_api::SystemOneRequest;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Extension, Json, Router,
};
use serde_json::{json, Value};
use std::sync::Arc;

#[allow(dead_code)]
pub struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl From<AuthError> for ApiError {
    fn from(value: AuthError) -> Self {
        Self::new(value.status(), value.message())
    }
}

impl From<KnowledgeError> for ApiError {
    fn from(value: KnowledgeError) -> Self {
        Self::new(value.status(), value.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({ "error": self.message, "status": self.status.as_u16() })),
        )
            .into_response()
    }
}

impl From<crate::artifacts::ArtifactError> for ApiError {
    fn from(value: crate::artifacts::ArtifactError) -> Self {
        Self::new(value.status(), value.to_string())
    }
}

impl From<crate::learning::LearningServiceError> for ApiError {
    fn from(value: crate::learning::LearningServiceError) -> Self {
        Self::new(value.status(), value.to_string())
    }
}

impl From<CpuWorkError> for ApiError {
    fn from(value: CpuWorkError) -> Self {
        match value {
            CpuWorkError::Expired => Self::new(StatusCode::REQUEST_TIMEOUT, "request timed out"),
            CpuWorkError::WorkerFailed => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "inference worker failed")
            }
        }
    }
}

type ApiResult = Result<Json<Value>, ApiError>;

/// Build the complete HTTP surface (REST + MCP on `/mcp`).
pub fn router(state: Arc<AppState>) -> Router {
    let limits = state.limits().clone();
    let security_state = state.transport();

    let router = Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/api/health", get(health))
        .route("/v1/systemone", post(systemone))
        .route("/api/v1/systemone", post(systemone))
        .route("/v1/decisions", post(decisions_evaluate))
        .route("/api/v1/decisions", post(decisions))
        .route("/api/decision", post(decisions))
        .route("/v1/chat/completions", post(decisions))
        .route("/v1/skills/decide", post(skills_decide))
        .route("/v1/knowledge/status", get(knowledge_status))
        .route("/v1/knowledge/catalog", get(knowledge_catalog))
        .route("/v1/knowledge/proposals", post(knowledge_propose))
        .route("/v1/knowledge/validate", post(knowledge_validate))
        .route("/v1/knowledge/promote", post(knowledge_promote))
        .route("/v1/knowledge/rollback", post(knowledge_rollback))
        .route("/v1/knowledge/revoke", post(knowledge_revoke))
        .route("/v1/artifacts/status", get(artifacts_status))
        .route(
            "/v1/artifacts/capabilities/status",
            get(artifacts_capabilities_status).post(artifacts_capabilities_status_post),
        )
        .route(
            "/v1/artifacts/capabilities/validate",
            post(artifacts_capabilities_validate),
        )
        .route(
            "/v1/artifacts/capabilities/approve",
            post(artifacts_capabilities_approve),
        )
        .route(
            "/v1/artifacts/capabilities/revoke",
            post(artifacts_capabilities_revoke),
        )
        .route("/v1/artifacts/decide", post(artifacts_decide))
        .route("/v1/artifacts/import", post(artifacts_import))
        .route("/v1/artifacts/validate", post(artifacts_validate))
        .route("/v1/artifacts/promote", post(artifacts_promote))
        .route("/v1/artifacts/rollback", post(artifacts_rollback))
        .route("/v1/artifacts/revoke", post(artifacts_revoke))
        .route("/v1/artifacts/freshness", post(artifacts_freshness))
        .route(
            "/v1/artifacts/restore/reconcile",
            post(artifacts_restore_reconcile),
        )
        .route("/v1/cascade/decide", post(cascade_decide))
        .route("/v1/cascade/status", get(cascade_status))
        .route("/v1/dynamic/choice", post(dynamic_choice))
        .route("/v1/dynamic/noul", post(dynamic_noul))
        .route("/v1/dynamic/score", post(dynamic_score))
        .route("/v1/learning/status", get(learning_status))
        .route("/v1/learning/observe", post(learning_observe))
        .route("/v1/learning/observations", get(learning_observations))
        .route("/v1/learning/feedback", post(learning_feedback))
        .route("/v1/learning/validate", post(learning_validate))
        .route("/v1/learning/datasets", get(learning_datasets))
        .route(
            "/v1/learning/datasets/approve",
            post(learning_dataset_approve),
        )
        .route("/v1/learning/candidates", post(learning_candidates))
        .route("/v1/learning/candidates", get(learning_candidate_list))
        .route(
            "/v1/learning/candidates/status",
            get(learning_candidates_status),
        )
        .route("/v1/learning/promote", post(learning_promote))
        .route("/v1/learning/rollback", post(learning_rollback))
        .route("/v1/learning/revoke", post(learning_revoke))
        .route("/v1/learning/ledger", get(learning_ledger))
        .route(
            "/v1/learning/semantic/status",
            get(learning_semantic_status),
        )
        .route(
            "/v1/learning/semantic/observe",
            post(learning_semantic_observe),
        )
        .route(
            "/v1/learning/semantic/compile",
            post(learning_semantic_compile),
        )
        .route(
            "/v1/learning/semantic/validate",
            post(learning_semantic_validate),
        )
        .route(
            "/v1/learning/semantic/promote",
            post(learning_semantic_promote),
        )
        .route(
            "/v1/learning/semantic/rollback",
            post(learning_semantic_rollback),
        )
        .route(
            "/v1/learning/semantic/revoke",
            post(learning_semantic_revoke),
        )
        .route("/v1/teacher/status", get(teacher_status))
        .route("/v1/diagnostics", get(diagnostics))
        .route("/mcp", post(crate::mcp::rpc_endpoint));

    // The semantic surface exists only in the `semantic` build. It never changes
    // decision semantics; it exposes the verified local encoder explicitly.
    #[cfg(feature = "semantic")]
    let router = router
        .route("/v1/semantic/status", get(semantic_status))
        .route("/v1/semantic/embed", post(semantic_embed));

    router
        .with_state(state)
        .layer(axum::middleware::from_fn_with_state(
            security_state,
            crate::security::enforce_limits,
        ))
        .layer(axum::middleware::from_fn(
            crate::security::add_security_headers,
        ))
        .layer(axum::extract::DefaultBodyLimit::max(limits.max_body_bytes))
}

async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": crate::SERVICE_NAME,
        "version": crate::SERVE_VERSION,
        "profile": state.config.execution_profile.as_str(),
        "engine_version": state.decision.engine_version(),
        "calibration_status": state.decision.calibration_status().as_str(),
        "tenant": state.config.tenant,
        "uptime_ms": state.started.elapsed().as_millis() as u64,
        "requests_served": state.requests(),
        "auth_required": state.auth.requires_key(),
        "semantic_linked": crate::semantic::LINKED,
    }))
}

#[cfg(feature = "semantic")]
async fn semantic_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(crate::semantic::status()))
}

#[cfg(feature = "semantic")]
async fn semantic_embed(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        let text = body
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`text` is required"))?;
        let as_query = body
            .get("mode")
            .and_then(|v| v.as_str())
            .map(|m| m.eq_ignore_ascii_case("query"))
            .unwrap_or(false);
        match crate::semantic::embed(text, as_query) {
            Ok(value) => Ok(Json(value)),
            Err(error) => Err(ApiError::new(StatusCode::SERVICE_UNAVAILABLE, error)),
        }
    })
    .await
    .map_err(ApiError::from)?
}

async fn ready(State(state): State<Arc<AppState>>) -> Response {
    if state.artifacts.is_quarantined() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "quarantined",
                "service": crate::SERVICE_NAME,
                "tenant": state.config.tenant,
                "knowledge_ready": false,
                "restore": state.artifacts.revocation().status_json(),
            })),
        )
            .into_response();
    }
    if state.is_ready() {
        (
            StatusCode::OK,
            Json(json!({
                "status": "ready",
                "service": crate::SERVICE_NAME,
                "tenant": state.config.tenant,
                "knowledge_ready": true,
                "restore": state.artifacts.revocation().status_json(),
            })),
        )
            .into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "status": "starting", "service": crate::SERVICE_NAME })),
        )
            .into_response()
    }
}

async fn systemone(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    Json(req): Json<SystemOneRequest>,
) -> Result<Json<alr_models::systemone_api::SystemOneResponse>, ApiError> {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        let risk = state
            .decision
            .parse_risk(None)
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
        let resp = state
            .decision
            .decide_systemone(&req, risk)
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e.to_string()))?;
        // Typed JSON keeps `f32` wire formatting identical to the full runtime; going
        // through `serde_json::Value` would widen probabilities to `f64` and change
        // the bytes on the wire.
        Ok(Json(resp))
    })
    .await
    .map_err(ApiError::from)?
}

async fn decisions_evaluate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    body: axum::body::Bytes,
) -> Result<Json<alr_models::decisions::DecisionsResponse>, ApiError> {
    let principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        crate::decisions::check_raw_json_strict(
            &body,
            alr_models::decisions::DECISIONS_MAX_JSON_DEPTH,
        )
        .map_err(|err| ApiError::new(err.status_code(), err.message()))?;
        let mut req: alr_models::decisions::DecisionsRequest = serde_json::from_slice(&body)
            .map_err(|e| {
                ApiError::new(
                    StatusCode::BAD_REQUEST,
                    format!("invalid decisions payload: {e}"),
                )
            })?;
        if req.consistency.is_none() {
            if let Some(hdr) = headers
                .get("x-alr-consistency")
                .and_then(|v| v.to_str().ok())
            {
                req.consistency = Some(hdr.to_string());
            }
        }
        state
            .evaluate_decisions_scoped_for_principal(&req, &principal)
            .map(Json)
            .map_err(|err| ApiError::new(err.status_code(), err.message()))
    })
    .await
    .map_err(ApiError::from)?
}

async fn decisions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    Json(req): Json<JevDecisionRequest>,
) -> Result<Json<alr_models::jev_playground::JevDecisionResponse>, ApiError> {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        let risk = state
            .decision
            .parse_risk(None)
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
        let (resp, _report) = state
            .decision
            .decide_jev(&req, risk)
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e.to_string()))?;
        Ok(Json(resp))
    })
    .await
    .map_err(ApiError::from)?
}

async fn skills_decide(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        let text = body
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`text` is required"))?;
        let domain = body.get("domain").and_then(|v| v.as_str());
        let min_margin = body
            .get("min_margin")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.15);
        let risk = state
            .decision
            .parse_risk(body.get("risk_class").and_then(|v| v.as_str()))
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
        let decision = state.knowledge.decide(text, domain, min_margin, risk)?;
        Ok(Json(decision))
    })
    .await
    .map_err(ApiError::from)?
}

async fn knowledge_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    let domain = headers
        .get("x-alr-domain")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    Ok(Json(state.knowledge.status(domain.as_deref())?))
}

async fn knowledge_propose(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Propose)?;
    state.count_request();
    Ok(Json(state.knowledge.propose(&principal.actor, &body)?))
}

async fn knowledge_validate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Validate)?;
    state.count_request();
    let (skill_id, version) = skill_and_version(&body)?;
    Ok(Json(state.knowledge.validate(
        skill_id,
        version,
        &principal.actor,
    )?))
}

async fn knowledge_promote(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Promote)?;
    state.count_request();
    let (skill_id, version) = skill_and_version(&body)?;
    Ok(Json(state.knowledge.promote(
        &principal.actor,
        skill_id,
        version,
    )?))
}

async fn knowledge_rollback(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Admin)?;
    state.count_request();
    let (skill_id, version) = skill_and_version(&body)?;
    Ok(Json(state.knowledge.rollback(
        &principal.actor,
        skill_id,
        version,
    )?))
}

async fn knowledge_revoke(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Revoke)?;
    state.count_request();
    let skill_id = body
        .get("skill_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`skill_id` is required"))?;
    let reason = body
        .get("reason")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`reason` is required"))?;
    Ok(Json(state.knowledge.revoke(
        &principal.actor,
        skill_id,
        reason,
    )?))
}

async fn artifacts_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.artifacts.status()))
}

async fn artifacts_decide(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        let text = body
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`text` is required"))?;
        state
            .input_limits
            .check_text("text", text)
            .map_err(input_error)?;
        let strong = body
            .get("consistency")
            .and_then(|value| value.as_str())
            .map(|value| value.eq_ignore_ascii_case("strong"))
            .or_else(|| {
                headers
                    .get("x-alr-consistency")
                    .and_then(|value| value.to_str().ok())
                    .map(|value| value.eq_ignore_ascii_case("strong"))
            })
            .unwrap_or(false);
        Ok(Json(state.artifacts.decide_with_consistency(text, strong)?))
    })
    .await
    .map_err(ApiError::from)?
}

/// Bounded operational diagnostics: status classes, latency buckets, generation
/// identity and transport limits. No input text, actor, tenant or route label is
/// exposed, and the shape does not grow with traffic.
async fn diagnostics(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    let catalog = state.catalog.snapshot();
    Ok(Json(json!({
        "service": crate::SERVICE_NAME,
        "version": crate::SERVE_VERSION,
        "uptime_ms": state.started.elapsed().as_millis() as u64,
        "request_count": state.requests(),
        "ready": state.is_ready(),
        "shutting_down": state.is_shutting_down(),
        "http": state.http.snapshot(),
        "transport_limits": {
            "max_body_bytes": state.limits().max_body_bytes,
            "max_concurrent_requests": state.limits().max_concurrent_requests,
            "rate_limit_rps": state.limits().rate_limit_rps,
            "request_timeout_ms": state.limits().request_timeout_ms,
        },
        "input_limits": state.input_limits.snapshot(),
        "knowledge": {
            "active_artifact": state.artifacts.active_identity().map(|(id, sha, generation)| json!({
                "artifact_id": id,
                "sha256": sha,
                "generation": generation,
            })),
            "catalog_units": catalog.get("count").cloned().unwrap_or(json!(0)),
            "dispatch_order": catalog.get("dispatch_order").cloned().unwrap_or(json!([])),
        },
        "learning_enabled": state.learning.enabled(),
        "restore": state.artifacts.revocation().status_json(),
        "cascade": state.cascade.status(),
    })))
}

fn input_error(error: crate::limits::InputLimitError) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, error.to_string())
}

async fn artifacts_import(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Admin)?;
    state.count_request();
    Ok(Json(state.artifacts.import(&principal.actor, &body)?))
}

async fn artifacts_validate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Validate)?;
    state.count_request();
    let artifact_id = body
        .get("artifact_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`artifact_id` is required"))?;
    Ok(Json(
        state.artifacts.validate(&principal.actor, artifact_id)?,
    ))
}

async fn artifacts_promote(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Promote)?;
    state.count_request();
    let artifact_id = body
        .get("artifact_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`artifact_id` is required"))?;
    Ok(Json(
        state.artifacts.promote(&principal.actor, artifact_id)?,
    ))
}

async fn artifacts_rollback(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Admin)?;
    state.count_request();
    Ok(Json(state.artifacts.rollback(&principal.actor)?))
}

async fn cascade_decide(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    let text = body
        .get("text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`text` is required"))?;
    let strong = body
        .get("consistency")
        .and_then(|value| value.as_str())
        .map(|value| value.eq_ignore_ascii_case("strong"))
        .or_else(|| {
            headers
                .get("x-alr-consistency")
                .and_then(|value| value.to_str().ok())
                .map(|value| value.eq_ignore_ascii_case("strong"))
        })
        .unwrap_or(false);
    Ok(Json(state.cascade.decide_checked(text, strong)?))
}

/// V8.6 dynamic Choice over caller-supplied candidate descriptions.
async fn dynamic_choice(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        let text = body
            .get("state")
            .or_else(|| body.get("text"))
            .and_then(|value| value.as_str())
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`state` is required"))?;
        let criteria = body
            .get("criteria")
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`criteria` is required"))?;
        state
            .input_limits
            .check_text("state", text)
            .map_err(input_error)?;
        state
            .input_limits
            .check_choice(criteria)
            .map_err(input_error)?;
        let mut options = alr_models::dynamic_choice::DynamicChoiceOptions::default();
        if let Some(value) = body.get("min_alignment").and_then(|value| value.as_f64()) {
            options.min_alignment = value.clamp(0.0, 1.0);
        }
        if let Some(value) = body.get("min_margin").and_then(|value| value.as_f64()) {
            options.min_margin = value.clamp(0.0, 1.0);
        }
        let strong = is_strong_consistency(&headers, &body);
        let domain = body.get("domain").and_then(|v| v.as_str());
        let task_profile = body.get("task_profile").and_then(|v| v.as_str());
        let question = alr_models::jev_playground::JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: body
                .get("instructions")
                .and_then(|value| value.as_str())
                .map(str::to_string),
            proposition: None,
            criteria: Some(criteria.clone()),
            threshold: None,
        };
        let value = state.evaluate_dynamic_choice_scoped(
            text,
            &question,
            &options,
            strong,
            domain,
            task_profile,
        )?;
        Ok(Json(value))
    })
    .await
    .map_err(ApiError::from)?
}

fn is_strong_consistency(headers: &HeaderMap, body: &Value) -> bool {
    body.get("consistency")
        .and_then(|value| value.as_str())
        .map(|value| value.eq_ignore_ascii_case("strong"))
        .or_else(|| {
            headers
                .get("x-alr-consistency")
                .and_then(|value| value.to_str().ok())
                .map(|value| value.eq_ignore_ascii_case("strong"))
        })
        .unwrap_or(false)
}

/// V8.6 dynamic Noul over a previously unseen proposition.
async fn dynamic_noul(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        let text = body
            .get("state")
            .or_else(|| body.get("text"))
            .and_then(|value| value.as_str())
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`state` is required"))?;
        let proposition = body
            .get("proposition")
            .and_then(|value| value.as_str())
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`proposition` is required"))?;
        state
            .input_limits
            .check_text("state", text)
            .map_err(input_error)?;
        state
            .input_limits
            .check_proposition(proposition)
            .map_err(input_error)?;
        let strong = is_strong_consistency(&headers, &body);
        let domain = body.get("domain").and_then(|v| v.as_str());
        let task_profile = body.get("task_profile").and_then(|v| v.as_str());
        let question = alr_models::jev_playground::JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: body
                .get("instructions")
                .and_then(|value| value.as_str())
                .map(str::to_string),
            proposition: Some(proposition.to_string()),
            criteria: body.get("criteria").cloned(),
            threshold: None,
        };
        let value =
            state.evaluate_dynamic_noul_scoped(text, &question, strong, domain, task_profile)?;
        Ok(Json(value))
    })
    .await
    .map_err(ApiError::from)?
}

/// V8.6 dynamic Score over a previously unseen rubric.
async fn dynamic_score(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<CpuAdmission>,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    cpu.run(move || {
        let text = body
            .get("state")
            .or_else(|| body.get("text"))
            .and_then(|value| value.as_str())
            .unwrap_or("");
        let premise = body.get("premise").and_then(|v| v.as_str());
        let hypothesis = body.get("hypothesis").and_then(|v| v.as_str());
        let task_profile = body.get("task_profile").and_then(|v| v.as_str());
        if task_profile != Some("sts_pair")
            && body
                .get("state")
                .or_else(|| body.get("text"))
                .and_then(|v| v.as_str())
                .is_none()
        {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                "`state` is required",
            ));
        }
        let criteria = body
            .get("criteria")
            .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`criteria` is required"))?;
        if !text.is_empty() {
            state
                .input_limits
                .check_text("state", text)
                .map_err(input_error)?;
        }
        if let Some(p) = premise {
            state
                .input_limits
                .check_text("premise", p)
                .map_err(input_error)?;
        }
        if let Some(h) = hypothesis {
            state
                .input_limits
                .check_text("hypothesis", h)
                .map_err(input_error)?;
        }
        state
            .input_limits
            .check_rubric(criteria)
            .map_err(input_error)?;
        let strong = is_strong_consistency(&headers, &body);
        let domain = body.get("domain").and_then(|v| v.as_str());
        let sts_pair = match (premise, hypothesis) {
            (Some(p), Some(h)) => Some((p, h)),
            (Some(_), None) | (None, Some(_)) => {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    "`premise` and `hypothesis` must both be provided together",
                ));
            }
            (None, None) => None,
        };
        let effective_text = if text.is_empty() {
            premise.unwrap_or("")
        } else {
            text
        };
        let value = state.evaluate_dynamic_score_scoped(
            effective_text,
            criteria,
            strong,
            domain,
            task_profile,
            sts_pair,
        )?;
        Ok(Json(value))
    })
    .await
    .map_err(ApiError::from)?
}

async fn artifacts_capabilities_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    axum::extract::Query(params): axum::extract::Query<std::collections::BTreeMap<String, String>>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.artifacts.capability_status_summary(
        params.get("domain").map(String::as_str),
        params.get("task_profile").map(String::as_str),
    )))
}

async fn artifacts_capabilities_status_post(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.artifacts.capability_status_summary(
        body.get("domain").and_then(Value::as_str),
        body.get("task_profile").and_then(Value::as_str),
    )))
}

async fn artifacts_capabilities_validate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Validate)?;
    state.count_request();
    if let Some(claimed) = body.get("validator").and_then(Value::as_str) {
        if claimed != principal.actor {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "validator identity comes from the authenticated credential, not the request body",
            ));
        }
    }
    let evidence: crate::capability_evidence::SubmittedCapabilityEvidence =
        serde_json::from_value(body.clone()).map_err(|err| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                format!("invalid capability evidence payload: {err}"),
            )
        })?;
    Ok(Json(state.artifacts.validate_capability(
        &principal.actor,
        principal.kind.as_str(),
        evidence,
    )?))
}

async fn artifacts_capabilities_approve(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Promote)?;
    state.count_request();
    Ok(Json(
        state
            .artifacts
            .approve_capability(&principal.actor, &body)?,
    ))
}

async fn artifacts_capabilities_revoke(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Revoke)?;
    state.count_request();
    Ok(Json(
        state.artifacts.revoke_capability(&principal.actor, &body)?,
    ))
}

async fn cascade_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.cascade.status()))
}

async fn learning_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.learning.status()))
}

/// Canonical read-only view of active validated knowledge (V8.7).
async fn knowledge_catalog(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.catalog.snapshot()))
}

async fn teacher_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    let mut status = state.teacher.status();
    if let Some(object) = status.as_object_mut() {
        object.insert(
            "permission_required".to_string(),
            json!(crate::Permission::Teach.as_str()),
        );
    }
    Ok(Json(status))
}

async fn learning_observations(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.learning.observations(None, 200)))
}

async fn learning_observe(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Learn)?;
    state.count_request();
    let text = body
        .get("text")
        .and_then(|value| value.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`text` is required"))?;
    if text.trim().is_empty() {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "`text` must not be empty",
        ));
    }
    let domain = body.get("domain").and_then(|value| value.as_str());
    let confidence = body
        .get("local_confidence")
        .and_then(|value| value.as_f64())
        .unwrap_or(0.0);
    let candidates: Vec<String> = state
        .artifacts
        .active_artifact()
        .map(|artifact| {
            artifact
                .classifier
                .classes
                .iter()
                .filter(|label| !label.starts_with("__background__"))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let summary = state.learning.observe(
        text,
        domain.unwrap_or(&state.config.learning.domain),
        None,
        confidence,
        candidates,
    );
    let _ = principal;
    Ok(Json(summary))
}

async fn learning_feedback(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Learn)?;
    state.count_request();
    Ok(Json(state.learning.feedback(&body, &principal)?))
}

async fn learning_candidates(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Propose)?;
    state.count_request();
    // V8.6 SEC-V86-1. A validator is an authenticated identity, never a request
    // field. The only body-declared validator accepted is a configured automated
    // evaluator, because then the name denotes a credential the process owns and
    // its audit identity is recorded as a service, not as a human reviewer.
    if let Some(validator) = body.get("validator").and_then(|value| value.as_str()) {
        let configured = state.auth.configured_kind(validator);
        let permissions = state.auth.configured_permissions(validator);
        let kind = configured.ok_or_else(|| {
            ApiError::new(
                StatusCode::FORBIDDEN,
                format!("`{validator}` is not a configured principal"),
            )
        })?;
        if kind != crate::auth::PrincipalKind::Service {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                format!(
                    "delegated validation is refused: `{validator}` is a human principal; a human validator must authenticate at POST /v1/learning/validate because naming it here would attribute validation to an identity that never authenticated"
                ),
            ));
        }
        if !permissions
            .iter()
            .any(|held| held.implies(crate::Permission::Validate))
        {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                format!(
                    "automated evaluator `{validator}` does not hold the `validate` permission"
                ),
            ));
        }
        if state.auth.configured_tenant(validator) != Some(principal.tenant.as_str()) {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                format!("validator `{validator}` belongs to another tenant"),
            ));
        }
        if validator == principal.actor {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "the proposer cannot validate its own candidate",
            ));
        }
    }
    let domain = body
        .get("domain")
        .and_then(|value| value.as_str())
        .unwrap_or(&state.config.learning.domain);
    Ok(Json(
        state.learning.build_candidate(domain, &principal.actor)?,
    ))
}

async fn learning_candidate_list(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult {
    state
        .auth
        .require_management(&headers, crate::Permission::Propose)?;
    state.count_request();
    Ok(Json(state.learning.candidates()))
}

async fn learning_validate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Validate)?;
    state.count_request();
    let candidate_id = body
        .get("candidate_id")
        .and_then(|value| value.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`candidate_id` is required"))?;
    if let Some(claimed) = body.get("validator").and_then(|value| value.as_str()) {
        if claimed != principal.actor {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "the validator identity comes from the authenticated credential, not the request body",
            ));
        }
    }
    Ok(Json(state.learning.validate_candidate(
        candidate_id,
        &principal.actor,
        principal.kind,
    )?))
}

async fn learning_datasets(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.learning.datasets()))
}

async fn learning_dataset_approve(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Admin)?;
    state.count_request();
    let dataset_id = body
        .get("dataset_id")
        .and_then(|value| value.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`dataset_id` is required"))?;
    Ok(Json(
        state
            .learning
            .approve_dataset(&principal.actor, dataset_id)?,
    ))
}

async fn learning_candidates_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.learning.candidates()))
}

async fn learning_promote(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Promote)?;
    state.count_request();
    let candidate_id = body
        .get("candidate_id")
        .and_then(|value| value.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`candidate_id` is required"))?;
    Ok(Json(
        state.learning.promote(candidate_id, &principal.actor)?,
    ))
}

async fn learning_rollback(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Admin)?;
    state.count_request();
    Ok(Json(state.learning.rollback(&principal.actor)?))
}

async fn learning_revoke(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Revoke)?;
    state.count_request();
    let reason = body
        .get("reason")
        .and_then(|value| value.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`reason` is required"))?;
    Ok(Json(state.learning.revoke(&principal.actor, reason)?))
}

fn parse_semantic_mechanism(
    raw: Option<&str>,
) -> Result<Option<alr_models::continual_semantic::ContinualMechanism>, ApiError> {
    let Some(s) = raw else {
        return Ok(None);
    };
    use alr_models::continual_semantic::ContinualMechanism;
    match s {
        "frozen_zero_shot" => Ok(Some(ContinualMechanism::FrozenZeroShot)),
        "centroid_ema" => Ok(Some(ContinualMechanism::CentroidEma)),
        "multi_prototype" => Ok(Some(ContinualMechanism::MultiPrototype)),
        "multi_prototype_hard_neg" => Ok(Some(ContinualMechanism::MultiPrototypeHardNeg)),
        _ => Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            format!("unsupported continual semantic mechanism `{s}`"),
        )),
    }
}

async fn learning_semantic_status(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.learning.semantic_status()))
}

async fn learning_semantic_observe(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Learn)?;
    state.count_request();
    let text = body
        .get("text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`text` is required"))?;
    state
        .input_limits
        .check_text("text", text)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e.to_string()))?;
    let domain = body.get("domain").and_then(|v| v.as_str());
    let label = body.get("label").and_then(|v| v.as_str());
    let wrong_label = body.get("wrong_label").and_then(|v| v.as_str());
    let source = body.get("supervision_source").and_then(|v| v.as_str());
    let part = match body.get("partition").and_then(|v| v.as_str()) {
        Some("train") => Some(alr_models::learning::Partition::Train),
        Some("validation") => Some(alr_models::learning::Partition::Validation),
        Some(other) => {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                format!("unsupported semantic partition `{other}`"),
            ));
        }
        None => None,
    };
    let persist_preview = body
        .get("persist_preview")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    Ok(Json(state.learning.semantic_observe(
        domain,
        text,
        label,
        wrong_label,
        source,
        &principal,
        part,
        persist_preview,
    )?))
}

async fn learning_semantic_compile(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Propose)?;
    state.count_request();
    let domain = body.get("domain").and_then(|v| v.as_str());
    let mechanism = parse_semantic_mechanism(body.get("mechanism").and_then(|v| v.as_str()))?;
    Ok(Json(state.learning.semantic_compile(
        domain,
        &principal.actor,
        mechanism,
    )?))
}

async fn learning_semantic_validate(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Validate)?;
    state.count_request();
    let domain = body.get("domain").and_then(|v| v.as_str());
    let adapter_id = body
        .get("adapter_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`adapter_id` is required"))?;
    let dataset_id = body.get("dataset_id").and_then(|v| v.as_str());
    let task_profile = body.get("task_profile").and_then(|v| v.as_str());
    let candidates: Vec<(String, String)> = match body.get("criteria") {
        Some(c) => alr_models::dynamic_choice::candidates_from_criteria(c)
            .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e.to_string()))?
            .into_iter()
            .map(|c| (c.label, c.description))
            .collect(),
        None => Vec::new(),
    };
    let heldout_ood: Vec<String> = body
        .get("heldout_ood")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let parse_opt_f64 = |field: &str| -> Result<Option<f64>, ApiError> {
        let Some(v) = body.get(field) else {
            return Ok(None);
        };
        if v.is_null() {
            return Ok(None);
        }
        let num = v.as_f64().ok_or_else(|| {
            ApiError::new(
                StatusCode::BAD_REQUEST,
                format!("`{field}` must be a finite number"),
            )
        })?;
        if !num.is_finite() {
            return Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                format!("`{field}` must be finite"),
            ));
        }
        Ok(Some(num))
    };
    let min_acc = parse_opt_f64("min_accuracy")?;
    let max_far = parse_opt_f64("max_ood_far")?;
    Ok(Json(state.learning.semantic_validate(
        domain,
        adapter_id,
        &principal.actor,
        dataset_id,
        task_profile,
        &candidates,
        &heldout_ood,
        min_acc,
        max_far,
    )?))
}

async fn learning_semantic_promote(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Promote)?;
    state.count_request();
    let domain = body.get("domain").and_then(|v| v.as_str());
    let adapter_id = body
        .get("adapter_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`adapter_id` is required"))?;
    Ok(Json(state.learning.semantic_promote(
        domain,
        adapter_id,
        &principal.actor,
    )?))
}

async fn learning_semantic_rollback(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Admin)?;
    state.count_request();
    let domain = body
        .as_ref()
        .and_then(|Json(b)| b.get("domain").and_then(|v| v.as_str()));
    Ok(Json(
        state.learning.semantic_rollback(domain, &principal.actor)?,
    ))
}

async fn learning_semantic_revoke(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Revoke)?;
    state.count_request();
    let domain = body.get("domain").and_then(|v| v.as_str());
    let reason = body
        .get("reason")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`reason` is required"))?;
    Ok(Json(state.learning.semantic_revoke(
        domain,
        &principal.actor,
        reason,
    )?))
}

async fn learning_ledger(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.learning.ledger(200)))
}

async fn artifacts_revoke(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Revoke)?;
    state.count_request();
    let reason = body
        .get("reason")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`reason` is required"))?;
    Ok(Json(state.artifacts.revoke(&principal.actor, reason)?))
}

async fn artifacts_freshness(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    let expected_generation = body
        .get("generation")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`generation` is required"))?;
    let expected_artifact_id = body.get("artifact_id").and_then(|v| v.as_str());
    let expected_revocation_seq = body.get("revocation_seq").and_then(|v| v.as_u64());
    Ok(Json(state.artifacts.verify_freshness(
        expected_artifact_id,
        expected_generation,
        expected_revocation_seq,
    )))
}

async fn artifacts_restore_reconcile(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> ApiResult {
    let principal = state
        .auth
        .require_management(&headers, crate::Permission::Admin)?;
    state.count_request();
    let outcome = state.artifacts.reconcile_restore_with(&principal.actor, &body, |recovery| {
        let purged_skills = state.knowledge.reconcile_revoked_skills().map_err(|e| crate::artifacts::ArtifactError::Io(e.to_string()))?;
        let (purged, discarded) = state.learning.recover_continual(recovery, &principal.actor).map_err(|e| crate::artifacts::ArtifactError::Io(e.to_string()))?;
        Ok(json!({"purged_revoked_skills":purged_skills,"purged_revoked_continual_adapters":purged,"discarded_continual_adapters":discarded}))
    })?;
    Ok(Json(outcome))
}

fn skill_and_version(body: &Value) -> Result<(&str, u32), ApiError> {
    let skill_id = body
        .get("skill_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`skill_id` is required"))?;
    let version = body
        .get("version")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`version` is required"))?;
    let version = u32::try_from(version)
        .map_err(|_| ApiError::new(StatusCode::BAD_REQUEST, "`version` is out of range"))?;
    Ok((skill_id, version))
}
