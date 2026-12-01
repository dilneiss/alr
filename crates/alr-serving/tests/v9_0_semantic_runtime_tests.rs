//! V9.0 End-to-end headless serving tests for governed SemanticRepresentation
//! (`ALRKA1` / `ALRSR1`): REST/MCP parity, `R0` fallback, revocation/quarantine safety,
//! catalog capabilities, and strong-mode HTTP 409 generation linearizability.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::knowledge_artifact::{
    sha256_hex, ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability,
    ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization,
    RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use alr_models::semantic_compiler::{
    calibrate_semantic_model, train_semantic_model, ContrastiveGroup, RepresentationFlavor,
    SemanticTrainConfig,
};
use alr_serving::{
    AppState, ArtifactProfile, CalibrationMode, ConcurrencyHook, EvaluationDatasetConfig,
    Permission, PrincipalConfig, RaceBoundary, ServeConfig,
};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const ADMIN_KEY: &str = "v9-0-admin-key-0123456789abcdef";
const IMPORTER_KEY: &str = "v9-0-importer-key-0123456789abcd";
const VALIDATOR_KEY: &str = "v9-0-validator-key-0123456789abc";
const PROMOTER_KEY: &str = "v9-0-promoter-key-0123456789ab";
const REVOKER_KEY: &str = "v9-0-revoker-key-0123456789abc";
const READER_KEY: &str = "v9-0-reader-key-0123456789abcdef";
const HMAC_KEY: &str = "v9-0-checkpoint-hmac-secret-2026";

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "alr-v9-0-runtime-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn eval_dataset(dir: &Path) -> EvaluationDatasetConfig {
    let mut lines = Vec::new();
    for i in 0..100 {
        let (text, label) = if i % 2 == 0 {
            ("refund please", "refund")
        } else {
            ("card please", "card")
        };
        lines.push(json!({"text": text, "label": label, "is_oos": false}).to_string());
    }
    for i in 0..100 {
        lines.push(
            json!({"text": format!("weather {i}"), "label": "oos", "is_oos": true}).to_string(),
        );
    }
    let body = lines.join("\n") + "\n";
    let path = dir.join("eval.jsonl");
    std::fs::create_dir_all(dir).expect("eval dir");
    std::fs::write(&path, body.as_bytes()).expect("eval write");
    EvaluationDatasetConfig {
        dataset_id: "fixture".into(),
        path,
        sha256: sha256_hex(body.as_bytes()),
        split: "operational_eval".into(),
        notes: Some("v9 runtime fixture".into()),
    }
}

fn build_config(data_dir: &Path, auth_dir: Option<&Path>, eval_root: &Path) -> ServeConfig {
    let ds = eval_dataset(eval_root);
    let tenant = "tenant_v9".to_string();
    ServeConfig {
        evaluation_datasets: vec![ds],
        port: 0,
        data_dir: data_dir.to_path_buf(),
        api_key: None,
        principals: vec![
            PrincipalConfig {
                actor: "admin".into(),
                tenant: tenant.clone(),
                api_key: Some(ADMIN_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Admin],
                automated: false,
            },
            PrincipalConfig {
                actor: "importer".into(),
                tenant: tenant.clone(),
                api_key: Some(IMPORTER_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Admin, Permission::Propose],
                automated: false,
            },
            PrincipalConfig {
                actor: "validator".into(),
                tenant: tenant.clone(),
                api_key: Some(VALIDATOR_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Validate],
                automated: false,
            },
            PrincipalConfig {
                actor: "promoter".into(),
                tenant: tenant.clone(),
                api_key: Some(PROMOTER_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Promote, Permission::Revoke],
                automated: false,
            },
            PrincipalConfig {
                actor: "revoker".into(),
                tenant: tenant.clone(),
                api_key: Some(REVOKER_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Revoke],
                automated: false,
            },
            PrincipalConfig {
                actor: "reader".into(),
                tenant: tenant.clone(),
                api_key: Some(READER_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer],
                automated: false,
            },
        ],
        tenant,
        artifact_profile: ArtifactProfile::OpenWorld,
        calibration: CalibrationMode::Off,
        max_body_bytes: 2 * 1024 * 1024,
        request_timeout: Duration::from_secs(20),
        revocation_authority_dir: auth_dir.map(Path::to_path_buf),
        revocation_require_authority: auth_dir.is_some(),
        revocation_authority_id: "v9-authority".into(),
        revocation_hmac_key: Some(HMAC_KEY.into()),
        capability_governance: alr_serving::CapabilityGovernanceMode::LegacyArtifactBundle,
        ..Default::default()
    }
}

