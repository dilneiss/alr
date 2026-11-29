//! Trustworthy artifact evaluation evidence.
//!
//! V8.3 accepted validation evidence supplied by the importer and only checked
//! that its `artifact_sha256` matched the stored file. A digest binds evidence to
//! a *model identifier*; it proves nothing about whether an evaluation was run.
//! An importer could therefore manufacture `{accuracy: 0.99, far: 0.0}` and have
//! it promoted.
//!
//! This module replaces that with two independently verifiable mechanisms:
//!
//! 1. **Re-evaluation** (default). An authorized validator runs the stored
//!    artifact over a dataset whose bytes are pinned by SHA-256 in the serving
//!    configuration, and every metric is derived from the resulting counts. The
//!    importer's numbers are compared against the recomputation and cannot
//!    override it.
//! 2. **Authenticated evidence**. A configured, independent evaluator signs the
//!    count bundle with HMAC-SHA256. The signature covers the artifact digest,
//!    dataset digest, split, policy digest, counts and calibration measurements.
//!    The validator accepts it only if the evaluator identity/revision and key
//!    are configured and the signature verifies.
//!
//! Both mechanisms bind the artifact digest, dataset digest, split identifier,
//! evaluator identity and revision, implementation revision, evaluation policy,
//! sample counts, in-domain/out-of-domain counts, correct/incorrect decisions,
//! abstentions, false accepts, false rejects, calibration measurements and the
//! evaluation timestamp.
//!
//! Development fixtures are used. No protected final-test labels are required or
//! read.

use alr_models::knowledge_artifact::KnowledgeArtifact;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Evidence bundle format version.
pub const EVIDENCE_FORMAT_VERSION: u32 = 1;
/// Implementation identity recorded in every verified bundle.
pub const EVIDENCE_IMPLEMENTATION: &str = "alr-serving evidence evaluator v1";
/// Minimum number of evaluation rows accepted for promotion.
pub const MIN_EVALUATION_SAMPLES: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceMode {
    /// Run the artifact over the trusted dataset; ignore submitted metrics.
    Reevaluate,
    /// Accept a signed bundle from a configured evaluator.
    Signed,
    /// Prefer a valid signed bundle, otherwise re-evaluate.
    Either,
}

impl EvidenceMode {
    pub fn parse(raw: &str) -> Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "reevaluate" | "re_evaluate" => Ok(Self::Reevaluate),
            "signed" => Ok(Self::Signed),
            "either" | "auto" => Ok(Self::Either),
            other => bail!("`{other}` is not one of reevaluate, signed, either"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reevaluate => "reevaluate",
            Self::Signed => "signed",
            Self::Either => "either",
        }
    }
}

/// A dataset the validator is allowed to evaluate against. The digest is
/// configuration, not a claim supplied with the artifact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluationDatasetConfig {
    pub dataset_id: String,
    pub path: PathBuf,
    pub sha256: String,
    /// Split identifier recorded in the evidence, e.g. `validation` or
    /// `operational_eval`. A split containing `train` is refused.
    pub split: String,
    #[serde(default)]
    pub notes: Option<String>,
}

/// An independent evaluator allowed to sign evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvaluatorConfig {
    pub evaluator_id: String,
    /// Implementation revision of the evaluator.
    pub revision: String,
    /// HMAC secret. Never serialized into status output.
    pub key: String,
}

/// Threshold and context under which evidence is accepted. Its digest is bound
/// into the evidence so a bundle produced under one policy cannot be replayed
/// under another.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidencePolicy {
    pub min_accuracy: f64,
    pub max_far: f64,
    pub min_samples: usize,
    pub artifact_profile: String,
    pub engine_version: String,
    pub tenant: String,
}

