//! MCP (Model Context Protocol) transport over HTTP / JSON-RPC.
//!
//! The headless runtime implements the protocol subset the decision service
//! needs: `initialize`, `notifications/initialized`, `ping`, `tools/list` and
//! `tools/call`. It shares the REST process state, so a REST promotion and an
//! MCP decision see the same knowledge generation — there is no second
//! knowledge universe.
//!
//! `alr.decide` keeps the argument contract of `alr-mcp` (`request`,
//! `risk_class`, `engine_version`, `calibration_dir`). Per-request engine
//! versions and calibration directories are rejected instead of allocating a new
//! decision service per request, which is the V7 cache regression.

use crate::server::AppState;
use alr_models::systemone_api::SystemOneRequest;
use axum::{
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Extension, Json,
};
use serde_json::{json, Value};
use std::sync::Arc;

const JSONRPC_VERSION: &str = "2.0";
const PROTOCOL_VERSION: &str = "2024-11-05";

pub async fn rpc_endpoint(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Extension(cpu): Extension<crate::security::CpuAdmission>,
    body: Bytes,
) -> Response {
    let principal = match state.auth.authenticate(&headers) {
        Ok(p) => p,
        Err(e) => {
            return (
                e.status(),
                Json(json!({ "error": e.message(), "status": e.status().as_u16() })),
            )
                .into_response();
        }
    };

    if let Err(e) = crate::decisions::check_raw_json_strict(&body, 32) {
        return Json(json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": Value::Null,
            "error": { "code": -32700, "message": format!("parse error: {}", e.message()) }
        }))
        .into_response();
    }

    let request: Value = match serde_json::from_slice(&body) {
        Ok(v) => v,
        Err(e) => {
            return Json(json!({
                "jsonrpc": JSONRPC_VERSION,
                "id": Value::Null,
                "error": { "code": -32700, "message": format!("parse error: {e}") }
            }))
            .into_response();
        }
    };
    state.count_request();

    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let method = request
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .to_string();
    let params = request.get("params").cloned().unwrap_or(json!({}));

    // Notifications carry no id and get no JSON-RPC body back.
    if id.is_null() && method.starts_with("notifications/") {
        return StatusCode::ACCEPTED.into_response();
    }

    let outcome = if inference_tool(&method, &params) {
        match cpu
            .run(move || dispatch(&state, &principal, &method, &params))
            .await
        {
            Ok(result) => result,
            Err(error) => return crate::rest::ApiError::from(error).into_response(),
        }
    } else {
        dispatch(&state, &principal, &method, &params)
    };
    match outcome {
        Ok(result) => Json(json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "result": result,
        }))
        .into_response(),
        Err(RpcError { code, message }) => Json(json!({
            "jsonrpc": JSONRPC_VERSION,
            "id": id,
            "error": { "code": code, "message": message },
        }))
        .into_response(),
    }
}

// Explicit allowlist: never detach a governance mutation on HTTP timeout.
fn inference_tool(method: &str, params: &Value) -> bool {
    method == "tools/call"
        && matches!(
            params.get("name").and_then(Value::as_str),
            Some(
                "alr.decisions.evaluate"
                    | "alr.decide"
                    | "alr.skills.decide"
                    | "alr.artifact.decide"
                    | "alr.dynamic.choice"
                    | "alr.dynamic.noul"
                    | "alr.dynamic.score"
            )
        )
}

struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn method_not_found(method: &str) -> Self {
        Self {
            code: -32601,
            message: format!("Method not found: {method}"),
        }
    }

    fn invalid_params(message: impl Into<String>) -> Self {
        Self {
            code: -32602,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            code: -32603,
            message: message.into(),
        }
    }

    fn forbidden(tool: &str, permission: crate::Permission) -> Self {
        Self {
            code: -32003,
            message: format!(
                "`{tool}` requires the `{}` permission; the authenticated principal does not hold it",
                permission.as_str()
            ),
        }
    }
}

