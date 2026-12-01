//! V9.4 End-to-end headless serving tests for Semantic Score (`Capability::Score` + `v94`),
//! Multi-Criteria Score, REST/MCP parity, strict capability enforcement (a V9.3 artifact without
//! `Capability::Score` never dispatches V9.4 Score), tamper rejection, and revocation fallback.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::dynamic_score::parse_rubric;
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
use alr_models::semantic_v94::{
    calibrate_v94_score_model, fit_v94_decoupled_choice, train_v94_score_model, ScoreCalExample,
    ScoreTrainConfig, ScoreTrainExample,
};
use alr_serving::{
    AppState, ArtifactProfile, CalibrationMode, EvaluationDatasetConfig, Permission,
    PrincipalConfig, ServeConfig,
};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const IMPORTER_KEY: &str = "v9-4-importer-key-0123456789abcd";
const VALIDATOR_KEY: &str = "v9-4-validator-key-0123456789abc";
const PROMOTER_KEY: &str = "v9-4-promoter-key-0123456789ab";
const REVOKER_KEY: &str = "v9-4-revoker-key-0123456789abc";
const READER_KEY: &str = "v9-4-reader-key-0123456789abcdef";
const HMAC_KEY: &str = "v9-4-checkpoint-hmac-secret-2026";

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "alr-v9-4-runtime-{tag}-{}-{nanos}",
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
        notes: Some("v9.4 runtime fixture".into()),
    }
}

fn build_config(data_dir: &Path, auth_dir: Option<&Path>, eval_root: &Path) -> ServeConfig {
    let ds = eval_dataset(eval_root);
    let tenant = "tenant_v94".to_string();
    ServeConfig {
        evaluation_datasets: vec![ds],
        port: 0,
        data_dir: data_dir.to_path_buf(),
        api_key: None,
        principals: vec![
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
        revocation_authority_id: "v94-authority".into(),
        revocation_hmac_key: Some(HMAC_KEY.into()),
        capability_governance: alr_serving::CapabilityGovernanceMode::LegacyArtifactBundle,
        ..Default::default()
    }
}

fn severity_rubric_json() -> Value {
    json!({
        "rubric_id": "v94_sev",
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels": [
            "compliant: normal operation with zero impact",
            "watch: minor visual glitch quickly resolved",
            "deviation: moderate checkout latency",
            "outage: major outage blocking orders",
            "critical: severe data breach and fund loss"
        ]
    })
}

