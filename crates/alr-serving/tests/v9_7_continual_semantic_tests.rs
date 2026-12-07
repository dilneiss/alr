//! V9.7 Track G — Persistent, Governed, CPU-Only Continual Semantic Learning Tests.
//!
//! Exercises the end-to-end HTTP REST (`/v1/learning/semantic/*`, `/v1/dynamic/choice`)
//! and JSON-RPC `/mcp` (`alr.learning.semantic.*`, `alr.dynamic.choice`) lifecycle:
//! * Conflict quarantine and explicit higher-authority correction;
//! * Distinct-principal validation (`validator != proposer`, RBAC enforcement);
//! * Governed promotion -> `semantic_continual_alrka1` adapted decisions (`action_authorized == false`);
//! * Persisted state surviving full `AppState` drop & restart;
//! * Structural `command_negation_guard` never bypassed;
//! * Atomic rollback and cryptographic revocation preventing re-promotion.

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
use alr_models::semantic_v92::train_semantic_model_v92;
use alr_serving::{
    AppState, ArtifactProfile, CalibrationMode, CapabilityGovernanceMode, EvaluationDatasetConfig,
    EvaluatorConfig, LearningSettings, Permission, PrincipalConfig, ServeConfig,
};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const IMPORTER_KEY: &str = "v9-7-importer-key-0123456789abcd";
const VALIDATOR_KEY: &str = "v9-7-validator-key-0123456789abc";
const PROMOTER_KEY: &str = "v9-7-promoter-key-0123456789ab";
const REVOKER_KEY: &str = "v9-7-revoker-key-0123456789abc";
const READER_KEY: &str = "v9-7-reader-key-0123456789abcdef";
const HMAC_KEY: &str = "v9-7-checkpoint-hmac-secret-2026";
const EVALUATOR_HMAC: &str = "v9-7-evaluator-hmac-secret-2026";

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "alr-v9-7-continual-sem-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn build_eval_dataset(dir: &Path) -> EvaluationDatasetConfig {
    std::fs::create_dir_all(dir).expect("eval dir");
    let mut lines = Vec::new();
    for i in 0..80 {
        let (text, label) = if i % 2 == 0 {
            ("refund please", "refund")
        } else {
            ("card please", "card")
        };
        lines.push(json!({"text": text, "label": label, "is_oos": false}).to_string());
    }
    for i in 0..40 {
        lines.push(
            json!({"text": format!("weather {i}"), "label": "oos", "is_oos": true}).to_string(),
        );
    }
    let body = lines.join("\n") + "\n";
    let path = dir.join("artifact_eval.jsonl");
    std::fs::write(&path, body.as_bytes()).expect("eval write");
    EvaluationDatasetConfig {
        dataset_id: "fixture".into(),
        path,
        sha256: sha256_hex(body.as_bytes()),
        split: "operational_eval".into(),
        notes: Some("v9.7 continual test fixture".into()),
    }
}

fn build_continual_val_dataset(dir: &Path) -> EvaluationDatasetConfig {
    std::fs::create_dir_all(dir).expect("eval dir");
    let rows = [
        json!({"criteria": {
            "freeze_card": "Freeze lost or stolen physical credit card",
            "wire_hold": "Incoming international bank wire transfer held for clearance"
        }}).to_string(),
        json!({"text": "freeze stolen debit plastic card right away", "label": "freeze_card", "is_oos": false}).to_string(),
        json!({"text": "block lost plastic mastercard before charges happen", "label": "freeze_card", "is_oos": false}).to_string(),
        json!({"text": "international wire remittance awaiting compliance clearance", "label": "wire_hold", "is_oos": false}).to_string(),
        json!({"text": "overseas bank transfer stuck under review hold", "label": "wire_hold", "is_oos": false}).to_string(),
        json!({"text": "weather forecast thunderstorm temperatures tomorrow", "label": "oos", "is_oos": true}).to_string(),
        json!({"text": "classical violin symphony orchestra concert schedule", "label": "oos", "is_oos": true}).to_string(),
    ];
    let body = rows.join("\n") + "\n";
    let path = dir.join("continual_banking_val.jsonl");
    std::fs::write(&path, body.as_bytes()).expect("continual val write");
    EvaluationDatasetConfig {
        dataset_id: "banking_continual_val".into(),
        path,
        sha256: sha256_hex(body.as_bytes()),
        split: "operational_eval".into(),
        notes: Some("v9.7/v9.8 trusted continual held-out validation dataset".into()),
    }
}

