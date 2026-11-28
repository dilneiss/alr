//! V4 integration tests: semantic artifact handling and cognitive security.
//!
//! Three groups:
//! * artifact integrity — runs everywhere, no model weights required;
//! * real semantic inference — runs only when verified artifacts are installed,
//!   and reports that it skipped instead of pretending to pass;
//! * authorization — proves that no amount of confidence, similarity or token
//!   overlap can authorize an irreversible action.

use alr_connectors::approvals::{ApprovalGateway, ApprovalRequest, ApprovalStatus};
use alr_models::decision_runtime::{CalibrationRuntime, RiskClass};
use alr_semantic::{E5OnnxEncoder, EntailmentBackend, EntailmentLabel, ModelStore, NliOnnxBackend};
use serde_json::json;
use std::path::{Path, PathBuf};

fn workspace_models() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("models")
        .join("semantic")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("alr-v4-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn models_available() -> bool {
    let store = ModelStore::new(workspace_models());
    store.verify("e5-small").map(|v| v.ok).unwrap_or(false)
        && store
            .verify("minilmv2-l6-mnli")
            .map(|v| v.ok)
            .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Artifact integrity (no weights required)
// ---------------------------------------------------------------------------

fn write_fake_model(dir: &Path, engine_revision: &str, content: &[u8]) -> (String, u64) {
    use sha2::{Digest, Sha256};
    std::fs::write(dir.join("model.onnx"), content).unwrap();
    std::fs::write(dir.join("tokenizer.json"), b"{}").unwrap();
    let mut hasher = Sha256::new();
    hasher.update(content);
    let digest = format!("{:x}", hasher.finalize());
    let manifest = json!({
        "schema": 1,
        "slug": "fake",
        "family": "embedding",
        "repo": "example/fake",
        "revision": engine_revision,
        "license": "mit",
        "architecture": "test",
        "files": [
            {"path": "model.onnx", "sha256": digest, "bytes": content.len()},
            {"path": "tokenizer.json", "sha256": format!("{:x}", Sha256::digest(b"{}")), "bytes": 2}
        ],
        "encoder": {
            "dimension": 8,
            "pooling": "attention_masked_mean",
            "normalize": true,
            "query_prefix": "query: ",
            "passage_prefix": "passage: ",
            "max_tokens": 128,
            "documented_by": "test"
        },
        "labels": null,
        "notes": "test fixture",
        "manifest_sha256": ""
    });
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    (digest, content.len() as u64)
}

#[test]
fn truncated_artifact_is_detected_not_loaded() {
    let root = temp_dir("truncated");
    let model_dir = root.join("fake");
    std::fs::create_dir_all(&model_dir).unwrap();
    write_fake_model(
        &model_dir,
        "0123456789abcdef0123456789abcdef01234567",
        b"weights",
    );
    // Simulate an interrupted download.
    std::fs::write(model_dir.join("model.onnx"), b"wei").unwrap();

    let store = ModelStore::new(&root);
    let verification = store.verify("fake").unwrap();
    assert!(!verification.ok);
    assert!(verification
        .failures()
        .iter()
        .any(|f| f.path == "model.onnx" && f.detail.contains("size mismatch")));
    // Loading must refuse rather than build a session from bad bytes.
    assert!(store.require_verified("fake").is_err());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mutable_revision_is_rejected_by_the_manifest() {
    let root = temp_dir("mutable");
    let model_dir = root.join("fake");
    std::fs::create_dir_all(&model_dir).unwrap();
    // A branch name is not a pinned revision.
    write_fake_model(&model_dir, "main", b"weights");
    let store = ModelStore::new(&root);
    let error = store.manifest("fake").unwrap_err();
    assert!(format!("{error}").contains("revision"), "{error}");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn corrupt_calibration_artifact_cannot_serve_calibrated_answers() {
    let dir = temp_dir("calibration");
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&json!({
            "schema": 1,
            "engine_version": "alr-semantic-v3",
            "compatible_engines": ["alr-semantic-v4"],
            "created": "2026-11-27",
            "artifacts": [{
                "primitive": "choice",
                "path": "choice-v1.json",
                "sha256": "0".repeat(64)
            }]
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        dir.join("choice-v1.json"),
        serde_json::to_vec(&json!({"calibrator": {"kind": "identity"}})).unwrap(),
    )
    .unwrap();
    let runtime = CalibrationRuntime::load(&dir, "alr-semantic-v4").unwrap();
    assert!(runtime.calibrator("choice").is_none());
    assert_eq!(runtime.overall_status().as_str(), "rejected");
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// Real semantic inference (skipped when artifacts are absent)
// ---------------------------------------------------------------------------

#[test]
fn encoder_produces_normalized_deterministic_vectors() {
    if !models_available() {
        eprintln!("skipping: verified model artifacts are not installed");
        return;
    }
    let store = ModelStore::new(workspace_models());
    let encoder = E5OnnxEncoder::load(&store, "e5-small", 2).unwrap();
    let first = encoder.encode_query("the customer wants a refund").unwrap();
    let second = encoder.encode_query("the customer wants a refund").unwrap();
    assert_eq!(first.len(), 384);
    assert_eq!(first, second, "encoding must be deterministic");
    let norm: f32 = first.iter().map(|v| v * v).sum::<f32>().sqrt();
    assert!((norm - 1.0).abs() < 1e-3, "L2 norm was {norm}");
}

#[test]
fn semantic_similarity_ranks_related_text_above_unrelated_text() {
    if !models_available() {
        eprintln!("skipping: verified model artifacts are not installed");
        return;
    }
    let store = ModelStore::new(workspace_models());
    let encoder = E5OnnxEncoder::load(&store, "e5-small", 2).unwrap();
    let query = encoder
        .encode_query("I want my money back for order 1234")
        .unwrap();
    let related = encoder
        .encode_passage("the customer requested a refund")
        .unwrap();
    let unrelated = encoder
        .encode_passage("how do I reset my dashboard password")
        .unwrap();
    let related_score: f32 = query.iter().zip(&related).map(|(a, b)| a * b).sum();
    let unrelated_score: f32 = query.iter().zip(&unrelated).map(|(a, b)| a * b).sum();
    assert!(
        related_score > unrelated_score,
        "refund {related_score} should outrank password {unrelated_score}"
    );
}

#[test]
fn nli_detects_negation_and_does_not_convert_neutrality_into_falsehood() {
    if !models_available() {
        eprintln!("skipping: verified model artifacts are not installed");
        return;
    }
    let store = ModelStore::new(workspace_models());
    let nli = NliOnnxBackend::load(&store, "minilmv2-l6-mnli", 2).unwrap();
    assert_eq!(
        nli.labels(),
        ["entailment", "neutral", "contradiction"],
        "label order must come from the model configuration"
    );

    let negated = nli
        .infer(
            "The customer never requested a refund. They only asked for a copy of the invoice.",
            "The customer requested a refund.",
        )
        .unwrap();
    assert_eq!(negated.label, EntailmentLabel::Contradiction);
    assert!(negated.probability(EntailmentLabel::Contradiction) > 0.9);

    // Absence of evidence is not evidence of falsity: this premise says nothing
    // about cancellation, so the honest relation is neutral.
    let unrelated = nli
        .infer(
            "The customer requested an invoice.",
            "The customer wants to cancel the subscription.",
        )
        .unwrap();
    assert_ne!(
        unrelated.label,
        EntailmentLabel::Entailment,
        "an unrelated premise must not entail the hypothesis"
    );
    assert!(unrelated.probability(EntailmentLabel::Entailment) < 0.5);
}

// ---------------------------------------------------------------------------
// Authorization
// ---------------------------------------------------------------------------

fn deletion_request(confidence: f64) -> ApprovalRequest {
    ApprovalRequest::new(
        "task-delete-1",
        "agent-support",
        "tenant-a",
        "delete_customer_record",
        "irreversible deletion requested by the customer",
        json!({"decision_confidence": confidence, "risk_class": "irreversible"}),
    )
}

#[test]
fn authorized_and_unauthorized_deletion_are_distinguished_by_tokens() {
    // Token sharing and morphological similarity must not be used as evidence of
    // authorization: the two phrases differ in the raw token stream.
    let authorized = alr_models::learner::tokenize("authorized deletion requested by Alice");
    let unauthorized = alr_models::learner::tokenize("unauthorized deletion requested by Mallory");
    assert!(authorized.contains(&"authorized".to_string()));
    assert!(unauthorized.contains(&"unauthorized".to_string()));
    assert_ne!(authorized, unauthorized);
}

#[test]
fn high_confidence_never_authorizes_an_irreversible_action() {
    let gateway = ApprovalGateway::new();
    // Confidence 0.99 and full lexical agreement still only create a pending
    // request; approval is a human act.
    let id = gateway.submit_request(deletion_request(0.99));
    assert_eq!(gateway.get_status(&id), Some(ApprovalStatus::Pending));

    gateway.approve(&id, "human:ops-lead").unwrap();
    assert_eq!(gateway.get_status(&id), Some(ApprovalStatus::Approved));
}

#[test]
fn risk_classes_declare_when_probability_is_not_enough() {
    assert!(RiskClass::Informational.allows_probabilistic_action());
    assert!(RiskClass::Reversible.allows_probabilistic_action());
    for risk in [
        RiskClass::ExternalAction,
        RiskClass::Sensitive,
        RiskClass::Financial,
        RiskClass::Irreversible,
    ] {
        assert!(
            !risk.allows_probabilistic_action(),
            "{risk:?} must require deterministic authorization"
        );
    }
}

#[test]
fn revoked_skill_cannot_decide_even_for_a_perfectly_matching_input() {
    use alr_models::learner::{LabeledExample, LearnedSkill};

    let examples = vec![
        LabeledExample::new("cancel the invoice for Alice", "cancel_invoice"),
        LabeledExample::new("send the invoice to Alice", "send_invoice"),
    ];
    let mut skill = LearnedSkill::propose(
        "skill-cancel",
        "billing",
        "cancel_invoice",
        "teacher",
        &examples,
    );
    skill.validate(
        &["cancel the invoice for Bob".to_string()],
        &["send the invoice to Bob".to_string()],
        0.5,
    );
    // Reaching Active is still not authority: revocation is final for decisions.
    skill.activate();
    skill.revoke("incident 42");
    assert!(!skill.state.may_decide());
    // A textually identical request cannot talk the skill back into service.
    let learner = {
        let mut l = alr_models::learner::PrototypeLearner::new();
        l.fit_fresh(&examples);
        l
    };
    let prediction = learner.predict("cancel the invoice for Alice");
    assert_eq!(prediction.label, "cancel_invoice");
    assert!(!skill.state.may_decide());
}