impl EvidencePolicy {
    pub fn digest(&self) -> String {
        sha256_hex(&serde_json::to_vec(self).expect("policy is serializable"))
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct EvaluationCounts {
    pub in_domain: usize,
    pub out_of_domain: usize,
    pub correct: usize,
    pub incorrect: usize,
    pub abstentions: usize,
    pub false_accepts: usize,
    pub false_rejects: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct EvidenceMetrics {
    pub accuracy: f64,
    pub coverage: f64,
    pub selective_accuracy: f64,
    pub far: f64,
    pub false_reject_rate: f64,
    pub ece: f64,
    pub brier: f64,
    pub nll: f64,
}

/// A count bundle submitted by an importer or signed by an evaluator. Metrics
/// are *claims* until they are recomputed or signature-verified.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmittedEvidence {
    pub format_version: u32,
    pub artifact_sha256: String,
    pub dataset_sha256: String,
    pub split: String,
    pub evaluator_id: String,
    pub evaluator_revision: String,
    pub configuration_sha256: String,
    pub counts: EvaluationCounts,
    pub metrics: EvidenceMetrics,
    #[serde(default)]
    pub calibration_samples: usize,
    pub evaluated_at: String,
    #[serde(default)]
    pub signature: Option<String>,
}

/// The verified bundle stored in the registry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedEvaluation {
    pub format_version: u32,
    pub artifact_sha256: String,
    pub dataset_id: String,
    pub dataset_sha256: String,
    pub split: String,
    pub evaluator_id: String,
    pub evaluator_revision: String,
    pub implementation: String,
    pub configuration_sha256: String,
    pub counts: EvaluationCounts,
    pub metrics: EvidenceMetrics,
    pub calibration_samples: usize,
    pub evaluated_at: String,
    pub evidence_mode: String,
    pub evidence_digest: String,
}

impl VerifiedEvaluation {
    /// Canonical bytes used for the evidence digest and the replay ledger.
    fn canonical(&self) -> Vec<u8> {
        let mut clone = self.clone();
        clone.evidence_digest.clear();
        serde_json::to_vec(&clone).expect("verified evidence is serializable")
    }