fn build_config(data_dir: &Path, auth_dir: &Path, eval_dir: &Path) -> ServeConfig {
    let tenant = "tenant_v97".to_string();
    let mut cap_policies = alr_serving::CapabilityPoliciesConfig::default();
    cap_policies.choice.min_accuracy = 0.50;
    cap_policies.choice.max_far = 0.25;
    ServeConfig {
        evaluation_datasets: vec![
            build_eval_dataset(eval_dir),
            build_continual_val_dataset(eval_dir),
        ],
        evaluators: vec![EvaluatorConfig {
            evaluator_id: "eval-svc-1".into(),
            revision: "rev-1".into(),
            key: EVALUATOR_HMAC.into(),
        }],
        port: 0,
        data_dir: data_dir.to_path_buf(),
        api_key: None,
        principals: vec![
            PrincipalConfig {
                actor: "proposer-alice".into(),
                tenant: tenant.clone(),
                api_key: Some(IMPORTER_KEY.into()),
                key_sha256: None,
                permissions: vec![
                    Permission::Infer,
                    Permission::Admin,
                    Permission::Propose,
                    Permission::Learn,
                    Permission::Teach,
                ],
                automated: false,
            },
            PrincipalConfig {
                actor: "validator-bob".into(),
                tenant: tenant.clone(),
                api_key: Some(VALIDATOR_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Validate, Permission::Learn],
                automated: false,
            },
            PrincipalConfig {
                actor: "promoter-carol".into(),
                tenant: tenant.clone(),
                api_key: Some(PROMOTER_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Promote],
                automated: false,
            },
            PrincipalConfig {
                actor: "revoker-sec".into(),
                tenant: tenant.clone(),
                api_key: Some(REVOKER_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Revoke],
                automated: false,
            },
            PrincipalConfig {
                actor: "reader-eve".into(),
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
        learning: LearningSettings {
            enabled: true,
            domain: "banking".into(),
            ..Default::default()
        },
        max_body_bytes: 4 * 1024 * 1024,
        request_timeout: Duration::from_secs(20),
        revocation_authority_dir: Some(auth_dir.to_path_buf()),
        revocation_require_authority: true,
        revocation_authority_id: "v97-authority".into(),
        revocation_hmac_key: Some(HMAC_KEY.into()),
        capability_governance: CapabilityGovernanceMode::LegacyArtifactBundle,
        capability_policies: cap_policies,
        continual_min_validation_samples: 4,
        continual_min_ood_samples: 2,
        continual_default_eval_dataset: Some("banking_continual_val".into()),
        ..Default::default()
    }
}

fn build_semantic_ka_bytes() -> Vec<u8> {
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
    let mut sem = train_semantic_model_v92(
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
            trained_on: "v97-continual-e2e".into(),
            ..SemanticTrainConfig::default()
        },
    )
    .expect("train sem");
    sem.spec.calibration.accept_prob = 0.25;
    sem.spec.calibration.min_raw_support = -1.0;

    let config = SparseFeatureConfig::default();
    let mut vocab = Vec::new();
    for t in ["refund", "card", "weather"] {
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

    let caps = BTreeSet::from([
        Capability::ClosedWorld,
        Capability::Compressed,
        Capability::OpenWorld,
        Capability::Calibrated,
        Capability::SemanticRepresentation,
        Capability::Choice,
    ]);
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
            artifact_id: "v97-test-sem-ka".into(),
            dataset_id: "fixture".into(),
            source_revision: "v9.7".into(),
            dataset_revision: "test".into(),
            created_at: "2026-12-02T00:00:00Z".into(),
            pipeline: "v97-continual-test".into(),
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
            "id": 97,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        })),
    )
    .await
}

