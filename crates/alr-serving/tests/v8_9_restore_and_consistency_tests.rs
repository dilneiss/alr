//! V8.9 Track A: Mandatory 16-case Restore Integrity Campaign & 10-point Deterministic
//! Concurrency / Generation Linearizability Regression Suite.
//!
//! Runs over the real headless `AppState` and HTTP REST/MCP routers without mocks.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::knowledge_artifact::{
    sha256_hex, ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability,
    ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization,
    RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use alr_serving::revocation::{
    AUTHORITY_CHECKPOINT_FILE, IMPORT_INPROGRESS_FILE, REVOCATION_CHECKPOINT_FILE,
    REVOCATION_LEDGER_FILE, REVOCATION_PENDING_FILE,
};
use alr_serving::{
    AppState, ArtifactProfile, CalibrationMode, ConcurrencyHook, EvaluationDatasetConfig,
    Permission, PrincipalConfig, RaceBoundary, ServeConfig,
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

const ADMIN_KEY: &str = "v8-9-admin-key-0123456789abcdef";
const IMPORTER_KEY: &str = "v8-9-importer-key-0123456789abcd";
const VALIDATOR_KEY: &str = "v8-9-validator-key-0123456789abc";
const PROMOTER_KEY: &str = "v8-9-promoter-key-0123456789ab";
const REVOKER_KEY: &str = "v8-9-revoker-key-0123456789abc";
const READER_KEY: &str = "v8-9-reader-key-0123456789abcdef";
const HMAC_KEY: &str = "v8-9-checkpoint-hmac-secret-2026";

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "alr-v8-9-track-a-{tag}-{}-{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).expect("temp dir");
    path
}

fn eval_dataset(dir: &Path) -> EvaluationDatasetConfig {
    let mut lines = Vec::new();
    for index in 0..100 {
        let (text, label) = if index % 2 == 0 {
            ("refund please", "refund")
        } else {
            ("card please", "card")
        };
        lines.push(json!({"text": text, "label": label, "is_oos": false}).to_string());
    }
    for index in 0..100 {
        lines.push(
            json!({"text": format!("weather forecast {index}"), "label": "oos", "is_oos": true})
                .to_string(),
        );
    }
    let body = lines.join("\n") + "\n";
    let path = dir.join("eval-dataset.jsonl");
    std::fs::create_dir_all(dir).expect("eval dir");
    std::fs::write(&path, body.as_bytes()).expect("eval write");
    EvaluationDatasetConfig {
        dataset_id: "fixture".to_string(),
        path,
        sha256: sha256_hex(body.as_bytes()),
        split: "operational_eval".to_string(),
        notes: Some("v8.9 test fixture".to_string()),
    }
}

fn build_config(
    data_dir: &Path,
    authority_dir: Option<&Path>,
    require_authority: bool,
    tenant: &str,
    eval_root: &Path,
) -> ServeConfig {
    let dataset = eval_dataset(eval_root);
    ServeConfig {
        evaluation_datasets: vec![dataset],
        port: 0,
        data_dir: data_dir.to_path_buf(),
        api_key: None,
        principals: vec![
            PrincipalConfig {
                actor: "admin".to_string(),
                tenant: tenant.to_string(),
                api_key: Some(ADMIN_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Admin],
                automated: false,
            },
            PrincipalConfig {
                actor: "importer".to_string(),
                tenant: tenant.to_string(),
                api_key: Some(IMPORTER_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Admin, Permission::Propose],
                automated: false,
            },
            PrincipalConfig {
                actor: "validator".to_string(),
                tenant: tenant.to_string(),
                api_key: Some(VALIDATOR_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Validate],
                automated: false,
            },
            PrincipalConfig {
                actor: "promoter".to_string(),
                tenant: tenant.to_string(),
                api_key: Some(PROMOTER_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Promote, Permission::Revoke],
                automated: false,
            },
            PrincipalConfig {
                actor: "revoker".to_string(),
                tenant: tenant.to_string(),
                api_key: Some(REVOKER_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Revoke],
                automated: false,
            },
            PrincipalConfig {
                actor: "reader".to_string(),
                tenant: tenant.to_string(),
                api_key: Some(READER_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer],
                automated: false,
            },
        ],
        tenant: tenant.to_string(),
        artifact_profile: ArtifactProfile::OpenWorld,
        calibration: CalibrationMode::Off,
        max_body_bytes: 512 * 1024,
        request_timeout: Duration::from_secs(20),
        revocation_authority_dir: authority_dir.map(Path::to_path_buf),
        revocation_require_authority: require_authority,
        revocation_authority_id: "v89-test-authority".to_string(),
        revocation_hmac_key: Some(HMAC_KEY.to_string()),
        ..Default::default()
    }
}

fn build_artifact(tag: &str) -> Vec<u8> {
    let config = SparseFeatureConfig::default();
    let mut vocab: Vec<String> = Vec::new();
    for text in ["refund", "card", "weather", tag] {
        for token in alr_models::classifiers::extract_sparse_tokens(text, &config) {
            if !vocab.contains(&token) {
                vocab.push(token);
            }
        }
    }
    let tok = |word: &str| -> u32 {
        let tokens = alr_models::classifiers::extract_sparse_tokens(word, &config);
        vocab.iter().position(|t| tokens.contains(t)).unwrap() as u32
    };
    let features = vocab.len();
    let refund = tok("refund") as usize;
    let card = tok("card") as usize;
    let weather = tok("weather") as usize;
    let mut weights = vec![0u8; features * 3];
    weights[refund * 3] = 120;
    weights[card * 3 + 1] = 120;
    weights[weather * 3 + 2] = 127;
    let classifier = ClassifierSection {
        quant: Quantization::Int8,
        classes: vec![
            "refund".to_string(),
            "card".to_string(),
            BG_LABEL.to_string(),
        ],
        bias: vec![0.0, 0.0, 0.0],
        row_scales: vec![0.01; features],
        weights,
    };
    let schema = FeatureSchema {
        config: config.clone(),
        vocab: vocab.clone(),
        idf: vec![1.0; features],
    };
    let positives = vec![
        Prototype {
            label: "refund".to_string(),
            features: vec![(tok("refund"), 1.0)],
        },
        Prototype {
            label: "card".to_string(),
            features: vec![(tok("card"), 1.0)],
        },
    ];
    let negatives = vec![Prototype {
        label: BG_LABEL.to_string(),
        features: vec![(tok("weather"), 1.0)],
    }];
    let capabilities = BTreeSet::from([
        Capability::ClosedWorld,
        Capability::Choice,
        Capability::Compressed,
        Capability::OpenWorld,
        Capability::Calibrated,
    ]);
    let gate = RejectionConfig {
        profile: "open_world".to_string(),
        min_top_prob: 0.40,
        min_bg_logit_margin: -10.0,
        min_pos_proto_sim: 0.20,
        max_bg_proto_sim: 0.90,
        min_known_energy: -50.0,
        per_class_min_prob: BTreeMap::new(),
        combiner: None,
        min_combined: 0.0,
        fitted_on: "unit".to_string(),
    };
    let background = BackgroundHead {
        label: BG_LABEL.to_string(),
        energy_mean_known: 0.0,
        energy_std_known: 0.1,
        calibrated_far_on_calibration: 0.01,
        positive_rows: 100,
        negative_rows: 100,
    };
    let mut art = KnowledgeArtifact::new(
        capabilities,
        schema,
        classifier,
        positives,
        negatives,
        ArtifactOptions {
            background: Some(background),
            rejection: Some(gate),
            ..Default::default()
        },
        Provenance {
            artifact_id: tag.to_string(),
            dataset_id: "fixture".to_string(),
            source_revision: "v89-test".to_string(),
            dataset_revision: "test".to_string(),
            created_at: "2026-11-29T00:00:00Z".to_string(),
            pipeline: "v89 fixture".to_string(),
            train_rows: 30,
            calibration_rows: 100,
            validation_rows: 200,
            seeds: vec![7],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "temperature".to_string(),
        temperature: 1.0,
        ece: 0.02,
        brier: 0.08,
        nll: 0.2,
        samples: 100,
        fitted_on: "calibration".to_string(),
        classifier_sha256: art.classifier_sha256(),
    });
    art.to_bytes().expect("artifact bytes")
}

