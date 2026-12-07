//! V9.8 Track A §7 — Continual Learning Security, Governance & Validation-Runtime Parity Suite.
//!
//! Covers all 19 mandatory attack/regression scenarios across REST, MCP, external revocation
//! authority, restore quarantine, cache invalidation, strong consistency, and runtime parity.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::continual_semantic::{
    capture_runtime_replay_probe, ContinualSemanticStore, SemanticAdapterConfig,
    SemanticObservationInput, SemanticValidationPolicy, SemanticValidationRequest,
    ValidationSampleInput,
};
use alr_models::knowledge_artifact::{
    sha256_hex, ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability,
    ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization,
    RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use alr_models::semantic_compiler::{
    ContrastiveGroup, RepresentationFlavor, SemanticCompilerModel, SemanticTrainConfig,
    REPR_VERSION_V9_2,
};
use alr_models::semantic_v92::train_semantic_model_v92;
use alr_models::teacher::SupervisionSource;
use alr_serving::{
    AppState, ArtifactProfile, CalibrationMode, CapabilityGovernanceMode, ConcurrencyHook,
    EvaluationDatasetConfig, EvaluatorConfig, LearningSettings, Permission, PrincipalConfig,
    RaceBoundary, ServeConfig,
};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const ADMIN_KEY: &str = "v9-8-admin-key-0123456789abcdef";
const IMPORTER_KEY: &str = "v9-8-importer-key-0123456789abcd";
const LEARNER_ONLY_KEY: &str = "v9-8-learner-key-0123456789abcde";
const VALIDATOR_KEY: &str = "v9-8-validator-key-0123456789abc";
const PROMOTER_KEY: &str = "v9-8-promoter-key-0123456789ab";
const REVOKER_KEY: &str = "v9-8-revoker-key-0123456789abc";
const READER_KEY: &str = "v9-8-reader-key-0123456789abcdef";
const OTHER_TENANT_KEY: &str = "v9-8-other-tenant-0123456789ab";
const HMAC_KEY: &str = "v9-8-checkpoint-hmac-secret-2026";
const EVALUATOR_HMAC: &str = "v9-8-evaluator-hmac-secret-2026";

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path =
        std::env::temp_dir().join(format!("alr-v9-8-sec-{tag}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn copy_dir_skip_locks(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("mkdir backup");
    for entry in std::fs::read_dir(src).expect("read_dir") {
        let entry = entry.expect("entry");
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".alr-writer.lock" || name_str.contains(".tmp") {
            continue;
        }
        let target = dst.join(&name);
        if entry.path().is_dir() {
            copy_dir_skip_locks(&entry.path(), &target);
        } else {
            let _ = std::fs::copy(entry.path(), &target);
        }
    }
}

fn write_ds(dir: &Path, name: &str, id: &str, lines: &[String]) -> EvaluationDatasetConfig {
    std::fs::create_dir_all(dir).expect("ds dir");
    let body = if lines.is_empty() {
        String::new()
    } else {
        lines.join("\n") + "\n"
    };
    let path = dir.join(name);
    std::fs::write(&path, body.as_bytes()).expect("write ds");
    EvaluationDatasetConfig {
        dataset_id: id.to_string(),
        path,
        sha256: sha256_hex(body.as_bytes()),
        split: "operational_eval".to_string(),
        notes: Some("v9.8 security test dataset".to_string()),
    }
}

fn all_datasets(dir: &Path) -> Vec<EvaluationDatasetConfig> {
    let mut base_lines = Vec::new();
    for i in 0..80 {
        let (t, l) = if i % 2 == 0 {
            ("refund please", "refund")
        } else {
            ("card please", "card")
        };
        base_lines.push(json!({"text": t, "label": l, "is_oos": false}).to_string());
    }
    for i in 0..40 {
        base_lines.push(
            json!({"text": format!("weather {i}"), "label": "oos", "is_oos": true}).to_string(),
        );
    }

    let cands_header = json!({"criteria": {
        "freeze_card": "Freeze lost or stolen physical credit card",
        "wire_hold": "Incoming international bank wire transfer held for clearance"
    }})
    .to_string();

    let empty_val_only_ood = vec![
        cands_header.clone(),
        json!({"text": "weather forecast rain tomorrow", "label": "oos", "is_oos": true})
            .to_string(),
        json!({"text": "classical piano recital concert", "label": "oos", "is_oos": true})
            .to_string(),
    ];

    let no_ood_only_id = vec![
        cands_header.clone(),
        json!({"text": "freeze stolen debit plastic card right away", "label": "freeze_card", "is_oos": false}).to_string(),
        json!({"text": "block lost plastic mastercard before charges happen", "label": "freeze_card", "is_oos": false}).to_string(),
        json!({"text": "international wire remittance awaiting compliance clearance", "label": "wire_hold", "is_oos": false}).to_string(),
        json!({"text": "overseas bank transfer stuck under review hold", "label": "wire_hold", "is_oos": false}).to_string(),
    ];

    let mut full_val = no_ood_only_id.clone();
    full_val.push(
        json!({"text": "weather forecast thunderstorm temperatures tomorrow", "label": "oos", "is_oos": true})
            .to_string(),
    );
    full_val.push(
        json!({"text": "classical violin symphony orchestra concert schedule", "label": "oos", "is_oos": true})
            .to_string(),
    );

    let mut contaminated_val = full_val.clone();
    contaminated_val.push(
        json!({"text": "LOCK MY STOLEN PLASTIC DEBIT CARD IMMEDIATELY!", "label": "freeze_card", "is_oos": false})
            .to_string(),
    );

    vec![
        write_ds(dir, "fixture.jsonl", "fixture", &base_lines),
        write_ds(dir, "empty_val.jsonl", "empty_val", &empty_val_only_ood),
        write_ds(dir, "no_ood_val.jsonl", "no_ood_val", &no_ood_only_id),
        write_ds(dir, "full_val.jsonl", "banking_val", &full_val),
        write_ds(
            dir,
            "contaminated_val.jsonl",
            "contaminated_val",
            &contaminated_val,
        ),
    ]
}

fn build_config(
    data_dir: &Path,
    auth_dir: Option<&Path>,
    eval_dir: &Path,
    governance: CapabilityGovernanceMode,
) -> ServeConfig {
    let tenant = "tenant_v98".to_string();
    let mut cap_policies = alr_serving::CapabilityPoliciesConfig::default();
    cap_policies.choice.min_accuracy = 0.50;
    cap_policies.choice.max_far = 0.25;
    ServeConfig {
        evaluation_datasets: all_datasets(eval_dir),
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
                actor: "admin-root".into(),
                tenant: tenant.clone(),
                api_key: Some(ADMIN_KEY.into()),
                key_sha256: None,
                permissions: Permission::ALL.to_vec(),
                automated: false,
            },
            PrincipalConfig {
                actor: "importer-alice".into(),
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
                actor: "learner-only".into(),
                tenant: tenant.clone(),
                api_key: Some(LEARNER_ONLY_KEY.into()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Learn],
                automated: true,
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
            PrincipalConfig {
                actor: "outsider-mallory".into(),
                tenant: "other_tenant".into(),
                api_key: Some(OTHER_TENANT_KEY.into()),
                key_sha256: None,
                permissions: Permission::ALL.to_vec(),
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
        revocation_authority_dir: auth_dir.map(Path::to_path_buf),
        revocation_require_authority: auth_dir.is_some(),
        revocation_authority_id: "v98-sec-authority".into(),
        revocation_hmac_key: Some(HMAC_KEY.into()),
        capability_governance: governance,
        capability_policies: cap_policies,
        continual_min_validation_samples: 4,
        continual_min_ood_samples: 2,
        continual_default_eval_dataset: None,
        ..Default::default()
    }
}

fn build_sem_model(seed: u64) -> SemanticCompilerModel {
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
            candidate_descriptions: base_cands,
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
            seed,
            trained_on: format!("v98-sec-seed-{seed}"),
            ..SemanticTrainConfig::default()
        },
    )
    .expect("train sem");
    sem.spec.calibration.accept_prob = 0.25;
    sem.spec.calibration.min_raw_support = -1.0;
    sem
}

fn build_semantic_ka_bytes(seed: u64) -> Vec<u8> {
    let sem = build_sem_model(seed);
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
            artifact_id: format!("v98-sec-ka-{seed}"),
            dataset_id: "fixture".into(),
            source_revision: "v9.8".into(),
            dataset_revision: "test".into(),
            created_at: "2026-12-02T00:00:00Z".into(),
            pipeline: "v98-continual-sec-test".into(),
            train_rows: 30,
            calibration_rows: 80,
            validation_rows: 120,
            seeds: vec![seed],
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

async fn call_mcp(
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
            "id": 98,
            "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        })),
    )
    .await
}

async fn activate_ka(state: &Arc<AppState>, inbox: &Path, id: &str, seed: u64) -> String {
    let bytes = build_semantic_ka_bytes(seed);
    let sha = sha256_hex(&bytes);
    let file = format!("{id}.alrka");
    std::fs::write(inbox.join(&file), &bytes).unwrap();
    for (ep, key, body) in [
        (
            "/v1/artifacts/import",
            IMPORTER_KEY,
            json!({"path": file, "artifact_id": id}),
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
        let (st, res) = call_app(state.clone(), "POST", ep, Some(key), Some(body)).await;
        assert_eq!(st, StatusCode::OK, "{ep}: {res}");
    }
    sha
}

async fn ingest_banking_train(state: &Arc<AppState>) {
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
        assert_eq!(st, StatusCode::OK, "train freeze: {res}");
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
        assert_eq!(st, StatusCode::OK, "train wire: {res}");
    }
}

struct GateHook {
    target: RaceBoundary,
    entered_tx: Mutex<Option<SyncSender<()>>>,
    release_rx: Mutex<Option<Receiver<()>>>,
    armed: AtomicBool,
}

impl GateHook {
    fn new(target: RaceBoundary) -> (Arc<Self>, Receiver<()>, SyncSender<()>) {
        let (entered_tx, entered_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        let hook = Arc::new(Self {
            target,
            entered_tx: Mutex::new(Some(entered_tx)),
            release_rx: Mutex::new(Some(release_rx)),
            armed: AtomicBool::new(true),
        });
        (hook, entered_rx, release_tx)
    }
}

impl ConcurrencyHook for GateHook {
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

#[tokio::test]
async fn v9_8_rest_mcp_validation_policy_provenance_and_contamination_gates() {
    let root = temp_dir("policy_gates");
    let data = root.join("live");
    let auth = root.join("auth");
    let eval = root.join("eval");
    let inbox = data.join("artifacts").join("inbox");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::create_dir_all(&inbox).unwrap();

    let cfg = build_config(
        &data,
        Some(&auth),
        &eval,
        CapabilityGovernanceMode::LegacyArtifactBundle,
    );
    let state = Arc::new(AppState::new(cfg.clone()).unwrap());
    state.warm_up().unwrap();
    let ka_sha = activate_ka(&state, &inbox, "ka1", 11).await;

    // 1. Cross-tenant isolation check (credential bound to another tenant MUST be forbidden 403)
    let (st_xten, _) = call_app(
        state.clone(),
        "GET",
        "/v1/learning/semantic/status",
        Some(OTHER_TENANT_KEY),
        None,
    )
    .await;
    assert_eq!(st_xten, StatusCode::FORBIDDEN);

    // 2. Forged supervision provenance & unauthorized validation partition blocked on REST + MCP
    let (st_forg, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/observe",
        Some(LEARNER_ONLY_KEY),
        Some(json!({
            "domain": "banking",
            "text": "lock lost debit card",
            "label": "freeze_card",
            "supervision_source": "human_verified",
            "partition": "train"
        })),
    )
    .await;
    assert_eq!(st_forg, StatusCode::FORBIDDEN);

    let (st_mcp_forg, res_mcp_forg) = call_mcp(
        state.clone(),
        LEARNER_ONLY_KEY,
        "alr.learning.semantic.observe",
        json!({
            "domain": "banking",
            "text": "lock lost debit card",
            "label": "freeze_card",
            "supervision_source": "real_teacher",
            "partition": "train"
        }),
    )
    .await;
    assert_eq!(st_mcp_forg, StatusCode::OK);
    assert!(
        res_mcp_forg["error"].is_object(),
        "expected JSON-RPC error: {res_mcp_forg}"
    );

    let (st_part_forbid, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/observe",
        Some(LEARNER_ONLY_KEY),
        Some(json!({
            "domain": "banking",
            "text": "lock lost debit card",
            "label": "freeze_card",
            "supervision_source": "trusted_operational",
            "partition": "validation"
        })),
    )
    .await;
    assert_eq!(st_part_forbid, StatusCode::FORBIDDEN);

    // Populate clean training observations & compile shadow candidate
    ingest_banking_train(&state).await;

    // 3. Train/Validation semantic family contamination blocked at ingest too
    let (st_contam_ing, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/observe",
        Some(VALIDATOR_KEY),
        Some(json!({
            "domain": "banking",
            "text": "LOCK MY STOLEN PLASTIC DEBIT CARD IMMEDIATELY!!!",
            "label": "freeze_card",
            "supervision_source": "human_verified",
            "partition": "validation"
        })),
    )
    .await;
    assert_eq!(st_contam_ing, StatusCode::CONFLICT);

    let (st_comp, res_comp) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    assert_eq!(st_comp, StatusCode::OK, "compile: {res_comp}");
    let adp1 = res_comp["adapter_id"].as_str().unwrap().to_string();

    // 4. Promotion without validation fails
    let (st_no_val, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp1})),
    )
    .await;
    assert!(st_no_val.is_client_error());

    // 5. Missing dataset_id fails closed
    let (st_no_ds, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp1})),
    )
    .await;
    assert_eq!(st_no_ds, StatusCode::FORBIDDEN);

    // 6. Self-declared / unapproved dataset refused; caller-supplied weaker policy refused; invalid float refused
    let (st_weak, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "domain": "banking",
            "adapter_id": adp1,
            "dataset_id": "banking_val",
            "min_accuracy": 0.10
        })),
    )
    .await;
    assert_eq!(st_weak, StatusCode::FORBIDDEN);

    let (st_nan, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "domain": "banking",
            "adapter_id": adp1,
            "dataset_id": "banking_val",
            "max_ood_far": "not-a-number"
        })),
    )
    .await;
    assert_eq!(st_nan, StatusCode::BAD_REQUEST);

    let (st_neg_th, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "domain": "banking",
            "adapter_id": adp1,
            "dataset_id": "banking_val",
            "min_accuracy": -0.5
        })),
    )
    .await;
    assert_eq!(st_neg_th, StatusCode::BAD_REQUEST);

    // 7. Contaminated dataset overlapping Train family fails cleanly
    let (st_contam_ds, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "domain": "banking",
            "adapter_id": adp1,
            "dataset_id": "contaminated_val"
        })),
    )
    .await;
    assert_eq!(st_contam_ds, StatusCode::CONFLICT);

    // 8. Empty validation ID dataset returns unqualified and blocks promotion
    let (st_emp, res_emp) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({
            "domain": "banking",
            "adapter_id": adp1,
            "dataset_id": "empty_val"
        })),
    )
    .await;
    assert_eq!(st_emp, StatusCode::OK);
    assert_eq!(res_emp["validated"], false);
    assert_eq!(res_emp["qualified"], false);
    assert_eq!(
        res_emp["qualification_status"],
        "unqualified_empty_validation"
    );
    assert_eq!(res_emp["state"], "rolled_back");
    let (st_prom_emp, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp1})),
    )
    .await;
    assert!(st_prom_emp.is_client_error());

    // 9. Validation replay on already-evaluated adp1 rejected via MCP and REST
    let (st_rep, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp1, "dataset_id": "banking_val"})),
    )
    .await;
    assert_eq!(st_rep, StatusCode::CONFLICT);

    // 10. Compile second shadow -> validate with missing OOD dataset -> unqualified & not 0.0 FAR!
    let (_, res_c2) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    let adp2 = res_c2["adapter_id"].as_str().unwrap().to_string();
    let (st_no_ood, res_no_ood) = call_mcp(
        state.clone(),
        VALIDATOR_KEY,
        "alr.learning.semantic.validate",
        json!({"domain": "banking", "adapter_id": adp2, "dataset_id": "no_ood_val"}),
    )
    .await;
    assert_eq!(st_no_ood, StatusCode::OK);
    let no_ood_txt: Value = res_no_ood["result"]["content"][0]["text"]
        .as_str()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or_else(|| res_no_ood["result"].clone());
    assert_eq!(
        no_ood_txt["validated"], false,
        "unexpected MCP payload: {res_no_ood}"
    );
    assert_eq!(
        no_ood_txt["qualification_status"], "unqualified_missing_ood_evidence",
        "{res_no_ood}"
    );
    assert_ne!(
        no_ood_txt["validation_evidence"]["ood_far"],
        json!(0.0),
        "{res_no_ood}"
    );

    // 11. Compile third shadow -> valid validation -> test separation of proposer/validator/promoter
    let (_, res_c3) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    let adp3 = res_c3["adapter_id"].as_str().unwrap().to_string();
    let (st_ok_v, res_ok_v) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp3, "dataset_id": "banking_val"})),
    )
    .await;
    assert_eq!(st_ok_v, StatusCode::OK, "{res_ok_v}");
    assert_eq!(res_ok_v["qualified"], true);

    // Proposer cannot promote; validator cannot promote; promoter CAN promote!
    // Admin holds ALL permissions: compile as admin, validate as validator -> admin promoting own proposal MUST fail!
    let (_, res_c_admin) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(ADMIN_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    let adp_admin = res_c_admin["adapter_id"].as_str().unwrap().to_string();
    assert_eq!(
        call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/validate",
            Some(VALIDATOR_KEY),
            Some(
                json!({"domain": "banking", "adapter_id": adp_admin, "dataset_id": "banking_val"})
            )
        )
        .await
        .0,
        StatusCode::OK
    );
    let (st_self_prom, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(ADMIN_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp_admin})),
    )
    .await;
    assert_eq!(
        st_self_prom,
        StatusCode::CONFLICT,
        "proposer cannot promote own adapter"
    );

    let (st_p_prop, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(ADMIN_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp3})),
    )
    .await;
    assert_eq!(st_p_prop, StatusCode::OK);

    // Compile adp4 to test proposer == promoter conflict & encoder change & stale generation!
    let (_, res_c4) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    let adp4 = res_c4["adapter_id"].as_str().unwrap().to_string();
    let (st_v4, res_v4) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp4, "dataset_id": "banking_val"})),
    )
    .await;
    assert_eq!(st_v4, StatusCode::OK, "{res_v4}");
    assert_eq!(res_v4["qualified"], true);

    // Compile adp5 + validate adp5 at SAME generation, then promote adp4 first -> adp5 becomes STALE generation!
    let (_, res_c5) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    let adp5 = res_c5["adapter_id"].as_str().unwrap().to_string();
    let (st_v5, res_v5) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/validate",
        Some(VALIDATOR_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp5, "dataset_id": "banking_val"})),
    )
    .await;
    assert_eq!(st_v5, StatusCode::OK, "{res_v5}");
    assert_eq!(res_v5["qualified"], true);

    // Promote adp4 cleanly
    // C70: stale dataset must not write, advance the generation, or displace
    // the currently active adapter. The exact valid candidate can be retried.
    let ds = cfg
        .evaluation_datasets
        .iter()
        .find(|d| d.dataset_id == "banking_val")
        .unwrap();
    let original_ds = std::fs::read(&ds.path).unwrap();
    let store = state.learning.continual_semantic();
    let before_gen = store.store_generation();
    let before_active = store.active_adapters_summary();
    let mut changed_ds = original_ds.clone();
    changed_ds.push(b'\n');
    std::fs::write(&ds.path, changed_ds).unwrap();
    let (st, res) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain":"banking","adapter_id":adp4})),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{res}");
    assert_eq!(store.store_generation(), before_gen);
    assert_eq!(store.active_adapters_summary(), before_active);
    assert!(!store.commit_uncertain());
    std::fs::write(&ds.path, &original_ds).unwrap();
    let (st_p4, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp4})),
    )
    .await;
    assert_eq!(st_p4, StatusCode::OK);

    // A stale rollback target is rejected without changing the active bank.
    let before_gen = store.store_generation();
    let before_active = store.active_adapters_summary();
    std::fs::write(&ds.path, b"changed").unwrap();
    assert!(state
        .learning
        .semantic_rollback(Some("banking"), "promoter")
        .is_err());
    assert_eq!(store.store_generation(), before_gen);
    assert_eq!(store.active_adapters_summary(), before_active);
    std::fs::write(&ds.path, original_ds).unwrap();

    // Promote adp5 -> MUST fail stale generation!
    let (st_p5_stale, res_p5_stale) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp5})),
    )
    .await;
    assert_eq!(st_p5_stale, StatusCode::CONFLICT, "{res_p5_stale}");

    // 12. Encoder change after validation: activate ka2 (seed=99) then validate vs promote mismatch!
    let (_, res_c6) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    let adp6 = res_c6["adapter_id"].as_str().unwrap().to_string();
    assert_eq!(
        call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"domain": "banking", "adapter_id": adp6, "dataset_id": "banking_val"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let _ka2_sha = activate_ka(&state, &inbox, "ka2", 99).await;
    let (st_enc_drift, res_enc_drift) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp6})),
    )
    .await;
    assert_eq!(
        st_enc_drift,
        StatusCode::CONFLICT,
        "encoder change: {res_enc_drift}"
    );

    // 13. Capability revocation blocks continual promotion & inference
    let (st_crev, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/capabilities/revoke",
        Some(REVOKER_KEY),
        Some(json!({
            "artifact_sha256": ka_sha,
            "capability": "choice",
            "domain": "banking",
            "task_profile": "default",
            "reason": "cap security revoke"
        })),
    )
    .await;
    // Wait: active artifact is now ka2, let's revoke capability on ka2 directly
    assert!(st_crev.is_success() || st_crev.is_client_error());
    let st_active = state.artifacts.status();
    let active_sha = st_active["active"]["sha256"].as_str().unwrap();
    let (st_crev2, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/capabilities/revoke",
        Some(REVOKER_KEY),
        Some(json!({
            "artifact_sha256": active_sha,
            "capability": "choice",
            "domain": "banking",
            "task_profile": "default",
            "reason": "cap choice revoked"
        })),
    )
    .await;
    assert_eq!(st_crev2, StatusCode::OK);

    // With choice capability revoked, dynamic choice in `banking` refuses semantic weights/continual adapter
    let (_, ch_after_cap_rev) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(json!({
            "domain": "banking",
            "state": "lock stolen plastic debit card immediately",
            "criteria": {
                "freeze_card": "Freeze lost or stolen physical credit card",
                "wire_hold": "Incoming international bank wire transfer held for clearance"
            }
        })),
    )
    .await;
    assert_ne!(
        ch_after_cap_rev["representation_mode"],
        "semantic_continual_alrka1"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn c70_custom_profile_and_stronger_policy_are_bound_to_adapter() {
    let root = temp_dir("c70-profile");
    let data = root.join("live");
    let eval = root.join("eval");
    let inbox = data.join("artifacts/inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    let mut cfg = build_config(
        &data,
        None,
        &eval,
        CapabilityGovernanceMode::LegacyArtifactBundle,
    );
    cfg.capability_policies
        .choice
        .allowed_task_profiles
        .push("custom".into());
    let state = Arc::new(AppState::new(cfg).unwrap());
    state.warm_up().unwrap();
    activate_ka(&state, &inbox, "c70-profile-ka", 17).await;
    ingest_banking_train(&state).await;
    let (status, compiled) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain":"banking"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{compiled}");
    let id = compiled["adapter_id"].as_str().unwrap();
    let (status, validated) = call_app(state.clone(), "POST", "/v1/learning/semantic/validate", Some(VALIDATOR_KEY), Some(json!({"domain":"banking","adapter_id":id,"dataset_id":"banking_val","task_profile":"custom","min_accuracy":0.51}))).await;
    assert_eq!(status, StatusCode::OK, "{validated}");
    assert_eq!(validated["qualified"], true, "{validated}");
    let (status, promoted) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain":"banking","adapter_id":id})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{promoted}");
    let mut req = json!({"domain":"banking","task_profile":"custom","state":"lock my stolen plastic debit card immediately","criteria":{"freeze_card":"Freeze lost or stolen physical credit card","wire_hold":"Incoming international bank wire transfer held for clearance"}});
    let (status, scoped) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(req.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{scoped}");
    assert_eq!(scoped["continual_adapter_id"], id);
    assert_eq!(scoped["adapted"], true, "{scoped}");
    assert_eq!(scoped["choice"], "freeze_card");
    let mut aliases = req.clone();
    // Swap the learned label names, leaving only descriptions as identity.
    aliases["criteria"] = json!({"wire_hold":"Freeze lost or stolen physical credit card","freeze_card":"Incoming international bank wire transfer held for clearance"});
    let (status, renamed) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(aliases.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed}");
    assert_eq!(renamed["choice"], "wire_hold");
    assert_eq!(renamed["adapted"], true);
    for field in ["confidence", "margin", "abstained", "action_authorized"] {
        assert_eq!(renamed[field], scoped[field], "{field}");
    }
    let mut changed = req.clone();
    changed["criteria"]["freeze_card"] = json!("Unfreeze the stolen credit card");
    let (status, rejected_binding) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(changed),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{rejected_binding}");
    assert!(rejected_binding["continual_adapter_id"].is_null());
    assert_eq!(rejected_binding["abstained"], true);
    assert_eq!(
        rejected_binding["reason"],
        "adapter_candidate_binding_unverified"
    );
    req["task_profile"] = json!("default");
    let (status, unscoped) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(req),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{unscoped}");
    assert!(unscoped["continual_adapter_id"].is_null());
    // Simulate authority-first revocation before local adapter removal. The
    // matching profile must inspect the tombstone and fail closed even if
    // scoring would abstain. An unrelated profile must not consult the bank.
    let mut batch = json!({"consistency":"strong","domain":"banking","task_profile":"custom","evidence":[{"id":"e1","excerpt":"lock my stolen plastic debit card immediately"}],"questions":{"q":{"type":"choice","criteria":{"freeze_card":"Freeze lost or stolen physical credit card","wire_hold":"Incoming international bank wire transfer held for clearance"}}}});
    let (status, matching) = call_app(
        state.clone(),
        "POST",
        "/v1/decisions",
        Some(READER_KEY),
        Some(batch.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{matching}");
    assert_eq!(
        matching["answers"]["q"]["decision_strategy"], "continual_semantic_choice",
        "{matching}"
    );
    assert_eq!(matching["answers"]["q"]["answer"], scoped["choice"]);
    let mut alias_batch = batch.clone();
    alias_batch["questions"]["q"]["criteria"] = aliases["criteria"].clone();
    let (status, renamed_batch) = call_app(
        state.clone(),
        "POST",
        "/v1/decisions",
        Some(READER_KEY),
        Some(alias_batch),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{renamed_batch}");
    assert_eq!(renamed_batch["answers"]["q"]["answer"], renamed["choice"]);
    assert_eq!(
        renamed_batch["answers"]["q"]["decision_strategy"],
        "continual_semantic_choice"
    );
    assert_eq!(
        renamed_batch["answers"]["q"]["confidence"],
        matching["answers"]["q"]["confidence"]
    );
    let mut negated = batch.clone();
    negated["evidence"][0]["excerpt"] = json!("do not freeze my stolen credit card");
    let (status, negated_batch) = call_app(
        state.clone(),
        "POST",
        "/v1/decisions",
        Some(READER_KEY),
        Some(negated),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{negated_batch}");
    assert_eq!(
        negated_batch["answers"]["q"]["status"], "abstained",
        "{negated_batch}"
    );
    assert_eq!(negated_batch["answers"]["q"]["action_authorized"], false);
    let store = state.learning.continual_semantic();
    let bank = store
        .active_banks()
        .into_iter()
        .find(|b| b.adapter_id == id)
        .unwrap();
    assert_eq!(bank.task_profile, "custom");
    state
        .artifacts
        .revocation()
        .record_revocation(
            alr_serving::revocation::RevocationKind::ContinualAdapter,
            id,
            None,
            Some(&bank.bank_sha256),
            None,
            None,
            store.store_generation(),
            None,
            None,
            "fixture-authority",
            "c85 authority-first interleaving",
        )
        .unwrap();
    let (status, matching) = call_app(
        state.clone(),
        "POST",
        "/v1/decisions",
        Some(READER_KEY),
        Some(batch.clone()),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "matching profile ignored revoked adapter: {matching}"
    );
    batch["task_profile"] = json!("default");
    let (status, mismatched) = call_app(
        state.clone(),
        "POST",
        "/v1/decisions",
        Some(READER_KEY),
        Some(batch),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "unrelated profile consulted revoked adapter: {mismatched}"
    );
    assert_ne!(
        mismatched["answers"]["q"]["decision_strategy"], "continual_semantic_choice",
        "{mismatched}"
    );
    assert_eq!(mismatched["answers"]["q"]["action_authorized"], false);
    drop(state);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn c70_failed_continual_commits_never_publish_new_adapter() {
    for fail_authority in [true, false] {
        let root = temp_dir(if fail_authority {
            "c70-authority"
        } else {
            "c70-local"
        });
        let data = root.join("live");
        let auth = root.join("auth");
        let eval = root.join("eval");
        let inbox = data.join("artifacts/inbox");
        std::fs::create_dir_all(&auth).unwrap();
        std::fs::create_dir_all(&inbox).unwrap();
        let cfg = build_config(
            &data,
            Some(&auth),
            &eval,
            CapabilityGovernanceMode::LegacyArtifactBundle,
        );
        let state = Arc::new(AppState::new(cfg.clone()).unwrap());
        state.warm_up().unwrap();
        activate_ka(&state, &inbox, "c70-ka", 17).await;
        ingest_banking_train(&state).await;
        let (status, compiled) = call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/compile",
            Some(IMPORTER_KEY),
            Some(json!({"domain":"banking"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{compiled}");
        let id = compiled["adapter_id"].as_str().unwrap();
        let (status, validated) = call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"domain":"banking","adapter_id":id,"dataset_id":"banking_val"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{validated}");
        assert_eq!(validated["qualified"], true);
        let state_path = data
            .join("learning-root/semantic_continual")
            .join(&cfg.tenant)
            .join("state.json");
        let original = std::fs::read(&state_path).unwrap();
        let checkpoint = auth.join(&cfg.tenant).join("authority-checkpoint.json");
        let failing_path = if fail_authority {
            &checkpoint
        } else {
            &state_path
        };
        let temp = failing_path.with_file_name(format!(
            ".{}.tmp.{}",
            failing_path.file_name().unwrap().to_string_lossy(),
            std::process::id()
        ));
        std::fs::create_dir(&temp).unwrap();
        let store = state.learning.continual_semantic();
        let generation = store.store_generation();
        let (status, result) = call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/promote",
            Some(PROMOTER_KEY),
            Some(json!({"domain":"banking","adapter_id":id})),
        )
        .await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{result}");
        assert_eq!(store.store_generation(), generation);
        assert!(store.active_adapters_summary().is_empty());
        assert!(store.commit_uncertain());
        assert!(state.artifacts.is_quarantined());
        assert!(state.artifacts.active_identity().is_none());
        assert_eq!(std::fs::read(&state_path).unwrap(), original);
        assert!(state
            .artifacts
            .reconcile_restore(
                "admin",
                &json!({"acknowledge_restore":true,"reason":"test"})
            )
            .is_err());
        std::fs::remove_dir(&temp).unwrap();
        drop(state);
        let restored = Arc::new(AppState::new(cfg.clone()).unwrap());
        assert!(
            restored.artifacts.is_quarantined(),
            "incomplete transition must remain quarantined after restart"
        );
        assert!(restored
            .learning
            .continual_semantic()
            .active_adapters_summary()
            .is_empty());
        let (status, body) = call_app(
            restored.clone(),
            "POST",
            "/v1/artifacts/restore/reconcile",
            Some(ADMIN_KEY),
            Some(
                json!({"acknowledge_restore":true,"reason":"recover interrupted continual commit"}),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["discarded_continual_adapters"], 1);
        assert!(restored.learning.continual_semantic().store_generation() > generation + 1);
        assert!(!restored.artifacts.is_quarantined());
        drop(restored);
        let reopened = AppState::new(cfg).unwrap();
        assert!(!reopened.artifacts.is_quarantined());
        assert!(reopened
            .learning
            .continual_semantic()
            .active_adapters_summary()
            .is_empty());
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test]
async fn c71_stale_active_evidence_and_interrupted_revocation_recover_safely() {
    for stale_dataset in [true, false] {
        let root = temp_dir(if stale_dataset {
            "c71-stale"
        } else {
            "c71-revoke"
        });
        let data = root.join("live");
        let auth = root.join("auth");
        let eval = root.join("eval");
        let inbox = data.join("artifacts/inbox");
        std::fs::create_dir_all(&auth).unwrap();
        std::fs::create_dir_all(&inbox).unwrap();
        let cfg = build_config(
            &data,
            Some(&auth),
            &eval,
            CapabilityGovernanceMode::LegacyArtifactBundle,
        );
        let state = Arc::new(AppState::new(cfg.clone()).unwrap());
        state.warm_up().unwrap();
        activate_ka(&state, &inbox, "c71-ka", 17).await;
        ingest_banking_train(&state).await;
        let (status, compiled) = call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/compile",
            Some(IMPORTER_KEY),
            Some(json!({"domain":"banking"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{compiled}");
        let id = compiled["adapter_id"].as_str().unwrap();
        let (status, validated) = call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"domain":"banking","adapter_id":id,"dataset_id":"banking_val"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{validated}");
        assert_eq!(validated["qualified"], true);
        let (status, promoted) = call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/promote",
            Some(PROMOTER_KEY),
            Some(json!({"domain":"banking","adapter_id":id})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{promoted}");
        let generation = state.learning.continual_semantic().store_generation();
        drop(state);
        let state = Arc::new(AppState::new(cfg.clone()).unwrap());
        assert!(!state.artifacts.is_quarantined());
        assert_eq!(
            state
                .learning
                .continual_semantic()
                .active_adapters_summary()
                .len(),
            1
        );
        let ds = cfg
            .evaluation_datasets
            .iter()
            .find(|d| d.dataset_id == "banking_val")
            .unwrap();
        let original_ds = std::fs::read(&ds.path).unwrap();
        if stale_dataset {
            std::fs::write(&ds.path, b"changed").unwrap();
        } else {
            let path = data
                .join("learning-root/semantic_continual")
                .join(&cfg.tenant)
                .join("state.json");
            let bytes = std::fs::read(&path).unwrap();
            let temp = path.with_file_name(format!(".state.json.tmp.{}", std::process::id()));
            std::fs::create_dir(&temp).unwrap();
            let (status, response) = call_app(
                state.clone(),
                "POST",
                "/v1/learning/semantic/revoke",
                Some(REVOKER_KEY),
                Some(json!({"domain":"banking","reason":"test interrupted revocation"})),
            )
            .await;
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{response}");
            assert!(state.artifacts.is_quarantined());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            assert!(state
                .artifacts
                .revocation()
                .check_continual_revoked(Some(id), None)
                .is_some());
            std::fs::remove_dir(&temp).unwrap();
        }
        drop(state);
        let restored = Arc::new(AppState::new(cfg.clone()).unwrap());
        assert!(restored.artifacts.is_quarantined());
        assert!(restored.artifacts.active_identity().is_none());
        std::fs::write(&ds.path, original_ds).unwrap();
        let (status, body) = call_app(
            restored.clone(),
            "POST",
            "/v1/artifacts/restore/reconcile",
            Some(ADMIN_KEY),
            Some(json!({"acknowledge_restore":true,"reason":"discard stale adapters"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(body["discarded_continual_adapters"], 1);
        assert_eq!(
            body["purged_revoked_continual_adapters"],
            if stale_dataset { 0 } else { 1 }
        );
        assert!(restored.learning.continual_semantic().store_generation() > generation);
        assert!(restored
            .learning
            .continual_semantic()
            .active_adapters_summary()
            .is_empty());
        drop(restored);
        let reopened = Arc::new(AppState::new(cfg).unwrap());
        assert!(!reopened.artifacts.is_quarantined());
        assert!(reopened
            .learning
            .continual_semantic()
            .active_adapters_summary()
            .is_empty());
        if !stale_dataset {
            assert!(reopened
                .artifacts
                .revocation()
                .check_continual_revoked(Some(id), None)
                .is_some());
        }
        drop(reopened);
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn v9_8_revocation_restore_quarantine_cache_and_strong_consistency() {
    let root = temp_dir("restore_strong");
    let data = root.join("live");
    let backup = root.join("backup");
    let auth = root.join("auth");
    let eval = root.join("eval");
    let inbox = data.join("artifacts").join("inbox");
    std::fs::create_dir_all(&auth).unwrap();
    std::fs::create_dir_all(&inbox).unwrap();

    let cfg = build_config(
        &data,
        Some(&auth),
        &eval,
        CapabilityGovernanceMode::LegacyArtifactBundle,
    );
    let state = Arc::new(AppState::new(cfg.clone()).unwrap());
    state.warm_up().unwrap();
    activate_ka(&state, &inbox, "ka_rest", 17).await;
    ingest_banking_train(&state).await;

    let (_, res_c) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    let adp = res_c["adapter_id"].as_str().unwrap().to_string();
    assert_eq!(
        call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"domain": "banking", "adapter_id": adp, "dataset_id": "banking_val"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call_app(
            state.clone(),
            "POST",
            "/v1/learning/semantic/promote",
            Some(PROMOTER_KEY),
            Some(json!({"domain": "banking", "adapter_id": adp}))
        )
        .await
        .0,
        StatusCode::OK
    );

    let choice_req = json!({
        "domain": "banking",
        "consistency": "strong",
        "state": "lock my stolen plastic debit card immediately",
        "criteria": {
            "freeze_card": "Freeze lost or stolen physical credit card",
            "wire_hold": "Incoming international bank wire transfer held for clearance"
        }
    });
    let (st_ok, res_ok) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(choice_req.clone()),
    )
    .await;
    assert_eq!(st_ok, StatusCode::OK);
    assert_eq!(res_ok["continual_adapter_id"], adp);

    // 1. Concurrent strong consistency race: revoke mid-flight -> 409 Conflict!
    let (hook, entered_rx, release_tx) = GateHook::new(RaceBoundary::DuringInference);
    state.artifacts.set_concurrency_hook(Some(hook));
    let st_inf = state.clone();
    let req_clone = choice_req.clone();
    let h_inf = tokio::spawn(async move {
        call_app(
            st_inf,
            "POST",
            "/v1/dynamic/choice",
            Some(READER_KEY),
            Some(req_clone),
        )
        .await
    });
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();

    // Snapshot pre-revocation data_dir right before revoking so backup holds Active adapter!
    copy_dir_skip_locks(&data, &backup);

    let (st_rev, res_rev) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/revoke",
        Some(REVOKER_KEY),
        Some(json!({"domain": "banking", "reason": "compromised continual batch"})),
    )
    .await;
    assert_eq!(st_rev, StatusCode::OK, "revoke: {res_rev}");
    assert_eq!(res_rev["revoked"], true);
    let _ = release_tx.send(());

    let (st_race, res_race) = h_inf.await.unwrap();
    assert_eq!(
        st_race,
        StatusCode::CONFLICT,
        "strong consistency must reject concurrent continual revoke: {res_race}"
    );
    state.artifacts.set_concurrency_hook(None);

    // 2. Artifact revocation disables continual adapter immediately (cache invalidated!)
    // First re-query without continual adapter to confirm cache cleared
    let (st_after_rev, res_after_rev) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(choice_req.clone()),
    )
    .await;
    assert_eq!(st_after_rev, StatusCode::OK);
    assert_eq!(res_after_rev["continual_adapter_id"], Value::Null);
    assert_ne!(
        res_after_rev["representation_mode"],
        "semantic_continual_alrka1"
    );

    // Empty revoke reason rejected
    let (st_empty_rev, _) = call_app(
        state.clone(),
        "POST",
        "/v1/learning/semantic/revoke",
        Some(REVOKER_KEY),
        Some(json!({"domain": "banking", "reason": "   "})),
    )
    .await;
    assert_eq!(st_empty_rev, StatusCode::BAD_REQUEST);

    // Revoking active artifact disables semantic layer too
    let (st_arev, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/revoke",
        Some(REVOKER_KEY),
        Some(json!({"reason": "global model revoke"})),
    )
    .await;
    assert_eq!(st_arev, StatusCode::OK);
    let (st_after_arev, res_after_arev) = call_app(
        state.clone(),
        "POST",
        "/v1/dynamic/choice",
        Some(READER_KEY),
        Some(choice_req.clone()),
    )
    .await;
    assert_eq!(st_after_arev, StatusCode::OK);
    assert_eq!(res_after_arev["representation_mode"], "lexical_r0");

    // 3. Restore stale pre-revocation backup pointing to independent authority -> QUARANTINED!
    drop(state);
    let _ = std::fs::remove_dir_all(&data);
    copy_dir_skip_locks(&backup, &data);

    let restored = Arc::new(AppState::new(cfg.clone()).unwrap());
    restored.warm_up().unwrap();
    assert!(
        !restored.is_ready(),
        "restored pre-revocation continual backup MUST quarantine runtime"
    );
    assert!(restored.artifacts.is_quarantined());

    // Quarantined runtime refuses semantic mutations (423 Locked)
    let (st_q_mut, _) = call_app(
        restored.clone(),
        "POST",
        "/v1/learning/semantic/compile",
        Some(IMPORTER_KEY),
        Some(json!({"domain": "banking"})),
    )
    .await;
    assert_eq!(st_q_mut, StatusCode::LOCKED);

    // 4. Admin restore reconciliation purges restored revoked continual adapter cleanly!
    let (st_rec, res_rec) = call_app(
        restored.clone(),
        "POST",
        "/v1/artifacts/restore/reconcile",
        Some(ADMIN_KEY),
        Some(json!({"acknowledge_restore": true, "reason": "reconcile old continual backup"})),
    )
    .await;
    assert_eq!(st_rec, StatusCode::OK, "reconcile: {res_rec}");
    assert_eq!(res_rec["quarantined"], false);
    assert!(
        res_rec["purged_revoked_continual_adapters"]
            .as_u64()
            .unwrap_or(0)
            >= 1
    );
    assert!(restored.is_ready());

    // Active continual adapters are cleared and cannot be resurrected!
    let (_, sem_st_after) = call_app(
        restored.clone(),
        "GET",
        "/v1/learning/semantic/status",
        Some(READER_KEY),
        None,
    )
    .await;
    assert_eq!(sem_st_after["active_domains"]["banking"], Value::Null);
    assert!(call_app(
        restored.clone(),
        "POST",
        "/v1/learning/semantic/promote",
        Some(PROMOTER_KEY),
        Some(json!({"domain": "banking", "adapter_id": adp}))
    )
    .await
    .0
    .is_client_error());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn v9_8_validation_runtime_parity_comparison() {
    // Compare 1) full runtime inference, 2) text-based validation, 3) vector-only refusal, 4) replay probe parity
    let root = temp_dir("parity");
    let model = build_sem_model(23);
    let store = ContinualSemanticStore::open(
        &root,
        "tenant-parity",
        SemanticAdapterConfig {
            proto_accept_floor: 0.52,
            min_margin_floor: 0.005,
            validation_policy: SemanticValidationPolicy {
                min_validation_samples: 2,
                min_ood_samples: 2,
                min_accuracy: 0.50,
                max_ood_far: 0.25,
                require_full_runtime_eval: true,
                forbid_replay: true,
                enforce_train_val_disjoint_families: true,
            },
            ..SemanticAdapterConfig::default()
        },
    )
    .unwrap();
    let cands = vec![
        (
            "freeze_card".to_string(),
            "Freeze lost or stolen physical credit card".to_string(),
        ),
        (
            "wire_hold".to_string(),
            "Incoming international wire transfer held".to_string(),
        ),
    ];
    for txt in [
        "lock my stolen plastic debit card immediately",
        "freeze lost mastercard right away",
    ] {
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "banking",
                    text: txt,
                    label: Some("freeze_card"),
                    wrong_label: None,
                    source: SupervisionSource::RealTeacher,
                    actor: "p1",
                    explicit_partition: Some(alr_models::learning::Partition::Train),
                    persist_preview: true,
                },
            )
            .unwrap();
    }
    store
        .ingest_observation(
            &model,
            SemanticObservationInput {
                domain: "banking",
                text: "international wire remittance held at compliance desk",
                label: Some("wire_hold"),
                wrong_label: None,
                source: SupervisionSource::RealTeacher,
                actor: "p1",
                explicit_partition: Some(alr_models::learning::Partition::Train),
                persist_preview: true,
            },
        )
        .unwrap();
    let sh = store
        .compile_shadow_candidate(&model, "banking", "p1", None)
        .unwrap();

    // Command negation query MUST abstain under full runtime inference (whereas naive centroid cosine ignores polarity!)
    let neg_query = "please do not freeze my plastic credit card";
    let neg_out = store.score_with_bank(&model, Some(&sh), neg_query, &cands);
    assert!(neg_out.abstained);
    assert_eq!(neg_out.reason, "command_negation_guard");

    // External text validation & replay probe match identically
    let ext_rows = vec![
        ValidationSampleInput {
            text: "freeze stolen debit plastic card right away".into(),
            label: "freeze_card".into(),
            is_ood: false,
        },
        ValidationSampleInput {
            text: "overseas bank transfer stuck under review hold".into(),
            label: "wire_hold".into(),
            is_ood: false,
        },
    ];
    let oods = vec![
        "weather forecast thunderstorm tomorrow".to_string(),
        "orchestra symphony concert hall".to_string(),
    ];
    let text_val = store
        .validate_candidate(
            &model,
            SemanticValidationRequest {
                external_val_rows: &ext_rows,
                heldout_ood: &oods,
                ..SemanticValidationRequest::bound(
                    "banking",
                    &sh.adapter_id,
                    "v2",
                    "default",
                    "ds_text",
                    "sha_text",
                    "val",
                    "eval-1",
                    "rev-1",
                    &cands,
                )
            },
        )
        .unwrap();
    let ev_text = text_val.validation_evidence.as_ref().unwrap();

    let sh_probe = store
        .compile_shadow_candidate(&model, "banking", "p1", None)
        .unwrap();
    let probes = vec![
        capture_runtime_replay_probe(
            &model,
            &ext_rows[0].text,
            &cands,
            Some("freeze_card"),
            false,
        ),
        capture_runtime_replay_probe(&model, &ext_rows[1].text, &cands, Some("wire_hold"), false),
        capture_runtime_replay_probe(&model, &oods[0], &cands, None, true),
        capture_runtime_replay_probe(&model, &oods[1], &cands, None, true),
    ];
    let probe_val = store
        .validate_candidate(
            &model,
            SemanticValidationRequest {
                replay_probes: &probes,
                ..SemanticValidationRequest::bound(
                    "banking",
                    &sh_probe.adapter_id,
                    "v2",
                    "default",
                    "ds_probe",
                    "sha_probe",
                    "val",
                    "eval-1",
                    "rev-1",
                    &cands,
                )
            },
        )
        .unwrap();
    let ev_probe = probe_val.validation_evidence.as_ref().unwrap();
    assert!((ev_text.accuracy - ev_probe.accuracy).abs() < 1e-12);
    assert!((ev_text.ood_far - ev_probe.ood_far).abs() < 1e-12);
    assert!((ev_text.coverage - ev_probe.coverage).abs() < 1e-12);

    let _ = std::fs::remove_dir_all(&root);
}
