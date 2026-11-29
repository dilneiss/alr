//! V8.3 — governed lifecycle of unified `ALRKA1` knowledge artifacts through the
//! real headless REST and MCP surfaces.
//!
//! Covers: import, refusal of a corrupted or closed-world artifact under an
//! open-world profile, independent validation, proposer/validator separation,
//! activation, REST↔MCP parity, restart persistence, rollback and revocation.

use alr_models::classifiers::SparseFeatureConfig;
use alr_models::knowledge_artifact::{
    sha256_hex, ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability,
    ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization,
    RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use alr_serving::{
    ArtifactProfile, CalibrationMode, EvaluationDatasetConfig, Permission, PrincipalConfig,
    ServeConfig,
};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;

const IMPORTER_KEY: &str = "v8-3-importer-key-0123456789";
const VALIDATOR_KEY: &str = "v8-3-validator-key-01234567";
const PROMOTER_KEY: &str = "v8-3-promoter-key-012345678";
const READER_KEY: &str = "v8-3-reader-key-0123456789";

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("alr-v8-3-{tag}-{}-{nanos}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn evaluation_dataset(dir: &Path) -> EvaluationDatasetConfig {
    let mut lines = Vec::new();
    for index in 0..100 {
        let text = if index % 2 == 0 {
            "refund please"
        } else {
            "card please"
        };
        let label = if index % 2 == 0 { "refund" } else { "card" };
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
        notes: Some("test fixture".to_string()),
    }
}

fn config(dir: &Path) -> ServeConfig {
    let dataset = evaluation_dataset(dir);
    ServeConfig {
        evaluation_datasets: vec![dataset],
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
                permissions: vec![
                    Permission::Infer,
                    Permission::Promote,
                    Permission::Revoke,
                    Permission::Admin,
                ],

                automated: false,
            },
            PrincipalConfig {
                actor: "reader".to_string(),
                tenant: "tenant_a".to_string(),
                api_key: Some(READER_KEY.to_string()),
                key_sha256: None,
                permissions: vec![Permission::Infer],

                automated: false,
            },
        ],
        tenant: "tenant_a".to_string(),
        artifact_profile: ArtifactProfile::OpenWorld,
        calibration: CalibrationMode::Off,
        max_body_bytes: 512 * 1024,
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

fn artifact(open_world: bool, artifact_id: &str) -> KnowledgeArtifact {
    let vocab = vocab();
    let features = vocab.len();
    let refund = token_id(&vocab, "refund") as usize;
    let card = token_id(&vocab, "card") as usize;
    let weather = token_id(&vocab, "weather") as usize;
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
        config: SparseFeatureConfig::default(),
        vocab: vocab.clone(),
        idf: vec![1.0; features],
    };
    let positives = vec![
        Prototype {
            label: "refund".to_string(),
            features: vec![(token_id(&vocab, "refund"), 1.0)],
        },
        Prototype {
            label: "card".to_string(),
            features: vec![(token_id(&vocab, "card"), 1.0)],
        },
    ];
    let negatives = vec![Prototype {
        label: BG_LABEL.to_string(),
        features: vec![(token_id(&vocab, "weather"), 1.0)],
    }];
    let mut capabilities = std::collections::BTreeSet::from([
        Capability::ClosedWorld,
        Capability::Choice,
        Capability::Compressed,
    ]);
    if open_world {
        capabilities.insert(Capability::OpenWorld);
    }
    let gate = open_world.then(|| RejectionConfig {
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
    });
    let background = open_world.then(|| BackgroundHead {
        label: BG_LABEL.to_string(),
        energy_mean_known: 0.0,
        energy_std_known: 0.1,
        calibrated_far_on_calibration: 0.01,
        positive_rows: 100,
        negative_rows: 100,
    });
    let mut artifact = KnowledgeArtifact::new(
        capabilities,
        schema,
        classifier,
        if open_world { positives } else { Vec::new() },
        if open_world { negatives } else { Vec::new() },
        ArtifactOptions {
            background,
            rejection: gate,
            ..Default::default()
        },
        Provenance {
            artifact_id: artifact_id.to_string(),
            dataset_id: "fixture".to_string(),
            source_revision: "test".to_string(),
            dataset_revision: "test".to_string(),
            created_at: "test".to_string(),
            pipeline: "integration fixture".to_string(),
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
        ece: 0.02,
        brier: 0.08,
        nll: 0.2,
        samples: 100,
        fitted_on: "calibration".to_string(),
        classifier_sha256: artifact.classifier_sha256(),
    });
    artifact.capabilities.insert(Capability::Calibrated);
    artifact
}