fn build_semantic_alrka1(tag: &str) -> Vec<u8> {
    let base_cands = vec![
        "A payment processed more than once for one purchase".to_string(),
        "Customer wants to cancel an outgoing bank wire".to_string(),
        "Customer cannot sign into the portal due to lockout".to_string(),
    ];
    let groups = vec![
        ContrastiveGroup {
            query: "two debits hit after a single purchase checkout".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "twin charges appeared for the same transaction".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "halt my outgoing bank transfer right now".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(1),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "unable to log in portal locked my account".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(2),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "weather forecast for tomorrow morning".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: None,
            teacher_probs: None,
        },
    ];
    let mut sem = train_semantic_model(
        &groups,
        None,
        &[],
        &SemanticTrainConfig {
            flavor: RepresentationFlavor::CalibratedHybridR4,
            dim: 32,
            subword_buckets: 256,
            max_vocab: 2048,
            epochs: 12,
            learning_rate: 0.03,
            trained_on: "unit".into(),
            ..SemanticTrainConfig::default()
        },
    )
    .expect("train sem");
    let named = vec![
        ("dup_charge".into(), base_cands[0].clone()),
        ("cancel_wire".into(), base_cands[1].clone()),
        ("login_fail".into(), base_cands[2].clone()),
    ];
    let cal_id = vec![
        (
            "two debits appeared on single purchase".into(),
            named.clone(),
            "dup_charge".into(),
        ),
        (
            "unable to login portal locked".into(),
            named.clone(),
            "login_fail".into(),
        ),
    ];
    let cal_oos = vec![("recommend dinner near station".into(), named)];
    calibrate_semantic_model(&mut sem, &cal_id, &cal_oos, 0.05, "v9-rt-cal");
    sem.spec.calibration.min_raw_support = 0.01;
    sem.spec.calibration.platt_a = 1.0;
    sem.spec.calibration.platt_b = -0.2;
    sem.spec.calibration.accept_prob = 0.35;

    let config = SparseFeatureConfig::default();
    let mut vocab = Vec::new();
    for t in ["refund", "card", "weather", tag] {
        for tok in alr_models::classifiers::extract_sparse_tokens(t, &config) {
            if !vocab.contains(&tok) {
                vocab.push(tok);
            }
        }
    }
    let idx = |w: &str| -> u32 {
        let toks = alr_models::classifiers::extract_sparse_tokens(w, &config);
        vocab.iter().position(|t| toks.contains(t)).unwrap() as u32
    };
    let r_idx = idx("refund");
    let c_idx = idx("card");
    let w_idx = idx("weather");
    let nf = vocab.len();
    let mut weights = vec![0u8; nf * 3];
    weights[r_idx as usize * 3] = 120;
    weights[c_idx as usize * 3 + 1] = 120;
    weights[w_idx as usize * 3 + 2] = 127;

    let mut art = KnowledgeArtifact::new(
        BTreeSet::from([
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Compressed,
            Capability::OpenWorld,
            Capability::Calibrated,
            Capability::SemanticRepresentation,
        ]),
        FeatureSchema {
            config,
            vocab,
            idf: vec![1.0; nf],
        },
        ClassifierSection {
            quant: Quantization::Int8,
            classes: vec!["refund".into(), "card".into(), BG_LABEL.into()],
            bias: vec![0.0; 3],
            row_scales: vec![0.01; nf],
            weights,
        },
        vec![
            Prototype {
                label: "refund".into(),
                features: vec![(r_idx, 1.0)],
            },
            Prototype {
                label: "card".into(),
                features: vec![(c_idx, 1.0)],
            },
        ],
        vec![Prototype {
            label: BG_LABEL.into(),
            features: vec![(w_idx, 1.0)],
        }],
        ArtifactOptions {
            background: Some(BackgroundHead {
                label: BG_LABEL.into(),
                energy_mean_known: 0.0,
                energy_std_known: 0.1,
                calibrated_far_on_calibration: 0.01,
                positive_rows: 100,
                negative_rows: 100,
            }),
            rejection: Some(RejectionConfig {
                profile: "open_world".into(),
                min_top_prob: 0.4,
                min_bg_logit_margin: -10.0,
                min_pos_proto_sim: 0.2,
                max_bg_proto_sim: 0.9,
                min_known_energy: -50.0,
                per_class_min_prob: BTreeMap::new(),
                combiner: None,
                min_combined: 0.0,
                fitted_on: "unit".into(),
            }),
            semantic_representation: Some(sem),
            ..Default::default()
        },
        Provenance {
            artifact_id: tag.into(),
            dataset_id: "fixture".into(),
            source_revision: "v9.0".into(),
            dataset_revision: "test".into(),
            created_at: "2026-11-29T00:00:00Z".into(),
            pipeline: "v9-runtime-test".into(),
            train_rows: 30,
            calibration_rows: 100,
            validation_rows: 200,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "temperature".into(),
        temperature: 1.0,
        ece: 0.02,
        brier: 0.08,
        nll: 0.2,
        samples: 100,
        fitted_on: "calibration".into(),
        classifier_sha256: art.classifier_sha256(),
    });
    art.to_bytes().expect("encode semantic alrka1")
}

