//! V9.5 Mandatory Governed Capability Activation & Score Acceptance Isolation Suite (§6 & §7).
//!
//! Verifies all 17 capability isolation invariants across REST and MCP under the default
//! `CapabilityGovernanceMode::Strict` policy, plus post-fix Score prefix/cross-lingual
//! abstention behavior and explicit opt-in legacy compatibility.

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
    AppState, ArtifactProfile, CalibrationMode, CapabilityFallbackPolicy, CapabilityGovernanceMode,
    CapabilityPoliciesConfig, CapabilityPolicyConfig, EvaluationDatasetConfig, EvidenceMode,
    Permission, PrincipalConfig, ServeConfig,
};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const IMPORTER_KEY: &str = "v9-5-importer-key-0123456789abcd";
const VALIDATOR_KEY: &str = "v9-5-validator-key-0123456789abc";
const PROMOTER_KEY: &str = "v9-5-promoter-key-0123456789ab";
const REVOKER_KEY: &str = "v9-5-revoker-key-0123456789abc";
const READER_KEY: &str = "v9-5-reader-key-0123456789abcdef";
const HMAC_KEY: &str = "v9-5-checkpoint-hmac-secret-2026";
const EVALUATOR_HMAC: &str = "v9-5-evaluator-hmac-secret-2026";

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "alr-v9-5-capgov-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn severity_rubric_json() -> Value {
    json!({
        "rubric_id": "incident_sev_v95",
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels": [
            "compliant: normal operation with zero impact",
            "watch: minor ui glitch quickly resolved",
            "deviation: delayed processing affecting orders",
            "outage: major service block halting checkout",
            "critical: severe fund loss or customer data breach"
        ]
    })
}

fn sts_rubric_json() -> Value {
    json!({
        "rubric_id": "sts_pair_v95",
        "direction": "ascending",
        "min": 1.0,
        "max": 3.0,
        "levels": [
            "completely unrelated sentences",
            "partially overlapping meaning",
            "completely equivalent meaning"
        ]
    })
}

fn write_dataset(
    dir: &Path,
    filename: &str,
    dataset_id: &str,
    lines: Vec<String>,
) -> EvaluationDatasetConfig {
    std::fs::create_dir_all(dir).expect("eval dir");
    let body = lines.join("\n") + "\n";
    let path = dir.join(filename);
    std::fs::write(&path, body.as_bytes()).expect("eval write");
    EvaluationDatasetConfig {
        dataset_id: dataset_id.to_string(),
        path,
        sha256: sha256_hex(body.as_bytes()),
        split: "operational_eval".to_string(),
        notes: Some(format!("v9.5 test fixture {dataset_id}")),
    }
}

fn all_datasets(eval_root: &Path) -> Vec<EvaluationDatasetConfig> {
    let mut art_lines = Vec::new();
    for i in 0..80 {
        let (text, label) = if i % 2 == 0 {
            ("refund please", "refund")
        } else {
            ("card please", "card")
        };
        art_lines.push(json!({"text": text, "label": label, "is_oos": false}).to_string());
    }
    for i in 0..40 {
        art_lines.push(
            json!({"text": format!("weather {i}"), "label": "oos", "is_oos": true}).to_string(),
        );
    }
    let ds_art = write_dataset(eval_root, "artifact_eval.jsonl", "fixture", art_lines);

    let choice_cands = json!([
        {"label": "dup_charge", "description": "customer charged twice duplicate debit on credit card"},
        {"label": "cancel_wire", "description": "cancel outgoing wire bank transfer immediately"},
        {"label": "login_fail", "description": "cannot log into portal account locked"}
    ]);
    let ds_choice = write_dataset(
        eval_root,
        "choice_eval.jsonl",
        "cap_choice_eval",
        vec![
            json!({"state": "customer charged twice duplicate debit on credit card", "candidates": choice_cands, "gold_label": "dup_charge"}).to_string(),
            json!({"state": "cancel outgoing wire bank transfer immediately", "candidates": choice_cands, "gold_label": "cancel_wire"}).to_string(),
            json!({"state": "cannot log into portal account locked", "candidates": choice_cands, "gold_label": "login_fail"}).to_string(),
            json!({"state": "rainy mountain forecast thunderstorm tomorrow", "candidates": choice_cands, "gold_label": null}).to_string(),
        ],
    );

    let ds_noul = write_dataset(
        eval_root,
        "noul_eval.jsonl",
        "cap_noul_eval",
        vec![
            json!({"state": "The payment settled.", "proposition": "The payment settled.", "label": "TRUE"}).to_string(),
            json!({"state": "The payment was declined.", "proposition": "The payment settled.", "label": "FALSE"}).to_string(),
            json!({"state": "Tomorrow will be sunny in Lisbon.", "proposition": "The payment settled.", "label": "UNKNOWN"}).to_string(),
        ],
    );

    let rb = severity_rubric_json();
    let ds_score = write_dataset(
        eval_root,
        "score_eval.jsonl",
        "cap_score_eval",
        vec![
            json!({"state": "Normal operation with zero impact today.", "rubric": rb, "target_norm": 0.0, "ood": false}).to_string(),
            json!({"state": "Severe fund loss and customer data breach detected.", "rubric": rb, "target_norm": 1.0, "ood": false}).to_string(),
            json!({"state": "bananas orbit astronomy Tuesday", "rubric": rb, "ood": true}).to_string(),
        ],
    );

    let sts_rb = sts_rubric_json();
    let ds_sts = write_dataset(
        eval_root,
        "score_sts_eval.jsonl",
        "cap_score_sts_eval",
        vec![
            json!({"premise": "completely equivalent meaning payment settled", "hypothesis": "completely equivalent meaning payment settled", "rubric": sts_rb, "target_norm": 1.0, "ood": false}).to_string(),
            json!({"premise": "completely unrelated sentences declined", "hypothesis": "tomorrow weather sunny", "rubric": sts_rb, "target_norm": 0.0, "ood": false}).to_string(),
        ],
    );

    vec![ds_art, ds_choice, ds_noul, ds_score, ds_sts]
}

