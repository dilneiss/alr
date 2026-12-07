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

fn build_c91_precision_fixture(tag: &str) -> Vec<u8> {
    use alr_models::semantic_compiler::REPR_VERSION_V9_5;
    use alr_models::semantic_v95::{QMatV95, SemanticV95Spec, V95_SENT_DIM};

    let mut artifact = KnowledgeArtifact::from_bytes(&build_semantic_alrka1(tag)).unwrap();
    let model = artifact.semantic_representation.as_mut().unwrap();
    let dim = model.spec.dim;
    let buckets = model.spec.subword_buckets;
    let mut pieces: Vec<_> = (0..buckets).map(|i| format!("piece{i}")).collect();
    for (i, token) in ["<s>", "<pad>", "</s>", "<unk>"].into_iter().enumerate() {
        pieces[i] = token.into();
    }
    let mat = |rows: usize, cols: usize| QMatV95 {
        rows,
        cols,
        scales: vec![0.01; rows],
        data: vec![0; rows * cols],
    };
    let mut bias = vec![0.0; V95_SENT_DIM];
    bias[0] = 1.0;
    let mut spec_json = json!({
        "schema":1,"model_tag":tag,"dim":dim,"tok_dim":8,"cross_dim":8,
        "esim_hidden":8,"cross_hidden":8,"max_seq_len":16,"unk_id":3,
        "sp_pieces":pieces,"sp_scores":vec![-1.0;buckets],
        "pos_emb":mat(16,dim),"emb_scale":1.0,"ln0_g":vec![1.0;dim],
        "ln0_b":vec![0.0;dim],"conv_w":vec![0.0;3*dim],"conv_b":vec![0.0;dim],
        "ln1_g":vec![1.0;dim],"ln1_b":vec![0.0;dim],"layers":[],
        "attn_pool_w":vec![0.0;dim],"attn_pool_b":0.0,"cls_mix":0.0,
        "sent_proj":mat(V95_SENT_DIM,dim),"sent_bias":bias,
        "tok_proj":mat(8,dim),"tok_bias":vec![0.0;8],
        "xa_proj":mat(8,dim),"xa_bias":vec![0.0;8],
        "esim_w":mat(8,32),"esim_b":vec![0.0;8],
        "cross_hidden_w":mat(8,32),"cross_hidden_b":vec![0.0;8]
    });
    let heads = json!({
        "w_cross_choice":vec![0.0;8],"b_cross_choice":0.0,
        "w_nli":vec![vec![0.0;8];3],"b_nli":[0.0,0.0,0.0],
        "w_cross_score":vec![0.0;8],"b_cross_score":0.0,
        "choice_gate":{"rank_weights":[1.0,0.0,0.0,0.0,0.0],
            "accept_weights":vec![0.0;10],"accept_bias":0.0,"platt_a":1.0,
            "platt_b":0.0,"accept_threshold":0.5,"min_cos_floor":0.25,
            "rerank_top_k":4,"score_temp":1.0},
        "noul_cal":{"temp":1.0,"entail_threshold":0.5,"contradict_threshold":0.5,"min_margin":0.15},
        "score_head":{"pair_weights":vec![0.0;7],"pair_temp":1.0,
            "ood_weights":vec![0.0;6],"ood_bias":0.0,"ood_threshold":0.5,
            "min_cos_floor":0.2,"conformal_q80_norm":0.2,"conformal_q90_norm":0.3}
    });
    spec_json
        .as_object_mut()
        .unwrap()
        .extend(heads.as_object().unwrap().clone());
    let spec: SemanticV95Spec =
        serde_json::from_value(spec_json).expect("synthetic precision fixture");
    model.spec.repr_version = REPR_VERSION_V9_5;
    model.spec.v95 = Some(spec);
    artifact.to_bytes().expect("serialize synthetic V95")
}