fn build_semantic_ka(tag: &str, with_v94_score: bool) -> Vec<u8> {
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
            epochs: 8,
            learning_rate: 0.03,
            repr_version: REPR_VERSION_V9_2,
            enable_contextual: true,
            enable_fusion: true,
            trained_on: "v94-runtime".into(),
            ..SemanticTrainConfig::default()
        },
    )
    .unwrap();
    let named = vec![
        ("dup_charge".to_string(), base_cands[0].clone()),
        ("cancel_wire".to_string(), base_cands[1].clone()),
        ("login_fail".to_string(), base_cands[2].clone()),
    ];
    let fit_id = vec![
        (
            "two debits appeared".into(),
            named.clone(),
            "dup_charge".into(),
        ),
        (
            "cancel wire now".into(),
            named.clone(),
            "cancel_wire".into(),
        ),
    ];
    fit_compact_reranker_v92(&mut base, &fit_id, &[], 2).unwrap();
    fit_router_v92(&mut base, &fit_id).unwrap();
    fit_factorized_heads_staged_v92(&mut base, &fit_id, &[], &fit_id, &[], 0.1, "v94", true)
        .unwrap();

    let rel_pairs = vec![
        V93RelationPair {
            premise: "The payment settled.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.92, 0.04, 0.04],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "The payment was declined.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.04, 0.92, 0.04],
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
            mlp_hidden: 24,
            epochs: 8,
            batch_size: 2,
            ..Default::default()
        },
    )
    .unwrap();
    let choice_fit = vec![
        V93ChoiceExample {
            query: "two debits hit checkout".into(),
            candidates: named.clone(),
            gold_label: Some("dup_charge".into()),
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "pizza pasta weather".into(),
            candidates: named,
            gold_label: None,
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.0,
        },
    ];
    fit_task_conditioned_choice_v93(
        &mut sem,
        &choice_fit,
        &choice_fit,
        V93ChoiceFitMode::T6FullV93,
    )
    .unwrap();

    if with_v94_score {
        let rb = parse_rubric(&severity_rubric_json()).unwrap();
        let train_ex = vec![
            ScoreTrainExample {
                query: "Normal operation with zero impact.".into(),
                rubric: rb.clone(),
                gold_level: 0,
                gold_norm: 0.0,
                teacher_probs: None,
                weight: 1.0,
            },
            ScoreTrainExample {
                query: "Severe data breach and fund loss.".into(),
                rubric: rb.clone(),
                gold_level: 4,
                gold_norm: 1.0,
                teacher_probs: None,
                weight: 1.0,
            },
        ];
        sem = train_v94_score_model(
            &sem,
            &train_ex,
            &ScoreTrainConfig {
                epochs: 12,
                ..Default::default()
            },
        )
        .unwrap();
        let cal_ex = vec![
            ScoreCalExample {
                query: "Normal operation with zero impact.".into(),
                rubric: rb.clone(),
                gold_norm: 0.0,
                expect_abstain: false,
            },
            ScoreCalExample {
                query: "Severe data breach and fund loss.".into(),
                rubric: rb,
                gold_norm: 1.0,
                expect_abstain: false,
            },
        ];
        calibrate_v94_score_model(&mut sem, &cal_ex).unwrap();
        fit_v94_decoupled_choice(&mut sem, &choice_fit, &choice_fit).unwrap();
    }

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

    let mut caps = BTreeSet::from([
        Capability::ClosedWorld,
        Capability::Choice,
        Capability::Noul,
        Capability::Compressed,
        Capability::OpenWorld,
        Capability::Calibrated,
        Capability::SemanticRepresentation,
    ]);
    if with_v94_score {
        caps.insert(Capability::Score);
    }

    let mut art = KnowledgeArtifact::new(
        caps,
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
            source_revision: "v9.4".into(),
            dataset_revision: "test".into(),
            created_at: "2026-12-01T00:00:00Z".into(),
            pipeline: "v94-runtime-test".into(),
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
    art.to_bytes().expect("encode alrka1")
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

async fn promote_bytes(state: Arc<AppState>, inbox: &Path, id: &str, bytes: &[u8]) {
    std::fs::write(inbox.join(format!("{id}.alrka")), bytes).unwrap();
    for (path, key, body) in [
        (
            "/v1/artifacts/import",
            IMPORTER_KEY,
            json!({ "path": format!("{id}.alrka"), "artifact_id": id }),
        ),
        (
            "/v1/artifacts/validate",
            VALIDATOR_KEY,
            json!({ "artifact_id": id }),
        ),
        (
            "/v1/artifacts/promote",
            PROMOTER_KEY,
            json!({ "artifact_id": id }),
        ),
    ] {
        let (st, res) = call_app(state.clone(), "POST", path, Some(key), Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{path}: {res}");
    }
}

#[tokio::test]
async fn v9_4_score_runtime_capability_and_mcp_parity() {
    let root = temp_dir("score");
    let data_dir = root.join("live");
    let auth_dir = root.join("authority");
    let eval_root = root.join("eval");
    std::fs::create_dir_all(&auth_dir).unwrap();
    let state =
        Arc::new(AppState::new(build_config(&data_dir, Some(&auth_dir), &eval_root)).unwrap());
    state.warm_up().unwrap();

    // 1. Pre-promotion fallback uses `structural_v94_fallback` with action_authorized = false
    let (st0, pre_score) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({
            "state": "Major outage blocking orders right now.",
            "criteria": severity_rubric_json()
        })),
    )
    .await;
    assert_eq!(st0, StatusCode::OK);
    assert_eq!(pre_score["representation_mode"], "structural_v94_fallback");
    assert_eq!(pre_score["score_capability_declared"], false);
    assert_eq!(pre_score["action_authorized"], false);

    let inbox = data_dir.join("artifacts").join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();

    // 2. Promoting a V9.3 artifact (SemanticRepresentation WITHOUT Capability::Score) MUST NOT enable semantic Score!
    let v93_bytes = build_semantic_ka("v93-no-score", false);
    promote_bytes(state.clone(), &inbox, "v93-no-score", &v93_bytes).await;
    let (st_v93_score, v93_score) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({
            "state": "Major outage blocking orders right now.",
            "criteria": severity_rubric_json()
        })),
    )
    .await;
    assert_eq!(st_v93_score, StatusCode::OK);
    assert_eq!(v93_score["representation_mode"], "structural_v94_fallback");
    assert_eq!(v93_score["score_capability_declared"], false);
    assert_eq!(v93_score["action_authorized"], false);

    // 3. Tampered V9.4 artifact is rejected on import
    let v94_bytes = build_semantic_ka("v94-live-score", true);
    let mut corrupt = v94_bytes.clone();
    let clen = corrupt.len();
    corrupt[clen - 9] ^= 0x3C;
    std::fs::write(inbox.join("v94-corrupt.alrka"), &corrupt).unwrap();
    let (st_bad, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/import",
        Some(IMPORTER_KEY),
        Some(json!({ "path": "v94-corrupt.alrka", "artifact_id": "v94-corrupt" })),
    )
    .await;
    assert_ne!(st_bad, StatusCode::OK);

    // 4. Promote valid V9.4 artifact WITH Capability::Score + SemanticRepresentation
    promote_bytes(state.clone(), &inbox, "v94-live-score", &v94_bytes).await;
    let (st_s, sem_score) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({
            "state": "Severe data breach and fund loss reported today.",
            "criteria": severity_rubric_json(),
            "consistency": "strong"
        })),
    )
    .await;
    assert_eq!(st_s, StatusCode::OK, "v94 rest score: {sem_score}");
    assert_eq!(sem_score["representation_mode"], "semantic_alrka1_v94");
    assert_eq!(sem_score["score_capability_declared"], true);
    assert_eq!(sem_score["action_authorized"], false);
    assert_eq!(sem_score["abstained"], false);
    assert!(sem_score["score"].as_f64().unwrap() > 2.5);

    // MCP `alr.dynamic.score` matches REST identically
    let (st_mcp, mcp_resp) = call_app(
        state.clone(),
        "POST",
        "/mcp",
        Some(READER_KEY),
        Some(json!({
            "jsonrpc": "2.0",
            "id": 94,
            "method": "tools/call",
            "params": {
                "name": "alr.dynamic.score",
                "arguments": {
                    "state": "Severe data breach and fund loss reported today.",
                    "criteria": severity_rubric_json(),
                    "consistency": "strong"
                }
            }
        })),
    )
    .await;
    assert_eq!(st_mcp, StatusCode::OK);
    let mcp_score = &mcp_resp["result"];
    assert_eq!(mcp_score["representation_mode"], "semantic_alrka1_v94");
    assert_eq!(mcp_score["score"], sem_score["score"]);
    assert_eq!(mcp_score["action_authorized"], false);

    // Multi-criteria over REST `/v1/dynamic/score` + OOD abstention
    let mc_criteria = json!({
        "rubric_id": "mc_live",
        "min": 0.0,
        "max": 100.0,
        "criteria": [
            { "criterion_id": "severity", "weight": 1.0, "critical": true, "rubric": severity_rubric_json() },
            { "criterion_id": "safety", "weight": 2.0, "critical": false, "rubric": severity_rubric_json() }
        ]
    });
    let (st_mc, mc_resp) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({ "state": "Severe data breach and fund loss.", "criteria": mc_criteria })),
    )
    .await;
    assert_eq!(st_mc, StatusCode::OK, "mc={mc_resp}");
    assert_eq!(mc_resp["multi_criteria"], true);
    assert_eq!(mc_resp["action_authorized"], false);

    let (st_ood, ood_resp) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({ "state": "zzz qqq", "criteria": severity_rubric_json() })),
    )
    .await;
    assert_eq!(st_ood, StatusCode::OK);
    assert_eq!(ood_resp["abstained"], true);
    assert_eq!(ood_resp["action_authorized"], false);

    // Revocation restores structural fallback
    let (st_rev, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/revoke",
        Some(REVOKER_KEY),
        Some(json!({ "artifact_id": "v94-live-score", "reason": "v94 runtime test" })),
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK);
    let (st_after, after_score) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({
            "state": "Major outage blocking orders right now.",
            "criteria": severity_rubric_json()
        })),
    )
    .await;
    assert_eq!(st_after, StatusCode::OK);
    assert_eq!(
        after_score["representation_mode"],
        "structural_v94_fallback"
    );
    assert_eq!(after_score["action_authorized"], false);
}