fn permissive_policies(fallback: CapabilityFallbackPolicy) -> CapabilityPoliciesConfig {
    let mut choice = CapabilityPolicyConfig::default_choice();
    choice.min_accuracy = 0.50;
    choice.max_far = 0.50;
    choice.fallback_policy = fallback;

    let mut noul = CapabilityPolicyConfig::default_noul();
    noul.min_accuracy = 0.50;
    noul.max_far = 0.50;
    noul.max_ece = 0.65;
    noul.fallback_policy = fallback;

    let mut score = CapabilityPolicyConfig::default_score();
    score.min_accuracy = 0.40;
    score.min_exact_agreement = 0.40;
    score.max_mae = 0.60;
    score.max_ece = 0.65;
    score.min_ood_abstention = 0.40;
    score.allowed_task_profiles = vec!["default".into(), "sts_pair".into()];
    score.fallback_policy = fallback;

    CapabilityPoliciesConfig {
        choice,
        noul,
        score,
    }
}

fn build_strict_config(
    data_dir: &Path,
    auth_dir: Option<&Path>,
    eval_root: &Path,
    policies: CapabilityPoliciesConfig,
) -> ServeConfig {
    let tenant = "tenant_v95".to_string();
    ServeConfig {
        evaluation_datasets: all_datasets(eval_root),
        evaluators: vec![alr_serving::EvaluatorConfig {
            evaluator_id: "eval-svc-1".into(),
            revision: "rev-1".into(),
            key: EVALUATOR_HMAC.into(),
        }],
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
                permissions: vec![Permission::Infer, Permission::Promote],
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
        max_body_bytes: 4 * 1024 * 1024,
        request_timeout: Duration::from_secs(20),
        revocation_authority_dir: auth_dir.map(Path::to_path_buf),
        revocation_require_authority: auth_dir.is_some(),
        revocation_authority_id: "v95-authority".into(),
        revocation_hmac_key: Some(HMAC_KEY.into()),
        capability_policies: policies,
        // Intentionally relies on `ServeConfig::default().capability_governance == Strict`!
        ..Default::default()
    }
}

fn build_ka_with_caps(
    tag: &str,
    declare_choice: bool,
    declare_noul: bool,
    declare_score: bool,
) -> Vec<u8> {
    let base_cands = vec![
        "customer charged twice duplicate debit on credit card".to_string(),
        "cancel outgoing wire bank transfer immediately".to_string(),
        "cannot log into portal account locked".to_string(),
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
            epochs: 6,
            learning_rate: 0.03,
            repr_version: REPR_VERSION_V9_2,
            enable_contextual: true,
            enable_fusion: true,
            trained_on: "v95-capgov".into(),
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
            "charged twice credit card".into(),
            named.clone(),
            "dup_charge".into(),
        ),
        (
            "cancel wire transfer".into(),
            named.clone(),
            "cancel_wire".into(),
        ),
        (
            "portal locked cannot log".into(),
            named.clone(),
            "login_fail".into(),
        ),
    ];
    fit_compact_reranker_v92(&mut base, &fit_id, &[], 2).unwrap();
    fit_router_v92(&mut base, &fit_id).unwrap();
    fit_factorized_heads_staged_v92(&mut base, &fit_id, &[], &fit_id, &[], 0.1, "v95", true)
        .unwrap();

    let rel_pairs = vec![
        V93RelationPair {
            premise: "The payment settled.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.95, 0.025, 0.025],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "The wire transfer completed.".into(),
            hypothesis: "The wire transfer completed.".into(),
            target_probs: [0.95, 0.025, 0.025],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "The payment was declined.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.025, 0.95, 0.025],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "The wire was rejected.".into(),
            hypothesis: "The wire completed.".into(),
            target_probs: [0.025, 0.95, 0.025],
            weight: 1.0,
        },
        V93RelationPair {
            premise: "Tomorrow will be sunny in Lisbon.".into(),
            hypothesis: "The payment settled.".into(),
            target_probs: [0.025, 0.025, 0.95],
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
            epochs: 28,
            batch_size: 2,
            ..Default::default()
        },
    )
    .unwrap();
    let choice_fit = vec![
        V93ChoiceExample {
            query: "charged twice duplicate debit credit card".into(),
            candidates: named.clone(),
            gold_label: Some("dup_charge".into()),
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "cancel outgoing wire bank transfer".into(),
            candidates: named.clone(),
            gold_label: Some("cancel_wire".into()),
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.0,
        },
        V93ChoiceExample {
            query: "rainy mountain forecast".into(),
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

    let rb = parse_rubric(&severity_rubric_json()).unwrap();
    let sts_rb = parse_rubric(&sts_rubric_json()).unwrap();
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
            query: "Severe fund loss and customer data breach.".into(),
            rubric: rb.clone(),
            gold_level: 4,
            gold_norm: 1.0,
            teacher_probs: None,
            weight: 1.0,
        },
        ScoreTrainExample {
            query: "The payment was declined. Tomorrow will be sunny in Lisbon.".into(),
            rubric: sts_rb.clone(),
            gold_level: 0,
            gold_norm: 0.0,
            teacher_probs: Some(vec![0.94, 0.04, 0.02]),
            weight: 1.0,
        },
        ScoreTrainExample {
            query: "completely equivalent meaning The payment settled.".into(),
            rubric: sts_rb.clone(),
            gold_level: 2,
            gold_norm: 1.0,
            teacher_probs: Some(vec![0.02, 0.04, 0.94]),
            weight: 1.0,
        },
    ];
    sem = train_v94_score_model(
        &sem,
        &train_ex,
        &ScoreTrainConfig {
            epochs: 20,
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
            query: "Severe fund loss and customer data breach.".into(),
            rubric: rb,
            gold_norm: 1.0,
            expect_abstain: false,
        },
    ];
    calibrate_v94_score_model(&mut sem, &cal_ex).unwrap();
    fit_v94_decoupled_choice(&mut sem, &choice_fit, &choice_fit).unwrap();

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
        Capability::Compressed,
        Capability::OpenWorld,
        Capability::Calibrated,
        Capability::SemanticRepresentation,
    ]);
    if declare_choice {
        caps.insert(Capability::Choice);
    }
    if declare_noul {
        caps.insert(Capability::Noul);
    }
    if declare_score {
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
                positive_rows: 80,
                negative_rows: 40,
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
            source_revision: "v9.5".into(),
            dataset_revision: "test".into(),
            created_at: "2026-12-01T00:00:00Z".into(),
            pipeline: "v95-capgov-test".into(),
            train_rows: 30,
            calibration_rows: 80,
            validation_rows: 120,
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
        samples: 80,
        fitted_on: "calibration".into(),
        classifier_sha256: art.classifier_sha256(),
    });
    art.to_bytes().expect("encode ka")
}

