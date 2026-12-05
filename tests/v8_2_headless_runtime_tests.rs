//! V8.2 — headless runtime: transport parity, authentication boundaries,
//! governed knowledge lifecycle, persistence, revocation and limits.
//!
//! These tests start real HTTP servers on ephemeral loopback ports. Nothing is
//! mocked: the same canonical engine answers through the full runtime
//! (`JevPlaygroundServer`, `McpServer`) and through the headless runtime
//! (`alr-serving`).

use alr_agent::systemone::{SystemOneAnswer, SystemOneEngine, SystemOneRequest};
use alr_agent::{AgentLoop, SupportDatabase};
use alr_cli::playground_server::JevPlaygroundServer;
use alr_connectors::{ApprovalGateway, EventStore, TaskQueue};
use alr_llm::MockLlmTeacher;
use alr_mcp::server::{McpContext, McpServer};
use alr_memory::SqliteMemoryStore;
use alr_models::jev_playground::{JevDecisionRequest, JevQuestionInput, JevState};
use alr_models::ModelRegistry;
use alr_serving::server::AppState;
use alr_serving::{server, ServeConfig};
use alr_transfer::{CapabilityRegistry, SkillTransferEngine};
use alr_world::{Alr3DLab, LabScenario};
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

const API_KEY: &str = "v8-2-headless-test-key-0123456789";
const PROPOSER_KEY: &str = "v8-2-proposer-key-0123456789";
const APPROVER_KEY: &str = "v8-2-approver-key-0123456789";
const READER_KEY: &str = "v8-2-reader-key-0123456789";

/// Identity is configured, never claimed: three principals with distinct
/// credentials and separated permissions.
fn governed_config(dir: &Path) -> ServeConfig {
    let mut config = uncalibrated(headless_config(dir, None));
    config.principals = vec![
        alr_serving::PrincipalConfig {
            actor: "alice".to_string(),
            tenant: "tenant_a".to_string(),
            api_key: Some(PROPOSER_KEY.to_string()),
            key_sha256: None,
            permissions: vec![
                alr_serving::Permission::Infer,
                alr_serving::Permission::Propose,
                alr_serving::Permission::Promote,
            ],

            automated: false,
        },
        alr_serving::PrincipalConfig {
            actor: "bob".to_string(),
            tenant: "tenant_a".to_string(),
            api_key: Some(APPROVER_KEY.to_string()),
            key_sha256: None,
            permissions: vec![
                alr_serving::Permission::Infer,
                alr_serving::Permission::Validate,
                alr_serving::Permission::Promote,
                alr_serving::Permission::Revoke,
            ],

            automated: false,
        },
        alr_serving::PrincipalConfig {
            actor: "reader".to_string(),
            tenant: "tenant_a".to_string(),
            api_key: Some(READER_KEY.to_string()),
            key_sha256: None,
            permissions: vec![alr_serving::Permission::Infer],

            automated: false,
        },
    ];
    config
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("alr-v8-2-{tag}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn headless_config(dir: &Path, api_key: Option<&str>) -> ServeConfig {
    ServeConfig {
        port: 0,
        data_dir: dir.to_path_buf(),
        api_key: api_key.map(str::to_string),
        tenant: "tenant_a".to_string(),
        max_body_bytes: 64 * 1024,
        request_timeout: Duration::from_secs(20),
        ..Default::default()
    }
}

/// Explicitly uncalibrated serving. Needed by the lifecycle tests because this
/// repository ships calibration artifacts, and a calibrated ECE gate on a tiny
/// seven-check fixture legitimately rejects a fresh prototype skill.
fn uncalibrated(mut config: ServeConfig) -> ServeConfig {
    config.calibration = alr_serving::CalibrationMode::Off;
    config
}

async fn spawn_headless(config: ServeConfig) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let state = Arc::new(AppState::new(config).expect("headless state"));
    state.warm_up().expect("warm up");
    server::spawn(state).await.expect("spawn headless")
}