async fn call_app(
    state: Arc<AppState>,
    method: &str,
    path: &str,
    key: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let app = alr_serving::rest::router(state);
    let mut req = Request::builder().method(method).uri(path);
    if let Some(k) = key {
        req = req.header("authorization", format!("Bearer {k}"));
    }
    let body = if let Some(b) = body {
        req = req.header("content-type", "application/json");
        Body::from(b.to_string())
    } else {
        Body::empty()
    };
    let resp = app.oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let parsed = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
    (status, parsed)
}

#[tokio::test]
async fn v9_0_semantic_artifact_lifecycle_rest_mcp_parity_and_safety_gates() {
    let root = temp_dir("lifecycle");
    let data_dir = root.join("live");
    let auth_dir = root.join("authority");
    let eval_root = root.join("eval");
    std::fs::create_dir_all(&auth_dir).unwrap();
    let state =
        Arc::new(AppState::new(build_config(&data_dir, Some(&auth_dir), &eval_root)).unwrap());
    state.warm_up().unwrap();

    let criteria = json!({
        "dup_charge": "A payment processed more than once for one purchase",
        "cancel_wire": "Customer wants to cancel an outgoing bank wire",
        "login_fail": "Customer cannot sign into the portal due to lockout"
    });
    let state_text = "two debits hit after a single purchase checkout";

    // 1. Before any artifact promotion: REST & MCP both run R0 fallback cleanly with action_authorized=false.
    let (st, r0_rest) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(json!({ "state": state_text, "criteria": criteria })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "r0 rest: {r0_rest}");
    assert_eq!(r0_rest["representation_mode"], "lexical_r0");
    assert_eq!(r0_rest["action_authorized"], false);

    // 2. Import, validate, and promote semantic ALRKA1 artifact carrying ALRSR1.
    let inbox = data_dir.join("artifacts").join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    let art_bytes = build_semantic_alrka1("v9-sem-live-a");
    std::fs::write(inbox.join("v9-sem-live-a.alrka"), &art_bytes).unwrap();

    let (st, res) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/import",
        Some(IMPORTER_KEY),
        Some(json!({ "path": "v9-sem-live-a.alrka", "artifact_id": "v9-sem-live-a" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "import: {res}");

    let (st, res) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/validate",
        Some(VALIDATOR_KEY),
        Some(json!({ "artifact_id": "v9-sem-live-a" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "validate: {res}");

    let (st, res) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/promote",
        Some(PROMOTER_KEY),
        Some(json!({ "artifact_id": "v9-sem-live-a" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "promote: {res}");

    // 3. Catalog reports active SemanticRepresentation schema & capability.
    let (st, cat) = call_app(
        state.clone(),
        "GET",
        "/v1/knowledge/catalog",
        Some(READER_KEY),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let art_desc = cat["descriptors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["identity"] == "artifact:v9-sem-live-a")
        .expect("artifact descriptor in catalog");
    assert_eq!(art_desc["feature_schema"], "alrka1_semantic_alrsr1_v1");

    // 4. REST and MCP execute identically via active SemanticRepresentation with action_authorized=false.
    let (st, rest_sem) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(json!({ "state": state_text, "criteria": criteria, "consistency": "strong" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "rest sem: {rest_sem}");
    assert_eq!(rest_sem["representation_mode"], "semantic_alrka1");
    assert_eq!(rest_sem["choice"], "dup_charge");
    assert_eq!(rest_sem["action_authorized"], false);
    assert_eq!(rest_sem["consistency"], "strong");

    let (st, mcp_resp) = call_app(
        state.clone(),
        "POST",
        "/mcp",
        Some(READER_KEY),
        Some(json!({
            "jsonrpc": "2.0",
            "id": 9,
            "method": "tools/call",
            "params": {
                "name": "alr.dynamic.choice",
                "arguments": { "state": state_text, "criteria": criteria, "consistency": "strong" }
            }
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let mcp_sem = mcp_resp["result"].clone();
    assert_eq!(
        mcp_sem["representation_mode"], "semantic_alrka1",
        "mcp_resp: {mcp_resp}"
    );
    assert_eq!(mcp_sem["choice"], rest_sem["choice"]);
    assert_eq!(mcp_sem["generation"], rest_sem["generation"]);
    assert_eq!(mcp_sem["action_authorized"], false);
    assert!(
        (mcp_sem["confidence"].as_f64().unwrap() - rest_sem["confidence"].as_f64().unwrap()).abs()
            < 1e-12
    );

    // 5. Revocation deactivates SemanticRepresentation cleanly -> reverts to lexical_r0 (no resurrection).
    let (st, rev) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/revoke",
        Some(REVOKER_KEY),
        Some(json!({ "artifact_id": "v9-sem-live-a", "reason": "v9 revoke test" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "revoke: {rev}");

    let (st, post_rev) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(json!({ "state": state_text, "criteria": criteria })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(post_rev["representation_mode"], "lexical_r0");

    // 6. Quarantine fails closed with HTTP 423 Locked until Admin reconciles.
    state
        .artifacts
        .revocation()
        .flag_quarantine("simulated stale backup test".to_string());
    state.artifacts.sync_quarantine_state();
    let (st_q, body_q) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(json!({ "state": state_text, "criteria": criteria })),
    )
    .await;
    assert_eq!(st_q, StatusCode::LOCKED, "quarantined response: {body_q}");

    let (st_rec, res_rec) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/restore/reconcile",
        Some(ADMIN_KEY),
        Some(json!({ "reason": "cleared test quarantine", "acknowledge_restore": true, "allow_unavailable_authority": true })),
    )
    .await;
    assert_eq!(st_rec, StatusCode::OK, "reconcile: {res_rec}");
    let (st_ok, after_rec) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(json!({ "state": state_text, "criteria": criteria })),
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK, "after reconcile: {after_rec}");

    let _ = std::fs::remove_dir_all(&root);
}

struct BarrierHook {
    target: RaceBoundary,
    entered_tx: parking_lot::Mutex<Option<SyncSender<()>>>,
    release_rx: parking_lot::Mutex<Option<Receiver<()>>>,
    armed: AtomicBool,
}

impl BarrierHook {
    fn new(target: RaceBoundary) -> (Arc<Self>, Receiver<()>, SyncSender<()>) {
        let (etx, erx) = mpsc::sync_channel(1);
        let (rtx, rrx) = mpsc::sync_channel(1);
        let hook = Arc::new(Self {
            target,
            entered_tx: parking_lot::Mutex::new(Some(etx)),
            release_rx: parking_lot::Mutex::new(Some(rrx)),
            armed: AtomicBool::new(true),
        });
        (hook, erx, rtx)
    }
}

impl ConcurrencyHook for BarrierHook {
    fn on_point(&self, point: RaceBoundary) {
        if point == self.target && self.armed.swap(false, Ordering::SeqCst) {
            if let Some(tx) = self.entered_tx.lock().take() {
                let _ = tx.send(());
            }
            if let Some(rx) = self.release_rx.lock().take() {
                let _ = rx.recv_timeout(Duration::from_secs(5));
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn v9_0_dynamic_choice_strong_consistency_generation_conflict_during_revocation() {
    let root = temp_dir("strong_race");
    let data_dir = root.join("live");
    let eval_root = root.join("eval");
    let state = Arc::new(AppState::new(build_config(&data_dir, None, &eval_root)).unwrap());
    state.warm_up().unwrap();

    let inbox = data_dir.join("artifacts").join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    std::fs::write(
        inbox.join("v9-race.alrka"),
        build_semantic_alrka1("v9-race"),
    )
    .unwrap();
    call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/import",
        Some(IMPORTER_KEY),
        Some(json!({ "path": "v9-race.alrka", "artifact_id": "v9-race" })),
    )
    .await;
    call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/validate",
        Some(VALIDATOR_KEY),
        Some(json!({ "artifact_id": "v9-race" })),
    )
    .await;
    call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/promote",
        Some(PROMOTER_KEY),
        Some(json!({ "artifact_id": "v9-race" })),
    )
    .await;

    let (hook, entered_rx, release_tx) = BarrierHook::new(RaceBoundary::BeforeValidation);
    state.artifacts.set_concurrency_hook(Some(hook));

    let st_reader = state.clone();
    let reader_task = tokio::spawn(async move {
        call_app(
            st_reader,
            "POST",
            "/v1/dynamic/choice",
            Some(READER_KEY),
            Some(json!({
                "state": "two debits hit after checkout",
                "criteria": {
                    "dup_charge": "A payment processed more than once",
                    "login_fail": "Cannot login due to password lockout"
                },
                "consistency": "strong"
            })),
        )
        .await
    });

    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("dynamic choice reached BeforeValidation hook");

    let (rev_st, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/revoke",
        Some(REVOKER_KEY),
        Some(json!({ "artifact_id": "v9-race", "reason": "interleaved strong-mode test" })),
    )
    .await;
    assert_eq!(rev_st, StatusCode::OK);
    let _ = release_tx.send(());

    let (reader_status, reader_body) = reader_task.await.unwrap();
    assert_eq!(
        reader_status,
        StatusCode::CONFLICT,
        "strong dynamic choice crossing revocation must return 409 Conflict: {reader_body}"
    );
    state.artifacts.set_concurrency_hook(None);
    let _ = std::fs::remove_dir_all(&root);
}
