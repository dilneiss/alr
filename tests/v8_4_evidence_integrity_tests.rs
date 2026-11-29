//! V8.4 — trustworthy evaluation evidence through the real REST management
//! surface.
//!
//! Every case starts from the same governed lifecycle (import by one principal,
//! validate by another) and changes exactly one thing: a fabricated metric, a
//! fabricated count, a foreign artifact digest, a foreign dataset digest, an
//! untrusted evaluator, a modified signed bundle, a replayed policy, a missing
//! dataset, a missing signature, self-approval or cross-tenant access.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::knowledge_artifact::{
    sha256_hex, ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability,
    ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization,
    RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use alr_serving::evidence::{
    sign, EvaluationCounts, EvidenceMetrics, EvidencePolicy, SubmittedEvidence,
    EVIDENCE_FORMAT_VERSION,
};
use alr_serving::{
    AppState, ArtifactProfile, CalibrationMode, EvaluationDatasetConfig, EvaluatorConfig,
    EvidenceMode, Permission, PrincipalConfig, ServeConfig,
};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const IMPORTER_KEY: &str = "v8-4-importer-key-0123456789";
const VALIDATOR_KEY: &str = "v8-4-validator-key-01234567";
const PROMOTER_KEY: &str = "v8-4-promoter-key-012345678";
const EVALUATOR_KEY: &str = "v8-4-independent-evaluator-key";
const EVALUATOR_ID: &str = "independent-evaluator";
const EVALUATOR_REVISION: &str = "v8.4.0";

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("alr-v8-4-{tag}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn evaluation_dataset(dir: &Path) -> EvaluationDatasetConfig {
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
    let path = dir.join("operational-eval.jsonl");
    std::fs::write(&path, body.as_bytes()).unwrap();
    EvaluationDatasetConfig {
        dataset_id: "fixture".to_string(),
        path,
        sha256: sha256_hex(body.as_bytes()),
        split: "operational_eval".to_string(),
        notes: Some("independent development fixture".to_string()),
    }
}

fn serve_config(dir: &Path, mode: EvidenceMode) -> ServeConfig {
    ServeConfig {
        port: 0,
        data_dir: dir.to_path_buf(),
        api_key: None,
        principals: vec![
            PrincipalConfig {
                actor: "alice".to_string(),
                tenant: "tenant_a".to_string(),
                api_key: Some(IMPORTER_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Admin],

                automated: false,
            },
            PrincipalConfig {
                actor: "bob".to_string(),
                tenant: "tenant_a".to_string(),
                api_key: Some(VALIDATOR_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Validate],

                automated: false,
            },
            PrincipalConfig {
                actor: "carol".to_string(),
                tenant: "tenant_a".to_string(),
                api_key: Some(PROMOTER_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer, Permission::Promote, Permission::Admin],

                automated: false,
            },
        ],
        tenant: "tenant_a".to_string(),
        artifact_profile: ArtifactProfile::OpenWorld,
        artifact_min_accuracy: 0.80,
        artifact_max_far: 0.10,
        evaluation_datasets: vec![evaluation_dataset(dir)],
        evaluators: vec![EvaluatorConfig {
            evaluator_id: EVALUATOR_ID.to_string(),
            revision: EVALUATOR_REVISION.to_string(),
            key: EVALUATOR_KEY.to_string(),
        }],
        evidence_mode: mode,
        calibration: CalibrationMode::Off,
        max_body_bytes: 1024 * 1024,
        request_timeout: Duration::from_secs(20),
        ..Default::default()
    }
}

fn vocab() -> Vec<String> {
    let config = SparseFeatureConfig::default();
    let mut out: Vec<String> = Vec::new();
    for text in ["refund", "card", "weather"] {
        for token in alr_models::classifiers::extract_sparse_tokens(text, &config) {
            if !out.contains(&token) {
                out.push(token);
            }
        }
    }
    out
}

fn token_id(vocab: &[String], word: &str) -> u32 {
    let config = SparseFeatureConfig::default();
    let tokens = alr_models::classifiers::extract_sparse_tokens(word, &config);
    vocab.iter().position(|t| tokens.contains(t)).unwrap() as u32
}