async fn spawn_full_playground(dir: &Path) -> SocketAddr {
    // Hermetic: the full playground must not inherit a developer `.env` password,
    // otherwise the canonical-engine parity test observes a login wall instead.
    std::env::remove_var("ALR_PLAYGROUND_PASSWORD");
    std::env::remove_var("ALR_API_KEY");
    let srv = JevPlaygroundServer::with_data_dir(0, dir);
    let app = srv.create_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

fn make_mcp_ctx() -> McpContext {
    let store = SqliteMemoryStore::open(":memory:").unwrap();
    let agent = Arc::new(Mutex::new(AgentLoop::new(
        store.clone(),
        Arc::new(MockLlmTeacher::new()),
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

async fn spawn_full_mcp() -> SocketAddr {
    let app = McpServer::create_router(make_mcp_ctx());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    addr
}

fn systemone_payload() -> Value {
    json!({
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
    })
}

fn jev_payload() -> JevDecisionRequest {
    let mut questions = HashMap::new();
    questions.insert(
        "route".to_string(),
        JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: Some("Select the target support action".to_string()),
            proposition: None,
            criteria: Some(json!({
                "block_card": "block or freeze card immediately",
                "statement_check": "check statement balance or recent charge",
                "refund": "process duplicate refund request"
            })),
            threshold: None,
        },
    );
    questions.insert(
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
    questions.insert(
        "severity".to_string(),
        JevQuestionInput {
            r#type: "score".to_string(),
            instructions: Some("Severity level".to_string()),
            proposition: None,
            criteria: Some(json!([
                "minor inquiry",
                "billing verification",
                "duplicate failed refund charge urgent"
            ])),
            threshold: None,
        },
    );
    JevDecisionRequest {
        model: "alr-systemone-native-v1".to_string(),
        state: JevState::Texto(
            "Please do not block my card, instead check my statement because a duplicate \
             refund charge failed yesterday"
                .to_string(),
        ),
        questions,
    }
}

/// Recursive numeric comparison: REST serialises `f32` natively while the MCP
/// envelope goes through `serde_json::Value`, which widens to `f64`. The values
/// are identical; only the shortest representation differs.
fn assert_json_close(a: &Value, b: &Value, tol: f64, path: &str) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            assert!(
                (x - y).abs() <= tol,
                "numeric mismatch at {path}: {x} vs {y}"
            );
        }
        (Value::Object(x), Value::Object(y)) => {
            assert_eq!(x.len(), y.len(), "object size mismatch at {path}");
            for (key, value) in x {
                let other = y.get(key).unwrap_or_else(|| panic!("missing {path}.{key}"));
                assert_json_close(value, other, tol, &format!("{path}.{key}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            assert_eq!(x.len(), y.len(), "array size mismatch at {path}");
            for (index, (left, right)) in x.iter().zip(y.iter()).enumerate() {
                assert_json_close(left, right, tol, &format!("{path}[{index}]"));
            }
        }
        _ => assert_eq!(a, b, "value mismatch at {path}"),
    }
}

fn auth(api_key: &str) -> (&'static str, String) {
    ("authorization", format!("Bearer {api_key}"))
}

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap()
}

fn proposal() -> Value {
    json!({
        "skill_id": "refund_duplicate_charge",
        "intent": "refund_duplicate_charge",
        "domain": "support",
        "examples": [
            {"text": "I need a refund for the duplicate charge", "label": "refund_duplicate_charge"},
            {"text": "refund the duplicate charge on my card", "label": "refund_duplicate_charge"},
            {"text": "please refund duplicate charge, I was billed twice", "label": "refund_duplicate_charge"},
            {"text": "the duplicate charge on my invoice must be refunded", "label": "refund_duplicate_charge"},
            {"text": "my parcel arrived damaged", "label": "other"},
            {"text": "I cannot log in to the account", "label": "other"}
        ],
        "positive_checks": [
            "refund the duplicate charge please",
            "I was billed twice, refund the duplicate charge",
            "send me a refund for the duplicate charge"
        ],
        "negative_checks": [
            "what are your business hours",
            "how do I reset my password",
            "update my delivery address",
            "the mobile app crashes on start"
        ],
        "risk_policy": "informational"
    })
}

#[tokio::test]
async fn rest_and_mcp_parity_across_headless_full_and_canonical_engine() {
    let dir = temp_dir("parity");
    let headless = spawn_headless(headless_config(&dir.join("headless"), Some(API_KEY)))
        .await
        .0;
    let full = spawn_full_playground(&dir.join("full")).await;
    let full_mcp = spawn_full_mcp().await;
    let http = client();
    let payload = systemone_payload();
    let (auth_name, auth_value) = auth(API_KEY);

    let headless_sys: Value = http
        .post(format!("http://{headless}/v1/systemone"))
        .header(auth_name, &auth_value)
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let full_sys: Value = http
        .post(format!("http://{full}/v1/systemone"))
        .header(auth_name, &auth_value)
        .json(&payload)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let jev = jev_payload();
    let headless_dec: Value = http
        .post(format!("http://{headless}/api/v1/decisions"))
        .header(auth_name, &auth_value)
        .json(&jev)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let full_dec: Value = http
        .post(format!("http://{full}/api/v1/decisions"))
        .header(auth_name, &auth_value)
        .json(&jev)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let mcp_call = json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": {
            "name": "alr.decide",
            "arguments": { "request": payload, "risk_class": "informational" }
        }
    });
    let headless_mcp: Value = http
        .post(format!("http://{headless}/mcp"))
        .header(auth_name, &auth_value)
        .json(&mcp_call)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let full_mcp_resp: Value = http
        .post(format!("http://{full_mcp}/mcp"))
        .header(auth_name, &auth_value)
        .json(&mcp_call)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let direct = SystemOneEngine::new()
        .ask(&serde_json::from_value::<SystemOneRequest>(payload.clone()).unwrap())
        .unwrap();

    // Winning candidate and abstention semantics.
    assert_eq!(
        headless_sys["answers"]["route"]["choice"],
        "statement_check"
    );
    assert_eq!(full_sys["answers"]["route"]["choice"], "statement_check");
    assert_eq!(
        headless_dec["answers"]["route"]["choice"],
        "statement_check"
    );
    assert_eq!(full_dec["answers"]["route"]["choice"], "statement_check");
    assert_eq!(
        headless_mcp["result"]["answers"]["route"]["choice"],
        "statement_check"
    );
    assert_eq!(
        full_mcp_resp["result"]["answers"]["route"]["choice"],
        "statement_check"
    );
    if let SystemOneAnswer::Choice(choice) = &direct.answers["route"] {
        assert_eq!(choice.choice, "statement_check");
    } else {
        panic!("canonical engine must return a Choice answer");
    }

    // Full numeric parity, not just the winner.
    let keys = ["route", "conflicting_action", "severity"];
    for key in keys {
        assert_eq!(
            headless_sys["answers"][key], full_sys["answers"][key],
            "headless and full REST must agree byte-for-byte on `{key}`"
        );
        assert_eq!(
            headless_mcp["result"]["answers"][key], full_mcp_resp["result"]["answers"][key],
            "headless MCP and full MCP must agree byte-for-byte on `{key}`"
        );
        assert_json_close(
            &headless_sys["answers"][key],
            &headless_mcp["result"]["answers"][key],
            1e-6,
            key,
        );
    }
    assert_eq!(headless_sys["model"], direct.model);
    assert_eq!(
        headless_sys["calibration"], full_sys["calibration"],
        "calibration reporting must match the full runtime on the same artifacts"
    );

    // JEV endpoint parity: probabilities and confidence inside tolerance.
    match (
        headless_dec["answers"]["route"]["probabilities"].as_object(),
        full_dec["answers"]["route"]["probabilities"].as_object(),
    ) {
        (Some(a), Some(b)) => {
            assert_eq!(a.len(), b.len());
            for (label, p) in a {
                let q = b.get(label).expect("same labels");
                assert!((p.as_f64().unwrap() - q.as_f64().unwrap()).abs() < 1e-9);
            }
        }
        _ => panic!("expected probability maps"),
    }
    assert!(
        (headless_dec["answers"]["route"]["confidence"]
            .as_f64()
            .unwrap()
            - full_dec["answers"]["route"]["confidence"].as_f64().unwrap())
        .abs()
            < 1e-9
    );

    // The two canonical endpoint shapes agree on the ordinal score computed by
    // the same engine for the same state and criteria.
    let sys_score = headless_sys["answers"]["severity"]["score"]
        .as_f64()
        .unwrap();
    let dec_score = headless_dec["answers"]["severity"]["score"]
        .as_f64()
        .unwrap();
    assert!(
        (sys_score - dec_score).abs() < 1e-6,
        "System One and JEV score must agree: {sys_score} vs {dec_score}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn authentication_tenant_and_management_boundaries() {
    let dir = temp_dir("auth");
    let secured = spawn_headless(headless_config(&dir.join("secured"), Some(API_KEY)))
        .await
        .0;
    let open = spawn_headless(headless_config(&dir.join("open"), None))
        .await
        .0;
    let http = client();
    let payload = systemone_payload();
    let (auth_name, auth_value) = auth(API_KEY);

    // No credentials.
    let res = http
        .post(format!("http://{secured}/v1/systemone"))
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 401);

    // Wrong credentials.
    let res = http
        .post(format!("http://{secured}/v1/systemone"))
        .header("authorization", "Bearer definitely-not-the-key-1234")
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 401);

    // Correct credentials, via `x-api-key` as well.
    let res = http
        .post(format!("http://{secured}/v1/systemone"))
        .header("x-api-key", API_KEY)
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 200);

    // MCP requires the same credentials.
    let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping"});
    let res = http
        .post(format!("http://{secured}/mcp"))
        .json(&ping)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 401);

    // Cross-tenant request is refused.
    let res = http
        .post(format!("http://{secured}/v1/systemone"))
        .header(auth_name, &auth_value)
        .header("x-alr-tenant", "tenant_b")
        .json(&payload)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 403);

    // Knowledge management is never unauthenticated: on a keyless process it is
    // forbidden outright, and on a secured process it needs a valid key + actor.
    let res = http
        .post(format!("http://{open}/v1/knowledge/proposals"))
        .json(&proposal())
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 403);

    let res = http
        .post(format!("http://{secured}/v1/knowledge/proposals"))
        .json(&proposal())
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.status().as_u16(),
        401,
        "management without credentials must be refused"
    );

    let res = http
        .post(format!("http://{secured}/v1/knowledge/proposals"))
        .header(auth_name, &auth_value)
        .json(&proposal())
        .send()
        .await
        .unwrap();
    assert_eq!(
        res.status().as_u16(),
        200,
        "a configured principal does not need to claim an actor"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn governed_lifecycle_promotes_serves_survives_restart_and_revokes() {
    let dir = temp_dir("lifecycle");
    let data = dir.join("headless");
    let first_state = Arc::new(AppState::new(governed_config(&data)).expect("headless state"));
    first_state.warm_up().expect("warm up");
    let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let (addr, server_handle) = server::spawn_with_shutdown(first_state, async move {
        let _ = shutdown_rx.await;
    })
    .await
    .expect("spawn headless");
    let http = client();
    let (auth_name, auth_value) = auth(PROPOSER_KEY);
    let (apr_name, apr_value) = auth(APPROVER_KEY);

    // An unfamiliar request abstains while the bank is empty.
    let unknown = json!({"text": "refund the duplicate charge", "domain": "support"});
    let before: Value = http
        .post(format!("http://{addr}/v1/skills/decide"))
        .header(auth_name, &auth_value)
        .json(&unknown)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(before["decision"]["matched"], false);
    assert_eq!(before["decision"]["abstained"], true);
    assert_eq!(before["action_authorized"], false);

    // Ingest authorized feedback -> validated artifact (never active).
    let proposed: Value = http
        .post(format!("http://{addr}/v1/knowledge/proposals"))
        .header(auth_name, &auth_value)
        .header("x-alr-actor", "teacher-bot")
        .json(&proposal())
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let version = proposed["version"].as_u64().unwrap();
    assert_eq!(proposed["state"], "validated");
    assert_eq!(proposed["action_authorized"], false);

    // Independent validation measures the artifact against held-out checks.
    let validated: Value = http
        .post(format!("http://{addr}/v1/knowledge/validate"))
        .header(apr_name, &apr_value)
        .json(&json!({"skill_id": "refund_duplicate_charge", "version": version}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(validated["integrity_ok"], true);
    assert_eq!(validated["accepted"], true);
    assert_eq!(validated["independent_validator"], true);
    assert!(validated["metrics"]["accuracy"].as_f64().unwrap() >= 0.8);

    // Self-approval is refused.
    let self_promote = http
        .post(format!("http://{addr}/v1/knowledge/promote"))
        .header(auth_name, &auth_value)
        .header("x-alr-actor", "teacher-bot")
        .json(&json!({"skill_id": "refund_duplicate_charge", "version": version}))
        .send()
        .await
        .unwrap();
    assert_eq!(self_promote.status().as_u16(), 403);

    // A different actor promotes through the governed gate.
    let promoted: Value = http
        .post(format!("http://{addr}/v1/knowledge/promote"))
        .header(apr_name, &apr_value)
        .json(&json!({"skill_id": "refund_duplicate_charge", "version": version}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        promoted["approved"], true,
        "promotion must be approved: {promoted}"
    );
    assert_eq!(promoted["index_segmented"], true);
    assert!(promoted["generation"].as_u64().unwrap() >= 1);
    assert_eq!(promoted["action_authorized"], false);

    // A previously unseen related input is now answered locally.
    let related = json!({
        "text": "I was billed twice, please refund the duplicate charge now",
        "domain": "support"
    });
    let after: Value = http
        .post(format!("http://{addr}/v1/skills/decide"))
        .header(auth_name, &auth_value)
        .json(&related)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(after["decision"]["matched"], true, "decision: {after}");
    assert_eq!(after["decision"]["skill_id"], "refund_duplicate_charge");
    assert_eq!(after["active_skills"], 1);
    assert_eq!(after["action_authorized"], false);

    // MCP sees the same knowledge generation (no second universe).
    let mcp_decide: Value = http
        .post(format!("http://{addr}/mcp"))
        .header(auth_name, &auth_value)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 11,
            "method": "tools/call",
            "params": {
                "name": "alr.skills.decide",
                "arguments": { "text": "refund the duplicate charge", "domain": "support" }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        mcp_decide["result"]["decision"]["skill_id"],
        "refund_duplicate_charge"
    );
    assert_eq!(
        mcp_decide["result"]["generation"], after["generation"],
        "REST and MCP must share the published generation"
    );

    // Restart recovery: stop the first writer cleanly so its directory lock releases,
    // then start a fresh process on the same data directory to serve the learned knowledge.
    drop(http);
    let _ = shutdown_tx.send(());
    let _ = server_handle.await;
    let http = client();
    let restarted = spawn_headless(governed_config(&data)).await.0;
    let status: Value = http
        .get(format!("http://{restarted}/v1/knowledge/status"))
        .header(auth_name, &auth_value)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status["tenant"], "tenant_a");
    let after_restart: Value = http
        .post(format!("http://{restarted}/v1/skills/decide"))
        .header(auth_name, &auth_value)
        .json(&related)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        after_restart["decision"]["skill_id"],
        "refund_duplicate_charge"
    );
    assert!(
        after_restart["generation"].as_u64().unwrap() >= 1,
        "a restarted process publishes its own rebuilt index generation"
    );

    // Revocation: new-generation requests cannot use revoked knowledge.
    let revoked: Value = http
        .post(format!("http://{restarted}/v1/knowledge/revoke"))
        .header(apr_name, &apr_value)
        .json(&json!({
            "skill_id": "refund_duplicate_charge",
            "reason": "knowledge superseded after incident INC-42"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(revoked["revoked"], true);
    assert_eq!(revoked["active_skills"], 0);
    assert_eq!(revoked["cache_invalidated"], true);

    let after_revoke: Value = http
        .post(format!("http://{restarted}/v1/skills/decide"))
        .header(auth_name, &auth_value)
        .json(&related)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        after_revoke["decision"]["matched"], false,
        "revoked knowledge must not be served: {after_revoke}"
    );
    assert!(after_revoke["active_skills"].as_u64().unwrap() == 0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn request_limits_and_error_semantics() {
    let dir = temp_dir("limits");
    let mut config = headless_config(&dir.join("headless"), Some(API_KEY));
    config.max_body_bytes = 2048;
    let addr = spawn_headless(config).await.0;
    let http = client();
    let (auth_name, auth_value) = auth(API_KEY);

    // Body limit.
    let oversized = json!({"state": "x".repeat(8192), "questions": {}});
    let res = http
        .post(format!("http://{addr}/v1/systemone"))
        .header(auth_name, &auth_value)
        .json(&oversized)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 413);

    // Invalid decision payload: empty questions map is a client error, not a 500.
    let res = http
        .post(format!("http://{addr}/v1/systemone"))
        .header(auth_name, &auth_value)
        .json(&json!({"state": "hello", "questions": {}}))
        .send()
        .await
        .unwrap();
    assert_eq!(res.status().as_u16(), 400);
    let body: Value = res.json().await.unwrap();
    assert!(body["error"].as_str().unwrap().contains("questions"));

    // Unknown MCP method -> JSON-RPC -32601.
    let unknown: Value = http
        .post(format!("http://{addr}/mcp"))
        .header(auth_name, &auth_value)
        .json(&json!({"jsonrpc":"2.0","id":2,"method":"tools/nope"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(unknown["error"]["code"], -32601);

    // Per-request calibration directories are rejected (one shared service).
    let rejected: Value = http
        .post(format!("http://{addr}/mcp"))
        .header(auth_name, &auth_value)
        .json(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "alr.decide",
                "arguments": {
                    "request": systemone_payload(),
                    "calibration_dir": "models/calibration"
                }
            }
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(rejected["error"]["code"], -32602);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn incremental_index_matches_a_full_rebuild_through_the_serving_path() {
    use alr_models::compiled_store::CompiledSkillStore;
    use alr_models::continuous_learning::ConcurrentSkillRegistry;

    let dir = temp_dir("incremental");
    let data = dir.join("headless");
    let addr = spawn_headless(governed_config(&data)).await.0;
    let http = client();
    let (auth_name, auth_value) = auth(PROPOSER_KEY);
    let (apr_name, apr_value) = auth(APPROVER_KEY);

    let shipping = json!({
        "skill_id": "refund_shipping_fee",
        "intent": "refund_shipping_fee",
        "domain": "support",
        "examples": [
            {"text": "refund the shipping fee for order 991", "label": "refund_shipping_fee"},
            {"text": "the shipping fee must be refunded", "label": "refund_shipping_fee"},
            {"text": "please refund the shipping fee charged on delivery", "label": "refund_shipping_fee"},
            {"text": "refund shipping fee, the delivery cost was wrong", "label": "refund_shipping_fee"},
            {"text": "my parcel arrived damaged", "label": "other"},
            {"text": "I cannot log in to the account", "label": "other"}
        ],
        "positive_checks": [
            "refund the shipping fee please",
            "I want the shipping fee refunded",
            "refund the shipping fee for the delivery"
        ],
        "negative_checks": [
            "what are your business hours",
            "how do I reset my password",
            "the mobile app crashes on start",
            "how do I export a report"
        ],
        "risk_policy": "informational"
    });

    for body in [proposal(), shipping] {
        let skill_id = body["skill_id"].as_str().unwrap().to_string();
        let proposed: Value = http
            .post(format!("http://{addr}/v1/knowledge/proposals"))
            .header(auth_name, &auth_value)
            .header("x-alr-actor", "teacher-bot")
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(
            proposed["state"], "validated",
            "propose {skill_id}: {proposed}"
        );
        let version = proposed["version"].as_u64().unwrap();
        let promoted: Value = http
            .post(format!("http://{addr}/v1/knowledge/promote"))
            .header(apr_name, &apr_value)
            .json(&json!({"skill_id": skill_id, "version": version}))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(promoted["approved"], true, "promote {skill_id}: {promoted}");
    }

    let served: Value = http
        .post(format!("http://{addr}/v1/skills/decide"))
        .header(auth_name, &auth_value)
        .json(&json!({"text": "refund the duplicate charge", "domain": "support"}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(served["decision"]["skill_id"], "refund_duplicate_charge");
    assert_eq!(served["index_segmented"], true);
    assert!(served["generation"].as_u64().unwrap() >= 2);

    // A registry rebuilt from the persisted artifacts (the "full rebuild" path)
    // must reach the same decision as the incrementally published index.
    let rebuilt =
        ConcurrentSkillRegistry::open(CompiledSkillStore::new(data.clone()), "tenant_a", "support")
            .expect("rebuilt registry");
    let rebuilt_decision = rebuilt.evaluate(
        "refund the duplicate charge",
        0.15,
        None,
        alr_models::RiskClass::Informational,
    );
    assert_eq!(
        rebuilt_decision.skill_id.as_deref(),
        Some("refund_duplicate_charge")
    );
    assert_eq!(
        rebuilt_decision.matched,
        served["decision"]["matched"].as_bool().unwrap()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn readiness_reports_loaded_knowledge() {
    let dir = temp_dir("ready");
    let addr = spawn_headless(headless_config(&dir.join("headless"), Some(API_KEY)))
        .await
        .0;
    let http = client();
    let health: Value = http
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["status"], "ok");
    assert_eq!(health["service"], "alr-serve");
    assert_eq!(health["auth_required"], true);

    let ready = http
        .get(format!("http://{addr}/ready"))
        .send()
        .await
        .unwrap();
    assert_eq!(ready.status().as_u16(), 200);

    let _ = std::fs::remove_dir_all(&dir);
}