#[tokio::test]
async fn c91_serving_precision_pinned_across_promotion_rollback_restart() {
    use alr_models::continual_semantic::encoder_digest_of;
    use alr_models::semantic_v95::SemanticRuntimeMemoryMode::{F32Dequantized, Int8Compact};

    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("live");
    let authority = root.path().join("authority");
    let eval = root.path().join("eval");
    std::fs::create_dir_all(&authority).unwrap();
    let config = || build_config(&data_dir, Some(&authority), &eval);
    let state = Arc::new(AppState::new(config()).unwrap());
    state.warm_up().unwrap();
    let inbox = data_dir.join("artifacts").join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();

    let assert_pinned = |state: &AppState, expected_id: &str| {
        assert_eq!(state.artifacts.active_identity().unwrap().0, expected_id);
        state
            .artifacts
            .with_active_semantic_representation(|model| {
                let model = model.expect("active semantic representation");
                let v = model.spec.v95.as_ref().expect("V95 representation");
                let identity = encoder_digest_of(model);
                let first = v.encode_text_cached(model, "refund");
                assert_eq!(v.runtime_memory_mode(), F32Dequantized);
                assert!(!v.set_runtime_memory_mode(Int8Compact));
                assert!(v.set_runtime_memory_mode(F32Dequantized));
                assert_eq!(encoder_digest_of(model), identity);
                assert!(Arc::ptr_eq(&first, &v.encode_text_cached(model, "refund")));
                identity
            })
    };

    let mut identities = Vec::new();
    for id in ["precision-a", "precision-b"] {
        let file = format!("{id}.alrka");
        let bytes = build_c91_precision_fixture(id);
        let detached = KnowledgeArtifact::from_bytes(&bytes).unwrap();
        assert!(
            detached
                .semantic_representation()
                .unwrap()
                .spec
                .v95
                .as_ref()
                .unwrap()
                .set_runtime_memory_mode(Int8Compact),
            "fixture must start unpinned"
        );
        std::fs::write(inbox.join(&file), bytes).unwrap();
        for (path, key, body) in [
            (
                "/v1/artifacts/import",
                IMPORTER_KEY,
                json!({"path":file,"artifact_id":id}),
            ),
            (
                "/v1/artifacts/validate",
                VALIDATOR_KEY,
                json!({"artifact_id":id}),
            ),
            (
                "/v1/artifacts/promote",
                PROMOTER_KEY,
                json!({"artifact_id":id}),
            ),
        ] {
            let (status, response) =
                call_app(state.clone(), "POST", path, Some(key), Some(body)).await;
            assert_eq!(status, StatusCode::OK, "{path}: {response}");
        }
        identities.push(assert_pinned(&state, id));
    }
    assert_ne!(identities[0], identities[1]);
    let (denied, _) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/rollback",
        Some(PROMOTER_KEY),
        None,
    )
    .await;
    assert_eq!(denied, StatusCode::FORBIDDEN);
    assert_eq!(assert_pinned(&state, "precision-b"), identities[1]);
    let (status, response) = call_app(
        state.clone(),
        "POST",
        "/v1/artifacts/rollback",
        Some(ADMIN_KEY),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "rollback: {response}");
    assert_eq!(assert_pinned(&state, "precision-a"), identities[0]);
    drop(state);
    let restored = AppState::new(config()).unwrap();
    restored.warm_up().unwrap();
    assert_eq!(assert_pinned(&restored, "precision-a"), identities[0]);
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