async fn call_app(
    state: Arc<AppState>,
    method: &str,
    path: &str,
    api_key: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let app = alr_serving::rest::router(state);
    let mut builder = Request::builder().method(method).uri(path);
    if let Some(key) = api_key {
        builder = builder.header("authorization", format!("Bearer {key}"));
    }
    let req = if let Some(b) = body {
        builder
            .header("content-type", "application/json")
            .body(Body::from(b.to_string()))
            .unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    };
    let resp = app.oneshot(req).await.expect("oneshot");
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 4 * 1024 * 1024)
        .await
        .expect("read body");
    let parsed = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&bytes).to_string() }));
    (status, parsed)
}

async fn promote_bytes(state: Arc<AppState>, inbox: &Path, id: &str, bytes: &[u8]) -> String {
    let sha = sha256_hex(bytes);
    let fname = format!("{id}.alrka");
    std::fs::write(inbox.join(&fname), bytes).unwrap();
    for (path, key, body) in [
        (
            "/v1/artifacts/import",
            IMPORTER_KEY,
            json!({"path": fname, "artifact_id": id}),
        ),
        (
            "/v1/artifacts/validate",
            VALIDATOR_KEY,
            json!({
                "artifact_id": id,
                "evidence": {
                    "artifact_sha256": sha,
                    "dataset_id": "fixture",
                    "split": "operational_eval",
                    "evaluator_id": "eval-svc-1",
                    "evaluator_revision": "rev-1",
                    "counts": { "tp_or_known": 80, "fp": 0, "fn": 0, "oos_total": 40, "oos_accepted": 0 },
                    "metrics": { "accuracy": 1.0, "far": 0.0, "ece": 0.02, "brier": 0.04 },
                    "signature_hex": ""
                }
            }),
        ),
        (
            "/v1/artifacts/promote",
            PROMOTER_KEY,
            json!({"artifact_id": id}),
        ),
    ] {
        let (st, res) = call_app(state.clone(), "POST", path, Some(key), Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{path}: {res}");
    }
    sha
}

async fn validate_and_approve_cap(
    state: Arc<AppState>,
    sha: &str,
    cap: &str,
    domain: &str,
    task_profile: &str,
    dataset_id: &str,
) {
    let (stv, resv) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/capabilities/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "artifact_sha256": sha,
            "tenant": "tenant_v95",
            "domain": domain,
            "capability": cap,
            "task_profile": task_profile,
            "dataset_id": dataset_id,
            "split": "operational_eval",
            "evaluator_id": "eval-svc-1",
            "evaluator_revision": "rev-1"
        })),
    )
    .await;
    assert_eq!(stv, StatusCode::OK, "validate {cap}: {resv}");
    assert_eq!(
        resv["passed_policy"], true,
        "policy failed for {cap}: {resv}"
    );

    let (sta, resa) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/capabilities/approve",
        Some(PROMOTER_KEY),
        Some(json!({
            "artifact_sha256": sha,
            "capability": cap,
            "domain": domain,
            "task_profile": task_profile
        })),
    )
    .await;
    assert_eq!(sta, StatusCode::OK, "approve {cap}: {resa}");
    assert_eq!(resa["capability_state"]["authorized"], true);
}

fn choice_payload(domain: Option<&str>, task_profile: Option<&str>) -> Value {
    let mut obj = json!({
        "state": "customer charged twice duplicate debit on credit card",
        "criteria": {
            "dup_charge": "customer charged twice duplicate debit on credit card",
            "cancel_wire": "cancel outgoing wire bank transfer immediately",
            "login_fail": "cannot log into portal account locked"
        }
    });
    if let Some(d) = domain {
        obj["domain"] = json!(d);
    }
    if let Some(p) = task_profile {
        obj["task_profile"] = json!(p);
    }
    obj
}

