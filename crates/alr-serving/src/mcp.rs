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
    Json,
};
use serde_json::{json, Value};
use std::sync::Arc;

const JSONRPC_VERSION: &str = "2.0";
const PROTOCOL_VERSION: &str = "2024-11-05";

pub async fn rpc_endpoint(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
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

    let outcome = dispatch(&state, &principal, &method, &params);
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
                .evaluate_dynamic_choice(text, &question, &options, strong)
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
            let question = alr_models::jev_playground::JevQuestionInput {
                r#type: "noul".to_string(),
                instructions: None,
                proposition: Some(proposition.to_string()),
                criteria: args.get("criteria").cloned(),
                threshold: None,
            };
            let detailed = state.decision.dynamic_noul_detailed(text, &question);
            let assessment = detailed.assessment;
            Ok(serde_json::json!({
                "decision_state": assessment.decision_state(),
                "p_true": assessment.p_true,
                "evidence_state": assessment.evidence_state,
                "strategy": assessment.strategy,
                "affirmative": assessment.affirmative,
                "negative": assessment.negative,
                "evidence": detailed.evidence,
                "action_authorized": false,
            }))
        }
        "alr.dynamic.score" => {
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
                .check_rubric(criteria)
                .map_err(|error| RpcError::invalid_params(error.to_string()))?;
            let question = alr_models::jev_playground::JevQuestionInput {
                r#type: "score".to_string(),
                instructions: None,
                proposition: None,
                criteria: Some(criteria.clone()),
                threshold: None,
            };
            let outcome = state
                .decision
                .dynamic_score(text, &question)
                .map_err(|error| RpcError::invalid_params(error.to_string()))?;
            serde_json::to_value(outcome).map_err(|error| RpcError::internal(error.to_string()))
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
        other => Err(RpcError::method_not_found(other)),
    }
}

fn tool_definitions() -> Vec<Value> {
    vec![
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
                    "criteria": { "type": "object" }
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
    ]
}