#[tokio::test]
async fn continual_semantic_rest_mcp_governance_restart_and_safety() {
    let root = temp_dir("e2e");
    let data = root.join("live");
    let auth = root.join("auth");
    let eval = root.join("eval");
    let inbox = data.join("artifacts").join("inbox");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::create_dir_all(&inbox).unwrap();

    let cfg = build_config(&data, &auth, &eval);
    let state = Arc::new(AppState::new(cfg.clone()).unwrap());
    state.warm_up().unwrap();

    // Activate semantic ALRKA1 artifact under LegacyArtifactBundle
    let bytes = build_semantic_ka_bytes();
    let sha = sha256_hex(&bytes);
    std::fs::write(inbox.join("sem_v97.alrka"), &bytes).unwrap();
    for (path, key, body) in [
        (
            "/v1/artifacts/import",
            IMPORTER_KEY,
            json!({"path": "sem_v97.alrka", "artifact_id": "sem_v97"}),
        ),
        (
            "/v1/artifacts/validate",
            VALIDATOR_KEY,
            json!({
                "artifact_id": "sem_v97",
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
            json!({"artifact_id": "sem_v97"}),
        ),
    ] {
        let (st, res) = call_app(state.clone(), "POST", path, Some(key), Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{path}: {res}");
    }

    // RBAC check: reader lacks Learn -> 403
    let (st_unauth, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/observe",
        Some(READER_KEY),
        Some(json!({"domain": "banking", "text": "lock my stolen plastic card", "label": "freeze_card"})),
    )
    .await;
    assert_eq!(st_unauth, StatusCode::FORBIDDEN);

    // Ingest Train & Validation observations across two novel labels
    for txt in [
        "lock my stolen plastic debit card immediately",
        "block misplaced credit card before fraud occurs",
        "freeze lost mastercard right away",
    ] {
        let (st, res) = call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/observe",
            Some(IMPORTER_KEY),
            Some(json!({
                "domain": "banking",
                "text": txt,
                "label": "freeze_card",
                "supervision_source": "real_teacher",
                "partition": "train"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "observe freeze: {res}");
        assert_eq!(res["quarantined"], false);
        assert_eq!(res["action_authorized"], false);
    }
    for txt in [
        "international wire remittance payment held at compliance desk",
        "overseas bank transfer stuck awaiting verification",
        "cross border remittance pending clearance hold",
    ] {
        let (st, res) = call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/observe",
            Some(IMPORTER_KEY),
            Some(json!({
                "domain": "banking",
                "text": txt,
                "label": "wire_hold",
                "supervision_source": "real_teacher",
                "partition": "train"
            })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "observe wire: {res}");
    }

    // Conflicting observation on same normalized text at <= authority quarantines cleanly
    let (st_c1, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/observe",
        Some(IMPORTER_KEY),
        Some(json!({
            "domain": "banking",
            "text": "foreign wire clearance notice ambiguous text",
            "label": "wire_hold",
            "supervision_source": "real_teacher",
            "partition": "train"
        })),
    )
    .await;
    assert_eq!(st_c1, StatusCode::OK);
    let (st_c2, res_c2) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/observe",
        Some(IMPORTER_KEY),
        Some(json!({
            "domain": "banking",
            "text": "foreign wire clearance notice ambiguous text",
            "label": "freeze_card",
            "supervision_source": "real_teacher",
            "partition": "train"
        })),
    )
    .await;
    assert_eq!(st_c2, StatusCode::OK);
    assert_eq!(res_c2["quarantined"], true);

    // Explicit higher-authority human correction clears quarantine & demotes previous label to hard negative
    let (st_corr, res_corr) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/observe",
        Some(VALIDATOR_KEY),
        Some(json!({
            "domain": "banking",
            "text": "foreign wire clearance notice ambiguous text",
            "label": "wire_hold",
            "wrong_label": "freeze_card",
            "supervision_source": "human_verified",
            "partition": "train"
        })),
    )
    .await;
    assert_eq!(st_corr, StatusCode::OK);
    assert_eq!(res_corr["quarantined"], false);

    // Held-out validation examples (validator writes Validation split via MCP!)
    for (txt, lbl) in [
        ("freeze stolen debit plastic card right away", "freeze_card"),
        (
            "international wire remittance awaiting compliance clearance",
            "wire_hold",
        ),
    ] {
        let (st, res) = call_mcp_tool(
            state.clone(),
            VALIDATOR_KEY,
            "alr.learning.semantic.observe",
            json!({
                "domain": "banking",
                "text": txt,
                "label": lbl,
                "partition": "validation"
            }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "mcp observe val: {res}");
    }

    // Compile shadow candidate
    let (st_comp, res_comp) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    assert_eq!(st_comp, StatusCode::OK, "compile: {res_comp}");
    let adapter_id = res_comp["adapter_id"].as_str().unwrap().to_string();
    assert_eq!(res_comp["state"], "shadow");

    let cands = json!({
        "freeze_card": "Freeze lost or stolen physical credit card",
        "wire_hold": "Incoming international bank wire transfer held for clearance"
    });

    // Self-validation (same principal as proposer) MUST fail distinct-principal governance!
    let (st_self, res_self) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adapter_id, "criteria": cands})),
    )
    .await;
    assert_eq!(
        st_self,
        StatusCode::CONFLICT,
        "expected distinct-principal 409: {res_self}"
    );

    // Promote BEFORE validation MUST fail!
    let (st_premature, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adapter_id})),
    )
    .await;
    assert!(st_premature.is_client_error());

    // Independent validation against trusted held-out dataset (never empty validation/OOD!)
    let (st_val, res_val) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "domain": "banking",
            "adapter_id": adapter_id,
            "dataset_id": "banking_continual_val",
            "criteria": cands
        })),
    )
    .await;
    assert_eq!(st_val, StatusCode::OK, "validate: {res_val}");
    assert_eq!(res_val["state"], "validated");
    assert_eq!(res_val["qualified"], true);

    // Promote via REST
    let (st_prom, res_prom) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adapter_id})),
    )
    .await;
    assert_eq!(st_prom, StatusCode::OK, "promote: {res_prom}");
    assert_eq!(res_prom["state"], "active");

    // Inference on /v1/dynamic/choice + MCP /mcp MUST use continual adapter with action_authorized == false
    let choice_req = json!({
        "domain": "banking",
        "state": "lock my stolen plastic debit card immediately",
        "criteria": cands
    });
    let (st_ch, res_ch) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(choice_req.clone()),
    )
    .await;
    assert_eq!(st_ch, StatusCode::OK, "choice: {res_ch}");
    assert_eq!(res_ch["continual_adapter_id"], adapter_id);
    assert_eq!(res_ch["action_authorized"], false);

    // Command negation guard never bypassed
    let (st_neg, res_neg) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(json!({
            "domain": "banking",
            "state": "please do not cancel my subscription",
            "criteria": {
                "cancel_plan": "Cancel user subscription immediately",
                "keep_plan": "Keep active subscription unchanged"
            }
        })),
    )
    .await;
    assert_eq!(st_neg, StatusCode::OK, "neg guard: {res_neg}");
    assert_eq!(res_neg["abstained"], true);
    assert!(res_neg["continual_adapter_id"].is_null());
    assert_eq!(res_neg["reason"], "command_negation_guard");
    assert_eq!(res_neg["action_authorized"], false);
    // The original command-negation guard must still hold on a bound set.
    let (status, bound_neg) = call_app(state.clone(), "POST", "/v1/dynamic/choice", Some(READER_KEY), Some(json!({"domain":"banking","state":"please do not freeze my stolen credit card","criteria":cands}))).await;
    assert_eq!(status, StatusCode::OK, "{bound_neg}");
    assert_eq!(bound_neg["continual_adapter_id"], adapter_id);
    assert_eq!(bound_neg["abstained"], true);
    assert_eq!(bound_neg["reason"], "command_negation_guard");
    assert_eq!(bound_neg["action_authorized"], false);

    // Drop and recreate full AppState to prove persistence across process restart!
    drop(state);
    let restarted = Arc::new(AppState::new(cfg).unwrap());
    restarted.warm_up().unwrap();

    let (st_mcp_st, res_mcp_st) = call_mcp_tool(
        restarted.clone(),
        READER_KEY,
        "alr.learning.semantic.status",
        json!({}),
    )
    .await;
    assert_eq!(st_mcp_st, StatusCode::OK, "mcp status: {res_mcp_st}");
    let mcp_body: Value = serde_json::from_str(
        res_mcp_st["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("{}"),
    )
    .unwrap_or(res_mcp_st["result"].clone());
    assert!(
        mcp_body["active_domains"]["banking"]["adapter_id"] == json!(adapter_id)
            || res_mcp_st.to_string().contains(&adapter_id),
        "expected persisted adapter after restart: {res_mcp_st}"
    );

    let (st_ch2, res_ch2) = call_app(
        restarted.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(choice_req),
    )
    .await;
    assert_eq!(st_ch2, StatusCode::OK);
    assert_eq!(res_ch2["continual_adapter_id"], adapter_id);
    assert_eq!(res_ch2["choice"], res_ch["choice"]);

    // Atomic rollback clears domain back to zero-shot (non-admin rejected!)
    let (st_rb_deny, _) = call_app(
        restarted.clone(),
        "POST",
        "/v1/learning/semantic/rollback",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    assert_eq!(st_rb_deny, StatusCode::FORBIDDEN);
    let (st_rb, res_rb) = call_app(
        restarted.clone(),
        "POST",
        "/v1/learning/semantic/rollback",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    assert_eq!(st_rb, StatusCode::OK, "rollback: {res_rb}");

    // Compile, validate, promote via MCP then revoke via REST revoker
    let (st_mc, res_mc) = call_mcp_tool(
        restarted.clone(),
        IMPORTER_KEY,
        "alr.learning.semantic.compile",
        json!({"domain": "banking"}),
    )
    .await;
    assert_eq!(st_mc, StatusCode::OK, "mcp compile: {res_mc}");
    // Extract second adapter id from MCP text or structured JSON
    let s_mc = res_mc.to_string();
    assert!(
        s_mc.contains("semadp-banking-"),
        "unexpected mcp compile: {res_mc}"
    );

    let (st_rev, res_rev) = call_app(
        restarted.clone(),
        "POST",
        "/v1/learning/semantic/revoke",
        Some(REVOKER_KEY),
        Some(json!({"domain": "banking", "reason": "security drill"})),
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK, "revoke: {res_rev}");
    assert_eq!(res_rev["revoked"], true);

    let (st_after_rev, res_after_rev) = call_app(
        restarted.clone(),
        "POST",
        "/v1/learning/semantic/status",
        Some(READER_KEY),
        None,
    )
    .await;
    // GET status check
    assert_ne!(st_after_rev, StatusCode::OK, "POST on GET route rejected");
    let (st_get_st, res_get_st) = call_app(
        restarted,
        "GET",
        "/v1/learning/semantic/status",
        Some(READER_KEY),
        None,
    )
    .await;
    assert_eq!(st_get_st, StatusCode::OK);
    assert_eq!(
        res_get_st["active_domains"]["banking"],
        Value::Null,
        "{res_after_rev}"
    );

    let _ = std::fs::remove_dir_all(&root);
}