fn artifact_rpc_error(error: &crate::ArtifactError) -> RpcError {
    let code = match error {
        crate::ArtifactError::Invalid(_) => -32602,
        crate::ArtifactError::NotFound(_) => -32004,
        crate::ArtifactError::Governance(_) => -32003,
        crate::ArtifactError::Conflict(_) => -32009,
        crate::ArtifactError::Quarantined(_) => -32023,
        crate::ArtifactError::Io(_) => -32603,
    };
    RpcError {
        code,
        message: error.to_string(),
    }
}

fn learning_rpc_error(error: &crate::LearningServiceError) -> RpcError {
    let code = match error {
        crate::LearningServiceError::Invalid(_) => -32602,
        crate::LearningServiceError::Forbidden(_) => -32003,
        crate::LearningServiceError::Governance(_) => -32009,
        crate::LearningServiceError::Quarantined(_) => -32023,
        crate::LearningServiceError::Learning(_) => -32009,
        crate::LearningServiceError::Io(_) => -32603,
    };
    RpcError {
        code,
        message: error.to_string(),
    }
}

fn dispatch(
    state: &Arc<AppState>,
    principal: &crate::auth::Principal,
    method: &str,
    params: &Value,
) -> Result<Value, RpcError> {
    match method {
        "initialize" => Ok(json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": {
                "name": crate::SERVICE_NAME,
                "version": crate::SERVE_VERSION,
            },
            "instructions": "Canonical ALR decisions. Probabilistic results never authorize external actions."
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::invalid_params("`name` is required"))?;
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            call_tool(state, principal, name, &args)
        }
        other => Err(RpcError::method_not_found(other)),
    }
}