fn noul_payload(domain: Option<&str>) -> Value {
    let mut obj = json!({
        "state": "The payment settled.",
        "proposition": "The payment settled."
    });
    if let Some(d) = domain {
        obj["domain"] = json!(d);
    }
    obj
}

fn score_payload(domain: Option<&str>, task_profile: Option<&str>) -> Value {
    let mut obj = json!({
        "state": "Severe fund loss and customer data breach detected.",
        "criteria": severity_rubric_json()
    });
    if let Some(d) = domain {
        obj["domain"] = json!(d);
    }
    if let Some(p) = task_profile {
        obj["task_profile"] = json!(p);
    }
    obj
}

async fn call_mcp_tool(
    state: Arc<AppState>,
    key: &str,
    name: &str,
    arguments: Value,
) -> (StatusCode, Value) {
    call_app(
        state,
        "POST",
        "/mcp",
        Some(key),
        Some(json!({
            "jsonrpc": "2.0",
            "id": 95,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        })),
    )
    .await
}

#[tokio::test]
async fn test_01_to_03_unqualified_capabilities_never_activate_on_artifact_promote() {
    assert_eq!(
        ServeConfig::default().capability_governance,
        CapabilityGovernanceMode::Strict,
        "default governance must strictly isolate capabilities"
    );
    let root = temp_dir("t01_03");
    let data = root.join("live");
    let auth = root.join("auth");
    let eval = root.join("eval");
    let inbox = data.join("artifacts").join("inbox");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::create_dir_all(&inbox).unwrap();
    let cfg = build_strict_config(
        &data,
        Some(&auth),
        &eval,
        permissive_policies(CapabilityFallbackPolicy::FallbackToBaseline),
    );
    let state = Arc::new(AppState::new(cfg).unwrap());
    state.warm_up().unwrap();

    // Case 1: Noul-only artifact promoted -> Choice MUST NOT become semantic_alrka1 (REST + MCP).
    let b_noul = build_ka_with_caps("noul-only", false, true, false);
    let sha1 = promote_bytes(state.clone(), &inbox, "noul-only", &b_noul).await;
    validate_and_approve_cap(
        state.clone(),
        &sha1,
        "noul",
        "default",
        "default",
        "cap_noul_eval",
    )
    .await;

    let (_, rc) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(choice_payload(None, None)),
    )
    .await;
    assert_eq!(
        rc["representation_mode"], "lexical_r0",
        "unqualified Choice ran semantic: {rc}"
    );
    assert_eq!(rc["capability_authorized"], false);
    assert_eq!(rc["action_authorized"], false);
    let (_, mc) = call_mcp_tool(
        state.clone(),
        READER_KEY,
        "alr.dynamic.choice",
        choice_payload(None, None),
    )
    .await;
    assert_eq!(mc["result"]["representation_mode"], "lexical_r0");
    assert_eq!(mc["result"]["capability_authorized"], false);
    // While Noul IS authorized:
    let (_, rn) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/noul",
        Some(READER_KEY),
        Some(noul_payload(None)),
    )
    .await;
    assert_eq!(rn["representation_mode"], "semantic_alrka1");
    assert_eq!(rn["capability_authorized"], true);

    // Case 2: Score-only artifact promoted -> Noul MUST NOT use semantic Noul.
    let b_score = build_ka_with_caps("score-only", false, false, true);
    let sha2 = promote_bytes(state.clone(), &inbox, "score-only", &b_score).await;
    validate_and_approve_cap(
        state.clone(),
        &sha2,
        "score",
        "default",
        "default",
        "cap_score_eval",
    )
    .await;
    let (_, rn2) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/noul",
        Some(READER_KEY),
        Some(noul_payload(None)),
    )
    .await;
    assert_eq!(rn2["representation_mode"], "evidence_v87");
    assert_eq!(rn2["capability_authorized"], false);
    let (_, mn2) = call_mcp_tool(
        state.clone(),
        READER_KEY,
        "alr.dynamic.noul",
        noul_payload(None),
    )
    .await;
    assert_eq!(mn2["result"]["representation_mode"], "evidence_v87");
    assert_eq!(mn2["result"]["capability_authorized"], false);

    // Case 3: Choice+Noul artifact promoted -> Score MUST NOT use semantic_alrka1_v94.
    let b_cn = build_ka_with_caps("choice-noul", true, true, false);
    let sha3 = promote_bytes(state.clone(), &inbox, "choice-noul", &b_cn).await;
    validate_and_approve_cap(
        state.clone(),
        &sha3,
        "choice",
        "default",
        "default",
        "cap_choice_eval",
    )
    .await;
    let (_, rs3) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(score_payload(None, None)),
    )
    .await;
    assert_eq!(rs3["representation_mode"], "structural_v94_fallback");
    assert_eq!(rs3["capability_authorized"], false);
    let (_, ms3) = call_mcp_tool(
        state.clone(),
        READER_KEY,
        "alr.dynamic.score",
        score_payload(None, None),
    )
    .await;
    assert_eq!(
        ms3["result"]["representation_mode"],
        "structural_v94_fallback"
    );
    assert_eq!(ms3["result"]["capability_authorized"], false);
}