fn artifact(artifact_id: &str) -> KnowledgeArtifact {
    let vocab = vocab();
    let features = vocab.len();
    let refund = token_id(&vocab, "refund") as usize;
    let card = token_id(&vocab, "card") as usize;
    let weather = token_id(&vocab, "weather") as usize;
    let mut weights = vec![0u8; features * 3];
    weights[refund * 3] = 120;
    weights[card * 3 + 1] = 120;
    weights[weather * 3 + 2] = 127;
    let mut artifact = KnowledgeArtifact::new(
        [
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::OpenWorld,
            Capability::Compressed,
        ],
        FeatureSchema {
            config: SparseFeatureConfig::default(),
            vocab: vocab.clone(),
            idf: vec![1.0; features],
        },
        ClassifierSection {
            quant: Quantization::Int8,
            classes: vec![
                "refund".to_string(),
                "card".to_string(),
                BG_LABEL.to_string(),
            ],
            bias: vec![0.0, 0.0, 0.0],
            row_scales: vec![0.01; features],
            weights,
        },
        vec![
            Prototype {
                label: "refund".to_string(),
                features: vec![(token_id(&vocab, "refund"), 1.0)],
            },
            Prototype {
                label: "card".to_string(),
                features: vec![(token_id(&vocab, "card"), 1.0)],
            },
        ],
        vec![Prototype {
            label: BG_LABEL.to_string(),
            features: vec![(token_id(&vocab, "weather"), 1.0)],
        }],
        ArtifactOptions {
            background: Some(BackgroundHead {
                label: BG_LABEL.to_string(),
                energy_mean_known: 0.0,
                energy_std_known: 0.1,
                calibrated_far_on_calibration: 0.0,
                positive_rows: 100,
                negative_rows: 100,
            }),
            rejection: Some(RejectionConfig {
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
            }),
            ..Default::default()
        },
        Provenance {
            artifact_id: artifact_id.to_string(),
            dataset_id: "fixture".to_string(),
            source_revision: "test".to_string(),
            dataset_revision: "test".to_string(),
            created_at: "test".to_string(),
            pipeline: "evidence integrity fixture".to_string(),
            train_rows: 30,
            calibration_rows: 100,
            validation_rows: 200,
            seeds: vec![7],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    artifact.calibration = Some(ArtifactCalibration {
        method: "temperature".to_string(),
        temperature: 1.0,
        ece: 0.0,
        brier: 0.0,
        nll: 0.0,
        samples: 100,
        fitted_on: "calibration".to_string(),
        classifier_sha256: artifact.classifier_sha256(),
    });
    artifact.capabilities.insert(Capability::Calibrated);
    artifact
}

fn policy(config: &ServeConfig) -> EvidencePolicy {
    EvidencePolicy {
        min_accuracy: config.artifact_min_accuracy as f64,
        max_far: config.artifact_max_far as f64,
        min_samples: 100,
        artifact_profile: "open_world".to_string(),
        engine_version: config.engine_version.clone(),
        tenant: config.tenant.clone(),
    }
}

fn metrics_for(
    correct: usize,
    in_domain: usize,
    false_accepts: usize,
    out_of_domain: usize,
) -> EvidenceMetrics {
    EvidenceMetrics {
        accuracy: correct as f64 / in_domain as f64,
        coverage: correct as f64 / in_domain as f64,
        selective_accuracy: 1.0,
        far: false_accepts as f64 / out_of_domain as f64,
        false_reject_rate: 0.0,
        ece: 0.012,
        brier: 0.03,
        nll: 0.10,
    }
}

fn bundle(
    config: &ServeConfig,
    artifact_sha: &str,
    dataset_sha: &str,
    counts: EvaluationCounts,
    metrics: EvidenceMetrics,
    evaluator: (&str, &str),
) -> SubmittedEvidence {
    SubmittedEvidence {
        format_version: EVIDENCE_FORMAT_VERSION,
        artifact_sha256: artifact_sha.to_string(),
        dataset_sha256: dataset_sha.to_string(),
        split: "operational_eval".to_string(),
        evaluator_id: evaluator.0.to_string(),
        evaluator_revision: evaluator.1.to_string(),
        configuration_sha256: policy(config).digest(),
        counts,
        metrics,
        calibration_samples: 100,
        evaluated_at: "unix:1700000000".to_string(),
        signature: None,
    }
}

fn honest() -> (EvaluationCounts, EvidenceMetrics) {
    (
        EvaluationCounts {
            in_domain: 100,
            out_of_domain: 100,
            correct: 100,
            incorrect: 0,
            abstentions: 0,
            false_accepts: 0,
            false_rejects: 0,
        },
        metrics_for(100, 100, 0, 100),
    )
}

struct Harness {
    state: Arc<AppState>,
}

impl Harness {
    fn new(config: ServeConfig) -> Self {
        let state = Arc::new(AppState::new(config).expect("state"));
        state.warm_up().expect("warm up");
        Self { state }
    }

    async fn call(
        &self,
        method: &str,
        path: &str,
        key: &str,
        body: Option<Value>,
        extra: Option<(&str, &str)>,
    ) -> (StatusCode, Value) {
        let app = alr_serving::rest::router(self.state.clone());
        let mut builder = Request::builder()
            .method(method)
            .uri(path)
            .header("authorization", format!("Bearer {key}"));
        if let Some((name, value)) = extra {
            builder = builder.header(name, value);
        }
        let request = match body {
            Some(value) => builder
                .header("content-type", "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = app.oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 4 * 1024 * 1024)
            .await
            .unwrap();
        let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, value)
    }

    async fn import(
        &self,
        dir: &Path,
        name: &str,
        bytes: &[u8],
        evidence: Option<Value>,
    ) -> (StatusCode, Value) {
        let inbox = dir.join("artifacts").join("inbox");
        std::fs::create_dir_all(&inbox).unwrap();
        std::fs::write(inbox.join(name), bytes).unwrap();
        let mut body = json!({"path": name, "artifact_id": name.trim_end_matches(".alrka")});
        if let Some(evidence) = evidence {
            body["evidence"] = evidence;
        }
        self.call(
            "POST",
            "/v1/artifacts/import",
            IMPORTER_KEY,
            Some(body),
            None,
        )
        .await
    }

    async fn validate(&self, artifact_id: &str) -> (StatusCode, Value) {
        self.call(
            "POST",
            "/v1/artifacts/validate",
            VALIDATOR_KEY,
            Some(json!({"artifact_id": artifact_id})),
            None,
        )
        .await
    }
}

/// Import an artifact with optional evidence, validate it, and return the
/// validation response.
async fn run_case(
    tag: &str,
    mode: EvidenceMode,
    evidence: impl Fn(&ServeConfig, &str, &str) -> Option<Value>,
) -> (StatusCode, Value, ServeConfig) {
    let dir = temp_dir(tag);
    let config = serve_config(&dir, mode);
    let bytes = artifact(tag).to_bytes().unwrap();
    let sha = sha256_hex(&bytes);
    let dataset_sha = config.evaluation_datasets[0].sha256.clone();
    let harness = Harness::new(config.clone());
    let (import_status, imported) = harness
        .import(
            &dir,
            &format!("{tag}.alrka"),
            &bytes,
            evidence(&config, &sha, &dataset_sha),
        )
        .await;
    assert_eq!(import_status, StatusCode::OK, "import failed: {imported}");
    let (status, body) = harness.validate(tag).await;
    let _ = std::fs::remove_dir_all(&dir);
    (status, body, config)
}

#[tokio::test]
async fn fabricated_importer_metrics_cannot_validate_an_artifact() {
    // Fabricated accuracy.
    let (status, body, _) = run_case(
        "fabricated-accuracy",
        EvidenceMode::Reevaluate,
        |c, sha, ds| {
            let (counts, _) = honest();
            let mut metrics = metrics_for(100, 100, 0, 100);
            metrics.accuracy = 0.999;
            Some(json!(bundle(
                c,
                sha,
                ds,
                counts,
                metrics,
                (EVALUATOR_ID, EVALUATOR_REVISION)
            )))
        },
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("metrics"));

    // Fabricated FAR.
    let (status, body, _) = run_case("fabricated-far", EvidenceMode::Reevaluate, |c, sha, ds| {
        let (counts, _) = honest();
        let mut metrics = metrics_for(100, 100, 0, 100);
        metrics.far = 0.0;
        metrics.accuracy = 1.0;
        let mut counts = counts;
        counts.false_accepts = 9;
        Some(json!(bundle(
            c,
            sha,
            ds,
            counts,
            metrics,
            (EVALUATOR_ID, EVALUATOR_REVISION)
        )))
    })
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Fabricated sample counts.
    let (status, body, _) = run_case(
        "fabricated-counts",
        EvidenceMode::Reevaluate,
        |c, sha, ds| {
            let (mut counts, mut metrics) = honest();
            counts.correct = 99;
            counts.incorrect = 1;
            metrics.accuracy = 0.99;
            metrics.selective_accuracy = 0.99;
            metrics.coverage = 1.0;
            Some(json!(bundle(
                c,
                sha,
                ds,
                counts,
                metrics,
                (EVALUATOR_ID, EVALUATOR_REVISION)
            )))
        },
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Invalid coverage in the claimed metrics.
    let (status, body, _) = run_case(
        "fabricated-coverage",
        EvidenceMode::Reevaluate,
        |c, sha, ds| {
            let (counts, _) = honest();
            let mut metrics = metrics_for(100, 100, 0, 100);
            metrics.coverage = 1.5;
            Some(json!(bundle(
                c,
                sha,
                ds,
                counts,
                metrics,
                (EVALUATOR_ID, EVALUATOR_REVISION)
            )))
        },
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");

    // Evidence belonging to another artifact.
    let (status, body, _) = run_case(
        "foreign-artifact",
        EvidenceMode::Reevaluate,
        |c, _sha, ds| {
            let (counts, metrics) = honest();
            Some(json!(bundle(
                c,
                "00".repeat(32).as_str(),
                ds,
                counts,
                metrics,
                (EVALUATOR_ID, EVALUATOR_REVISION)
            )))
        },
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("another artifact"));

    // Evidence belonging to another dataset.
    let (status, body, _) = run_case(
        "foreign-dataset",
        EvidenceMode::Reevaluate,
        |c, sha, _ds| {
            let (counts, metrics) = honest();
            Some(json!(bundle(
                c,
                sha,
                "11".repeat(32).as_str(),
                counts,
                metrics,
                (EVALUATOR_ID, EVALUATOR_REVISION)
            )))
        },
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("another dataset"));

    // Unauthorized evaluator identity.
    let (status, body, _) = run_case(
        "untrusted-evaluator",
        EvidenceMode::Reevaluate,
        |c, sha, ds| {
            let (counts, metrics) = honest();
            Some(json!(bundle(
                c,
                sha,
                ds,
                counts,
                metrics,
                ("rogue-evaluator", "v1")
            )))
        },
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("not trusted"));

    // Honest re-evaluation is accepted without any importer evidence.
    let (status, body, _) = run_case("honest", EvidenceMode::Reevaluate, |_, _, _| None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["accepted"], true);
    assert_eq!(body["metric_source"], "reevaluated");
    assert!(body.get("counts").is_none());
    assert_eq!(body["correct"], 100);
    assert_eq!(body["false_accepts"], 0);
    assert_eq!(body["accuracy"], 1.0);
    assert_eq!(body["far"], 0.0);
}

#[tokio::test]
async fn signed_evidence_is_authenticated_and_its_metrics_follow_from_counts() {
    // A correctly signed bundle from the configured evaluator is accepted.
    let dir = temp_dir("signed-ok");
    let config = serve_config(&dir, EvidenceMode::Signed);
    let bytes = artifact("signed-ok").to_bytes().unwrap();
    let sha = sha256_hex(&bytes);
    let (counts, metrics) = honest();
    let mut evidence = bundle(
        &config,
        &sha,
        &config.evaluation_datasets[0].sha256,
        counts,
        metrics,
        (EVALUATOR_ID, EVALUATOR_REVISION),
    );
    sign(&mut evidence, EVALUATOR_KEY);
    let harness = Harness::new(config);
    let (status, imported) = harness
        .import(&dir, "signed-ok.alrka", &bytes, Some(json!(evidence)))
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    let (status, body) = harness.validate("signed-ok").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["accepted"], true);
    assert_eq!(body["metric_source"], "signed");
    let _ = std::fs::remove_dir_all(&dir);

    // Modified counts invalidate the signature.
    let dir = temp_dir("signed-modified");
    let config = serve_config(&dir, EvidenceMode::Signed);
    let bytes = artifact("signed-modified").to_bytes().unwrap();
    let sha = sha256_hex(&bytes);
    let (counts, metrics) = honest();
    let mut evidence = bundle(
        &config,
        &sha,
        &config.evaluation_datasets[0].sha256,
        counts,
        metrics,
        (EVALUATOR_ID, EVALUATOR_REVISION),
    );
    sign(&mut evidence, EVALUATOR_KEY);
    evidence.counts.correct = 99;
    let harness = Harness::new(config);
    let (status, imported) = harness
        .import(&dir, "signed-modified.alrka", &bytes, Some(json!(evidence)))
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    let (status, body) = harness.validate("signed-modified").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("signature"));
    let _ = std::fs::remove_dir_all(&dir);

    // Signed evidence is mandatory in `signed` mode.
    let dir = temp_dir("signed-missing");
    let config = serve_config(&dir, EvidenceMode::Signed);
    let bytes = artifact("signed-missing").to_bytes().unwrap();
    let harness = Harness::new(config);
    let (status, imported) = harness
        .import(&dir, "signed-missing.alrka", &bytes, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    let (status, body) = harness.validate("signed-missing").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("signed evidence"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn evidence_cannot_be_replayed_under_another_policy_or_tenant() {
    // A bundle produced under a permissive policy is not reusable under a
    // stricter one.
    let dir = temp_dir("policy-replay");
    let permissive = serve_config(&dir, EvidenceMode::Reevaluate);
    let bytes = artifact("policy-replay").to_bytes().unwrap();
    let sha = sha256_hex(&bytes);
    let (counts, metrics) = honest();
    let evidence = bundle(
        &permissive,
        &sha,
        &permissive.evaluation_datasets[0].sha256,
        counts,
        metrics,
        (EVALUATOR_ID, EVALUATOR_REVISION),
    );
    let mut strict = serve_config(&dir, EvidenceMode::Reevaluate);
    strict.artifact_min_accuracy = 0.90;
    let harness = Harness::new(strict);
    let (status, imported) = harness
        .import(&dir, "policy-replay.alrka", &bytes, Some(json!(evidence)))
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    let (status, body) = harness.validate("policy-replay").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("incompatible evaluation policy"));
    let _ = std::fs::remove_dir_all(&dir);

    // No configured evaluation dataset means no trusted measurement is possible.
    let dir = temp_dir("missing-dataset");
    let mut config = serve_config(&dir, EvidenceMode::Reevaluate);
    config.evaluation_datasets.clear();
    let bytes = artifact("missing-dataset").to_bytes().unwrap();
    let harness = Harness::new(config);
    let (status, imported) = harness
        .import(&dir, "missing-dataset.alrka", &bytes, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    let (status, body) = harness.validate("missing-dataset").await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"]
        .as_str()
        .unwrap()
        .contains("no trusted evaluation dataset"));
    let _ = std::fs::remove_dir_all(&dir);

    // Self-approval is refused before any evaluation.
    let dir = temp_dir("self-approval");
    let config = serve_config(&dir, EvidenceMode::Reevaluate);
    let bytes = artifact("self-approval").to_bytes().unwrap();
    let harness = Harness::new(config);
    let (status, imported) = harness
        .import(&dir, "self-approval.alrka", &bytes, None)
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    let (status, body) = harness
        .call(
            "POST",
            "/v1/artifacts/validate",
            IMPORTER_KEY,
            Some(json!({"artifact_id": "self-approval"})),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body["error"].as_str().unwrap().contains("cannot validate"));

    // A validator cannot act in another tenant.
    let (status, body) = harness
        .call(
            "POST",
            "/v1/artifacts/validate",
            VALIDATOR_KEY,
            Some(json!({"artifact_id": "self-approval"})),
            Some(("x-alr-tenant", "tenant_b")),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let _ = std::fs::remove_dir_all(&dir);
}
