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
use crate::server::AppState;
use alr_models::jev_playground::JevDecisionRequest;
use alr_models::systemone_api::SystemOneRequest;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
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

type ApiResult = Result<Json<Value>, ApiError>;

/// Build the complete HTTP surface (REST + MCP on `/mcp`).
pub fn router(state: Arc<AppState>) -> Router {
    let limits = state.limits.clone();
    let security_state = crate::security::HttpSecurityState::new(limits.clone());

    let router = Router::new()
        .route("/health", get(health))
        .route("/ready", get(ready))
        .route("/api/health", get(health))
        .route("/v1/systemone", post(systemone))
        .route("/api/v1/systemone", post(systemone))
        .route("/api/v1/decisions", post(decisions))
        .route("/api/decision", post(decisions))
        .route("/v1/chat/completions", post(decisions))
        .route("/v1/skills/decide", post(skills_decide))
        .route("/v1/knowledge/status", get(knowledge_status))
        .route("/v1/knowledge/proposals", post(knowledge_propose))
        .route("/v1/knowledge/validate", post(knowledge_validate))
        .route("/v1/knowledge/promote", post(knowledge_promote))
        .route("/v1/knowledge/rollback", post(knowledge_rollback))
        .route("/v1/knowledge/revoke", post(knowledge_revoke))
        .route("/v1/artifacts/status", get(artifacts_status))
        .route("/v1/artifacts/decide", post(artifacts_decide))
        .route("/v1/artifacts/import", post(artifacts_import))
        .route("/v1/artifacts/validate", post(artifacts_validate))
        .route("/v1/artifacts/promote", post(artifacts_promote))
        .route("/v1/artifacts/rollback", post(artifacts_rollback))
        .route("/v1/artifacts/revoke", post(artifacts_revoke))
        .route("/v1/cascade/decide", post(cascade_decide))
        .route("/v1/cascade/status", get(cascade_status))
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
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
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
}

async fn ready(State(state): State<Arc<AppState>>) -> Response {
    if state.is_ready() {
        (
            StatusCode::OK,
            Json(json!({
                "status": "ready",
                "service": crate::SERVICE_NAME,
                "tenant": state.config.tenant,
                "knowledge_ready": true,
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
    Json(req): Json<SystemOneRequest>,
) -> Result<Json<alr_models::systemone_api::SystemOneResponse>, ApiError> {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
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
}

async fn decisions(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(req): Json<JevDecisionRequest>,
) -> Result<Json<alr_models::jev_playground::JevDecisionResponse>, ApiError> {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    let risk = state
        .decision
        .parse_risk(None)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e))?;
    let (resp, _report) = state
        .decision
        .decide_jev(&req, risk)
        .map_err(|e| ApiError::new(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(resp))
}

async fn skills_decide(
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
    Json(body): Json<Value>,
) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    let text = body
        .get("text")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::BAD_REQUEST, "`text` is required"))?;
    Ok(Json(state.artifacts.decide(text)?))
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
    Ok(Json(state.cascade.decide(text)))
}

async fn cascade_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> ApiResult {
    let _principal = state.auth.authenticate(&headers)?;
    state.count_request();
    Ok(Json(state.cascade.status()))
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