#[tokio::test]
async fn test_04_and_05_threshold_failure_and_corrupt_evidence_isolate_capabilities() {
    let root = temp_dir("t04_05");
    let data = root.join("live");
    let auth = root.join("auth");
    let eval = root.join("eval");
    let inbox = data.join("artifacts").join("inbox");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::create_dir_all(&inbox).unwrap();
    let mut pol = permissive_policies(CapabilityFallbackPolicy::FallbackToBaseline);
    pol.choice.min_accuracy = 0.999; // Force policy threshold failure on Choice while Noul passes!
    let mut pol2 = pol.clone();
    pol2.choice.min_accuracy = 0.50;

    // First insert a deliberately impossible threshold (`far < 0.0`? No, min_accuracy > actual/or fail threshold via signed? Wait: Choice min_accuracy=0.999 if <1.0).
    // On this synthetic 3-row choice eval let's add a tough policy (`max_far = -0.0` isn't valid -> set `min_accuracy = 1.0` AND use negative/bad eval? Wait: set `choice.min_exact_agreement` is score-only, so write a failing row in choice dataset OR set `evidence_mode = Signed`? Wait even simpler: add a bad row to choice_eval!)
    let mut cfg = build_strict_config(&data, Some(&auth), &eval, pol);
    // Append an unresolvable choice row so computed choice accuracy is <= 0.75 < 0.999
    let choice_path = cfg.evaluation_datasets[1].path.clone();
    let mut txt = std::fs::read_to_string(&choice_path).unwrap();
    txt.push_str(&json!({"state": "completely garbled ambiguous nonmatching xqz", "candidates": ["a", "b"], "gold_label": "a"}).to_string());
    txt.push('\n');
    std::fs::write(&choice_path, txt.as_bytes()).unwrap();
    cfg.evaluation_datasets[1].sha256 = sha256_hex(txt.as_bytes());

    let state = Arc::new(AppState::new(cfg).unwrap());
    state.warm_up().unwrap();
    let sha = promote_bytes(
        state.clone(),
        &inbox,
        "partial-qual",
        &build_ka_with_caps("partial-qual", true, true, true),
    )
    .await;

    // Test #4: Choice fails threshold -> evaluated=true, passed_policy=false, approve rejected!
    let (stc, resc) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/capabilities/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "artifact_sha256": sha,
            "tenant": "tenant_v95",
            "domain": "default",
            "capability": "choice",
            "task_profile": "default",
            "dataset_id": "cap_choice_eval",
            "split": "operational_eval",
            "evaluator_id": "eval-svc-1",
            "evaluator_revision": "rev-1"
        })),
    )
    .await;
    assert_eq!(stc, StatusCode::OK);
    assert_eq!(resc["evaluated"], true);
    assert_eq!(resc["passed_policy"], false);
    assert_eq!(resc["authorized"], false);

    let (stapp, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/capabilities/approve",
        Some(PROMOTER_KEY),
        Some(json!({ "capability": "choice", "domain": "default" })),
    )
    .await;
    assert_ne!(stapp, StatusCode::OK);

    // Noul passes and activates independently!
    validate_and_approve_cap(
        state.clone(),
        &sha,
        "noul",
        "default",
        "default",
        "cap_noul_eval",
    )
    .await;
    let (_, rn) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/noul",
        Some(READER_KEY),
        Some(noul_payload(None)),
    )
    .await;
    assert_eq!(rn["capability_authorized"], true);
    let (_, rc) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(choice_payload(None, None)),
    )
    .await;
    assert_eq!(rc["capability_authorized"], false);

    // Test #5: Corrupted/untrusted Score evidence rejected without harming Noul!
    let (st_bad_ds, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/capabilities/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "artifact_sha256": sha,
            "tenant": "tenant_v95",
            "domain": "default",
            "capability": "score",
            "task_profile": "default",
            "dataset_id": "missing_dataset",
            "split": "operational_eval",
            "evaluator_id": "eval-svc-1",
            "evaluator_revision": "rev-1"
        })),
    )
    .await;
    assert_ne!(st_bad_ds, StatusCode::OK);
    let (_, rn_still) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/noul",
        Some(READER_KEY),
        Some(noul_payload(None)),
    )
    .await;
    assert_eq!(rn_still["capability_authorized"], true);
}

