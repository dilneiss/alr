//! V9.3 End-to-end headless serving tests for SemanticRepresentation (`repr_version = 4`):
//! REST/MCP parity for both `/v1/dynamic/noul` and `/v1/dynamic/choice`, V9.3 reasoning metadata,
//! corrupt V9.3 artifact rejection, revocation fallback to preserved defaults, and HTTP 409 conflict.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::knowledge_artifact::{
    sha256_hex, ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability,
    ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization,
    RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use alr_models::semantic_compiler::{
    ContrastiveGroup, RepresentationFlavor, SemanticTrainConfig, REPR_VERSION_V9_2,
};
use alr_models::semantic_v92::{
    fit_compact_reranker_v92, fit_factorized_heads_staged_v92, fit_router_v92,
    train_semantic_model_v92,
};
use alr_models::semantic_v93::{
    fit_task_conditioned_choice_v93, train_semantic_v93_model, ChoiceTaskRegime, V93ChoiceExample,
    V93ChoiceFitMode, V93RelationPair, V93TrainConfig,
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

const ADMIN_KEY: &str = "v9-3-admin-key-0123456789abcdef";
const IMPORTER_KEY: &str = "v9-3-importer-key-0123456789abcd";
const VALIDATOR_KEY: &str = "v9-3-validator-key-0123456789abc";
const PROMOTER_KEY: &str = "v9-3-promoter-key-0123456789ab";
const REVOKER_KEY: &str = "v9-3-revoker-key-0123456789abc";
const READER_KEY: &str = "v9-3-reader-key-0123456789abcdef";
const HMAC_KEY: &str = "v9-3-checkpoint-hmac-secret-2026";

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "alr-v9-3-runtime-{tag}-{}-{nanos}",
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
        notes: Some("v9.3 runtime fixture".into()),
    }
}

fn build_config(data_dir: &Path, auth_dir: Option<&Path>, eval_root: &Path) -> ServeConfig {
    let ds = eval_dataset(eval_root);
    let tenant = "tenant_v93".to_string();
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
        revocation_authority_id: "v93-authority".into(),
        revocation_hmac_key: Some(HMAC_KEY.into()),
        capability_governance: alr_serving::CapabilityGovernanceMode::LegacyArtifactBundle,
        ..Default::default()
    }
}

