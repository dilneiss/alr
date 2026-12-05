//! V7 Cross-Transport Canonical Parity, Versioned Cache, and Budget Controller Tests (§5, §12, §22).
//!
//! Verifies that REST `/v1/systemone`, REST `/api/v1/decisions`, MCP `alr.decide`,
//! direct `JevTypedJudgeEngine`, and `SystemOneEngine` execute the single canonical
//! engine with identical outputs, enforce epoch-safe cache invalidation, and bound execution.

use alr_agent::systemone::{SystemOneAnswer, SystemOneEngine, SystemOneRequest};
use alr_agent::{AgentLoop, SupportDatabase};
use alr_cli::playground_server::JevPlaygroundServer;
use alr_connectors::{ApprovalGateway, EventStore, TaskQueue};
use alr_llm::MockLlmTeacher;
use alr_mcp::server::{McpContext, McpServer};
use alr_memory::SqliteMemoryStore;
use alr_models::decision_runtime::{
    DecisionBudgetProfile, ExecutionBudget, ExecutionBudgetController, RiskClass,
    UnifiedDecisionService,
};
use alr_models::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevDecisionResponse, JevQuestionInput, JevState,
    JevTypedJudgeEngine,
};
use alr_models::ModelRegistry;
use alr_transfer::{CapabilityRegistry, SkillTransferEngine};
use alr_world::{Alr3DLab, LabScenario};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let p = std::env::temp_dir().join(format!(
        "alr-v7-parity-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn make_mcp_ctx() -> McpContext {
    let store = SqliteMemoryStore::open(":memory:").unwrap();
    let mock_llm = Arc::new(MockLlmTeacher::new());
    let agent = Arc::new(Mutex::new(AgentLoop::new(
        store.clone(),
        mock_llm,
        0.80,
        0.50,
    )));
    McpContext {
        store,
        agent,
        support_db: SupportDatabase::new(),
        approval_gateway: ApprovalGateway::new(),
        task_queue: TaskQueue::new(),
        event_store: EventStore::new(),
        model_registry: ModelRegistry::new(),
        lab: Arc::new(RwLock::new(Alr3DLab::new(LabScenario::TargetAcquisition))),
        capability_registry: Arc::new(CapabilityRegistry::new()),
        transfer_engine: Arc::new(SkillTransferEngine::new()),
    }
}

#[tokio::test]
async fn canonical_engine_matches_across_rest_decisions_systemone_mcp_and_direct_calls() {
    let dir = temp_dir("all-transports");
    // Hermetic: canonical-engine parity is measured without developer credentials.
    std::env::remove_var("ALR_PLAYGROUND_PASSWORD");
    std::env::remove_var("ALR_API_KEY");
    let srv = JevPlaygroundServer::with_data_dir(0, &dir);
    let rest_app = srv.create_router();
    let rest_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let rest_addr = rest_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(rest_listener, rest_app).await;
    });

    let mcp_app = McpServer::create_router(make_mcp_ctx());
    let mcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mcp_addr = mcp_listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(mcp_listener, mcp_app).await;
    });

    let sys1_payload = json!({
        "state": "Please do not block my card, instead check my statement because a duplicate refund charge failed yesterday",
        "questions": {
            "route": {
                "type": "choice",
                "instructions": "Select the target support action",
                "criteria": {
                    "block_card": "block or freeze card immediately",
                    "statement_check": "check statement balance or recent charge",
                    "refund": "process duplicate refund request"
                }
            },
            "conflicting_action": {
                "type": "noul",
                "instructions": "Should we cancel and keep the account active at the same time?"
            },
            "severity": {
                "type": "score",
                "instructions": "Severity level",
                "criteria": [
                    "minor inquiry",
                    "billing verification",
                    "duplicate failed refund charge urgent"
                ]
            }
        },
        "temperature": 1.0
    });

    let client = reqwest::Client::new();

    // 1. REST /v1/systemone
    let rest_sys1: Value = client
        .post(format!("http://{rest_addr}/v1/systemone"))
        .json(&sys1_payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    // 2. REST /api/v1/decisions (uses JevDecisionRequest with Typed Judge engine)
    let mut jev_questions = HashMap::new();
    jev_questions.insert(
        "route".to_string(),
        JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some("Select the target support action".to_string()),
            proposition: None,
            criteria: Some(sys1_payload["questions"]["route"]["criteria"].clone()),
            threshold: None,
        },
    );
    jev_questions.insert(
        "conflicting_action".to_string(),
        JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: Some(
                "Should we cancel and keep the account active at the same time?".to_string(),
            ),
            proposition: None,
            criteria: None,
            threshold: None,
        },
    );
    jev_questions.insert(
        "severity".to_string(),
        JevQuestionInput {
            r#type: "score".to_string(),
            instructions: Some("Severity level".to_string()),
            proposition: None,
            criteria: Some(sys1_payload["questions"]["severity"]["criteria"].clone()),
            threshold: None,
        },
    );
    let jev_req = JevDecisionRequest {
        model: "alr-systemone-native-v1".to_string(),
        state: JevState::Texto(sys1_payload["state"].as_str().unwrap().to_string()),
        questions: jev_questions,
    };

    let rest_dec: JevDecisionResponse = client
        .post(format!("http://{rest_addr}/api/v1/decisions"))
        .json(&jev_req)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    // 3. MCP tools/call -> alr.decide
    let mcp_rpc: Value = client
        .post(format!("http://{mcp_addr}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 77,
            "method": "tools/call",
            "params": {
                "name": "alr.decide",
                "arguments": {
                    "request": sys1_payload,
                    "risk_class": "informational"
                }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let mcp_sys1 = &mcp_rpc["result"];

    // 4. Direct engine call (`SystemOneEngine::ask` + `JevTypedJudgeEngine::evaluate`)
    let direct_sys1_req: SystemOneRequest = serde_json::from_value(sys1_payload.clone()).unwrap();
    let direct_sys1 = SystemOneEngine::new().ask(&direct_sys1_req).unwrap();
    let direct_jev = JevTypedJudgeEngine::new().evaluate(&jev_req).unwrap();

    // Verify exact parity across all four entrypoints:
    assert_eq!(rest_sys1["answers"]["route"]["choice"], "statement_check");
    assert_eq!(mcp_sys1["answers"]["route"]["choice"], "statement_check");
    if let SystemOneAnswer::Choice(c) = &direct_sys1.answers["route"] {
        assert_eq!(c.choice, "statement_check");
    } else {
        panic!("expected Choice answer from SystemOneEngine");
    }
    match (&rest_dec.answers["route"], &direct_jev.answers["route"]) {
        (
            JevAnswerOutput::Choice { choice: c1, .. },
            JevAnswerOutput::Choice { choice: c2, .. },
        ) => {
            assert_eq!(c1, "statement_check");
            assert_eq!(c2, "statement_check");
        }
        _ => panic!("expected Choice outputs from JEV endpoints"),
    }

    // Score & Noul parity across REST /api/v1/decisions, /v1/systemone, MCP, and direct calls
    let s_sys1 = rest_sys1["answers"]["severity"]["score"].as_f64().unwrap();
    let s_mcp = mcp_sys1["answers"]["severity"]["score"].as_f64().unwrap();
    let s_dec = match rest_dec.answers["severity"] {
        JevAnswerOutput::Score { score, .. } => score as f64,
        _ => panic!("expected score"),
    };
    let s_dir = match direct_jev.answers["severity"] {
        JevAnswerOutput::Score { score, .. } => score as f64,
        _ => panic!("expected score"),
    };
    assert!((s_sys1 - s_mcp).abs() < 1e-4);
    assert!((s_dec - s_dir).abs() < 1e-4);
    assert!((s_sys1 - s_dec).abs() < 0.02);

    let n_sys1 = rest_sys1["answers"]["conflicting_action"]["noul"]
        .as_f64()
        .unwrap();
    let n_mcp = mcp_sys1["answers"]["conflicting_action"]["noul"]
        .as_f64()
        .unwrap();
    assert!((n_sys1 - n_mcp).abs() < 1e-4);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn versioned_cache_invalidates_across_all_epochs_and_budget_controller_bounds_execution() {
    let mut svc = UnifiedDecisionService::from_env("alr-v7-canonical")
        .with_tenant("tenant_alpha")
        .with_profile(DecisionBudgetProfile::HighAssurance);

    let probs = BTreeMap::from([("refund".to_string(), 0.91), ("cancel".to_string(), 0.09)]);
    let key = "refund|Check duplicate refund charge";

    let (_, hit0) = svc.get_or_compute_envelope(RiskClass::Financial, key, || {
        svc.envelope(
            "choice",
            0.91,
            &probs,
            "refund",
            "test",
            RiskClass::Financial,
            json!({}),
        )
    });
    assert!(!hit0);

    let (_, hit1) = svc.get_or_compute_envelope(RiskClass::Financial, key, || {
        panic!("expected cache hit in same epoch");
    });
    assert!(hit1);

    // Every epoch mutation must invalidate safely without serving stale entries:
    svc.bump_skill_bank_revision();
    let (_, hit_after_bank) = svc.get_or_compute_envelope(RiskClass::Financial, key, || {
        svc.envelope(
            "choice",
            0.91,
            &probs,
            "refund",
            "test",
            RiskClass::Financial,
            json!({}),
        )
    });
    assert!(!hit_after_bank, "skill bank revision must invalidate cache");

    svc.record_revocation("skill_refund_v1");
    let (_, hit_after_revoke) = svc.get_or_compute_envelope(RiskClass::Financial, key, || {
        svc.envelope(
            "choice",
            0.91,
            &probs,
            "refund",
            "test",
            RiskClass::Financial,
            json!({}),
        )
    });
    assert!(!hit_after_revoke, "revocation must invalidate cache");

    svc.bump_drift_generation();
    let (_, hit_after_drift) = svc.get_or_compute_envelope(RiskClass::Financial, key, || {
        svc.envelope(
            "choice",
            0.91,
            &probs,
            "refund",
            "test",
            RiskClass::Financial,
            json!({}),
        )
    });
    assert!(
        !hit_after_drift,
        "drift generation bump must invalidate cache"
    );

    // Cooperative cancellation and hard budget enforcement:
    let budget = ExecutionBudget::for_profile(DecisionBudgetProfile::Minimal);
    let ctrl = ExecutionBudgetController::new(budget);
    assert!(
        ctrl.try_consume_semantic().is_err(),
        "Minimal budget blocks semantic encoder"
    );
    assert!(
        ctrl.try_consume_teacher().is_err(),
        "Minimal budget blocks teacher calls"
    );
    assert!(ctrl.try_enter_depth().is_ok());
    assert!(
        ctrl.try_enter_depth().is_err(),
        "Minimal budget caps depth=1"
    );
    assert!(
        ctrl.check_execution_allowed(512 * 1024 * 1024).is_err(),
        "Memory limit triggers error"
    );

    ctrl.cancel();
    let cancel_err = ctrl.check_execution_allowed(1024).unwrap_err();
    assert_eq!(cancel_err.limit_name, "cancelled");
}