// Real loopback HTTP, two independently constructed routers, one governed
// disposable semantic fixture. Never load the frozen research candidate.
#[test]
fn c84_shared_http_admission_and_semantic_load() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("live");
        let mut cfg = build_config(&data, None, &root.path().join("eval"));
        cfg.max_concurrent_requests = 1;
        cfg.request_timeout = Duration::from_secs(1);
        let state = Arc::new(AppState::new(cfg).unwrap());
        state.warm_up().unwrap();
        let inbox = data.join("artifacts/inbox");
        std::fs::create_dir_all(&inbox).unwrap();
        std::fs::write(inbox.join("c84-fixture.alrka"), build_semantic_alrka1("c84-fixture")).unwrap();
        let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(10)).build().unwrap();
        let mut urls = Vec::new();
        let mut servers = Vec::new();
        for _ in 0..2 {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            urls.push(format!("http://{}", listener.local_addr().unwrap()));
            let app = alr_serving::rest::router(state.clone());
            let (stop, done) = tokio::sync::oneshot::channel();
            let handle = tokio::spawn(async move { axum::serve(listener, app).with_graceful_shutdown(async { let _ = done.await; }).await.unwrap(); });
            servers.push((stop,handle));
        }
        for (path,key,payload) in [
            ("/v1/artifacts/import",IMPORTER_KEY,json!({"path":"c84-fixture.alrka","artifact_id":"c84-fixture"})),
            ("/v1/artifacts/validate",VALIDATOR_KEY,json!({"artifact_id":"c84-fixture"})),
            ("/v1/artifacts/promote",PROMOTER_KEY,json!({"artifact_id":"c84-fixture"})),
        ] {
            let response = client.post(format!("{}{path}",urls[0])).bearer_auth(key).json(&payload).send().await.unwrap();
            let code=response.status(); let body:Value=response.json().await.unwrap(); assert_eq!(code,StatusCode::OK,"{path}: {body}");
        }
        let payload = json!({"state":"two debits hit after a single purchase checkout","criteria":{"dup_charge":"A payment processed more than once for one purchase","login_fail":"Customer cannot sign into the portal due to lockout"},"consistency":"strong"});
        let request = |idx:usize, mcp:bool, body:Value| {
            let client=client.clone();let url=urls[idx].clone();
            async move {
                let (path,body)=if mcp {("/mcp",json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"alr.dynamic.choice","arguments":body}}))} else {("/v1/dynamic/choice",body)};
                let start=std::time::Instant::now();
                let response=client.post(format!("{url}{path}")).bearer_auth(READER_KEY).json(&body).send().await.unwrap();
                let status=response.status();let value:Value=response.json().await.unwrap();
                (status,if mcp&&status==StatusCode::OK {value["result"].clone()}else{value},start.elapsed().as_secs_f64()*1000.0)
            }
        };
        // Completion accounting precedes permit destruction. Wait for a real
        // HTTP admission rather than assuming a zero running gauge is enough.
        let wait_capacity = || async {
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let status = client.get(format!("{}/health",urls[0])).send().await.unwrap().status();
                    if status == StatusCode::OK { break; }
                    assert_eq!(status,StatusCode::SERVICE_UNAVAILABLE);
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }).await.unwrap();
        };
        let (status,gold,_) = request(0,false,payload.clone()).await;
        assert_eq!(status,StatusCode::OK,"{gold}");assert_eq!(gold["representation_mode"],"semantic_alrka1");assert_eq!(gold["action_authorized"],false);
        let stable = |value:&Value,expected:&Value| { for field in ["representation_mode","choice","generation","action_authorized","confidence","ranking"] {assert_eq!(value[field],expected[field],"{field}");} };
        let mut sequential=Vec::new();
        for i in 0..32 { let (status,value,ms)=request(i%2,i%2==1,payload.clone()).await;assert_eq!(status,StatusCode::OK);stable(&value,&gold);sequential.push(ms); }
        // Two listeners cannot obtain two permits. Keep the sole CPU worker
        // occupied deterministically through the HTTP deadline.
        let (hook,entered,release)=BarrierHook::new(RaceBoundary::DuringInference);
        state.artifacts.set_concurrency_hook(Some(hook));
        let task=tokio::spawn(request(0,false,payload.clone()));
        tokio::time::timeout(Duration::from_secs(3),async { loop { match entered.try_recv() { Ok(())=>break, Err(mpsc::TryRecvError::Empty)=>tokio::time::sleep(Duration::from_millis(1)).await, Err(e)=>panic!("hook failed: {e}") } } }).await.unwrap();
        assert_eq!(request(1,true,payload.clone()).await.0,StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(task.await.unwrap().0,StatusCode::REQUEST_TIMEOUT);
        assert_eq!(state.http.snapshot()["cpu_jobs"]["running"],1);
        assert_eq!(request(1,true,payload.clone()).await.0,StatusCode::SERVICE_UNAVAILABLE);
        release.send(()).unwrap();
        state.artifacts.set_concurrency_hook(None);
        tokio::time::timeout(Duration::from_secs(3),async {while state.http.snapshot()["cpu_jobs"]["running"]!=0{tokio::time::sleep(Duration::from_millis(1)).await;}}).await.unwrap();
        wait_capacity().await;
        // The only blocking worker is now occupied by a test-only blocker.
        let (entered_tx,entered_rx)=tokio::sync::oneshot::channel();
        let (release_tx,release_rx)=mpsc::channel();
        let blocker=tokio::task::spawn_blocking(move || {let _=entered_tx.send(());let _=release_rx.recv_timeout(Duration::from_secs(5));});
        entered_rx.await.unwrap();
        let before=state.http.snapshot();
        assert_eq!(request(1,true,payload.clone()).await.0,StatusCode::REQUEST_TIMEOUT);
        release_tx.send(()).unwrap();blocker.await.unwrap();
        tokio::time::timeout(Duration::from_secs(3),async {while state.http.snapshot()["cpu_jobs"]["cancelled_before_start"]==before["cpu_jobs"]["cancelled_before_start"] {tokio::time::sleep(Duration::from_millis(1)).await;}}).await.unwrap();
        let after=state.http.snapshot();assert_eq!(after["cpu_jobs"]["completed"],before["cpu_jobs"]["completed"]);assert_eq!(after["cpu_jobs"]["running"],0);
        wait_capacity().await;
        let (status,value,_)=request(0,false,payload.clone()).await;assert_eq!(status,StatusCode::OK);stable(&value,&gold);
        // Mixed REST/MCP and repeated/distinct inputs, with a deliberately
        // tiny admission budget. Verify all successful replies against gold.
        let mut bodies=Vec::new();let mut expected=Vec::new();
        for i in 0..4 {let mut body=payload.clone();if i>0{body["state"]=json!(format!("two debits hit after checkout case {i}"));}let (status,value,_)=request(0,false,body.clone()).await;assert_eq!(status,StatusCode::OK);assert_eq!(value["action_authorized"],false);bodies.push(body);expected.push(value);}
        let mut accepted=0;let mut rejected=0;let mut samples=Vec::new();
        let before=state.http.snapshot();
        for _ in 0..8 { let mut tasks=Vec::new();for i in 0..8 {tasks.push((i%4,tokio::spawn(request(i%2,i%2==1,bodies[i%4].clone()))));}for (i,task) in tasks {let (status,value,ms)=task.await.unwrap();match status {StatusCode::OK=>{stable(&value,&expected[i]);accepted+=1;samples.push(ms);},StatusCode::SERVICE_UNAVAILABLE=>rejected+=1,_=>panic!("unexpected HTTP {status}: {value}")}} }
        assert_eq!(accepted+rejected,64);assert!(accepted>0);
        let diag:Value=client.get(format!("{}/v1/diagnostics",urls[1])).bearer_auth(READER_KEY).send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
        let http=&diag["http"];assert_eq!(diag["transport_limits"]["max_concurrent_requests"],1);
        assert_eq!(http["cpu_jobs"]["completed"].as_u64().unwrap()-before["cpu_jobs"]["completed"].as_u64().unwrap(),accepted);
        assert_eq!(http["rejected"]["overload"].as_u64().unwrap()-before["rejected"]["overload"].as_u64().unwrap(),rejected);
        assert_eq!(http["rejected"]["timeout"],2);assert_eq!(http["cpu_timing"]["peak_running"],1);assert_eq!(http["cpu_timing"]["cancelled_queue_residence_us"]["samples"],1);
        let p95=|mut v:Vec<f64>|{v.sort_by(f64::total_cmp);v[((v.len() as f64*0.95).ceil() as usize)-1]};
        println!("C84_HTTP {}",json!({"sequential_requests":32,"sequential_p95_ms":p95(sequential),"mixed_offered":64,"mixed_completed":accepted,"mixed_rejected":rejected,"mixed_p95_ms":p95(samples),"timeout_verified":2,"overload_while_timed_out_worker_running":true,"cpu_timing":http["cpu_timing"],"cpu_jobs":http["cpu_jobs"]}));
        for (stop,handle) in servers {let _=stop.send(());tokio::time::timeout(Duration::from_secs(3),handle).await.unwrap().unwrap();}
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c85_strong_dynamic_and_batch_commit_before_capability_revocation() {
    for batch in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("live");
        let state =
            Arc::new(AppState::new(build_config(&data, None, &root.path().join("eval"))).unwrap());
        state.warm_up().unwrap();
        let inbox = data.join("artifacts/inbox");
        std::fs::create_dir_all(&inbox).unwrap();
        std::fs::write(inbox.join("c85.alrka"), build_semantic_alrka1("c85")).unwrap();
        for (path, key, body) in [
            (
                "/v1/artifacts/import",
                IMPORTER_KEY,
                json!({"path":"c85.alrka","artifact_id":"c85"}),
            ),
            (
                "/v1/artifacts/validate",
                VALIDATOR_KEY,
                json!({"artifact_id":"c85"}),
            ),
            (
                "/v1/artifacts/promote",
                PROMOTER_KEY,
                json!({"artifact_id":"c85"}),
            ),
        ] {
            let (status, body) = call_app(state.clone(), "POST", path, Some(key), Some(body)).await;
            assert_eq!(status, StatusCode::OK, "{body}");
        }
        let criteria = json!({"dup_charge":"A payment processed more than once","login_fail":"Cannot login due to password lockout"});
        let (path, body) = if batch {
            (
                "/v1/decisions",
                json!({"consistency":"strong","domain":"default","task_profile":"default","evidence":[{"id":"e1","excerpt":"two debits hit after checkout"}],"questions":{"q":{"type":"choice","criteria":criteria}}}),
            )
        } else {
            (
                "/v1/dynamic/choice",
                json!({"consistency":"strong","domain":"default","task_profile":"default","state":"two debits hit after checkout","criteria":criteria}),
            )
        };
        let (hook, entered, release) = BarrierHook::new(RaceBoundary::AfterValidationBeforeCommit);
        state.artifacts.set_concurrency_hook(Some(hook));
        let reader = state.clone();
        let payload = body.clone();
        let infer = tokio::spawn(async move {
            call_app(reader, "POST", path, Some(READER_KEY), Some(payload)).await
        });
        entered
            .recv_timeout(Duration::from_secs(5))
            .expect("commit hook reached");
        let before = state.artifacts.revocation().revocation_seq();
        let mutation = state.clone();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let mut revoke = tokio::task::spawn_blocking(move || {
            let _ = started_tx.send(());
            mutation.artifacts.revoke_capability("revoker",&json!({"capability":"choice","domain":"default","task_profile":"default","reason":"c85 commit race"}))
        });
        started_rx.await.unwrap();
        // Unlike checking only the served generation, this also protects the
        // durable revocation write that occurs before served publication.
        assert!(
            tokio::time::timeout(Duration::from_millis(100), &mut revoke)
                .await
                .is_err(),
            "revocation escaped commit lock"
        );
        assert_eq!(state.artifacts.revocation().revocation_seq(), before);
        release.send(()).unwrap();
        let (status, committed) = infer.await.unwrap();
        assert_eq!(status, StatusCode::OK, "{committed}");
        if batch {
            assert_eq!(committed["answers"]["q"]["action_authorized"], false);
        } else {
            assert_eq!(committed["action_authorized"], false);
            assert_eq!(committed["revocation_seq"], before);
        }
        revoke.await.unwrap().unwrap();
        state.artifacts.set_concurrency_hook(None);
        assert!(state.artifacts.revocation().revocation_seq() > before);
        let (status, after) =
            call_app(state.clone(), "POST", path, Some(READER_KEY), Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{after}");
        if batch {
            assert!(!after["answers"]["q"]["decision_strategy"]
                .as_str()
                .unwrap()
                .contains("semantic"));
        } else {
            assert_eq!(after["capability_authorized"], false);
            assert_eq!(after["representation_mode"], "lexical_r0");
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