#[tokio::test]
async fn test_06_to_15_revocation_scope_policy_dataset_generation_restart_parity_tamper_replay() {
    let root = temp_dir("t06_15");
    let data = root.join("live");
    let auth = root.join("auth");
    let eval = root.join("eval");
    let inbox = data.join("artifacts").join("inbox");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::create_dir_all(&inbox).unwrap();

    let cfg = build_strict_config(
        &data,
        Some(&auth),
        &eval,
        permissive_policies(CapabilityFallbackPolicy::FallbackToBaseline),
    );
    let sha = {
        let state = Arc::new(AppState::new(cfg.clone()).unwrap());
        state.warm_up().unwrap();
        let bytes = build_ka_with_caps("multi-cap", true, true, true);
        let sha = promote_bytes(state.clone(), &inbox, "multi-cap", &bytes).await;
        validate_and_approve_cap(
            state.clone(),
            &sha,
            "choice",
            "support",
            "default",
            "cap_choice_eval",
        )
        .await;
        validate_and_approve_cap(
            state.clone(),
            &sha,
            "noul",
            "default",
            "default",
            "cap_noul_eval",
        )
        .await;
        validate_and_approve_cap(
            state.clone(),
            &sha,
            "score",
            "default",
            "default",
            "cap_score_eval",
        )
        .await;

        // Test #7: Domain & task_profile mismatch (`support` authorized, `billing` and `default` NOT!)
        let (_, r_sup) = call_app(
            state.clone(),
            "POST",
            "/v1/dynamic/choice",
            Some(READER_KEY),
            Some(choice_payload(Some("support"), None)),
        )
        .await;
        assert_eq!(r_sup["capability_authorized"], true);
        let (_, r_bil) = call_app(
            state.clone(),
            "POST",
            "/v1/dynamic/choice",
            Some(READER_KEY),
            Some(choice_payload(Some("billing"), None)),
        )
        .await;
        assert_eq!(r_bil["capability_authorized"], false);
        assert_eq!(r_bil["representation_mode"], "lexical_r0");
        let (_, r_prof) = call_app(state.clone(), "POST", "/v1/dynamic/score", Some(READER_KEY), Some(json!({
            "premise": "Two kids play.", "hypothesis": "Two children play.", "criteria": sts_rubric_json(), "task_profile": "sts_pair"
        }))).await;
        assert_eq!(r_prof["capability_authorized"], false);

        // Test #12: REST & MCP parity + catalog capability states
        let (_, mcp_n) = call_mcp_tool(
            state.clone(),
            READER_KEY,
            "alr.dynamic.noul",
            noul_payload(None),
        )
        .await;
        assert_eq!(mcp_n["result"]["capability_authorized"], true);
        let (_, mcp_c_bil) = call_mcp_tool(
            state.clone(),
            READER_KEY,
            "alr.dynamic.choice",
            choice_payload(Some("billing"), None),
        )
        .await;
        assert_eq!(mcp_c_bil["result"]["capability_authorized"], false);
        let (_, cat) = call_app(
            state.clone(),
            "GET",
            "/v1/knowledge/catalog",
            Some(READER_KEY),
            None,
        )
        .await;
        let (_, mcat) = call_mcp_tool(
            state.clone(),
            READER_KEY,
            "alr.knowledge.catalog",
            json!({}),
        )
        .await;
        assert_eq!(
            cat["descriptors"][0]["metadata"]["capability_states"],
            mcat["result"]["descriptors"][0]["metadata"]["capability_states"]
        );

        // Test #13: Unauthorized role & separate accountability (validator cannot approve!)
        let (st_unauth, _) = call_app(
            state.clone(),
            "POST",
            "/v1/artifacts/capabilities/approve",
            Some(READER_KEY),
            Some(json!({"capability": "score", "domain": "billing"})),
        )
        .await;
        assert_eq!(st_unauth, StatusCode::FORBIDDEN);
        let (st_self, _) = call_app(
            state.clone(),
            "POST",
            "/v1/artifacts/capabilities/approve",
            Some(VALIDATOR_KEY),
            Some(json!({"capability": "noul", "domain": "default"})),
        )
        .await;
        assert_eq!(st_self, StatusCode::FORBIDDEN);

        // Test #15: Replay evidence across capabilities/datasets rejected under BOTH Signed and Either modes
        let (_, cap_stat) = call_app(
            state.clone(),
            "GET",
            "/v1/artifacts/capabilities/status",
            Some(READER_KEY),
            None,
        )
        .await;
        let mut fake_ev = alr_serving::capability_evidence::SubmittedCapabilityEvidence {
            artifact_sha256: sha.clone(),
            tenant: "tenant_v95".into(),
            domain: "default".into(),
            capability: "choice".into(),
            task_profile: "default".into(),
            dataset_id: "cap_score_eval".into(), // Score dataset submitted to Choice!
            split: "operational_eval".into(),
            evaluator_id: "eval-svc-1".into(),
            evaluator_revision: "rev-1".into(),
            operating_point: serde_json::from_value(
                cap_stat["evaluations"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|e| e["capability"] == "score")
                    .unwrap()["operating_point"]
                    .clone(),
            )
            .unwrap(),
            rubric: None,
            signature_hex: String::new(),
        };
        let pol_dig = cfg.capability_policies.policy_digest("score");
        let ds_sha = &cfg.evaluation_datasets[3].sha256;
        alr_serving::capability_evidence::sign_capability_evidence(
            &mut fake_ev,
            ds_sha,
            &pol_dig,
            EVALUATOR_HMAC,
        )
        .unwrap();
        let (st_replay, _) = call_app(
            state.clone(),
            "POST",
            "/v1/artifacts/capabilities/validate",
            Some(VALIDATOR_KEY),
            Some(json!(fake_ev)),
        )
        .await;
        assert_ne!(
            st_replay,
            StatusCode::OK,
            "cross-capability dataset/evidence replay must fail"
        );
        let mut signed_mismatch = fake_ev.clone();
        signed_mismatch.signature_hex = "00".repeat(32);
        let mut cfg_signed = cfg.clone();
        cfg_signed.evidence_mode = EvidenceMode::Either;
        cfg_signed.data_dir = root.join("live_signed_replay");
        let auth_signed = root.join("auth_signed_replay");
        std::fs::create_dir_all(&auth_signed).unwrap();
        cfg_signed.revocation_authority_dir = Some(auth_signed);
        let state_signed = Arc::new(AppState::new(cfg_signed).unwrap());
        state_signed.warm_up().unwrap();
        let inbox_s = root
            .join("live_signed_replay")
            .join("artifacts")
            .join("inbox");
        std::fs::create_dir_all(&inbox_s).unwrap();
        let sha_s = promote_bytes(state_signed.clone(), &inbox_s, "replay-s", &bytes).await;
        signed_mismatch.artifact_sha256 = sha_s;
        let (st_bad_sig, _) = call_app(
            state_signed,
            "POST",
            "/v1/artifacts/capabilities/validate",
            Some(VALIDATOR_KEY),
            Some(json!(signed_mismatch)),
        )
        .await;
        assert_ne!(
            st_bad_sig,
            StatusCode::OK,
            "tampered/replayed signature must fail"
        );

        // Test #6: Revoke Choice (`support`) -> Choice disabled on REST & MCP while Noul & Score stay active!
        let (st_rev, _) = call_app(
            state.clone(),
            "POST",
            "/v1/artifacts/capabilities/revoke",
            Some(REVOKER_KEY),
            Some(
                json!({"capability": "choice", "domain": "support", "reason": "choice regression"}),
            ),
        )
        .await;
        assert_eq!(st_rev, StatusCode::OK);
        let (_, rc_after) = call_app(
            state.clone(),
            "POST",
            "/v1/dynamic/choice",
            Some(READER_KEY),
            Some(choice_payload(Some("support"), None)),
        )
        .await;
        assert_eq!(rc_after["capability_authorized"], false);
        assert_eq!(rc_after["representation_mode"], "lexical_r0");
        let (_, mc_after) = call_mcp_tool(
            state.clone(),
            READER_KEY,
            "alr.dynamic.choice",
            choice_payload(Some("support"), None),
        )
        .await;
        assert_eq!(mc_after["result"]["capability_authorized"], false);
        let (_, rn_ok) = call_app(
            state.clone(),
            "POST",
            "/v1/dynamic/noul",
            Some(READER_KEY),
            Some(noul_payload(None)),
        )
        .await;
        assert_eq!(rn_ok["capability_authorized"], true);
        let (_, rs_ok) = call_app(
            state.clone(),
            "POST",
            "/v1/dynamic/score",
            Some(READER_KEY),
            Some(score_payload(None, None)),
        )
        .await;
        assert_eq!(rs_ok["capability_authorized"], true);
        sha
    };

    // Test #11: Crash/restart recovery preserves revoked Choice & authorized Noul/Score
    {
        let state_restarted = Arc::new(AppState::new(cfg.clone()).unwrap());
        state_restarted.warm_up().unwrap();
        let (_, rc) = call_app(
            state_restarted.clone(),
            "POST",
            "/v1/dynamic/choice",
            Some(READER_KEY),
            Some(choice_payload(Some("support"), None)),
        )
        .await;
        assert_eq!(rc["capability_authorized"], false);
        let (_, rn) = call_app(
            state_restarted.clone(),
            "POST",
            "/v1/dynamic/noul",
            Some(READER_KEY),
            Some(noul_payload(None)),
        )
        .await;
        assert_eq!(rn["capability_authorized"], true);
        let (_, rs) = call_app(
            state_restarted.clone(),
            "POST",
            "/v1/dynamic/score",
            Some(READER_KEY),
            Some(score_payload(None, None)),
        )
        .await;
        assert_eq!(rs["capability_authorized"], true);
    }

    // Test #8: Policy digest change invalidates Noul grant upon restart with tightened policy!
    {
        let mut cfg_tight = cfg.clone();
        cfg_tight.capability_policies.noul.min_accuracy = 0.99;
        let state_policy = Arc::new(AppState::new(cfg_tight).unwrap());
        state_policy.warm_up().unwrap();
        let (_, rn) = call_app(
            state_policy.clone(),
            "POST",
            "/v1/dynamic/noul",
            Some(READER_KEY),
            Some(noul_payload(None)),
        )
        .await;
        assert_eq!(rn["capability_authorized"], false);
        let (_, rs) = call_app(
            state_policy.clone(),
            "POST",
            "/v1/dynamic/score",
            Some(READER_KEY),
            Some(score_payload(None, None)),
        )
        .await;
        assert_eq!(rs["capability_authorized"], true);
    }

    // Test #9: Evaluation dataset digest change invalidates Score grant immediately!
    let backup_score_ds = std::fs::read(&cfg.evaluation_datasets[3].path).unwrap();
    {
        let state = Arc::new(AppState::new(cfg.clone()).unwrap());
        state.warm_up().unwrap();
        std::fs::write(
            &cfg.evaluation_datasets[3].path,
            b"{\"state\":\"tampered\",\"rubric\":{},\"target_norm\":0.0}\n",
        )
        .unwrap();
        let (_, rs) = call_app(
            state.clone(),
            "POST",
            "/v1/dynamic/score",
            Some(READER_KEY),
            Some(score_payload(None, None)),
        )
        .await;
        assert_eq!(rs["capability_authorized"], false);
        assert!(
            rs["authorization_reason"]
                .as_str()
                .unwrap()
                .contains("digest"),
            "{rs}"
        );
    }
    std::fs::write(&cfg.evaluation_datasets[3].path, &backup_score_ds).unwrap();

    // Test #10: Generation/artifact switch invalidates old capability grants
    {
        let state = Arc::new(AppState::new(cfg.clone()).unwrap());
        state.warm_up().unwrap();
        let b2 = build_ka_with_caps("multi-cap-v2", true, true, true);
        let sha2 = promote_bytes(state.clone(), &inbox, "multi-cap-v2", &b2).await;
        assert_ne!(sha2, sha);
        let (_, rn) = call_app(
            state.clone(),
            "POST",
            "/v1/dynamic/noul",
            Some(READER_KEY),
            Some(noul_payload(None)),
        )
        .await;
        assert_eq!(rn["capability_authorized"], false);
    }

    // Test #14: Hand-edited tampered capability grant in registry.json quarantines runtime cleanly!
    {
        let reg_path = data.join("artifacts").join("registry.json");
        let mut reg_json: Value =
            serde_json::from_slice(&std::fs::read(&reg_path).unwrap()).unwrap();
        if let Some(grants) = reg_json
            .get_mut("capability_grants")
            .and_then(Value::as_array_mut)
        {
            if let Some(first) = grants.first_mut() {
                first["domain"] = json!("forged_domain");
            }
        }
        std::fs::write(&reg_path, serde_json::to_vec_pretty(&reg_json).unwrap()).unwrap();
        let state_tampered = Arc::new(AppState::new(cfg.clone()).unwrap());
        state_tampered.warm_up().unwrap();
        assert!(state_tampered.artifacts.is_quarantined());
        let (st, _) = call_app(
            state_tampered,
            "POST",
            "/v1/dynamic/noul",
            Some(READER_KEY),
            Some(noul_payload(None)),
        )
        .await;
        assert_eq!(st, StatusCode::LOCKED);
    }
}

