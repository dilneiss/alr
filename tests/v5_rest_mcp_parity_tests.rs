//! V5 REST, MCP, and CLI Calibration Parity Integration Tests (§15).
//!
//! Spins up live HTTP servers for both REST (`JevPlaygroundServer` `/v1/systemone`)
//! and MCP (`McpServer` `/mcp` JSON-RPC `tools/call` `alr.decide`), verifying:
//! - `tools/list` exposes `alr.decide`
//! - Identical `answers`, `calibration.version`, `calibration.status`, `decision_confidence`,
//!   `calibrated_probability`, `decision_status`, and `action_authorized == false`
//!   between REST and MCP
//! - Rejected/corrupt calibration artifacts degrade cleanly to `calibration_status == "rejected"`
//! - `action_authorized` remains strictly `false` across financial/irreversible risks.

use alr_agent::systemone::{
    SystemOneEngine, SystemOneQuestionDef, SystemOneQuestionType, SystemOneRequest,
};
use alr_agent::{AgentLoop, SupportDatabase};
use alr_cli::playground_server::JevPlaygroundServer;
use alr_connectors::{ApprovalGateway, EventStore, TaskQueue};
use alr_llm::MockLlmTeacher;
use alr_mcp::{McpContext, McpServer};
use alr_memory::SqliteMemoryStore;
use alr_models::decision_runtime::{
    CalibrationRuntime, DecisionBudgetProfile, RiskClass, UnifiedDecisionService,
};
use alr_models::ModelRegistry;
use alr_transfer::{CapabilityRegistry, SkillTransferEngine};
use alr_world::{Alr3DLab, LabScenario};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

fn temp_dir(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "alr-v5-parity-{name}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn sample_payload() -> Value {
    json!({
        "state": "Meu pagamento com cartao foi cobrado duas vezes na fatura urgente.",
        "questions": {
            "intent": {
                "type": "choice",
                "instructions": "Classifique o motivo do chamado",
                "criteria": {
                    "cobranca_duplicada": "cobranca duplicada duas vezes na fatura",
                    "cancelar_transferencia": "cancelar transferencia bancaria pendente",
                    "cartao_nao_chegou": "cartao fisico nao entregue atraso"
                }
            },
            "is_urgent": {
                "type": "noul",
                "instructions": "Cliente expressa urgencia na mensagem?",
                "proposition": "Mensagem contem solicitacao urgente"
            },
            "severity": {
                "type": "score",
                "instructions": "Avalie severidade do problema",
                "criteria": [
                    "Duvida simples sem prejuizo financeiro",
                    "Incomodo moderado com contorno",
                    "Cobranca duplicada urgente na fatura"
                ]
            }
        }
    })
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
async fn rest_and_mcp_produce_identical_decision_and_calibration_envelopes() {
    let dir = temp_dir("rest-mcp");
    // Hermetic: the transport-parity fixture must not inherit developer credentials.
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

    let client = reqwest::Client::new();
    let payload = sample_payload();

    // 1. Verify MCP tools/list advertises `alr.decide`.
    let tools_resp: Value = client
        .post(format!("http://{mcp_addr}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {}
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let tools = tools_resp["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "alr.decide"));

    // 2. Call REST /v1/systemone and MCP alr.decide with identical request.
    let rest_json: Value = client
        .post(format!("http://{rest_addr}/v1/systemone"))
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let mcp_rpc: Value = client
        .post(format!("http://{mcp_addr}/mcp"))
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "alr.decide",
                "arguments": {
                    "request": payload,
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
    let mcp_json = &mcp_rpc["result"];

    assert_eq!(rest_json["model"], mcp_json["model"]);
    let rest_resp: alr_agent::systemone::SystemOneResponse =
        serde_json::from_value(rest_json.clone()).unwrap();
    let mcp_resp: alr_agent::systemone::SystemOneResponse =
        serde_json::from_value(mcp_json.clone()).unwrap();
    assert_eq!(rest_resp.answers.len(), mcp_resp.answers.len());
    for qid in ["intent", "is_urgent", "severity"] {
        let ra = &rest_resp.answers[qid];
        let ma = &mcp_resp.answers[qid];
        assert_eq!(
            std::mem::discriminant(ra),
            std::mem::discriminant(ma),
            "answer variant mismatch for {qid}"
        );
        let r_ser = serde_json::to_value(ra).unwrap();
        let m_ser = serde_json::to_value(ma).unwrap();
        assert_eq!(r_ser["type"], m_ser["type"]);
        assert_eq!(r_ser["choice"], m_ser["choice"]);
        assert!(
            (r_ser["confidence"].as_f64().unwrap() - m_ser["confidence"].as_f64().unwrap()).abs()
                < 1e-5
        );
    }
    assert_eq!(
        !rest_json["calibration"].is_null(),
        !mcp_json["calibration"].is_null(),
        "REST and MCP must agree on calibration availability"
    );
    if !rest_json["calibration"].is_null() {
        assert_eq!(
            rest_json["calibration"]["version"],
            mcp_json["calibration"]["version"]
        );
        assert_eq!(
            rest_json["calibration"]["status"],
            mcp_json["calibration"]["status"]
        );
        assert_eq!(
            rest_json["calibration"]["artifacts"],
            mcp_json["calibration"]["artifacts"]
        );
        for qid in ["intent", "is_urgent", "severity"] {
            let re = &rest_json["calibration"]["answers"][qid];
            let me = &mcp_json["calibration"]["answers"][qid];
            assert_eq!(re["calibration_status"], me["calibration_status"]);
            assert_eq!(re["decision_status"], me["decision_status"]);
            assert_eq!(re["decision_confidence"], me["decision_confidence"]);
            assert_eq!(re["calibrated_probability"], me["calibrated_probability"]);
            assert_eq!(re["action_authorized"], json!(false));
            assert_eq!(me["action_authorized"], json!(false));
        }
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn tampered_calibration_artifact_degrades_to_rejected_and_high_risk_requires_approval() {
    let dir = temp_dir("tamper");
    let src_cal = Path::new("models/calibration");
    if src_cal.join("manifest.json").is_file() {
        // Copy real calibration dir and tamper choice-v1.json SHA-256.
        for entry in std::fs::read_dir(src_cal).unwrap() {
            let entry = entry.unwrap();
            if entry.path().is_file() {
                std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
            }
        }
        std::fs::write(dir.join("choice-v1.json"), b"{\"tampered\":true}").unwrap();

        let rt = CalibrationRuntime::load(&dir, "alr-semantic-v4").unwrap();
        let svc = UnifiedDecisionService::with_calibration("alr-semantic-v4", Some(rt))
            .with_profile(DecisionBudgetProfile::Balanced);

        let mut criteria = serde_json::Map::new();
        criteria.insert("refund".into(), json!("refund request"));
        criteria.insert("cancel".into(), json!("cancel transfer"));
        let mut questions = HashMap::new();
        questions.insert(
            "intent".into(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Choice,
                instructions: json!("Pick intent"),
                criteria: Some(Value::Object(criteria)),
            },
        );
        let req = SystemOneRequest {
            state: json!("refund request"),
            questions,
            temperature: 1.0,
        };
        let resp = SystemOneEngine::new()
            .ask_with_service(&req, &svc, RiskClass::Financial)
            .unwrap();
        let cal = resp.calibration.unwrap();
        let env = &cal.answers["intent"];
        assert_eq!(env.calibration_status, "rejected");
        assert!(env.calibrated_probability.is_none());
        assert!(!env.action_authorized);
        assert!(env.authorization_required.contains("approval"));
    }

    let _ = std::fs::remove_dir_all(&dir);
}