struct Harness {
    state: Arc<AppState>,
}

impl Harness {
    fn open(cfg: ServeConfig) -> Self {
        let state = Arc::new(AppState::new(cfg).expect("open AppState"));
        state.warm_up().expect("warm up");
        Self { state }
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        key: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let app = alr_serving::rest::router(self.state.clone());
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
        let resp = app
            .oneshot(req.body(body).expect("request"))
            .await
            .expect("resp");
        let status = resp.status();
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
            .await
            .expect("body");
        let json = serde_json::from_slice(&bytes).unwrap_or_else(|_| json!({}));
        (status, json)
    }
}

async fn promote_artifact(h: &Harness, data_dir: &Path, artifact_id: &str, raw: &[u8]) {
    let inbox = data_dir.join("artifacts").join("inbox");
    std::fs::create_dir_all(&inbox).expect("inbox");
    let filename = format!("{artifact_id}.alrka");
    std::fs::write(inbox.join(&filename), raw).expect("write inbox");

    let (st, res) = h
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path": filename, "artifact_id": artifact_id})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "import {artifact_id}: {res}");

    let (st, res) = h
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id": artifact_id})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "validate {artifact_id}: {res}");
    assert_eq!(res["accepted"], true, "validation accepted: {res}");

    let (st, res) = h
        .call(
            "POST",
            "/v1/artifacts/promote",
            Some(PROMOTER_KEY),
            Some(json!({"artifact_id": artifact_id})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "promote {artifact_id}: {res}");
}

fn copy_dir_tree(src: &Path, dst: &Path) {
    if dst.exists() {
        std::fs::remove_dir_all(dst).expect("clean dst");
    }
    std::fs::create_dir_all(dst).expect("create dst");
    for entry in std::fs::read_dir(src).expect("read src") {
        let entry = entry.expect("entry");
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if s == ".alr-writer.lock" || s == ".alr-writer.owner.json" {
            continue;
        }
        let target = dst.join(&name);
        if entry.file_type().expect("type").is_dir() {
            copy_dir_tree(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

#[tokio::test]
async fn c66_blob_binding_rejects_substitution_before_evaluation() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let auth = tmp.path().join("authority");
    std::fs::create_dir_all(&auth).unwrap();
    let cfg = build_config(
        &data,
        Some(&auth),
        true,
        "tenant_a",
        &tmp.path().join("eval"),
    );
    let h = Harness::open(cfg);
    let raw = build_artifact("original");
    let sha = sha256_hex(&raw);
    let inbox = data.join("artifacts/inbox");
    std::fs::write(inbox.join("original.alrka"), &raw).unwrap();
    let (status, body) = h
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path":"original.alrka","artifact_id":"original"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let registry = data.join("artifacts/registry.json");
    let before = std::fs::read(&registry).unwrap();
    let blob = data.join("artifacts").join(format!("{sha}.alrka"));
    // Same-length, validly serialized alternate artifact: this must fail
    // binding, rather than run an evaluation and attach evidence to original.
    let other = build_artifact("replaced");
    assert_eq!(raw.len(), other.len());
    assert_ne!(sha256_hex(&other), sha);
    std::fs::write(&blob, other).unwrap();
    let (status, body) = h
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id":"original"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(std::fs::read(&registry).unwrap(), before);
    assert!(h.state.artifacts.active_identity().is_none());
    // Restore exact bytes and prove normal validation still works.
    std::fs::write(&blob, &raw).unwrap();
    let (status, body) = h
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id":"original"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["accepted"], true);
    // Growth after validation must not activate a new generation.
    std::fs::OpenOptions::new()
        .write(true)
        .open(&blob)
        .unwrap()
        .set_len(raw.len() as u64 + 1)
        .unwrap();
    let before = std::fs::read(&registry).unwrap();
    let (status, body) = h
        .call(
            "POST",
            "/v1/artifacts/promote",
            Some(PROMOTER_KEY),
            Some(json!({"artifact_id":"original"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(std::fs::read(&registry).unwrap(), before);
    assert!(h.state.artifacts.active_identity().is_none());
}

#[tokio::test]
async fn c66_artifact_restore_rechecks_profile_and_size_ceiling() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let auth = tmp.path().join("authority");
    std::fs::create_dir_all(&auth).unwrap();
    let cfg = build_config(
        &data,
        Some(&auth),
        true,
        "tenant_a",
        &tmp.path().join("eval"),
    );
    let raw = build_artifact("active");
    let h = Harness::open(cfg.clone());
    promote_artifact(&h, &data, "active", &raw).await;
    drop(h);
    let mut small = cfg.clone();
    small.artifact_max_bytes = raw.len() - 1;
    if let Ok(state) = AppState::new(small) {
        assert!(state.artifacts.active_identity().is_none());
    }
    let mut closed = cfg.clone();
    closed.artifact_profile = ArtifactProfile::ClosedWorld;
    if let Ok(state) = AppState::new(closed) {
        assert!(state.artifacts.active_identity().is_none());
    }
    let h = Harness::open(cfg);
    assert_eq!(h.state.artifacts.active_identity().unwrap().0, "active");
}

#[tokio::test]
async fn c66_invalid_registry_digest_rejected_before_blob_lookup() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let auth = tmp.path().join("authority");
    std::fs::create_dir_all(&auth).unwrap();
    let cfg = build_config(
        &data,
        Some(&auth),
        true,
        "tenant_a",
        &tmp.path().join("eval"),
    );
    let h = Harness::open(cfg.clone());
    let raw = build_artifact("candidate");
    std::fs::write(data.join("artifacts/inbox/candidate.alrka"), raw).unwrap();
    let (status, body) = h
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path":"candidate.alrka","artifact_id":"candidate"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    drop(h);
    let registry = data.join("artifacts/registry.json");
    let original = std::fs::read(&registry).unwrap();
    let mut value: Value = serde_json::from_slice(&original).unwrap();
    value["records"][0]["sha256"] = json!("../outside");
    std::fs::write(&registry, serde_json::to_vec(&value).unwrap()).unwrap();
    assert!(AppState::new(cfg.clone()).is_err());
    std::fs::write(&registry, original).unwrap();
    let h = Harness::open(cfg);
    assert!(!h.state.artifacts.is_quarantined());
}

#[tokio::test]
async fn c67_registry_invariants_reject_corrupt_snapshots() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let auth = tmp.path().join("authority");
    std::fs::create_dir_all(&auth).unwrap();
    let cfg = build_config(
        &data,
        Some(&auth),
        true,
        "tenant_a",
        &tmp.path().join("eval"),
    );
    let h = Harness::open(cfg.clone());
    promote_artifact(&h, &data, "first", &build_artifact("first")).await;
    promote_artifact(&h, &data, "second", &build_artifact("second")).await;
    let registry = data.join("artifacts/registry.json");
    let original = std::fs::read(&registry).unwrap();
    let before = h.state.artifacts.active_identity();
    let (status, _) = h
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id":"second"})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(h.state.artifacts.active_identity(), before);
    assert_eq!(std::fs::read(&registry).unwrap(), original);
    drop(h);
    for case in 0..8 {
        let mut v: Value = serde_json::from_slice(&original).unwrap();
        match case {
            0 => {
                let duplicate = v["records"][0].clone();
                v["records"].as_array_mut().unwrap().push(duplicate);
            }
            1 => v["active"] = json!("first"),
            2 => v["records"][0]["state"] = json!("active"),
            3 => v["previous_active"] = json!("missing"),
            4 => v["records"][1]["verified_evidence"]["artifact_sha256"] = json!("a".repeat(64)),
            5 => v["records"][1]["verified_evidence"] = Value::Null,
            6 => v["evidence_ledger"] = json!([]),
            7 => v["records"][1]["validator"] = v["records"][1]["importer"].clone(),
            _ => unreachable!(),
        }
        std::fs::write(&registry, serde_json::to_vec(&v).unwrap()).unwrap();
        assert!(
            AppState::new(cfg.clone()).is_err(),
            "registry mutation {case} accepted"
        );
    }
    std::fs::OpenOptions::new()
        .write(true)
        .open(&registry)
        .unwrap()
        .set_len(64 * 1024 * 1024 + 1)
        .unwrap();
    assert!(
        AppState::new(cfg.clone()).is_err(),
        "oversize registry accepted"
    );
    std::fs::write(&registry, original).unwrap();
    let h = Harness::open(cfg);
    assert_eq!(h.state.artifacts.active_identity(), before);
}

#[tokio::test]
async fn c68_activation_requires_current_policy_and_dataset() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let cfg = build_config(&data, None, false, "tenant_a", &tmp.path().join("eval"));
    let h = Harness::open(cfg.clone());
    let raw = build_artifact("candidate");
    std::fs::write(data.join("artifacts/inbox/candidate.alrka"), raw).unwrap();
    assert_eq!(
        h.call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path":"candidate.alrka","artifact_id":"candidate"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, body) = h
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id":"candidate"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["accepted"], true);
    let path = &cfg.evaluation_datasets[0].path;
    let original = std::fs::read(path).unwrap();
    let registry = data.join("artifacts/registry.json");
    let snapshot = std::fs::read(&registry).unwrap();
    let mut changed = original.clone();
    changed.push(b'\n');
    std::fs::write(path, &changed).unwrap();
    assert!(h.state.artifacts.promote("promoter", "candidate").is_err());
    assert_eq!(std::fs::read(&registry).unwrap(), snapshot);
    assert!(h.state.artifacts.active_identity().is_none());
    std::fs::write(path, &original).unwrap();
    drop(h);
    let mut changed_cfg = cfg.clone();
    changed_cfg.artifact_min_accuracy = 0.5;
    assert_ne!(changed_cfg.artifact_min_accuracy, cfg.artifact_min_accuracy);
    let h = Harness::open(changed_cfg);
    assert!(h.state.artifacts.promote("promoter", "candidate").is_err());
    assert_eq!(std::fs::read(&registry).unwrap(), snapshot);
    let (status, body) = h
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id":"candidate"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["accepted"], true);
    h.state.artifacts.promote("promoter", "candidate").unwrap();
    drop(h);
    let restored = Harness::open(cfg);
    assert!(
        restored.state.artifacts.is_quarantined(),
        "stale active policy restored"
    );
    assert!(restored.state.artifacts.active_identity().is_none());
    let (status, body) = restored
        .call(
            "POST",
            "/v1/artifacts/restore/reconcile",
            Some(ADMIN_KEY),
            Some(json!({"acknowledge_restore":true,"reason":"revalidate stale evidence"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(restored.state.artifacts.active_identity().is_none());
    assert!(restored
        .state
        .artifacts
        .promote("promoter", "candidate")
        .is_err());
    let (status, body) = restored
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id":"candidate"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["accepted"], true);
    restored
        .state
        .artifacts
        .promote("promoter", "candidate")
        .unwrap();
}

#[tokio::test]
async fn c75_interrupted_dataset_inventory_commits_preserve_recovery_bytes() {
    use alr_serving::artifacts::DatasetTrust;
    for cut in ["authority", "registry"] {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("live");
        let auth = tmp.path().join("authority");
        std::fs::create_dir_all(&auth).unwrap();
        let cfg = build_config(
            &data,
            Some(&auth),
            true,
            "tenant_a",
            &tmp.path().join("eval"),
        );
        let mut ds = eval_dataset(&tmp.path().join("dynamic"));
        ds.dataset_id = "c75-dynamic".into();
        let h = Harness::open(cfg.clone());
        h.state
            .artifacts
            .register_evaluation_dataset("producer", ds.clone())
            .unwrap();
        let root = data.join("artifacts");
        let registry = root.join("registry.json");
        let staged = root.join("dataset-inventory-prepared.json");
        let authority = auth.join("tenant_a").join(AUTHORITY_CHECKPOINT_FILE);
        let original = std::fs::read(&registry).unwrap();
        let old_authority = std::fs::read(&authority).unwrap();
        let path = if cut == "authority" {
            &authority
        } else {
            &registry
        };
        let blocked = path.with_file_name(format!(
            ".{}.tmp.{}",
            path.file_name().unwrap().to_string_lossy(),
            std::process::id()
        ));
        std::fs::create_dir(&blocked).unwrap();
        assert!(h
            .state
            .artifacts
            .approve_dataset("independent", &ds.dataset_id)
            .is_err());
        assert!(h.state.artifacts.is_quarantined());
        assert_eq!(
            h.state
                .artifacts
                .dataset_trust(&ds.dataset_id)
                .unwrap()
                .trust,
            DatasetTrust::SelfDeclared
        );
        assert_eq!(std::fs::read(&registry).unwrap(), original);
        let prepared = std::fs::read(&staged).unwrap();
        std::fs::remove_dir(&blocked).unwrap();
        drop(h);
        if cut == "authority" {
            assert_eq!(std::fs::read(&authority).unwrap(), old_authority);
            // Preparation alone cannot grant trust. Even installing the
            // prepared bytes is rejected before the authority committed.
            std::fs::write(&registry, &prepared).unwrap();
            assert!(AppState::new(cfg.clone()).is_err());
            std::fs::write(&registry, &original).unwrap();
            let h = Harness::open(cfg.clone());
            assert_eq!(
                h.state
                    .artifacts
                    .dataset_trust(&ds.dataset_id)
                    .unwrap()
                    .trust,
                DatasetTrust::SelfDeclared
            );
            drop(h);
            std::fs::remove_file(&staged).unwrap();
            let h = Harness::open(cfg);
            h.state
                .artifacts
                .approve_dataset("independent", &ds.dataset_id)
                .unwrap();
            assert!(!staged.exists());
        } else {
            assert_ne!(std::fs::read(&authority).unwrap(), old_authority);
            assert!(AppState::new(cfg.clone()).is_err());
            // Explicit offline recovery installs the exact prepared bytes;
            // startup must still verify both authority bindings and HMACs.
            std::fs::write(&registry, &prepared).unwrap();
            let h = Harness::open(cfg.clone());
            assert_eq!(
                h.state
                    .artifacts
                    .dataset_trust(&ds.dataset_id)
                    .unwrap()
                    .trust,
                DatasetTrust::OperatorApproved
            );
            drop(h);
            std::fs::remove_file(&staged).unwrap();
            let h = Harness::open(cfg);
            assert!(!h.state.artifacts.is_quarantined());
        }
    }
}

#[tokio::test]
async fn c74_authority_inventory_blocks_signed_registry_replay() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let auth = tmp.path().join("authority");
    std::fs::create_dir_all(&auth).unwrap();
    let cfg = build_config(
        &data,
        Some(&auth),
        true,
        "tenant_a",
        &tmp.path().join("eval"),
    );
    let mut ds = eval_dataset(&tmp.path().join("dynamic"));
    ds.dataset_id = "dynamic".into();
    let h = Harness::open(cfg.clone());
    h.state
        .artifacts
        .register_evaluation_dataset("producer", ds.clone())
        .unwrap();
    let registry = data.join("artifacts/registry.json");
    let checkpoint = data.join("artifacts").join(REVOCATION_CHECKPOINT_FILE);
    let old_registry = std::fs::read(&registry).unwrap();
    let old_cp = std::fs::read(&checkpoint).unwrap();
    h.state
        .artifacts
        .approve_dataset("independent", &ds.dataset_id)
        .unwrap();
    drop(h);
    let current_registry = std::fs::read(&registry).unwrap();
    let current_cp = std::fs::read(&checkpoint).unwrap();
    let authority = auth.join("tenant_a").join(AUTHORITY_CHECKPOINT_FILE);
    let current_auth = std::fs::read(&authority).unwrap();
    // Restore a genuine signed older registration and its local checkpoint.
    std::fs::write(&registry, &old_registry).unwrap();
    assert!(AppState::new(cfg.clone()).is_err());
    std::fs::write(&checkpoint, &old_cp).unwrap();
    assert!(AppState::new(cfg.clone()).is_err());
    assert_eq!(std::fs::read(&authority).unwrap(), current_auth);
    // Delete the entire inventory, leaving the authoritative binding intact.
    let mut removed: Value = serde_json::from_slice(&current_registry).unwrap();
    removed["dynamic_datasets"] = json!([]);
    std::fs::write(&registry, serde_json::to_vec(&removed).unwrap()).unwrap();
    std::fs::write(&checkpoint, &current_cp).unwrap();
    assert!(AppState::new(cfg.clone()).is_err());
    std::fs::write(&registry, &current_registry).unwrap();
    let h = Harness::open(cfg);
    assert_eq!(
        h.state
            .artifacts
            .dataset_trust(&ds.dataset_id)
            .unwrap()
            .trust,
        alr_serving::artifacts::DatasetTrust::OperatorApproved
    );
}

#[tokio::test]
async fn c74_negative_revalidation_removes_prior_eligibility() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let cfg = build_config(&data, None, false, "tenant_a", &tmp.path().join("eval"));
    let h = Harness::open(cfg.clone());
    let raw = build_artifact("candidate");
    std::fs::write(data.join("artifacts/inbox/candidate.alrka"), raw).unwrap();
    assert_eq!(
        h.call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path":"candidate.alrka","artifact_id":"candidate"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, accepted) = h
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id":"candidate"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{accepted}");
    assert_eq!(accepted["accepted"], true);
    drop(h);
    // An explicitly operator-pinned replacement evaluation reverses labels.
    let mut changed = cfg.clone();
    changed.artifact_min_accuracy = 0.9;
    let ds = &mut changed.evaluation_datasets[0];
    let text = std::fs::read_to_string(&ds.path).unwrap();
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut v: Value = serde_json::from_str(line).unwrap();
        if v["is_oos"] == false {
            v["label"] = if v["label"] == "refund" {
                json!("card")
            } else {
                json!("refund")
            };
        }
        lines.push(v.to_string());
    }
    let bytes = lines.join("\n") + "\n";
    std::fs::write(&ds.path, &bytes).unwrap();
    ds.sha256 = sha256_hex(bytes.as_bytes());
    let h = Harness::open(changed.clone());
    let (status, rejected) = h
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id":"candidate"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{rejected}");
    assert_eq!(rejected["accepted"], false, "{rejected}");
    assert!(h.state.artifacts.promote("promoter", "candidate").is_err());
    let registry: Value =
        serde_json::from_slice(&std::fs::read(data.join("artifacts/registry.json")).unwrap())
            .unwrap();
    assert_eq!(registry["records"][0]["state"], "candidate");
    assert!(registry["records"][0]["validator"].is_null());
    assert_eq!(registry["evidence_ledger"].as_array().unwrap().len(), 1);
    drop(h);
    let h = Harness::open(changed);
    assert!(h.state.artifacts.promote("promoter", "candidate").is_err());
}

#[tokio::test]
async fn c69_dynamic_dataset_trust_survives_restart_only_with_bound_authority() {
    use alr_serving::artifacts::DatasetTrust;
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let cfg = build_config(&data, None, false, "tenant_a", &tmp.path().join("eval"));
    let mut ds = eval_dataset(&tmp.path().join("dynamic"));
    ds.dataset_id = "dynamic-fixture".into();
    let h = Harness::open(cfg.clone());
    h.state
        .artifacts
        .register_evaluation_dataset("producer", ds.clone())
        .unwrap();
    assert_eq!(
        h.state
            .artifacts
            .dataset_trust(&ds.dataset_id)
            .unwrap()
            .trust,
        DatasetTrust::SelfDeclared
    );
    assert!(h
        .state
        .artifacts
        .approve_dataset("producer", &ds.dataset_id)
        .is_err());
    drop(h);
    let h = Harness::open(cfg.clone());
    assert_eq!(
        h.state
            .artifacts
            .dataset_trust(&ds.dataset_id)
            .unwrap()
            .trust,
        DatasetTrust::SelfDeclared
    );
    assert!(h
        .state
        .artifacts
        .approve_dataset("producer", &ds.dataset_id)
        .is_err());
    h.state
        .artifacts
        .approve_dataset("independent", &ds.dataset_id)
        .unwrap();
    drop(h);
    let h = Harness::open(cfg.clone());
    assert_eq!(
        h.state
            .artifacts
            .dataset_trust(&ds.dataset_id)
            .unwrap()
            .trust,
        DatasetTrust::OperatorApproved
    );
    let original = std::fs::read(&ds.path).unwrap();
    std::fs::write(&ds.path, b"changed").unwrap();
    assert!(h
        .state
        .artifacts
        .approve_dataset("independent", &ds.dataset_id)
        .is_err());
    std::fs::write(&ds.path, original).unwrap();
    let mut changed = ds.clone();
    changed.split = "alternate_eval".into();
    assert!(h
        .state
        .artifacts
        .register_evaluation_dataset("producer", changed)
        .is_err());
    drop(h);
    let registry = data.join("artifacts/registry.json");
    let original = std::fs::read(&registry).unwrap();
    let mut v: Value = serde_json::from_slice(&original).unwrap();
    v["dynamic_datasets"][0]["trust"]["approved_by"] = json!("different-actor");
    std::fs::write(&registry, serde_json::to_vec(&v).unwrap()).unwrap();
    assert!(AppState::new(cfg.clone()).is_err());
    std::fs::write(&registry, original).unwrap();
    let mut no_key = cfg.clone();
    no_key.revocation_hmac_key = None;
    assert!(AppState::new(no_key).is_err());
    let h = Harness::open(cfg);
    assert_eq!(
        h.state
            .artifacts
            .dataset_trust(&ds.dataset_id)
            .unwrap()
            .trust,
        DatasetTrust::OperatorApproved
    );
}

#[tokio::test]
async fn c68_rollback_rejects_dataset_mutation_and_registry_evidence_tampering() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let cfg = build_config(&data, None, false, "tenant_a", &tmp.path().join("eval"));
    let h = Harness::open(cfg.clone());
    promote_artifact(&h, &data, "first", &build_artifact("first")).await;
    promote_artifact(&h, &data, "second", &build_artifact("second")).await;
    let registry = data.join("artifacts/registry.json");
    let snapshot = std::fs::read(&registry).unwrap();
    let path = &cfg.evaluation_datasets[0].path;
    let original = std::fs::read(path).unwrap();
    std::fs::write(path, b"changed").unwrap();
    let active = h.state.artifacts.active_identity();
    assert!(h.state.artifacts.rollback("promoter").is_err());
    assert_eq!(h.state.artifacts.active_identity(), active);
    assert_eq!(std::fs::read(&registry).unwrap(), snapshot);
    std::fs::write(path, original).unwrap();
    drop(h);
    let mut v: Value = serde_json::from_slice(&snapshot).unwrap();
    v["records"][0]["verified_evidence"]["metrics"]["ece"] = json!(0.987654321);
    std::fs::write(&registry, serde_json::to_vec(&v).unwrap()).unwrap();
    assert!(AppState::new(cfg.clone()).is_err());
    std::fs::write(&registry, snapshot).unwrap();
    let h = Harness::open(cfg);
    h.state.artifacts.rollback("promoter").unwrap();
    assert_eq!(h.state.artifacts.active_identity().unwrap().0, "first");
}

#[tokio::test]
async fn c67_failed_registry_commit_quarantines_and_blocks_in_process_reconcile() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let auth = tmp.path().join("authority");
    std::fs::create_dir_all(&auth).unwrap();
    let cfg = build_config(
        &data,
        Some(&auth),
        true,
        "tenant_a",
        &tmp.path().join("eval"),
    );
    let h = Harness::open(cfg.clone());
    promote_artifact(&h, &data, "first", &build_artifact("first")).await;
    let registry = data.join("artifacts/registry.json");
    let original = std::fs::read(&registry).unwrap();
    let temp = registry.with_file_name(format!(".registry.json.tmp.{}", std::process::id()));
    std::fs::create_dir(&temp).unwrap();
    let result = h.state.artifacts.rollback("promoter");
    assert!(result.is_err());
    assert!(h.state.artifacts.is_quarantined());
    assert!(h.state.artifacts.active_identity().is_none());
    assert_eq!(std::fs::read(&registry).unwrap(), original);
    assert!(h
        .state
        .artifacts
        .reconcile_restore(
            "admin",
            &json!({"acknowledge_restore":true,"reason":"test recovery"})
        )
        .is_err());
    std::fs::remove_dir(&temp).unwrap();
    drop(h);
    let h = Harness::open(cfg);
    assert_eq!(h.state.artifacts.active_identity().unwrap().0, "first");
}

#[tokio::test]
async fn c67_failed_authority_commit_clears_serving_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("live");
    let auth = tmp.path().join("authority");
    std::fs::create_dir_all(&auth).unwrap();
    let cfg = build_config(
        &data,
        Some(&auth),
        true,
        "tenant_a",
        &tmp.path().join("eval"),
    );
    let h = Harness::open(cfg);
    promote_artifact(&h, &data, "first", &build_artifact("first")).await;
    let checkpoint = auth.join("tenant_a").join(AUTHORITY_CHECKPOINT_FILE);
    let temp = checkpoint.with_file_name(format!(
        ".{}.tmp.{}",
        AUTHORITY_CHECKPOINT_FILE,
        std::process::id()
    ));
    std::fs::create_dir(&temp).unwrap();
    assert!(h.state.artifacts.rollback("promoter").is_err());
    assert!(h.state.artifacts.is_quarantined());
    assert!(h.state.artifacts.active_identity().is_none());
    assert!(h
        .state
        .artifacts
        .reconcile_restore(
            "admin",
            &json!({"acknowledge_restore":true,"reason":"test recovery"})
        )
        .is_err());
    std::fs::remove_dir(&temp).unwrap();
}

#[tokio::test]
async fn restore_campaign_cases_1_to_8_prevent_resurrection_and_enforce_fail_closed_quarantine() {
    let root = temp_dir("restore_1_to_8");
    let eval_root = root.join("eval");
    let auth_dir = root.join("authority");
    let live_dir = root.join("live");
    std::fs::create_dir_all(&auth_dir).unwrap();

    let cfg = || build_config(&live_dir, Some(&auth_dir), true, "tenant_a", &eval_root);
    let art1 = build_artifact("art-v1");
    let art1_sha = sha256_hex(&art1);

    // Promote art-v1 -> backup BEFORE revocation -> revoke art-v1 -> backup AFTER revocation.
    let h = Harness::open(cfg());
    promote_artifact(&h, &live_dir, "art-v1", &art1).await;
    let (st, d) = h
        .call(
            "POST",
            "/v1/cascade/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    drop(h);

    let backup_before_revoke = root.join("backup_before_revoke");
    copy_dir_tree(&live_dir, &backup_before_revoke);

    let h = Harness::open(cfg());
    let (st, rev) = h
        .call(
            "POST",
            "/v1/artifacts/revoke",
            Some(REVOKER_KEY),
            Some(json!({"reason": "incident v89 case 1"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "revoke: {rev}");
    drop(h);

    let backup_after_revoke = root.join("backup_after_revoke");
    copy_dir_tree(&live_dir, &backup_after_revoke);

    // Case 1: Restore pre-revocation backup -> MUST quarantine, NOT resurrect!
    copy_dir_tree(&backup_before_revoke, &live_dir);
    let h1 = Harness::open(cfg());
    let (st_ready, body_ready) = h1.call("GET", "/ready", None, None).await;
    assert_eq!(st_ready, StatusCode::SERVICE_UNAVAILABLE, "{body_ready}");
    assert_eq!(body_ready["status"], "quarantined");
    let (st_dec, body_dec) = h1
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(st_dec, StatusCode::LOCKED, "{body_dec}");
    assert!(h1.state.artifacts.active_artifact().is_none());
    drop(h1);

    // Case 2: Restore post-revocation backup -> starts verified with active = null.
    copy_dir_tree(&backup_after_revoke, &live_dir);
    let h2 = Harness::open(cfg());
    let (st_ready, body_ready) = h2.call("GET", "/ready", None, None).await;
    assert_eq!(st_ready, StatusCode::OK, "{body_ready}");
    assert!(h2.state.artifacts.active_artifact().is_none());

    // Case 8: Re-import revoked digest under different identifier -> 409 Conflict!
    let inbox = live_dir.join("artifacts").join("inbox");
    std::fs::write(inbox.join("alias.alrka"), &art1).unwrap();
    let (st_imp, body_imp) = h2
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path": "alias.alrka", "artifact_id": "totally-different-id"})),
        )
        .await;
    assert_eq!(st_imp, StatusCode::CONFLICT, "digest rejected: {body_imp}");
    assert!(body_imp["error"].as_str().unwrap_or("").contains(&art1_sha));
    drop(h2);

    // Case 4: Restore backup missing revocation ledger/checkpoint -> fail closed Quarantine!
    copy_dir_tree(&backup_after_revoke, &live_dir);
    std::fs::remove_file(live_dir.join("artifacts").join(REVOCATION_LEDGER_FILE)).unwrap();
    let h4 = Harness::open(cfg());
    assert!(h4.state.artifacts.is_quarantined());
    let (st4, _) = h4
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(st4, StatusCode::LOCKED);
    drop(h4);

    // Case 5: Corrupt revocation checkpoint HMAC/JSON -> Quarantine!
    copy_dir_tree(&backup_after_revoke, &live_dir);
    let cp_path = live_dir.join("artifacts").join(REVOCATION_CHECKPOINT_FILE);
    let mut cp: Value = serde_json::from_slice(&std::fs::read(&cp_path).unwrap()).unwrap();
    cp["hmac_sha256"] = json!("0".repeat(64));
    std::fs::write(&cp_path, serde_json::to_vec(&cp).unwrap()).unwrap();
    let h5 = Harness::open(cfg());
    assert!(h5.state.artifacts.is_quarantined());
    drop(h5);

    // Case 6: Unavailable independent authority -> distinctly AuthorityUnavailable + Quarantined!
    copy_dir_tree(&backup_after_revoke, &live_dir);
    let missing_auth = root.join("offline_authority");
    let h6 = Harness::open(build_config(
        &live_dir,
        Some(&missing_auth),
        true,
        "tenant_a",
        &eval_root,
    ));
    let (_, st6) = h6
        .call("GET", "/v1/artifacts/status", Some(READER_KEY), None)
        .await;
    assert_eq!(st6["restore"]["state"], "quarantined", "{st6}");
    assert_eq!(
        st6["restore"]["authority_mode"], "authority_unavailable",
        "{st6}"
    );
    drop(h6);

    // Case 7: Restore with inconsistent tenant metadata -> Quarantined!
    copy_dir_tree(&backup_after_revoke, &live_dir);
    let h7 = Harness::open(build_config(
        &live_dir,
        Some(&auth_dir),
        true,
        "tenant_other",
        &eval_root,
    ));
    assert!(h7.state.artifacts.is_quarantined());
    drop(h7);

    // Case 3: Older generation restored over newer generation -> Quarantined!
    // Promote art-v2 cleanly first on clean live2 -> backup at G1 -> promote art-v3 at G2 -> restore G1 backup.
    let auth3 = root.join("auth3");
    let live3 = root.join("live3");
    std::fs::create_dir_all(&auth3).unwrap();
    let cfg3 = || build_config(&live3, Some(&auth3), true, "tenant_a", &eval_root);
    let art2 = build_artifact("art-v2");
    let art3 = build_artifact("art-v3");
    let h = Harness::open(cfg3());
    promote_artifact(&h, &live3, "art-v2", &art2).await;
    drop(h);
    let backup_g1 = root.join("backup_g1");
    copy_dir_tree(&live3, &backup_g1);
    let h = Harness::open(cfg3());
    promote_artifact(&h, &live3, "art-v3", &art3).await;
    drop(h);
    copy_dir_tree(&backup_g1, &live3);
    let h3 = Harness::open(cfg3());
    assert!(
        h3.state.artifacts.is_quarantined(),
        "older G1 backup must quarantine over G2 authority"
    );
    drop(h3);

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn restore_campaign_cases_9_to_16_reconciliation_cache_and_recovery() {
    let root = temp_dir("restore_9_to_16");
    let eval_root = root.join("eval");
    let auth_dir = root.join("authority");
    let live_dir = root.join("live");
    std::fs::create_dir_all(&auth_dir).unwrap();
    let cfg = || build_config(&live_dir, Some(&auth_dir), true, "tenant_a", &eval_root);

    let art_a = build_artifact("art-a");
    let art_b = build_artifact("art-b");
    let art_c = build_artifact("art-c");
    let art_d = build_artifact("art-d");

    // Case 10: Multiple promotions & revocations: A -> revoke -> B -> C -> revoke C.
    let h = Harness::open(cfg());
    promote_artifact(&h, &live_dir, "art-a", &art_a).await;
    // Populate cascade T0 cache for Case 15.
    let (st, cached_res) = h
        .call(
            "POST",
            "/v1/cascade/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{cached_res}");
    let (st, cached_hit) = h
        .call(
            "POST",
            "/v1/cascade/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(cached_hit["tier"], "t0_verified_cache");
    drop(h);

    let backup_before_all_revokes = root.join("backup_pre_revokes");
    copy_dir_tree(&live_dir, &backup_before_all_revokes);

    let h = Harness::open(cfg());
    assert_eq!(
        h.call(
            "POST",
            "/v1/artifacts/revoke",
            Some(REVOKER_KEY),
            Some(json!({"reason": "revoke A"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    promote_artifact(&h, &live_dir, "art-b", &art_b).await;
    promote_artifact(&h, &live_dir, "art-c", &art_c).await;
    assert_eq!(
        h.call(
            "POST",
            "/v1/artifacts/revoke",
            Some(REVOKER_KEY),
            Some(json!({"reason": "revoke C"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    drop(h);

    // Case 10 & 14 & 15 & 16: Restore pre-revocation backup -> quarantined -> restart before reconcile stays quarantined ->
    // non-admin reconcile rejected -> Admin reconcile succeeds, invalidates caches -> restart persists clean ->
    // art-a & art-c stay blacklisted while clean art-d promotes cleanly!
    copy_dir_tree(&backup_before_all_revokes, &live_dir);
    let h1 = Harness::open(cfg());
    assert!(h1.state.artifacts.is_quarantined());
    // Restart before reconcile preserves quarantine!
    drop(h1);
    let h2 = Harness::open(cfg());
    assert!(h2.state.artifacts.is_quarantined());

    // Non-admin rejected with 403; anonymous rejected with 401.
    assert_eq!(
        h2.call(
            "POST",
            "/v1/artifacts/restore/reconcile",
            None,
            Some(json!({"acknowledge_restore": true, "reason": "anon"}))
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        h2.call(
            "POST",
            "/v1/artifacts/restore/reconcile",
            Some(PROMOTER_KEY),
            Some(json!({"acknowledge_restore": true, "reason": "non-admin"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );

    // Admin reconcile clears quarantine, invalidates caches, keeps both art-a & art-c revoked.
    let (st_rec, body_rec) = h2
        .call(
            "POST",
            "/v1/artifacts/restore/reconcile",
            Some(ADMIN_KEY),
            Some(json!({"acknowledge_restore": true, "reason": "operator restore verification"})),
        )
        .await;
    assert_eq!(st_rec, StatusCode::OK, "{body_rec}");
    assert_eq!(body_rec["reconciled"], true);
    assert_eq!(body_rec["cache_invalidated"], true);

    let (st_r, ready_body) = h2.call("GET", "/ready", None, None).await;
    assert_eq!(st_r, StatusCode::OK, "{ready_body}");
    // Case 15: cache entry cannot survive into post-reconcile queries.
    let (st_c, post_c) = h2
        .call(
            "POST",
            "/v1/cascade/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(st_c, StatusCode::OK, "{post_c}");
    assert_ne!(post_c["tier"], "t0_verified_cache");
    assert_eq!(post_c["accepted"], false);

    // Case 9: rollback while revoked / no previous active fails cleanly!
    let (st_rb, _) = h2
        .call("POST", "/v1/artifacts/rollback", Some(PROMOTER_KEY), None)
        .await;
    assert_eq!(st_rb, StatusCode::FORBIDDEN);

    // Promote fresh clean art-d after recovery -> restart persists clean verified state!
    promote_artifact(&h2, &live_dir, "art-d", &art_d).await;
    drop(h2);
    let h_after = Harness::open(cfg());
    assert!(!h_after.state.artifacts.is_quarantined());
    let (st_ok, dec_ok) = h_after
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(st_ok, StatusCode::OK, "{dec_ok}");
    assert_eq!(dec_ok["decision"]["intent"], "refund");

    // Case 13: External authority advances out-of-band while serving + live reconcile purges!
    let auth_cp_path = auth_dir.join("tenant_a").join(AUTHORITY_CHECKPOINT_FILE);
    let mut auth_cp: Value =
        serde_json::from_slice(&std::fs::read(&auth_cp_path).unwrap()).unwrap();
    let art_d_sha = sha256_hex(&art_d);
    let mut digests: Vec<String> =
        serde_json::from_value(auth_cp["revoked_digests"].clone()).unwrap();
    digests.push(art_d_sha.clone());
    auth_cp["revoked_digests"] = json!(digests);
    let cp_canonical = json!({
        "schema": auth_cp["schema"],
        "tenant": auth_cp["tenant"],
        "authority_id": auth_cp["authority_id"],
        "authority_configured": auth_cp["authority_configured"],
        "revocation_seq": auth_cp["revocation_seq"],
        "restore_generation": auth_cp["restore_generation"],
        "latest_generation": auth_cp["latest_generation"],
        "ledger_tip_hash": auth_cp["ledger_tip_hash"],
        "active_artifact_id": auth_cp["active_artifact_id"],
        "active_artifact_sha256": auth_cp["active_artifact_sha256"],
        "revoked_digests": auth_cp["revoked_digests"],
        "revoked_artifact_ids": auth_cp["revoked_artifact_ids"],
        "revoked_skill_ids": auth_cp["revoked_skill_ids"],
        "revoked_candidate_ids": auth_cp["revoked_candidate_ids"],
        "updated_at": auth_cp["updated_at"],
        "updated_by": auth_cp["updated_by"],
    });
    let cp_sha = sha256_hex(cp_canonical.to_string().as_bytes());
    auth_cp["checkpoint_sha256"] = json!(cp_sha);
    // Re-seal using HMAC key
    let hmac = alr_models_hmac(HMAC_KEY.as_bytes(), cp_sha.as_bytes());
    auth_cp["hmac_sha256"] = json!(hmac);
    std::fs::write(&auth_cp_path, serde_json::to_vec_pretty(&auth_cp).unwrap()).unwrap();

    let (st_live_rec, body_live_rec) = h_after
        .call(
            "POST",
            "/v1/artifacts/restore/reconcile",
            Some(ADMIN_KEY),
            Some(json!({"acknowledge_restore": true, "reason": "live external authority sync"})),
        )
        .await;
    assert_eq!(st_live_rec, StatusCode::OK, "{body_live_rec}");
    assert!(h_after.state.artifacts.active_artifact().is_none());
    drop(h_after);

    // Case 11: Interrupted revocation persistence marker triggers quarantine cleanly!
    std::fs::write(
        live_dir.join("artifacts").join(REVOCATION_PENDING_FILE),
        b"{}",
    )
    .unwrap();
    let h11 = Harness::open(cfg());
    assert!(h11.state.artifacts.is_quarantined());
    // A malformed intent has unknown scope. Admin acknowledgement alone
    // must not discard it or infer that no revocation was pending.
    assert_ne!(
        h11.call(
            "POST",
            "/v1/artifacts/restore/reconcile",
            Some(ADMIN_KEY),
            Some(json!({"acknowledge_restore": true, "reason": "recover interrupted revocation"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert!(h11.state.artifacts.is_quarantined());
    assert_eq!(
        std::fs::read(live_dir.join("artifacts").join(REVOCATION_PENDING_FILE)).unwrap(),
        b"{}"
    );
    drop(h11);
    // Fixture cleanup stands in for explicit operator repair, not a runtime
    // mechanism for silently deleting an unknown intent.
    std::fs::remove_file(live_dir.join("artifacts").join(REVOCATION_PENDING_FILE)).unwrap();

    // Case 12: Incomplete artifact import marker triggers quarantine cleanly!
    std::fs::write(
        live_dir.join("artifacts").join(IMPORT_INPROGRESS_FILE),
        b"{\"artifact_id\":\"half\"}",
    )
    .unwrap();
    let h12 = Harness::open(cfg());
    assert!(h12.state.artifacts.is_quarantined());
    drop(h12);

    let _ = std::fs::remove_dir_all(&root);
}

fn alr_models_hmac(key: &[u8], data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut k = [0u8; 64];
    if key.len() > 64 {
        let d = Sha256::digest(key);
        k[..32].copy_from_slice(&d);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; 64];
    let mut opad = [0x5cu8; 64];
    for i in 0..64 {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let ih = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(ih);
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = outer.finalize();
    let mut s = String::with_capacity(64);
    for b in digest {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deterministic_race_boundaries_exercise_409_and_linearizable_commits() {
    let root = temp_dir("race_boundaries");
    let eval_root = root.join("eval");
    let data_dir = root.join("live");
    let h = Harness::open(build_config(&data_dir, None, false, "tenant_a", &eval_root));
    let art_a = build_artifact("race-a");
    let art_b = build_artifact("race-b");
    let art_c = build_artifact("race-c");

    // Promote A -> validate B -> promote B (now active=B, previous_active=A).
    promote_artifact(&h, &data_dir, "race-a", &art_a).await;
    promote_artifact(&h, &data_dir, "race-b", &art_b).await;
    // Import & validate C ahead of time for replacement race.
    let inbox = data_dir.join("artifacts").join("inbox");
    std::fs::write(inbox.join("race-c.alrka"), &art_c).unwrap();
    assert_eq!(
        h.call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path": "race-c.alrka", "artifact_id": "race-c"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        h.call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id": "race-c"}))
        )
        .await
        .0,
        StatusCode::OK
    );

    // 1. Replacement race across BeforeSnapshot, AfterSnapshot, DuringInference, AfterInference, BeforeValidation.
    for (boundary, strong_mode, expect_status) in [
        (RaceBoundary::BeforeSnapshot, true, StatusCode::OK), // sees new generation cleanly
        (RaceBoundary::AfterSnapshot, false, StatusCode::OK), // snapshot keeps old generation cleanly
        (RaceBoundary::AfterSnapshot, true, StatusCode::CONFLICT), // strong detects change -> 409!
        (RaceBoundary::DuringInference, false, StatusCode::OK),
        (RaceBoundary::DuringInference, true, StatusCode::CONFLICT),
        (RaceBoundary::AfterInference, true, StatusCode::CONFLICT),
        (RaceBoundary::BeforeValidation, true, StatusCode::CONFLICT),
    ] {
        // Ensure active artifact before boundary test is reset cleanly by rollback/promote alternation or fresh state:
        let current_before = h.state.artifacts.active_identity().unwrap().2;
        let (hook, entered_rx, release_tx) = GateHook::new(boundary);
        h.state.artifacts.set_concurrency_hook(Some(hook));

        let state_bg = h.state.clone();
        let req_task = tokio::task::spawn_blocking(move || {
            state_bg
                .artifacts
                .decide_with_consistency("refund please", strong_mode)
        });
        entered_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("entered boundary");

        // Perform rollback / promotion while request is paused at boundary:
        if boundary == RaceBoundary::AfterInference {
            h.state.artifacts.rollback("promoter").expect("rollback");
        } else if h.state.artifacts.active_identity().unwrap().0 == "race-b" {
            h.state
                .artifacts
                .rollback("promoter")
                .expect("rollback to A");
        } else {
            h.state
                .artifacts
                .promote("promoter", "race-b")
                .unwrap_or_else(|_| {
                    // Rollback alternates B <-> A cleanly!
                    h.state.artifacts.rollback("promoter").unwrap()
                });
        }
        let _ = release_tx.send(());
        h.state.artifacts.set_concurrency_hook(None);

        let res = req_task.await.unwrap();
        match expect_status {
            StatusCode::CONFLICT => {
                assert!(
                    matches!(res, Err(alr_serving::ArtifactError::Conflict(_))),
                    "boundary {boundary:?} strong={strong_mode} expected Conflict, got {res:?}"
                );
            }
            StatusCode::OK => {
                let val = res.expect("snapshot or post-swap OK");
                if boundary == RaceBoundary::BeforeSnapshot {
                    assert!(val["generation"].as_u64().unwrap() > current_before);
                } else {
                    assert_eq!(val["generation"].as_u64().unwrap(), current_before);
                }
            }
            _ => unreachable!(),
        }
    }

    // 2. Replace with race-c + Cache Publication race (DuringCachePublication) on CascadeService!
    assert_eq!(
        h.call(
            "POST",
            "/v1/artifacts/promote",
            Some(PROMOTER_KEY),
            Some(json!({"artifact_id": "race-c"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (hook_cache, entered_cache, release_cache) =
        GateHook::new(RaceBoundary::DuringCachePublication);
    h.state.artifacts.set_concurrency_hook(Some(hook_cache));
    let state_cache = h.state.clone();
    let cache_task = tokio::task::spawn_blocking(move || {
        state_cache.cascade.decide_checked("refund please", true)
    });
    entered_cache
        .recv_timeout(Duration::from_secs(5))
        .expect("entered cache publication");
    // Revoke active race-c while cascade is attempting to publish T0 cache entry!
    assert_eq!(
        h.call(
            "POST",
            "/v1/artifacts/revoke",
            Some(REVOKER_KEY),
            Some(json!({"reason": "revoke during cache publication"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let _ = release_cache.send(());
    h.state.artifacts.set_concurrency_hook(None);
    let cache_res = cache_task.await.unwrap();
    assert!(
        matches!(cache_res, Err(alr_serving::ArtifactError::Conflict(_))),
        "expected Conflict when revoking during cache pub: {cache_res:?}"
    );
    assert_eq!(
        h.state.cascade.status()["cache_entries"],
        0,
        "stale entry must NOT enter T0 cache"
    );

    // 3. Re-promote clean art-d and test AfterValidationBeforeCommit + Knowledge Compaction race!
    let art_d = build_artifact("race-d");
    promote_artifact(&h, &data_dir, "race-d", &art_d).await;
    let gen_d = h.state.artifacts.active_identity().unwrap().2;

    let (hook_commit, entered_commit, release_commit) =
        GateHook::new(RaceBoundary::AfterValidationBeforeCommit);
    h.state.artifacts.set_concurrency_hook(Some(hook_commit));
    let state_commit = h.state.clone();
    let commit_task = tokio::task::spawn_blocking(move || {
        state_commit
            .artifacts
            .decide_with_consistency("refund please", true)
    });
    entered_commit
        .recv_timeout(Duration::from_secs(5))
        .expect("entered commit window");

    let rev_finished = Arc::new(AtomicBool::new(false));
    let rev_flag = rev_finished.clone();
    let state_rev = h.state.clone();
    let revoke_task = tokio::task::spawn_blocking(move || {
        let out = state_rev
            .artifacts
            .revoke("revoker", "commit linearizability test");
        rev_flag.store(true, Ordering::SeqCst);
        out
    });
    // Revocation MUST block on served.write() while decide(strong) holds the commit lock!
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        !rev_finished.load(Ordering::SeqCst),
        "revoke must wait at served.write() until committed read completes"
    );
    let _ = release_commit.send(());
    h.state.artifacts.set_concurrency_hook(None);

    let committed = commit_task
        .await
        .unwrap()
        .expect("pre-revocation commit succeeds");
    assert_eq!(committed["generation"], gen_d);
    let revoked_out = revoke_task
        .await
        .unwrap()
        .expect("revoke succeeds after commit");
    assert!(revoked_out["generation"].as_u64().unwrap() > gen_d);

    // Freshness endpoint immediately rejects stale generation!
    let (st_fresh, fresh_body) = h
        .call(
            "POST",
            "/v1/artifacts/freshness",
            Some(READER_KEY),
            Some(json!({"artifact_id": "race-d", "generation": gen_d})),
        )
        .await;
    assert_eq!(st_fresh, StatusCode::OK);
    assert_eq!(fresh_body["fresh"], false);

    // 4. Compaction race: promote skills triggering KnowledgeService + concurrent decide & revocation!
    let art_e = build_artifact("race-e");
    promote_artifact(&h, &data_dir, "race-e", &art_e).await;
    let st_knowledge = h.state.clone();
    let comp_task = tokio::task::spawn_blocking(move || {
        for idx in 0..8 {
            let sid = format!("skill_compact_{idx}");
            st_knowledge
                .knowledge
                .propose(
                    "importer",
                    &json!({
                        "skill_id": sid,
                        "intent": sid,
                        "domain": "support",
                        "examples": [
                            {"text": format!("refund order batch {idx}"), "label": sid},
                            {"text": format!("duplicate charge batch {idx}"), "label": sid},
                            {"text": format!("process refund {idx}"), "label": sid},
                            {"text": format!("billing refund {idx}"), "label": sid},
                            {"text": "my parcel arrived damaged", "label": "other"},
                            {"text": "what are business hours", "label": "other"}
                        ],
                        "positive_checks": [
                            format!("refund order batch {idx}"),
                            format!("duplicate charge batch {idx}"),
                            format!("process refund {idx}")
                        ],
                        "negative_checks": [
                            "what are your business hours",
                            "how do I reset my password",
                            "update delivery address",
                            "weather today is sunny"
                        ],
                        "risk_policy": "informational"
                    }),
                )
                .expect("propose skill");
            let val = st_knowledge
                .knowledge
                .validate(&sid, 1, "validator")
                .expect("validate skill");
            assert_eq!(val["accepted"], true, "{val}");
            st_knowledge
                .knowledge
                .promote("promoter", &sid, 1)
                .expect("promote skill");
        }
    });
    let st_infer = h.state.clone();
    let infer_task = tokio::task::spawn_blocking(move || {
        for _ in 0..30 {
            let _ = st_infer
                .artifacts
                .decide_with_consistency("refund please", true);
            let _ = st_infer.knowledge.decide(
                "refund order",
                Some("support"),
                0.0,
                alr_models::decision_runtime::RiskClass::Informational,
            );
        }
    });
    comp_task.await.unwrap();
    infer_task.await.unwrap();
    // Revoke skill_compact_0 via KnowledgeService -> verifies tombstone persisted in revocation ledger!
    let (st_kr, kr_body) = h
        .call(
            "POST",
            "/v1/knowledge/revoke",
            Some(REVOKER_KEY),
            Some(json!({"skill_id": "skill_compact_0", "reason": "compaction race cleanup"})),
        )
        .await;
    assert_eq!(st_kr, StatusCode::OK, "{kr_body}");
    assert!(kr_body["revocation_seq"].as_u64().unwrap() >= 1);

    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn skill_revocation_preserves_artifact_generation_and_clean_restart() {
    let root = temp_dir("skill_revoke_restart");
    let eval_root = root.join("eval");
    let data_dir = root.join("live");
    let auth_dir = root.join("authority");
    std::fs::create_dir_all(&auth_dir).unwrap();
    let art_a = build_artifact("sk-restart-a");

    let cfg = build_config(&data_dir, Some(&auth_dir), true, "tenant_a", &eval_root);
    let h = Harness::open(cfg.clone());
    promote_artifact(&h, &data_dir, "sk-restart-a", &art_a).await;

    for idx in 0..3 {
        let sid = format!("skill_restart_{idx}");
        h.state
            .knowledge
            .propose(
                "proposer",
                &json!({
                    "skill_id": sid,
                    "intent": format!("intent_{idx}"),
                    "domain": "support",
                    "examples": [
                        {"text": format!("restart refund token {idx}"), "label": format!("intent_{idx}")},
                        {"text": format!("urgent refund token {idx}"), "label": format!("intent_{idx}")},
                        {"text": "order pepperoni pizza", "label": "other"},
                        {"text": "weather forecast sunny", "label": "other"}
                    ],
                    "positive_checks": [format!("restart refund token {idx}"), format!("urgent refund token {idx}")],
                    "negative_checks": ["order pepperoni pizza", "weather forecast sunny"],
                    "risk_policy": "informational"
                }),
            )
            .expect("propose skill");
        let val = h
            .state
            .knowledge
            .validate(&sid, 1, "validator")
            .expect("validate skill");
        assert_eq!(val["accepted"], true, "{val}");
        h.state
            .knowledge
            .promote("promoter", &sid, 1)
            .expect("promote skill");
    }

    let (st_rv, rv_body) = h
        .call(
            "POST",
            "/v1/knowledge/revoke",
            Some(REVOKER_KEY),
            Some(json!({"skill_id": "skill_restart_0", "reason": "clean restart parity"})),
        )
        .await;
    assert_eq!(st_rv, StatusCode::OK, "{rv_body}");
    drop(h);

    // Restart with the exact same local dir + external authority: must stay ready, NOT falsely quarantine.
    let h2 = Harness::open(cfg);
    let (st_ready, ready_body) = h2.call("GET", "/ready", None, None).await;
    assert_eq!(
        st_ready,
        StatusCode::OK,
        "unexpected quarantine on restart: {ready_body}"
    );
    assert_eq!(
        h2.state
            .artifacts
            .active_identity()
            .as_ref()
            .map(|a| a.0.as_str()),
        Some("sk-restart-a")
    );
    assert!(
        h2.state.artifacts.revocation().status_json()["revoked_skills_count"]
            .as_u64()
            .unwrap_or(0)
            >= 1
    );

    let _ = std::fs::remove_dir_all(&root);
}