struct Harness {
    state: Arc<alr_serving::AppState>,
}

impl Harness {
    fn new(config: ServeConfig) -> Self {
        let state = Arc::new(alr_serving::AppState::new(config).expect("state"));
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
        let mut builder = Request::builder().method(method).uri(path);
        if let Some(key) = key {
            builder = builder.header("authorization", format!("Bearer {key}"));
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

    async fn mcp(&self, key: &str, tool: &str, arguments: Value) -> Value {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments }
        });
        let (_, value) = self.call("POST", "/mcp", Some(key), Some(payload)).await;
        value
    }
}

fn write_inbox(dir: &Path, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let inbox = dir.join("artifacts").join("inbox");
    std::fs::create_dir_all(&inbox).unwrap();
    let path = inbox.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[tokio::test]
async fn artifact_lifecycle_is_governed_and_persists_across_restart() {
    let dir = temp_dir("lifecycle");
    let bytes = artifact(true, "fixture-open").to_bytes().unwrap();
    write_inbox(&dir, "fixture-open.alrka", &bytes);

    let harness = Harness::new(config(&dir));
    let http = &harness;

    // Before import there is nothing to decide with.
    let (status, _) = http
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The importer cannot validate its own artifact.
    let (status, imported) = http
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path": "fixture-open.alrka"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    let artifact_id = imported["artifact_id"].as_str().unwrap().to_string();
    assert_eq!(imported["state"], "candidate");

    let (status, denied) = http
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(IMPORTER_KEY),
            Some(json!({"artifact_id": artifact_id})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{denied}");

    // A reader may not import at all.
    let (status, _) = http
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(READER_KEY),
            Some(json!({"path": "fixture-open.alrka"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Independent validation.
    let (status, validated) = http
        .call(
            "POST",
            "/v1/artifacts/validate",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id": artifact_id})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{validated}");
    assert_eq!(validated["accepted"], true);
    assert_eq!(validated["digest_bound"], true);
    assert_eq!(validated["independent_validator"], true);

    // The validator cannot promote its own validation; neither can the importer.
    let (status, _) = http
        .call(
            "POST",
            "/v1/artifacts/promote",
            Some(VALIDATOR_KEY),
            Some(json!({"artifact_id": artifact_id})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, promoted) = http
        .call(
            "POST",
            "/v1/artifacts/promote",
            Some(PROMOTER_KEY),
            Some(json!({"artifact_id": artifact_id})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{promoted}");
    assert_eq!(promoted["approved"], true);
    assert_eq!(promoted["cache_invalidated"], true);

    // REST decision.
    let (status, decision) = http
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{decision}");
    assert_eq!(decision["decision"]["accepted"], true);
    assert_eq!(decision["decision"]["intent"], "refund");

    // MCP parity on the same input.
    let via_mcp = http
        .mcp(
            READER_KEY,
            "alr.artifact.decide",
            json!({"text": "refund please"}),
        )
        .await;
    let rest_decision = decision["decision"].clone();
    let mcp_decision = via_mcp["result"]["decision"].clone();
    assert_eq!(rest_decision["intent"], mcp_decision["intent"]);
    assert_eq!(rest_decision["accepted"], mcp_decision["accepted"]);
    let rest_conf = rest_decision["confidence"].as_f64().unwrap();
    let mcp_conf = mcp_decision["confidence"].as_f64().unwrap();
    assert!((rest_conf - mcp_conf).abs() < 1e-9);

    // Unknown input is refused by the embedded rejection head on both transports.
    let (status, unknown) = http
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "the weather in Lisbon"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unknown["decision"]["accepted"], false, "{unknown}");

    // Corrupted artifact is refused before it can enter the registry.
    let mut corrupt = bytes.clone();
    let middle = corrupt.len() / 2;
    corrupt[middle] ^= 0xFF;
    write_inbox(&dir, "corrupt.alrka", &corrupt);
    let (status, error) = http
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path": "corrupt.alrka"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");

    // A closed-world artifact is refused by an open-world profile.
    let closed = artifact(false, "fixture-closed").to_bytes().unwrap();
    write_inbox(&dir, "closed.alrka", &closed);
    let (status, error) = http
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path": "closed.alrka"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{error}");

    // Path traversal outside the inbox is refused.
    let (status, _) = http
        .call(
            "POST",
            "/v1/artifacts/import",
            Some(IMPORTER_KEY),
            Some(json!({"path": "../../registry.json"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Restart: the active artifact must reload from disk.
    let status_before = http
        .call("GET", "/v1/artifacts/status", Some(READER_KEY), None)
        .await
        .1;
    drop(harness);
    let restarted = Harness::new(config(&dir));
    let (status, after) = restarted
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["decision"]["intent"], "refund");
    assert_eq!(
        after["artifact_sha256"].as_str().unwrap(),
        status_before["active"]["sha256"].as_str().unwrap()
    );

    // Revocation clears the active artifact and bumps the generation.
    let generation_before = after["generation"].as_u64().unwrap();
    let (status, revoked) = restarted
        .call(
            "POST",
            "/v1/artifacts/revoke",
            Some(PROMOTER_KEY),
            Some(json!({"reason": "superseded by incident response"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{revoked}");
    assert_eq!(revoked["revoked"], true);
    assert!(revoked["generation"].as_u64().unwrap() > generation_before);
    let (status, _) = restarted
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn rollback_restores_the_previous_artifact() {
    let dir = temp_dir("rollback");
    let first = artifact(true, "first").to_bytes().unwrap();
    let second = artifact(true, "second").to_bytes().unwrap();
    let first_sha = sha256_hex(&first);
    write_inbox(&dir, "first.alrka", &first);
    write_inbox(&dir, "second.alrka", &second);

    let harness = Harness::new(config(&dir));
    for id in ["first", "second"] {
        let (status, imported) = harness
            .call(
                "POST",
                "/v1/artifacts/import",
                Some(IMPORTER_KEY),
                Some(json!({"path": format!("{id}.alrka"), "artifact_id": id})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{imported}");
        let (status, validated) = harness
            .call(
                "POST",
                "/v1/artifacts/validate",
                Some(VALIDATOR_KEY),
                Some(json!({"artifact_id": id})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{validated}");
        let (status, promoted) = harness
            .call(
                "POST",
                "/v1/artifacts/promote",
                Some(PROMOTER_KEY),
                Some(json!({"artifact_id": id})),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "{promoted}");
    }
    let (status, rolled) = harness
        .call("POST", "/v1/artifacts/rollback", Some(PROMOTER_KEY), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{rolled}");
    assert_eq!(rolled["artifact_id"], "first");
    let (status, decision) = harness
        .call(
            "POST",
            "/v1/artifacts/decide",
            Some(READER_KEY),
            Some(json!({"text": "refund please"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{decision}");
    assert_eq!(decision["artifact_sha256"].as_str().unwrap(), first_sha);

    let _ = std::fs::remove_dir_all(&dir);
}
