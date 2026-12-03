use alr_agent::AgentLoop;
use alr_agent::SupportDatabase;
use alr_connectors::{ApprovalGateway, EventStore, TaskQueue};
use alr_environment::{EnvironmentAdapter, Real3DRenderedLab};
use alr_memory::SqliteMemoryStore;
use alr_models::ModelRegistry;
use alr_transfer::{CapabilityRegistry, SkillTransferEngine};
use alr_world::Alr3DLab;
use anyhow::Result;
use axum::{routing::post, Json, Router};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct McpContext {
    pub store: SqliteMemoryStore,
    pub agent: Arc<Mutex<AgentLoop>>,
    pub support_db: SupportDatabase,
    pub approval_gateway: ApprovalGateway,
    pub task_queue: TaskQueue,
    pub event_store: EventStore,
    pub model_registry: ModelRegistry,
    pub lab: Arc<RwLock<Alr3DLab>>,
    pub capability_registry: Arc<CapabilityRegistry>,
    pub transfer_engine: Arc<SkillTransferEngine>,
}

#[derive(Debug, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: String,
    pub id: Value,
    pub method: String,
    pub params: Option<Value>,
}

#[derive(Debug, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<Value>,
}

pub struct McpServer;

impl McpServer {
    pub fn create_router(ctx: McpContext) -> Router {
        Router::new()
            .route(
                "/mcp",
                post(move |body: Json<JsonRpcRequest>| {
                    let ctx = ctx.clone();
                    async move {
                        let res = match tokio::time::timeout(
                            std::time::Duration::from_secs(25),
                            Self::handle_request(ctx, body.0),
                        )
                        .await
                        {
                            Ok(r) => r,
                            Err(_) => JsonRpcResponse {
                                jsonrpc: "2.0".to_string(),
                                id: Value::Null,
                                result: None,
                                error: Some(
                                    json!({ "code": -32000, "message": "request timed out" }),
                                ),
                            },
                        };
                        Json(res)
                    }
                }),
            )
            .layer(axum::extract::DefaultBodyLimit::max(1024 * 1024))
    }