#[tokio::test]
async fn test_16_and_17_strong_consistency_fallback_policies_and_score_prefix_fixes() {
    let root = temp_dir("t16_17");
    let data = root.join("live");
    let auth = root.join("auth");
    let eval = root.join("eval");
    let inbox = data.join("artifacts").join("inbox");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::create_dir_all(&inbox).unwrap();

    // Test #17a: `CapabilityFallbackPolicy::Abstain` abstains instead of falling back when unauthorized
    let cfg_abs = build_strict_config(
        &data,
        Some(&auth),
        &eval,
        permissive_policies(CapabilityFallbackPolicy::Abstain),
    );
    let state_abs = Arc::new(AppState::new(cfg_abs).unwrap());
    state_abs.warm_up().unwrap();
    let sha = promote_bytes(
        state_abs.clone(),
        &inbox,
        "abs-art",
        &build_ka_with_caps("abs-art", true, true, true),
    )
    .await;

    let (_, rc_abs) = call_app(
        state_abs.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(choice_payload(None, None)),
    )
    .await;
    assert_eq!(rc_abs["abstained"], true);
    assert_eq!(rc_abs["representation_mode"], "abstained_unauthorized");
    assert_eq!(rc_abs["capability_authorized"], false);
    assert_eq!(rc_abs["action_authorized"], false);

    let (_, rs_abs) = call_app(
        state_abs.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(score_payload(None, None)),
    )
    .await;
    assert_eq!(rs_abs["abstained"], true);
    assert_eq!(rs_abs["representation_mode"], "abstained_unauthorized");
    assert_eq!(rs_abs["action_authorized"], false);

    // Qualify Score on default profile ONLY, then test §7 Score prefix / cross-lingual fixes!
    validate_and_approve_cap(
        state_abs.clone(),
        &sha,
        "score",
        "default",
        "default",
        "cap_score_eval",
    )
    .await;

    // §7 Verification: `"Premise: "` prefix gibberish & unrelated cross-lingual MUST abstain!
    let (_, prefix_gib) = call_app(
        state_abs.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({
            "state": "Premise: bananas orbit galaxies on Tuesday || Hypothesis: unrelated astronomy",
            "criteria": severity_rubric_json()
        })),
    )
    .await;
    assert_eq!(
        prefix_gib["abstained"], true,
        "Premise prefix bypassed abstention! {prefix_gib}"
    );
    assert_eq!(prefix_gib["action_authorized"], false);

    let (_, xling_gib) = call_app(
        state_abs.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({
            "state": "nao para com bananas gastronomia astronomia hoje",
            "criteria": severity_rubric_json()
        })),
    )
    .await;
    assert_eq!(
        xling_gib["abstained"], true,
        "cross_lingual heuristic bypassed abstention! {xling_gib}"
    );

    // Authorize `sts_pair` explicitly -> structured `premise`+`hypothesis` works cleanly when authorized!
    validate_and_approve_cap(
        state_abs.clone(),
        &sha,
        "score",
        "default",
        "sts_pair",
        "cap_score_sts_eval",
    )
    .await;
    let (_, sts_ok) = call_app(
        state_abs.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({
            "premise": "completely equivalent meaning payment settled",
            "hypothesis": "completely equivalent meaning payment settled",
            "task_profile": "sts_pair",
            "criteria": sts_rubric_json()
        })),
    )
    .await;
    assert_eq!(sts_ok["capability_authorized"], true);
    assert_eq!(
        sts_ok["abstained"], false,
        "authorized sts_pair should score: {sts_ok}"
    );
    assert_eq!(sts_ok["action_authorized"], false);

    // Test #16: Strong consistency returns 409 Conflict if capability revocation lands during inference!
    struct RevokeMidHook {
        artifacts: Arc<alr_serving::ArtifactService>,
    }
    impl alr_serving::ConcurrencyHook for RevokeMidHook {
        fn on_point(&self, point: alr_serving::RaceBoundary) {
            if point == alr_serving::RaceBoundary::AfterInference {
                let _ = self.artifacts.revoke_capability(
                    "revoker",
                    &json!({"capability": "score", "domain": "default", "reason": "race test"}),
                );
            }
        }
    }
    state_abs
        .artifacts
        .set_concurrency_hook(Some(Arc::new(RevokeMidHook {
            artifacts: state_abs.artifacts.clone(),
        })));
    let (st_conflict, res_conflict) = call_app(
        state_abs.clone(),
        "POST",
        "/v1/dynamic/score",
        Some(READER_KEY),
        Some(json!({
            "state": "Severe fund loss and customer data breach detected.",
            "criteria": severity_rubric_json(),
            "consistency": "strong"
        })),
    )
    .await;
    state_abs.artifacts.set_concurrency_hook(None);
    assert_eq!(
        st_conflict,
        StatusCode::CONFLICT,
        "expected 409 on mid-flight capability revocation: {res_conflict}"
    );
}