fn call_tool(
    state: &Arc<AppState>,
    principal: &crate::auth::Principal,
    name: &str,
    args: &Value,
) -> Result<Value, RpcError> {
    let actor = principal.actor.as_str();
    let check_text = |field: &str, text: &str| {
        state
            .input_limits
            .check_text(field, text)
            .map_err(|error| RpcError::invalid_params(error.to_string()))
    };
    match name {
        "alr.decisions.evaluate" => {
            let req_val = args.get("request").cloned().unwrap_or_else(|| args.clone());
            alr_models::decisions::check_json_depth(
                &req_val,
                alr_models::decisions::DECISIONS_MAX_JSON_DEPTH,
            )
            .map_err(|e| RpcError::invalid_params(e.to_string()))?;
            let req: alr_models::decisions::DecisionsRequest = serde_json::from_value(req_val)
                .map_err(|e| RpcError::invalid_params(format!("invalid decisions request: {e}")))?;
            let resp = state
                .evaluate_decisions_scoped_for_principal(&req, principal)
                .map_err(|e| {
                    let code = match e {
                        crate::decisions::DecisionsServiceError::Forbidden(_) => -32003,
                        crate::decisions::DecisionsServiceError::Conflict(_) => -32009,
                        crate::decisions::DecisionsServiceError::Quarantined(_) => -32023,
                        crate::decisions::DecisionsServiceError::Internal(_) => -32603,
                        _ => -32602,
                    };
                    RpcError {
                        code,
                        message: e.message().to_string(),
                    }
                })?;
            serde_json::to_value(resp).map_err(|e| RpcError {
                code: -32603,
                message: e.to_string(),
            })
        }
        "alr.decide" => {
            let req_val = args.get("request").cloned().unwrap_or_else(|| args.clone());
            let req: SystemOneRequest = serde_json::from_value(req_val)
                .map_err(|e| RpcError::invalid_params(format!("invalid `request`: {e}")))?;

            if let Some(engine) = args.get("engine_version").and_then(|v| v.as_str()) {
                if engine != state.decision.engine_version() {
                    return Err(RpcError::invalid_params(format!(
                        "engine_version `{engine}` is not served by this process (`{}`); \
                         per-request engines are rejected to keep one shared decision service",
                        state.decision.engine_version()
                    )));
                }
            }
            if args.get("calibration_dir").is_some() {
                return Err(RpcError::invalid_params(
                    "calibration_dir is not accepted per request; \
                     configure ALR_CALIBRATION_DIR for the process",
                ));
            }

            let risk = state
                .decision
                .parse_risk(args.get("risk_class").and_then(|v| v.as_str()))
                .map_err(RpcError::invalid_params)?;
            let resp = state
                .decision
                .decide_systemone(&req, risk)
                .map_err(|e| RpcError::internal(e.to_string()))?;
            serde_json::to_value(resp).map_err(|e| RpcError::internal(e.to_string()))
        }
        "alr.skills.decide" => {
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::invalid_params("`text` is required"))?;
            let domain = args.get("domain").and_then(|v| v.as_str());
            let min_margin = args
                .get("min_margin")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.15);
            let risk = state
                .decision
                .parse_risk(args.get("risk_class").and_then(|v| v.as_str()))
                .map_err(RpcError::invalid_params)?;
            state
                .knowledge
                .decide(text, domain, min_margin, risk)
                .map_err(|e| RpcError::internal(e.to_string()))
        }
        "alr.artifact.decide" => {
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::invalid_params("`text` is required"))?;
            check_text("text", text)?;
            let strong = args
                .get("consistency")
                .and_then(|value| value.as_str())
                .is_some_and(|value| value.eq_ignore_ascii_case("strong"));
            state
                .artifacts
                .decide_with_consistency(text, strong)
                .map_err(|e| artifact_rpc_error(&e))
        }
        "alr.artifacts.status" => Ok(state.artifacts.status()),
        "alr.artifacts.capabilities.status" => Ok(state.artifacts.capability_status_summary(
            args.get("domain").and_then(Value::as_str),
            args.get("task_profile").and_then(Value::as_str),
        )),
        "alr.artifacts.capabilities.validate" => {
            if !principal.has(crate::Permission::Validate) {
                return Err(RpcError::forbidden(name, crate::Permission::Validate));
            }
            let evidence: crate::capability_evidence::SubmittedCapabilityEvidence =
                serde_json::from_value(args.clone()).map_err(|err| {
                    RpcError::invalid_params(format!("invalid capability evidence: {err}"))
                })?;
            state
                .artifacts
                .validate_capability(actor, principal.kind.as_str(), evidence)
                .map_err(|e| artifact_rpc_error(&e))
        }
        "alr.artifacts.capabilities.approve" => {
            if !principal.has(crate::Permission::Promote) {
                return Err(RpcError::forbidden(name, crate::Permission::Promote));
            }
            state
                .artifacts
                .approve_capability(actor, args)
                .map_err(|e| artifact_rpc_error(&e))
        }
        "alr.artifacts.capabilities.revoke" => {
            if !principal.has(crate::Permission::Revoke) {
                return Err(RpcError::forbidden(name, crate::Permission::Revoke));
            }
            state
                .artifacts
                .revoke_capability(actor, args)
                .map_err(|e| artifact_rpc_error(&e))
        }
        "alr.cascade.decide" => {
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::invalid_params("`text` is required"))?;
            if !state.config.cascade_enabled {
                return Err(RpcError::invalid_params(
                    "cascade is disabled by ALR_CASCADE=off",
                ));
            }
            let strong = args
                .get("consistency")
                .and_then(|value| value.as_str())
                .is_some_and(|value| value.eq_ignore_ascii_case("strong"));
            state
                .cascade
                .decide_checked(text, strong)
                .map_err(|e| artifact_rpc_error(&e))
        }
        "alr.cascade.status" => Ok(state.cascade.status()),
        "alr.teacher.status" => Ok(state.teacher.status()),
        "alr.learning.status" => Ok(state.learning.status()),
        "alr.learning.observe" => {
            if !principal.has(crate::Permission::Learn) {
                return Err(RpcError::forbidden(name, crate::Permission::Learn));
            }
            let text = args
                .get("text")
                .and_then(|value| value.as_str())
                .ok_or_else(|| RpcError::invalid_params("`text` is required"))?;
            check_text("text", text)?;
            let domain = args.get("domain").and_then(|value| value.as_str());
            let confidence = args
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
            let _ = actor;
            Ok(state.learning.observe(
                text,
                domain.unwrap_or(&state.config.learning.domain),
                None,
                confidence,
                candidates,
            ))
        }
        // V8.6 dynamic intelligence over REST and MCP share the same engine methods.
        "alr.dynamic.choice" => {
            let text = args
                .get("state")
                .or_else(|| args.get("text"))
                .and_then(|value| value.as_str())
                .ok_or_else(|| RpcError::invalid_params("`state` is required"))?;
            let criteria = args
                .get("criteria")
                .ok_or_else(|| RpcError::invalid_params("`criteria` is required"))?;
            check_text("state", text)?;
            state
                .input_limits
                .check_choice(criteria)
                .map_err(|error| RpcError::invalid_params(error.to_string()))?;
            let strong = args
                .get("consistency")
                .and_then(|value| value.as_str())
                .is_some_and(|value| value.eq_ignore_ascii_case("strong"));
            let mut options = alr_models::dynamic_choice::DynamicChoiceOptions::default();
            if let Some(value) = args.get("min_alignment").and_then(|value| value.as_f64()) {
                options.min_alignment = value.clamp(0.0, 1.0);
            }
            if let Some(value) = args.get("min_margin").and_then(|value| value.as_f64()) {
                options.min_margin = value.clamp(0.0, 1.0);
            }
            let domain = args.get("domain").and_then(|v| v.as_str());
            let task_profile = args.get("task_profile").and_then(|v| v.as_str());
            let question = alr_models::jev_playground::JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: args
                    .get("instructions")
                    .and_then(|value| value.as_str())
                    .map(str::to_string),
                proposition: None,
                criteria: Some(criteria.clone()),
                threshold: None,
            };
            state
                .evaluate_dynamic_choice_scoped(
                    text,
                    &question,
                    &options,
                    strong,
                    domain,
                    task_profile,
                )
                .map_err(|error| artifact_rpc_error(&error))
        }
        "alr.dynamic.noul" => {
            let text = args
                .get("state")
                .or_else(|| args.get("text"))
                .and_then(|value| value.as_str())
                .ok_or_else(|| RpcError::invalid_params("`state` is required"))?;
            let proposition = args
                .get("proposition")
                .and_then(|value| value.as_str())
                .ok_or_else(|| RpcError::invalid_params("`proposition` is required"))?;
            check_text("state", text)?;
            state
                .input_limits
                .check_proposition(proposition)
                .map_err(|error| RpcError::invalid_params(error.to_string()))?;
            let strong = args
                .get("consistency")
                .and_then(|value| value.as_str())
                .is_some_and(|value| value.eq_ignore_ascii_case("strong"));
            let domain = args.get("domain").and_then(|v| v.as_str());
            let task_profile = args.get("task_profile").and_then(|v| v.as_str());
            let question = alr_models::jev_playground::JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: args
                    .get("instructions")
                    .and_then(|value| value.as_str())
                    .map(str::to_string),
                proposition: Some(proposition.to_string()),
                criteria: args.get("criteria").cloned(),
                threshold: None,
            };
            state
                .evaluate_dynamic_noul_scoped(text, &question, strong, domain, task_profile)
                .map_err(|error| artifact_rpc_error(&error))
        }
        "alr.dynamic.score" => {
            let text = args
                .get("state")
                .or_else(|| args.get("text"))
                .and_then(|value| value.as_str())
                .unwrap_or("");
            let premise = args.get("premise").and_then(|v| v.as_str());
            let hypothesis = args.get("hypothesis").and_then(|v| v.as_str());
            let task_profile = args.get("task_profile").and_then(|v| v.as_str());
            if task_profile != Some("sts_pair")
                && args
                    .get("state")
                    .or_else(|| args.get("text"))
                    .and_then(|v| v.as_str())
                    .is_none()
            {
                return Err(RpcError::invalid_params("`state` is required"));
            }
            let criteria = args
                .get("criteria")
                .ok_or_else(|| RpcError::invalid_params("`criteria` is required"))?;
            if !text.is_empty() {
                check_text("state", text)?;
            }
            if let Some(p) = premise {
                check_text("premise", p)?;
            }
            if let Some(h) = hypothesis {
                check_text("hypothesis", h)?;
            }
            state
                .input_limits
                .check_rubric(criteria)
                .map_err(|error| RpcError::invalid_params(error.to_string()))?;
            let strong = args
                .get("consistency")
                .and_then(|value| value.as_str())
                .is_some_and(|value| value.eq_ignore_ascii_case("strong"));
            let domain = args.get("domain").and_then(|v| v.as_str());
            let sts_pair = match (premise, hypothesis) {
                (Some(p), Some(h)) => Some((p, h)),
                (Some(_), None) | (None, Some(_)) => {
                    return Err(RpcError::invalid_params(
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
            state
                .evaluate_dynamic_score_scoped(
                    effective_text,
                    criteria,
                    strong,
                    domain,
                    task_profile,
                    sts_pair,
                )
                .map_err(|error| artifact_rpc_error(&error))
        }
        // Feedback inserts training labels, so it stays on the REST surface where
        // the `learn` permission and independent validator are enforced. MCP
        // exposes observation and read-only status only.
        "alr.knowledge.catalog" => Ok(state.catalog.snapshot()),
        "alr.knowledge.status" => {
            // Read-only, and already authenticated above: when a key is configured
            // a caller cannot reach this arm without it.
            let _ = actor;
            let domain = args.get("domain").and_then(|v| v.as_str());
            state
                .knowledge
                .status(domain)
                .map_err(|e| RpcError::internal(e.to_string()))
        }
        "alr.learning.semantic.status" => {
            let _ = actor;
            Ok(state.learning.semantic_status())
        }
        "alr.learning.semantic.observe" => {
            if !principal.has(crate::Permission::Learn) {
                return Err(RpcError::forbidden(name, crate::Permission::Learn));
            }
            let text = args
                .get("text")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::invalid_params("`text` is required"))?;
            check_text("text", text)?;
            let domain = args.get("domain").and_then(|v| v.as_str());
            let label = args.get("label").and_then(|v| v.as_str());
            let wrong_label = args.get("wrong_label").and_then(|v| v.as_str());
            let source = args.get("supervision_source").and_then(|v| v.as_str());
            let part = match args.get("partition").and_then(|v| v.as_str()) {
                Some("train") => Some(alr_models::learning::Partition::Train),
                Some("validation") => Some(alr_models::learning::Partition::Validation),
                Some(other) => {
                    return Err(RpcError::invalid_params(format!(
                        "unsupported partition `{other}`"
                    )));
                }
                None => None,
            };
            let persist_preview = args
                .get("persist_preview")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            state
                .learning
                .semantic_observe(
                    domain,
                    text,
                    label,
                    wrong_label,
                    source,
                    principal,
                    part,
                    persist_preview,
                )
                .map_err(|e| learning_rpc_error(&e))
        }
        "alr.learning.semantic.compile" => {
            if !principal.has(crate::Permission::Propose) {
                return Err(RpcError::forbidden(name, crate::Permission::Propose));
            }
            let domain = args.get("domain").and_then(|v| v.as_str());
            let mech = match args.get("mechanism").and_then(|v| v.as_str()) {
                Some("frozen_zero_shot") => {
                    Some(alr_models::continual_semantic::ContinualMechanism::FrozenZeroShot)
                }
                Some("centroid_ema") => {
                    Some(alr_models::continual_semantic::ContinualMechanism::CentroidEma)
                }
                Some("multi_prototype") => {
                    Some(alr_models::continual_semantic::ContinualMechanism::MultiPrototype)
                }
                Some("multi_prototype_hard_neg") => {
                    Some(alr_models::continual_semantic::ContinualMechanism::MultiPrototypeHardNeg)
                }
                Some(other) => {
                    return Err(RpcError::invalid_params(format!(
                        "unsupported mechanism `{other}`"
                    )));
                }
                None => None,
            };
            state
                .learning
                .semantic_compile(domain, actor, mech)
                .map_err(|e| learning_rpc_error(&e))
        }
        "alr.learning.semantic.validate" => {
            if !principal.has(crate::Permission::Validate) {
                return Err(RpcError::forbidden(name, crate::Permission::Validate));
            }
            let domain = args.get("domain").and_then(|v| v.as_str());
            let adapter_id = args
                .get("adapter_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::invalid_params("`adapter_id` is required"))?;
            let dataset_id = args.get("dataset_id").and_then(|v| v.as_str());
            let task_profile = args.get("task_profile").and_then(|v| v.as_str());
            let candidates: Vec<(String, String)> = match args.get("criteria") {
                Some(c) => alr_models::dynamic_choice::candidates_from_criteria(c)
                    .map_err(|e| RpcError::invalid_params(e.to_string()))?
                    .into_iter()
                    .map(|c| (c.label, c.description))
                    .collect(),
                None => Vec::new(),
            };
            let heldout_ood: Vec<String> = args
                .get("heldout_ood")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let parse_opt_f64 = |field: &str| -> Result<Option<f64>, RpcError> {
                let Some(v) = args.get(field) else {
                    return Ok(None);
                };
                if v.is_null() {
                    return Ok(None);
                }
                let num = v.as_f64().ok_or_else(|| {
                    RpcError::invalid_params(format!("`{field}` must be a finite number"))
                })?;
                if !num.is_finite() {
                    return Err(RpcError::invalid_params(format!(
                        "`{field}` must be finite"
                    )));
                }
                Ok(Some(num))
            };
            let min_acc = parse_opt_f64("min_accuracy")?;
            let max_far = parse_opt_f64("max_ood_far")?;
            state
                .learning
                .semantic_validate(
                    domain,
                    adapter_id,
                    actor,
                    dataset_id,
                    task_profile,
                    &candidates,
                    &heldout_ood,
                    min_acc,
                    max_far,
                )
                .map_err(|e| learning_rpc_error(&e))
        }
        "alr.learning.semantic.promote" => {
            if !principal.has(crate::Permission::Promote) {
                return Err(RpcError::forbidden(name, crate::Permission::Promote));
            }
            let domain = args.get("domain").and_then(|v| v.as_str());
            let adapter_id = args
                .get("adapter_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::invalid_params("`adapter_id` is required"))?;
            state
                .learning
                .semantic_promote(domain, adapter_id, actor)
                .map_err(|e| learning_rpc_error(&e))
        }
        "alr.learning.semantic.rollback" => {
            if !principal.has(crate::Permission::Admin) {
                return Err(RpcError::forbidden(name, crate::Permission::Admin));
            }
            let domain = args.get("domain").and_then(|v| v.as_str());
            state
                .learning
                .semantic_rollback(domain, actor)
                .map_err(|e| learning_rpc_error(&e))
        }
        "alr.learning.semantic.revoke" => {
            if !principal.has(crate::Permission::Revoke) {
                return Err(RpcError::forbidden(name, crate::Permission::Revoke));
            }
            let domain = args.get("domain").and_then(|v| v.as_str());
            let reason = args
                .get("reason")
                .and_then(|v| v.as_str())
                .ok_or_else(|| RpcError::invalid_params("`reason` is required"))?;
            state
                .learning
                .semantic_revoke(domain, actor, reason)
                .map_err(|e| learning_rpc_error(&e))
        }
        other => Err(RpcError::method_not_found(other)),
    }
}

fn tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "alr.decisions.evaluate",
            "description": "Evaluates a single or multi-question (1..=100) evidence-grounded ALR Decisions batch over Choice, Noul (4-state), and Score (2..=10) primitives strictly on CPU.",
            "inputSchema": {
                "type": "object",
                "required": ["questions"],
                "properties": {
                    "decision_prompt": { "type": "string" },
                    "subject": { "type": "object" },
                    "evidence": { "type": "array" },
                    "questions": { "type": ["object", "array"] },
                    "profile": { "type": "string", "enum": ["fast", "balanced", "deep_local"] },
                    "risk_class": { "type": "string" },
                    "consistency": { "type": "string", "enum": ["default", "strong"] },
                    "compatibility": { "type": "string", "enum": ["alr", "exa_decisions"] }
                }
            }
        }),
        json!({
            "name": "alr.decide",
            "description": "Evaluates structured Choice/Noul/Score decisions through the canonical UnifiedDecisionService and CalibrationRuntime.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "request": { "type": "object" },
                    "risk_class": { "type": "string" },
                    "engine_version": { "type": "string" },
                    "calibration_dir": { "type": "string" }
                },
                "required": ["request"]
            }
        }),
        json!({
            "name": "alr.skills.decide",
            "description": "Classifies text against the active learned skill bank of one domain. Advisory only: never authorizes an external action.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "domain": { "type": "string" },
                    "min_margin": { "type": "number" },
                    "risk_class": { "type": "string" }
                },
                "required": ["text"]
            }
        }),
        json!({
            "name": "alr.artifact.decide",
            "description": "Decides with the active unified ALRKA1 knowledge artifact, including its embedded open-world rejection head. Advisory only: never authorizes an external action.",
            "inputSchema": {
                "type": "object",
                "properties": { "text": { "type": "string" } },
                "required": ["text"]
            }
        }),
        json!({
            "name": "alr.cascade.decide",
            "description": "Runs the adaptive cascade (verified cache, structural guard, sparse knowledge, compact verifier, optional encoder) and reports which tier resolved the input. Advisory only: never authorizes an external action.",
            "inputSchema": {
                "type": "object",
                "properties": { "text": { "type": "string" } },
                "required": ["text"]
            }
        }),
        json!({
            "name": "alr.teacher.status",
            "description": "Teacher identity, capabilities, budgets and scoped reliability. Teacher replies never authorize actions.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "alr.learning.status",
            "description": "Governed learning lifecycle status: observations by state, candidates, generation and budgets.",
            "inputSchema": { "type": "object", "properties": {} },
        }),
        json!({
            "name": "alr.dynamic.choice",
            "description": "Choose among caller-supplied candidate descriptions, including labels never seen in training. Abstains when no candidate fits.",
            "inputSchema": {
                "type": "object",
                "required": ["state", "criteria"],
                "properties": {
                    "state": { "type": "string" },
                    "criteria": { "type": "object" }
                }
            }
        }),
        json!({
            "name": "alr.dynamic.noul",
            "description": "Evaluate a previously unseen proposition against the state, returning TRUE, FALSE, UNKNOWN or CONFLICTING_EVIDENCE.",
            "inputSchema": {
                "type": "object",
                "required": ["state", "proposition"],
                "properties": {
                    "state": { "type": "string" },
                    "proposition": { "type": "string" },
                    "criteria": { "type": "object" },
                    "consistency": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "alr.dynamic.score",
            "description": "Score an input against an ordinal rubric supplied at request time, with an explicit interval and abstention.",
            "inputSchema": {
                "type": "object",
                "required": ["state", "criteria"],
                "properties": {
                    "state": { "type": "string" },
                    "criteria": { "type": ["array", "object"] }
                }
            }
        }),
        json!({
            "name": "alr.learning.observe",
            "description": "Record an uncertain request as a learning observation and, when authorized, consult the teacher. The reply is quarantined candidate data.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "text": { "type": "string" },
                    "domain": { "type": "string" },
                    "local_confidence": { "type": "number" }
                },
                "required": ["text"]
            },
        }),
        json!({
            "name": "alr.cascade.status",
            "description": "Reports tier counts, abstentions, cache entries and encoder avoidance for the current process.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "alr.artifacts.status",
            "description": "Reports the artifact registry, the active artifact and its declared capabilities.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "alr.artifacts.capabilities.status",
            "description": "Reports per-capability governance state (supported, evaluated, approved, authorized) for Choice, Noul and Score.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "domain": { "type": "string" },
                    "task_profile": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "alr.artifacts.capabilities.validate",
            "description": "Validates one capability of an imported artifact against a trusted held-out evaluation dataset.",
            "inputSchema": {
                "type": "object",
                "required": ["artifact_sha256", "tenant", "domain", "capability", "dataset_id", "split", "evaluator_id", "evaluator_revision"],
                "properties": {
                    "artifact_sha256": { "type": "string" },
                    "tenant": { "type": "string" },
                    "domain": { "type": "string" },
                    "capability": { "type": "string" },
                    "task_profile": { "type": "string" },
                    "dataset_id": { "type": "string" },
                    "split": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "alr.artifacts.capabilities.approve",
            "description": "Explicitly approves a validated capability for one (domain, task_profile) scope on the active artifact.",
            "inputSchema": {
                "type": "object",
                "required": ["capability", "domain"],
                "properties": {
                    "artifact_id": { "type": "string" },
                    "artifact_sha256": { "type": "string" },
                    "capability": { "type": "string" },
                    "domain": { "type": "string" },
                    "task_profile": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "alr.artifacts.capabilities.revoke",
            "description": "Revokes a single capability scope cleanly across REST and MCP without disabling unrelated capabilities.",
            "inputSchema": {
                "type": "object",
                "required": ["capability", "reason"],
                "properties": {
                    "capability": { "type": "string" },
                    "domain": { "type": "string" },
                    "task_profile": { "type": "string" },
                    "reason": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "alr.knowledge.catalog",
            "description": "One coherent read-only view of active validated knowledge with capability-aware dispatch order.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "alr.knowledge.status",
            "description": "Reports the governed knowledge state: active skills, index generation, segments, calibration status and cache.",
            "inputSchema": {
                "type": "object",
                "properties": { "domain": { "type": "string" } }
            }
        }),
        json!({
            "name": "alr.learning.semantic.status",
            "description": "Reports persistent CPU-only continual semantic learning state (active domains, encoder digests, quarantined conflicts, budgets).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "alr.learning.semantic.observe",
            "description": "Ingests a verified or teacher-supervised observation for continual semantic adaptation (`Train`/`Validation` split, conflict quarantine).",
            "inputSchema": {
                "type": "object",
                "required": ["text"],
                "properties": {
                    "domain": { "type": "string" },
                    "text": { "type": "string" },
                    "label": { "type": "string" },
                    "wrong_label": { "type": "string" },
                    "partition": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "alr.learning.semantic.compile",
            "description": "Compiles non-quarantined Train semantic observations into a shadow adapter bound to `(tenant, domain, encoder_digest)`.",
            "inputSchema": {
                "type": "object",
                "properties": { "domain": { "type": "string" }, "mechanism": { "type": "string" } }
            }
        }),
        json!({
            "name": "alr.learning.semantic.validate",
            "description": "Independently validates a shadow continual semantic adapter against an independently trusted held-out dataset and capability policy (validator != proposer).",
            "inputSchema": {
                "type": "object",
                "required": ["adapter_id"],
                "properties": {
                    "domain": { "type": "string" },
                    "adapter_id": { "type": "string" },
                    "dataset_id": { "type": "string" },
                    "task_profile": { "type": "string" },
                    "criteria": { "type": "object" },
                    "heldout_ood": { "type": "array", "items": { "type": "string" } },
                    "min_accuracy": { "type": "number" },
                    "max_ood_far": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "alr.learning.semantic.promote",
            "description": "Promotes a Validated continual semantic adapter to Active for dynamic Choice inference.",
            "inputSchema": {
                "type": "object",
                "required": ["adapter_id"],
                "properties": { "domain": { "type": "string" }, "adapter_id": { "type": "string" } }
            }
        }),
        json!({
            "name": "alr.learning.semantic.rollback",
            "description": "Atomically rolls back the active continual semantic adapter for a domain.",
            "inputSchema": { "type": "object", "properties": { "domain": { "type": "string" } } }
        }),
        json!({
            "name": "alr.learning.semantic.revoke",
            "description": "Revokes and blacklists the active continual semantic adapter digest for a domain.",
            "inputSchema": {
                "type": "object",
                "required": ["reason"],
                "properties": { "domain": { "type": "string" }, "reason": { "type": "string" } }
            }
        }),
    ]
}