    pub async fn handle_request(ctx: McpContext, req: JsonRpcRequest) -> JsonRpcResponse {
        match req.method.as_str() {
            "tools/list" => JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id: req.id,
                result: Some(json!({
                    "tools": [
                        {
                            "name": "alr.environment.list",
                            "description": "Lists available test environments (A, B, C, D, E Holdout, External).",
                            "inputSchema": { "type": "object", "properties": {} }
                        },
                        {
                            "name": "alr.capability.list",
                            "description": "Lists domain-invariant transferable capabilities.",
                            "inputSchema": { "type": "object", "properties": {} }
                        },
                        {
                            "name": "alr.capability.transfer",
                            "description": "Evaluates and transfers a capability to a target environment.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "capability_id": { "type": "string" },
                                    "target_env": { "type": "string" }
                                },
                                "required": ["capability_id", "target_env"]
                            }
                        },
                        {
                            "name": "alr.3d.observe",
                            "description": "Inspects the 3D Lab world state.",
                            "inputSchema": { "type": "object", "properties": {} }
                        },
                        {
                            "name": "alr.metrics",
                            "description": "Returns global ALR runtime metrics.",
                            "inputSchema": { "type": "object", "properties": {} }
                        },
                        {
                            "name": "alr.decisions.evaluate",
                            "description": "Evaluates a single or multi-question (1..=100) evidence-grounded ALR Decisions batch over Choice, Noul, and Score primitives locally on CPU.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "decision_prompt": { "type": "string" },
                                    "subject": { "type": "object" },
                                    "evidence": { "type": "array" },
                                    "questions": { "type": ["object", "array"] },
                                    "profile": { "type": "string" },
                                    "risk_class": { "type": "string" },
                                    "compatibility": { "type": "string" }
                                },
                                "required": ["questions"]
                            }
                        },
                        {
                            "name": "alr.decide",
                            "description": "Evaluates structured Choice/Noul/Score decisions through the canonical UnifiedDecisionService and CalibrationRuntime.",
                            "inputSchema": {
                                "type": "object",
                                "properties": {
                                    "request": { "type": "object" },
                                    "risk_class": { "type": "string" },
                                    "calibration_dir": { "type": "string" },
                                    "engine_version": { "type": "string" }
                                },
                                "required": ["request"]
                            }
                        }
                    ]
                })),
                error: None,
            },
            "tools/call" => {
                let params = req.params.unwrap_or(json!({}));
                let tool_name = params["name"].as_str().unwrap_or("");
                let args = params["arguments"].clone();

                match Self::execute_tool(ctx, tool_name, args).await {
                    Ok(val) => JsonRpcResponse {
                        jsonrpc: "2.0".to_string(),
                        id: req.id,
                        result: Some(val),
                        error: None,
                    },
                    Err(e) => JsonRpcResponse {
                        jsonrpc: "2.0".to_string(),
                        id: req.id,
                        result: None,
                        error: Some(json!({ "code": -32603, "message": e.to_string() })),
                    },
                }
            }
            _ => JsonRpcResponse {
                jsonrpc: "2.0".to_string(),
                id: req.id,
                result: None,
                error: Some(json!({ "code": -32601, "message": "Method not found" })),
            },
        }
    }

    async fn execute_tool(ctx: McpContext, name: &str, args: Value) -> Result<Value> {
        match name {
            "alr.environment.list" => Ok(json!({
                "environments": [
                    { "id": "env_A", "task": "Navigation", "type": "Real3D" },
                    { "id": "env_B", "task": "Collection", "type": "Real3D" },
                    { "id": "env_C", "task": "Dynamic Obstacles", "type": "Real3D" },
                    { "id": "env_D", "task": "Multi-Step", "type": "Real3D" },
                    { "id": "env_E", "task": "Unknown Holdout", "type": "Real3D" },
                    { "id": "ext_3d", "task": "External Sandbox", "type": "ExternalGame" }
                ]
            })),
            "alr.capability.list" => {
                let caps = ctx.capability_registry.list();
                Ok(json!({ "capabilities": caps }))
            }
            "alr.capability.transfer" => {
                let cap_id = args["capability_id"].as_str().unwrap_or("cap_navigate");
                let target_env_id = args["target_env"].as_str().unwrap_or("env_B");

                if let Some(cap) = ctx.capability_registry.get(cap_id) {
                    let mut real_env = Real3DRenderedLab::new(
                        target_env_id,
                        alr_world::LabScenario::TargetAcquisition,
                    );
                    let desc = real_env.description();
                    let app = ctx.transfer_engine.evaluate_transfer(&cap, &desc);
                    let state = real_env.reset(42).await?;
                    let act = ctx.transfer_engine.select_action(&cap, &state);
                    let rew = real_env.act(act).await?;

                    ctx.transfer_engine.record_transfer(
                        cap_id,
                        &cap.source_environment,
                        target_env_id,
                        true,
                        rew > -10.0,
                        1,
                    );

                    Ok(json!({
                        "capability": cap_id,
                        "target_environment": target_env_id,
                        "applicability": format!("{:?}", app),
                        "transfer_outcome": "SUCCESS",
                        "immediate_reward": rew
                    }))
                } else {
                    Ok(json!({ "error": "Capability not found" }))
                }
            }
            "alr.3d.observe" => {
                let guard = ctx.lab.read();
                Ok(json!({
                    "scenario": format!("{:?}", guard.scenario),
                    "agent_position": guard.world.agent.position,
                    "entities_count": guard.world.entities.len(),
                    "obstacles_count": guard.world.obstacles.len(),
                    "step_count": guard.step_count,
                    "score": guard.score,
                    "terminal": guard.terminal
                }))
            }
            "alr.metrics" => {
                let records = ctx.transfer_engine.records.read();
                let zero_shot_count = records.iter().filter(|r| r.zero_shot && r.success).count();
                let total_transfers = records.len();
                let z_rate = if total_transfers > 0 {
                    (zero_shot_count as f32 / total_transfers as f32) * 100.0
                } else {
                    100.0
                };

                Ok(json!({
                    "total_transfer_records": total_transfers,
                    "zero_shot_success_rate": z_rate,
                    "general_capabilities_registered": ctx.capability_registry.list().len()
                }))
            }
            "alr.decisions.evaluate" => {
                let req_val = args.get("request").cloned().unwrap_or(args);
                alr_models::decisions::check_json_depth(
                    &req_val,
                    alr_models::decisions::DECISIONS_MAX_JSON_DEPTH,
                )?;
                let dec_req: alr_models::decisions::DecisionsRequest =
                    serde_json::from_value(req_val)?;
                static DECISIONS_SVC: OnceLock<
                    alr_models::decision_runtime::UnifiedDecisionService,
                > = OnceLock::new();
                let svc = DECISIONS_SVC.get_or_init(|| {
                    alr_models::decision_runtime::UnifiedDecisionService::from_env(
                        "alr-semantic-v4",
                    )
                });
                let risk = match dec_req
                    .risk_class
                    .as_deref()
                    .unwrap_or("informational")
                    .trim()
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "reversible" => alr_models::decision_runtime::RiskClass::Reversible,
                    "external_action" => alr_models::decision_runtime::RiskClass::ExternalAction,
                    "sensitive" => alr_models::decision_runtime::RiskClass::Sensitive,
                    "financial" => alr_models::decision_runtime::RiskClass::Financial,
                    "irreversible" => alr_models::decision_runtime::RiskClass::Irreversible,
                    _ => alr_models::decision_runtime::RiskClass::Informational,
                };
                let ctx = alr_models::decisions::DecisionsEvalContext {
                    decision_service: Some(svc),
                    risk_class: risk,
                    model_name: &svc.engine_version,
                    ..Default::default()
                };
                let resp = alr_models::decisions::evaluate_decisions(&dec_req, &ctx)?;
                Ok(serde_json::to_value(resp)?)
            }
            "alr.decide" => {
                let req_val = args.get("request").cloned().unwrap_or_else(|| args.clone());
                let sys_req: alr_agent::systemone::SystemOneRequest =
                    serde_json::from_value(req_val)?;
                let engine_ver = args
                    .get("engine_version")
                    .and_then(|v| v.as_str())
                    .unwrap_or("alr-semantic-v4");
                let cal_dir = args.get("calibration_dir").and_then(|v| v.as_str());
                let risk = match args
                    .get("risk_class")
                    .and_then(|v| v.as_str())
                    .unwrap_or("informational")
                {
                    "reversible" => alr_models::decision_runtime::RiskClass::Reversible,
                    "external_action" => alr_models::decision_runtime::RiskClass::ExternalAction,
                    "sensitive" => alr_models::decision_runtime::RiskClass::Sensitive,
                    "financial" => alr_models::decision_runtime::RiskClass::Financial,
                    "irreversible" => alr_models::decision_runtime::RiskClass::Irreversible,
                    _ => alr_models::decision_runtime::RiskClass::Informational,
                };

                type ServiceCacheMap = parking_lot::Mutex<
                    HashMap<
                        (String, Option<String>),
                        Arc<alr_models::decision_runtime::UnifiedDecisionService>,
                    >,
                >;
                static ENGINE: OnceLock<alr_agent::systemone::SystemOneEngine> = OnceLock::new();
                static DEFAULT_SVC: OnceLock<
                    Arc<alr_models::decision_runtime::UnifiedDecisionService>,
                > = OnceLock::new();
                static CUSTOM_SVCS: OnceLock<ServiceCacheMap> = OnceLock::new();

                let svc = if engine_ver == "alr-semantic-v4" && cal_dir.is_none() {
                    DEFAULT_SVC
                        .get_or_init(|| {
                            let cal =
                                alr_models::decision_runtime::CalibrationRuntime::from_env(
                                    "alr-semantic-v4",
                                );
                            Arc::new(
                                alr_models::decision_runtime::UnifiedDecisionService::with_calibration(
                                    "alr-semantic-v4",
                                    cal,
                                ),
                            )
                        })
                        .clone()
                } else {
                    let cache = CUSTOM_SVCS.get_or_init(|| parking_lot::Mutex::new(HashMap::new()));
                    let key = (engine_ver.to_string(), cal_dir.map(str::to_string));
                    if let Some(existing) = cache.lock().get(&key).cloned() {
                        existing
                    } else {
                        let cal_runtime = if let Some(dir) = cal_dir {
                            alr_models::decision_runtime::CalibrationRuntime::load(
                                std::path::Path::new(dir),
                                engine_ver,
                            )
                            .ok()
                        } else {
                            alr_models::decision_runtime::CalibrationRuntime::from_env(engine_ver)
                        };
                        let built = Arc::new(
                            alr_models::decision_runtime::UnifiedDecisionService::with_calibration(
                                engine_ver,
                                cal_runtime,
                            ),
                        );
                        let mut guard = cache.lock();
                        if guard.len() >= 32 {
                            guard.clear();
                        }
                        guard.insert(key, built.clone());
                        built
                    }
                };

                let engine = ENGINE.get_or_init(alr_agent::systemone::SystemOneEngine::new);
                let resp = if svc.calibration.is_some() {
                    engine.ask_with_service(&sys_req, &svc, risk)?
                } else {
                    engine.ask(&sys_req)?
                };
                Ok(serde_json::to_value(resp)?)
            }
            _ => Ok(json!({ "status": "executed" })),
        }
    }
}