fn build_v93_alrka1(tag: &str) -> Vec<u8> {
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
            teacher_probs: Some(vec![0.88, 0.06, 0.06]),
        },
        ContrastiveGroup {
            query: "cobranca duplicada na compra com cartao".into(),
            candidate_descriptions: base_cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        },
        ContrastiveGroup {
            query: "cancel my outgoing bank transfer right now".into(),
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
    let mut base = train_semantic_model_v92(
        &groups,
        None,
        &[],
        &SemanticTrainConfig {
            flavor: RepresentationFlavor::DistilledContextualV91,
            dim: 32,
            subword_buckets: 256,
            max_vocab: 2048,
            epochs: 10,
            learning_rate: 0.03,
            repr_version: REPR_VERSION_V9_2,
            enable_contextual: true,
            enable_fusion: true,
            trained_on: "v93-unit".into(),
            ..SemanticTrainConfig::default()
        },
    )
    .expect("train v92 base");

    let named = vec![
        ("dup_charge".to_string(), base_cands[0].clone()),
        ("cancel_wire".to_string(), base_cands[1].clone()),
        ("login_fail".to_string(), base_cands[2].clone()),
    ];
    let fit_id = vec![
        (
            "two debits appeared on single purchase".into(),
            named.clone(),
            "dup_charge".into(),
        ),
        (
            "cancel outgoing wire right now".into(),
            named.clone(),
            "cancel_wire".into(),
        ),
        (
            "unable to login portal locked".into(),
            named.clone(),
            "login_fail".into(),
        ),
    ];
    let fit_oos = vec![("recommend dinner near station".into(), named.clone())];
    fit_compact_reranker_v92(&mut base, &fit_id, &fit_oos, 3).expect("fit reranker");
    fit_router_v92(&mut base, &fit_id).expect("fit router");
    fit_factorized_heads_staged_v92(
        &mut base,
        &fit_id,
        &fit_oos,
        &fit_id,
        &fit_oos,
        0.10,
        "v93-runtime-base",
        true,
    )
    .expect("fit v92 heads");

    let rel_pairs = vec![
        V93RelationPair {
            premise: "The payment was settled.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.92, 0.04, 0.04],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "The payment was declined.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.03, 0.93, 0.04],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "If verified tomorrow it will settle.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.05, 0.05, 0.90],
            weight: 1.0,
        },
    ];
    let mut sem = train_semantic_v93_model(
        &base,
        &rel_pairs,
        &V93TrainConfig {
            use_sequence_encoder: true,
            seq_hidden: 16,
            attn_dim: 16,
            mlp_hidden: 32,
            epochs: 10,
            batch_size: 4,
            learning_rate: 0.025,
            seed: 11,
            teacher_id: "v93-runtime-test".into(),
            ..Default::default()
        },
    )
    .expect("train v93");
    let fit_choice = vec![
        V93ChoiceExample {
            query: "two debits hit after a single purchase checkout".into(),
            candidates: named.clone(),
            gold_label: Some("dup_charge".into()),
            regime_hint: ChoiceTaskRegime::OpenWorldIntent,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "cancel my outgoing bank transfer right now".into(),
            candidates: named.clone(),
            gold_label: Some("cancel_wire".into()),
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "recommend pizza downtown".into(),
            candidates: named,
            gold_label: None,
            regime_hint: ChoiceTaskRegime::OpenWorldIntent,
            weight: 1.0,
        },
    ];
    fit_task_conditioned_choice_v93(
        &mut sem,
        &fit_choice,
        &fit_choice,
        V93ChoiceFitMode::T6FullV93,
    )
    .expect("fit v93 choice");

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
            source_revision: "v9.3".into(),
            dataset_revision: "test".into(),
            created_at: "2026-11-30T00:00:00Z".into(),
            pipeline: "v93-runtime-test".into(),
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
    art.to_bytes().expect("encode v93 semantic alrka1")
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
async fn v9_3_semantic_noul_and_choice_runtime_parity_and_revocation() {
    let root = temp_dir("lifecycle");
    let data_dir = root.join("live");
    let auth_dir = root.join("authority");
    let eval_root = root.join("eval");
    std::fs::create_dir_all(&auth_dir).unwrap();
    let state =
        Arc::new(AppState::new(build_config(&data_dir, Some(&auth_dir), &eval_root)).unwrap());
    state.warm_up().unwrap();

    // Preserved defaults before any semantic artifact is promoted.
    let (st, base_noul) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/noul",
        Some(READER_KEY),
        Some(json!({
            "state": "The card is blocked now.",
            "proposition": "The card is blocked"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(base_noul["representation_mode"], "evidence_v87");
    assert_eq!(base_noul["action_authorized"], false);
    assert!(base_noul["v93_reasoning"].is_null());

    // Reject corrupt V9.3 artifact on import.
    let inbox = data_dir.join("artifacts").join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    let art_bytes = build_v93_alrka1("v9-3-sem-live");
    let mut bad_bytes = art_bytes.clone();
    let n = bad_bytes.len();
    bad_bytes[n - 7] ^= 0x5A;
    std::fs::write(inbox.join("v9-3-corrupt.alrka"), &bad_bytes).unwrap();
    let (st_bad, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/import",
        Some(IMPORTER_KEY),
        Some(json!({ "path": "v9-3-corrupt.alrka", "artifact_id": "v9-3-corrupt" })),
    )
    .await;
    assert_ne!(st_bad, StatusCode::OK);

    // Import, validate, and promote valid V9.3 ALRKA1 (`repr_version = 4`).
    std::fs::write(inbox.join("v9-3-sem-live.alrka"), &art_bytes).unwrap();
    for (path, key, body) in [
        (
            "/v1/artifacts/import",
            IMPORTER_KEY,
            json!({ "path": "v9-3-sem-live.alrka", "artifact_id": "v9-3-sem-live" }),
        ),
        (
            "/v1/artifacts/validate",
            VALIDATOR_KEY,
            json!({ "artifact_id": "v9-3-sem-live" }),
        ),
        (
            "/v1/artifacts/promote",
            PROMOTER_KEY,
            json!({ "artifact_id": "v9-3-sem-live" }),
        ),
    ] {
        let (st, res) = call_app(state.clone(), "POST", path, Some(key), Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{path}: {res}");
    }

    // Exercise 4-state Noul + REST/MCP parity under `strong` consistency.
    for (noul_state, noul_prop, expected_state) in [
        (
            "System log says card is blocked. Fraud monitor confirms card is not blocked.",
            "Card is blocked",
            "CONFLICTING_EVIDENCE",
        ),
        (
            "O cliente nao assinou o contrato nem confirmou a entrega.",
            "O cliente assinou o contrato",
            "FALSE",
        ),
        (
            "If the bank clears the batch tomorrow, funds will settle.",
            "The funds settled",
            "UNKNOWN",
        ),
    ] {
        let (st_r, rest_noul) = call_app(
            state.clone(),
            "POST",
            "/v1/dynamic/noul",
            Some(READER_KEY),
            Some(json!({
                "state": noul_state,
                "proposition": noul_prop,
                "consistency": "strong"
            })),
        )
        .await;
        assert_eq!(st_r, StatusCode::OK, "rest noul: {rest_noul}");
        assert_eq!(rest_noul["representation_mode"], "semantic_alrka1");
        assert_eq!(rest_noul["strategy"], "v93_semantic_reasoning");
        assert_eq!(
            rest_noul["decision_state"], expected_state,
            "noul={rest_noul}"
        );
        assert_eq!(rest_noul["action_authorized"], false);
        assert_eq!(rest_noul["consistency"], "strong");
        assert!(rest_noul["v93_reasoning"]["relation_probs"].is_array());
        assert_eq!(rest_noul["v93_reasoning"]["action_authorized"], false);

        let (st_m, mcp_resp) = call_app(
            state.clone(),
            "POST",
            "/mcp",
            Some(READER_KEY),
            Some(json!({
                "jsonrpc": "2.0",
                "id": 93,
                "method": "tools/call",
                "params": {
                    "name": "alr.dynamic.noul",
                    "arguments": {
                        "state": noul_state,
                        "proposition": noul_prop,
                        "consistency": "strong"
                    }
                }
            })),
        )
        .await;
        assert_eq!(st_m, StatusCode::OK);
        let mcp_noul = &mcp_resp["result"];
        assert_eq!(mcp_noul["decision_state"], rest_noul["decision_state"]);
        assert_eq!(mcp_noul["representation_mode"], "semantic_alrka1");
        assert_eq!(mcp_noul["action_authorized"], false);
        assert_eq!(
            mcp_noul["v93_reasoning"]["relation"],
            rest_noul["v93_reasoning"]["relation"]
        );
    }

    // Revocation cleanly falls back to preserved `evidence_v87` / `lexical_r0` defaults.
    let (st_rev, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/revoke",
        Some(REVOKER_KEY),
        Some(json!({ "artifact_id": "v9-3-sem-live", "reason": "v93 runtime test" })),
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK);

    let (st_after, noul_after) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/noul",
        Some(READER_KEY),
        Some(json!({
            "state": "The card is blocked now.",
            "proposition": "The card is blocked"
        })),
    )
    .await;
    assert_eq!(st_after, StatusCode::OK);
    assert_eq!(noul_after["representation_mode"], "evidence_v87");
    assert_eq!(noul_after["action_authorized"], false);
    assert!(noul_after["v93_reasoning"].is_null());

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
async fn v9_3_dynamic_noul_strong_mode_returns_409_on_generation_race() {
    let root = temp_dir("race409");
    let data_dir = root.join("live");
    let auth_dir = root.join("authority");
    let eval_root = root.join("eval");
    std::fs::create_dir_all(&auth_dir).unwrap();
    let cfg = build_config(&data_dir, Some(&auth_dir), &eval_root);
    let state = Arc::new(AppState::new(cfg).unwrap());
    state.warm_up().unwrap();

    let inbox = data_dir.join("artifacts").join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    std::fs::write(inbox.join("v9-3-a.alrka"), build_v93_alrka1("v9-3-a")).unwrap();
    std::fs::write(inbox.join("v9-3-b.alrka"), build_v93_alrka1("v9-3-b")).unwrap();
    for id in ["v9-3-a", "v9-3-b"] {
        let (st, _) = call_app(
            state.clone(),
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({ "path": format!("{id}.alrka"), "artifact_id": id })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
        let (st, _) = call_app(
            state.clone(),
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({ "artifact_id": id })),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }
    let (st, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/promote",
        Some(PROMOTER_KEY),
        Some(json!({ "artifact_id": "v9-3-a" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);

    let (hook, entered_rx, release_tx) = BarrierHook::new(RaceBoundary::BeforeValidation);
    state.artifacts.set_concurrency_hook(Some(hook));
    let st_clone = state.clone();
    let req_fut = tokio::spawn(async move {
        call_app(
            st_clone,
            "POST",
            "/v1/dynamic/noul",
            Some(READER_KEY),
            Some(json!({
                "state": "The card is blocked now.",
                "proposition": "The card is blocked",
                "consistency": "strong"
            })),
        )
        .await
    });

    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("hit hook");
    let (st, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/promote",
        Some(PROMOTER_KEY),
        Some(json!({ "artifact_id": "v9-3-b" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let _ = release_tx.send(());

    let (status, body) = req_fut.await.unwrap();
    assert_eq!(status, StatusCode::CONFLICT, "expected 409: {body}");
    let _ = std::fs::remove_dir_all(&root);
}