    pub fn recompute_digest(&mut self) {
        self.evidence_digest = sha256_hex(&self.canonical());
    }
}

#[derive(Debug, Clone, Deserialize)]
struct EvaluationRow {
    text: String,
    label: String,
    #[serde(default)]
    is_oos: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum EvidenceError {
    #[error("{0}")]
    Invalid(String),
    #[error("no trusted evaluation dataset is configured for `{0}`")]
    MissingDataset(String),
    #[error("evaluator `{0}` is not trusted")]
    UntrustedEvaluator(String),
    #[error("evidence signature is invalid: {0}")]
    Signature(String),
    #[error("{0}")]
    Unavailable(String),
}

impl From<anyhow::Error> for EvidenceError {
    fn from(value: anyhow::Error) -> Self {
        Self::Invalid(value.to_string())
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// HMAC-SHA256 implemented directly so evidence signing adds no dependency.
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&sha256_bytes(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner_pad = [0x36u8; 64];
    let mut outer_pad = [0x5cu8; 64];
    for index in 0..64 {
        inner_pad[index] ^= block[index];
        outer_pad[index] ^= block[index];
    }
    let mut inner = Sha256::new();
    inner.update(inner_pad);
    inner.update(message);
    let inner_digest = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(outer_pad);
    outer.update(inner_digest);
    let digest = outer.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

fn signature_message(evidence: &SubmittedEvidence) -> Vec<u8> {
    // Fixed field order, excluding the signature itself. Values that a signer
    // cannot change (policy, dataset, artifact) are included, so a signed bundle
    // is not transferable to another model, dataset or policy.
    serde_json::to_vec(&serde_json::json!({
        "format_version": evidence.format_version,
        "artifact_sha256": evidence.artifact_sha256,
        "dataset_sha256": evidence.dataset_sha256,
        "split": evidence.split,
        "evaluator_id": evidence.evaluator_id,
        "evaluator_revision": evidence.evaluator_revision,
        "configuration_sha256": evidence.configuration_sha256,
        "counts": evidence.counts,
        "metrics": evidence.metrics,
        "calibration_samples": evidence.calibration_samples,
        "evaluated_at": evidence.evaluated_at,
    }))
    .expect("signature payload is serializable")
}

impl SubmittedEvidence {
    /// Digest of the whole bundle including its signature, used for the replay
    /// ledger. A bundle replayed for another artifact keeps the same digest.
    pub fn digest(&self) -> String {
        let mut bytes = signature_message(self);
        if let Some(signature) = &self.signature {
            bytes.extend_from_slice(signature.as_bytes());
        }
        sha256_hex(&bytes)
    }
}

pub fn sign(evidence: &mut SubmittedEvidence, key: &str) {
    let digest = hmac_sha256(key.as_bytes(), &signature_message(evidence));
    evidence.signature = Some(digest.iter().map(|b| format!("{b:02x}")).collect());
}

fn verify_signature(evidence: &SubmittedEvidence, key: &str) -> Result<(), EvidenceError> {
    let Some(signature) = evidence.signature.as_deref() else {
        return Err(EvidenceError::Signature("missing signature".to_string()));
    };
    let expected = hmac_sha256(key.as_bytes(), &signature_message(evidence));
    let expected: String = expected.iter().map(|b| format!("{b:02x}")).collect();
    if !constant_time_eq(signature.as_bytes(), expected.as_bytes()) {
        return Err(EvidenceError::Signature(
            "HMAC does not match the signed counts".to_string(),
        ));
    }
    Ok(())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn load_rows(config: &EvaluationDatasetConfig) -> Result<Vec<EvaluationRow>, EvidenceError> {
    let bytes = std::fs::read(&config.path).map_err(|error| {
        EvidenceError::Unavailable(format!(
            "evaluation dataset `{}` is unreadable: {error}",
            config.path.display()
        ))
    })?;
    let actual = sha256_hex(&bytes);
    if actual != config.sha256.to_ascii_lowercase() {
        return Err(EvidenceError::Invalid(format!(
            "evaluation dataset `{}` digest {actual} does not match the configured {}",
            config.dataset_id, config.sha256
        )));
    }
    let text = String::from_utf8(bytes)
        .map_err(|e| EvidenceError::Invalid(format!("evaluation dataset is not UTF-8: {e}")))?;
    let mut rows = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let row: EvaluationRow = serde_json::from_str(line).map_err(|error| {
            EvidenceError::Invalid(format!("row {} is not valid JSON: {error}", index + 1))
        })?;
        if row.text.trim().is_empty() {
            return Err(EvidenceError::Invalid(format!(
                "row {} has empty text",
                index + 1
            )));
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err(EvidenceError::Invalid(
            "evaluation dataset has no rows".to_string(),
        ));
    }
    Ok(rows)
}

fn known_classes(artifact: &KnowledgeArtifact) -> BTreeSet<String> {
    artifact
        .classifier
        .classes
        .iter()
        .filter(|label| !label.starts_with("__background__"))
        .cloned()
        .collect()
}

/// Run an artifact over a trusted dataset and derive every metric from counts.
fn evaluate(
    artifact: &KnowledgeArtifact,
    rows: &[EvaluationRow],
) -> (EvaluationCounts, EvidenceMetrics) {
    let known = known_classes(artifact);
    let mut counts = EvaluationCounts::default();
    let mut confidences = Vec::new();
    let mut hits = Vec::new();
    let mut nll = 0.0;
    let mut nll_rows = 0usize;
    for row in rows {
        let in_domain = !row.is_oos && known.contains(&row.label);
        let decision = artifact.decide(&row.text);
        if in_domain {
            counts.in_domain += 1;
            if decision.accepted {
                if decision.intent.as_deref() == Some(row.label.as_str()) {
                    counts.correct += 1;
                    hits.push(true);
                } else {
                    counts.incorrect += 1;
                    hits.push(false);
                }
                confidences.push(decision.confidence);
                if let Some(probability) = artifact.class_probabilities(&row.text).get(&row.label) {
                    nll += -probability.max(1e-12).ln();
                    nll_rows += 1;
                }
            } else {
                counts.abstentions += 1;
                counts.false_rejects += 1;
            }
        } else {
            counts.out_of_domain += 1;
            if decision.accepted {
                counts.false_accepts += 1;
            }
        }
    }
    let decided = counts.correct + counts.incorrect;
    let metrics = EvidenceMetrics {
        accuracy: ratio(counts.correct, counts.in_domain),
        coverage: ratio(decided, counts.in_domain),
        selective_accuracy: ratio(counts.correct, decided),
        far: ratio(counts.false_accepts, counts.out_of_domain),
        false_reject_rate: ratio(counts.false_rejects, counts.in_domain),
        ece: ece(&confidences, &hits),
        brier: brier(&confidences, &hits),
        nll: if nll_rows == 0 {
            0.0
        } else {
            nll / nll_rows as f64
        },
    };
    (counts, metrics)
}

fn ratio(numerator: usize, denominator: usize) -> f64 {
    if denominator == 0 {
        0.0
    } else {
        numerator as f64 / denominator as f64
    }
}

fn ece(confidences: &[f64], hits: &[bool]) -> f64 {
    if confidences.is_empty() {
        return 0.0;
    }
    let mut bins = [(0.0f64, 0usize, 0usize); 10];
    for (confidence, hit) in confidences.iter().zip(hits.iter()) {
        let index = ((*confidence * 10.0).floor() as usize).min(9);
        bins[index].0 += *confidence;
        bins[index].1 += 1;
        bins[index].2 += usize::from(*hit);
    }
    let total = confidences.len() as f64;
    bins.iter()
        .filter(|(_, count, _)| *count > 0)
        .map(|(sum, count, correct)| {
            let confidence = sum / *count as f64;
            let accuracy = *correct as f64 / *count as f64;
            (*count as f64 / total) * (confidence - accuracy).abs()
        })
        .sum()
}

fn brier(confidences: &[f64], hits: &[bool]) -> f64 {
    if confidences.is_empty() {
        return 0.0;
    }
    confidences
        .iter()
        .zip(hits.iter())
        .map(|(confidence, hit)| {
            let target = if *hit { 1.0 } else { 0.0 };
            (confidence - target) * (confidence - target)
        })
        .sum::<f64>()
        / confidences.len() as f64
}

/// Metrics that follow mechanically from counts. Calibration measurements
/// (ECE/Brier/NLL) cannot be derived from counts and are carried over.
fn metrics_from_counts(
    counts: &EvaluationCounts,
    calibration: &EvidenceMetrics,
) -> EvidenceMetrics {
    let decided = counts.correct + counts.incorrect;
    EvidenceMetrics {
        accuracy: ratio(counts.correct, counts.in_domain),
        coverage: ratio(decided, counts.in_domain),
        selective_accuracy: ratio(counts.correct, decided),
        far: ratio(counts.false_accepts, counts.out_of_domain),
        false_reject_rate: ratio(counts.false_rejects, counts.in_domain),
        ece: calibration.ece,
        brier: calibration.brier,
        nll: calibration.nll,
    }
}

fn metrics_match(a: &EvidenceMetrics, b: &EvidenceMetrics) -> bool {
    let pairs = [
        (a.accuracy, b.accuracy),
        (a.coverage, b.coverage),
        (a.selective_accuracy, b.selective_accuracy),
        (a.far, b.far),
        (a.false_reject_rate, b.false_reject_rate),
        (a.ece, b.ece),
        (a.brier, b.brier),
        (a.nll, b.nll),
    ];
    pairs.iter().all(|(x, y)| (x - y).abs() <= 1e-9)
}

fn counts_match(a: &EvaluationCounts, b: &EvaluationCounts) -> bool {
    a == b
}

/// Verify one artifact's validation evidence.
///
/// The caller has already established that the validator is not the importer.
pub fn verify_evaluation(
    artifact: &KnowledgeArtifact,
    artifact_sha256: &str,
    submitted: Option<&SubmittedEvidence>,
    datasets: &[EvaluationDatasetConfig],
    evaluators: &[EvaluatorConfig],
    mode: EvidenceMode,
    policy: &EvidencePolicy,
) -> Result<VerifiedEvaluation, EvidenceError> {
    let dataset = datasets
        .iter()
        .find(|dataset| dataset.dataset_id == artifact.provenance.dataset_id)
        .ok_or_else(|| EvidenceError::MissingDataset(artifact.provenance.dataset_id.clone()))?;
    if dataset.split.to_ascii_lowercase().contains("train") {
        return Err(EvidenceError::Invalid(format!(
            "evaluation split `{}` looks like a training split",
            dataset.split
        )));
    }
    let rows = load_rows(dataset)?;
    let policy_digest = policy.digest();

    let mut signed_counts = None;
    if let Some(evidence) = submitted {
        if evidence.format_version != EVIDENCE_FORMAT_VERSION {
            return Err(EvidenceError::Invalid(format!(
                "unsupported evidence format version {}",
                evidence.format_version
            )));
        }
        if evidence.artifact_sha256 != artifact_sha256 {
            return Err(EvidenceError::Invalid(
                "evidence belongs to another artifact".to_string(),
            ));
        }
        if evidence.dataset_sha256 != dataset.sha256 {
            return Err(EvidenceError::Invalid(
                "evidence belongs to another dataset".to_string(),
            ));
        }
        if evidence.split != dataset.split {
            return Err(EvidenceError::Invalid(format!(
                "evidence split `{}` does not match the configured `{}`",
                evidence.split, dataset.split
            )));
        }
        if evidence.configuration_sha256 != policy_digest {
            return Err(EvidenceError::Invalid(
                "evidence was produced under an incompatible evaluation policy".to_string(),
            ));
        }
        if evidence.evaluator_revision.trim().is_empty() {
            return Err(EvidenceError::Invalid(
                "evidence has no evaluator revision".to_string(),
            ));
        }
        let evaluator = evaluators
            .iter()
            .find(|evaluator| evaluator.evaluator_id == evidence.evaluator_id)
            .ok_or_else(|| EvidenceError::UntrustedEvaluator(evidence.evaluator_id.clone()))?;
        if evaluator.revision != evidence.evaluator_revision {
            return Err(EvidenceError::UntrustedEvaluator(format!(
                "{}@{}",
                evidence.evaluator_id, evidence.evaluator_revision
            )));
        }
        let signature_ok = verify_signature(evidence, &evaluator.key).is_ok();
        match mode {
            EvidenceMode::Signed => {
                verify_signature(evidence, &evaluator.key)
                    .map_err(|e| EvidenceError::Signature(e.to_string()))?;
                signed_counts = Some(evidence.counts.clone());
            }
            EvidenceMode::Either if signature_ok => {
                signed_counts = Some(evidence.counts.clone());
            }
            EvidenceMode::Either | EvidenceMode::Reevaluate => {}
        }
    } else if mode == EvidenceMode::Signed {
        return Err(EvidenceError::Invalid(
            "signed evidence mode requires a submitted evidence bundle".to_string(),
        ));
    }

    let (recomputed_counts, recomputed_metrics) = evaluate(artifact, &rows);
    let in_domain_fallback = recomputed_counts.in_domain;
    let (counts, metrics, used_mode) = match signed_counts {
        Some(counts) => {
            // Signed evidence is trusted for its counts, but the counts must be
            // structurally consistent with the dataset the validator loaded.
            if counts.in_domain + counts.out_of_domain != rows.len() {
                return Err(EvidenceError::Invalid(format!(
                    "signed evidence declares {} rows but the dataset has {}",
                    counts.in_domain + counts.out_of_domain,
                    rows.len()
                )));
            }
            if counts.in_domain != recomputed_counts.in_domain
                || counts.out_of_domain != recomputed_counts.out_of_domain
            {
                return Err(EvidenceError::Invalid(
                    "signed evidence disagrees with the dataset composition".to_string(),
                ));
            }
            if counts.correct + counts.incorrect + counts.abstentions != counts.in_domain {
                return Err(EvidenceError::Invalid(
                    "signed evidence counts do not add up".to_string(),
                ));
            }
            if counts.false_rejects > counts.abstentions
                || counts.false_accepts > counts.out_of_domain
            {
                return Err(EvidenceError::Invalid(
                    "signed evidence has impossible false accept/reject counts".to_string(),
                ));
            }
            let claimed = submitted
                .map(|evidence| evidence.metrics.clone())
                .unwrap_or_else(|| recomputed_metrics.clone());
            let derived = metrics_from_counts(&counts, &claimed);
            if !metrics_match(&derived, &claimed) {
                return Err(EvidenceError::Invalid(
                    "signed evidence metrics do not follow from its counts".to_string(),
                ));
            }
            (counts, derived, "signed")
        }
        None => {
            if let Some(evidence) = submitted {
                if !counts_match(&evidence.counts, &recomputed_counts) {
                    return Err(EvidenceError::Invalid(format!(
                        "submitted counts do not match re-evaluation (submitted {:?}, measured {:?})",
                        evidence.counts, recomputed_counts
                    )));
                }
                if !metrics_match(&evidence.metrics, &recomputed_metrics) {
                    return Err(EvidenceError::Invalid(
                        "submitted metrics do not match metrics derived from re-evaluation"
                            .to_string(),
                    ));
                }
            }
            (recomputed_counts, recomputed_metrics, "reevaluated")
        }
    };

    if counts.in_domain == 0 {
        return Err(EvidenceError::Invalid(
            "evaluation dataset contains no in-domain rows for this artifact".to_string(),
        ));
    }
    if counts.out_of_domain == 0 {
        return Err(EvidenceError::Invalid(
            "evaluation dataset contains no out-of-domain rows; FAR is not measurable".to_string(),
        ));
    }

    let mut verified = VerifiedEvaluation {
        format_version: EVIDENCE_FORMAT_VERSION,
        artifact_sha256: artifact_sha256.to_string(),
        dataset_id: dataset.dataset_id.clone(),
        dataset_sha256: dataset.sha256.clone(),
        split: dataset.split.clone(),
        evaluator_id: submitted
            .map(|e| e.evaluator_id.clone())
            .unwrap_or_else(|| EVIDENCE_IMPLEMENTATION.to_string()),
        evaluator_revision: submitted
            .map(|e| e.evaluator_revision.clone())
            .unwrap_or_else(|| "v1".to_string()),
        implementation: EVIDENCE_IMPLEMENTATION.to_string(),
        configuration_sha256: policy_digest,
        counts,
        metrics,
        calibration_samples: submitted
            .map(|e| e.calibration_samples)
            .filter(|n| *n > 0)
            .unwrap_or(in_domain_fallback),
        evaluated_at: alr_models::knowledge_artifact::now_iso8601(),
        evidence_mode: used_mode.to_string(),
        evidence_digest: String::new(),
    };
    verified.recompute_digest();
    Ok(verified)
}

/// Resolve and hash an evaluation dataset once, for configuration output.
pub fn dataset_digest(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    Ok(sha256_hex(&bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hmac_matches_known_vector() {
        // RFC 4231 test case 2.
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn signature_detects_modified_counts() {
        let mut evidence = SubmittedEvidence {
            format_version: EVIDENCE_FORMAT_VERSION,
            artifact_sha256: "a".to_string(),
            dataset_sha256: "b".to_string(),
            split: "validation".to_string(),
            evaluator_id: "e".to_string(),
            evaluator_revision: "1".to_string(),
            configuration_sha256: "c".to_string(),
            counts: EvaluationCounts {
                in_domain: 10,
                correct: 10,
                ..Default::default()
            },
            metrics: EvidenceMetrics::default(),
            calibration_samples: 10,
            evaluated_at: "now".to_string(),
            signature: None,
        };
        sign(&mut evidence, "secret-key-long-enough");
        assert!(verify_signature(&evidence, "secret-key-long-enough").is_ok());
        evidence.counts.correct = 11;
        assert!(verify_signature(&evidence, "secret-key-long-enough").is_err());
        assert!(verify_signature(&evidence, "another-key-long-enough").is_err());
    }
}
