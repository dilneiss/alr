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
use std::io::Read;
use std::path::{Path, PathBuf};

/// Evidence bundle format version.
pub const EVIDENCE_FORMAT_VERSION: u32 = 1;
/// Implementation identity recorded in every verified bundle.
pub const EVIDENCE_IMPLEMENTATION: &str = "alr-serving evidence evaluator v1";
/// Minimum number of evaluation rows accepted for promotion.
pub const MIN_EVALUATION_SAMPLES: usize = 100;
pub(crate) const MAX_DATASET_BYTES: usize = 64 * 1024 * 1024;
pub(crate) const MAX_DATASET_LINE_BYTES: usize = 1024 * 1024;
pub(crate) const MAX_DATASET_ROWS: usize = 250_000;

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

impl EvaluationCounts {
    /// Check counts before any arithmetic or metric calculation, including
    /// values supplied by a trusted but potentially faulty evaluator.
    pub fn checked_total(&self) -> Result<usize, EvidenceError> {
        let invalid =
            || EvidenceError::Invalid("inconsistent or overflowing evaluation counts".to_string());
        let total = self
            .in_domain
            .checked_add(self.out_of_domain)
            .ok_or_else(invalid)?;
        let outcomes = self
            .correct
            .checked_add(self.incorrect)
            .and_then(|v| v.checked_add(self.abstentions))
            .ok_or_else(invalid)?;
        if self.in_domain == 0
            || self.out_of_domain == 0
            || outcomes != self.in_domain
            || self.false_rejects > self.abstentions
            || self.false_accepts > self.out_of_domain
        {
            return Err(invalid());
        }
        Ok(total)
    }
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

    /// Self-consistency is not authentication: the registry remains a trusted
    /// filesystem boundary. Never silently repair an existing evidence digest.
    pub fn verify_integrity(&self) -> Result<usize, EvidenceError> {
        let total = validate_measurement(&self.counts, &self.metrics)?;
        if self.format_version != EVIDENCE_FORMAT_VERSION
            || self.implementation != EVIDENCE_IMPLEMENTATION
            || self.evidence_digest != sha256_hex(&self.canonical())
        {
            return Err(EvidenceError::Invalid(
                "verified evidence digest or implementation mismatch".to_string(),
            ));
        }
        Ok(total)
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

/// Recheck the accepted evidence mode and, for signed evidence, the original
/// signature against the currently configured evaluator key and revision.
pub(crate) fn verify_current_authority(
    verified: &VerifiedEvaluation,
    submitted: Option<&serde_json::Value>,
    evaluators: &[EvaluatorConfig],
    mode: EvidenceMode,
) -> Result<(), EvidenceError> {
    let invalid = |reason: &str| EvidenceError::Invalid(reason.to_string());
    match verified.evidence_mode.as_str() {
        "reevaluated" if mode != EvidenceMode::Signed => Ok(()),
        "signed" if mode != EvidenceMode::Reevaluate => {
            let original: SubmittedEvidence = serde_json::from_value(
                submitted
                    .cloned()
                    .ok_or_else(|| invalid("signed evidence lacks original bundle"))?,
            )
            .map_err(|e| invalid(&e.to_string()))?;
            validate_measurement(&original.counts, &original.metrics)?;
            if original.format_version != verified.format_version
                || original.artifact_sha256 != verified.artifact_sha256
                || original.dataset_sha256 != verified.dataset_sha256
                || original.split != verified.split
                || original.configuration_sha256 != verified.configuration_sha256
                || original.evaluator_id != verified.evaluator_id
                || original.evaluator_revision != verified.evaluator_revision
                || original.counts != verified.counts
                || !metrics_match(&original.metrics, &verified.metrics)
            {
                return Err(invalid("signed and verified evidence disagree"));
            }
            let evaluator = evaluators
                .iter()
                .find(|e| {
                    e.evaluator_id == original.evaluator_id
                        && e.revision == original.evaluator_revision
                })
                .ok_or_else(|| EvidenceError::UntrustedEvaluator(original.evaluator_id.clone()))?;
            verify_signature(&original, &evaluator.key)
        }
        _ => Err(invalid("evidence mode no longer authorized")),
    }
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

pub(crate) fn read_pinned_dataset(
    config: &EvaluationDatasetConfig,
) -> Result<String, EvidenceError> {
    let bytes =
        alr_models::knowledge_artifact::read_artifact_bounded(&config.path, MAX_DATASET_BYTES)
            .map_err(|error| {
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
    String::from_utf8(bytes)
        .map_err(|e| EvidenceError::Invalid(format!("evaluation dataset is not UTF-8: {e}")))
}

/// Parse the exact byte snapshot that was hashed, with shared row and line
/// limits. Blank lines do not count as observations.
pub(crate) fn parse_pinned_jsonl<T: serde::de::DeserializeOwned>(
    text: &str,
) -> Result<Vec<T>, EvidenceError> {
    let mut rows = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.len() > MAX_DATASET_LINE_BYTES {
            return Err(EvidenceError::Invalid(format!(
                "evaluation row {} exceeds line ceiling",
                index + 1
            )));
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if rows.len() >= MAX_DATASET_ROWS {
            return Err(EvidenceError::Invalid(
                "evaluation dataset exceeds row ceiling".into(),
            ));
        }
        let row: T = serde_json::from_str(line).map_err(|error| {
            EvidenceError::Invalid(format!("row {} is not valid JSON: {error}", index + 1))
        })?;
        rows.push(row);
    }
    if rows.is_empty() {
        return Err(EvidenceError::Invalid(
            "evaluation dataset has no rows".to_string(),
        ));
    }
    Ok(rows)
}

fn load_rows(config: &EvaluationDatasetConfig) -> Result<Vec<EvaluationRow>, EvidenceError> {
    let text = read_pinned_dataset(config)?;
    let rows: Vec<EvaluationRow> = parse_pinned_jsonl(&text)?;
    if rows.iter().any(|r| r.text.trim().is_empty()) {
        return Err(EvidenceError::Invalid(
            "evaluation row has empty text".into(),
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

fn validate_measurement(
    counts: &EvaluationCounts,
    metrics: &EvidenceMetrics,
) -> Result<usize, EvidenceError> {
    let total = counts.checked_total()?;
    let bounded = [
        metrics.accuracy,
        metrics.coverage,
        metrics.selective_accuracy,
        metrics.far,
        metrics.false_reject_rate,
        metrics.ece,
        metrics.brier,
    ];
    if bounded
        .iter()
        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
        || !metrics.nll.is_finite()
        || metrics.nll < 0.0
        || !metrics_match(&metrics_from_counts(counts, metrics), metrics)
    {
        return Err(EvidenceError::Invalid(
            "invalid or inconsistent evaluation metrics".to_string(),
        ));
    }
    Ok(total)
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
        // Authenticate signed submissions before interpreting their claimed
        // measurements. All modes still check counts before arithmetic.
        validate_measurement(&evidence.counts, &evidence.metrics)?;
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
            let total = counts.checked_total()?;
            if total != rows.len() {
                return Err(EvidenceError::Invalid(format!(
                    "signed evidence declares {} rows but the dataset has {}",
                    total,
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
    verified.verify_integrity()?;
    Ok(verified)
}

/// Resolve and hash an evaluation dataset once, for configuration output.
pub fn dataset_digest(path: &Path) -> Result<String> {
    // Hash in constant memory; bound both preflight length and bytes read.
    let check = |m: &std::fs::Metadata| -> Result<()> {
        if !m.is_file() || m.len() > MAX_DATASET_BYTES as u64 {
            bail!(
                "{} is not a regular dataset within the byte ceiling",
                path.display()
            );
        }
        Ok(())
    };
    check(&std::fs::metadata(path)?)?;
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    check(&file.metadata()?)?;
    let mut reader = file.take(MAX_DATASET_BYTES as u64 + 1);
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut total = 0usize;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        total += n;
        if total > MAX_DATASET_BYTES {
            bail!("dataset exceeds byte ceiling");
        }
        hasher.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c69_pinned_snapshot_rejects_changed_bytes_and_limits() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("eval.jsonl");
        let raw = b"{\"text\":\"fixture\",\"label\":\"yes\"}\r\n";
        std::fs::write(&path, raw).unwrap();
        let cfg = EvaluationDatasetConfig {
            dataset_id: "fixture".into(),
            path: path.clone(),
            sha256: sha256_hex(raw),
            split: "validation".into(),
            notes: None,
        };
        assert_eq!(dataset_digest(&path).unwrap(), cfg.sha256);
        let snapshot = read_pinned_dataset(&cfg).unwrap();
        std::fs::write(&path, b"changed").unwrap();
        assert!(read_pinned_dataset(&cfg).is_err());
        let rows: Vec<EvaluationRow> = parse_pinned_jsonl(&snapshot).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "fixture");
        assert!(
            parse_pinned_jsonl::<serde_json::Value>(&" ".repeat(MAX_DATASET_LINE_BYTES + 1))
                .is_err()
        );
        assert!(
            parse_pinned_jsonl::<serde_json::Value>(&"{}\n".repeat(MAX_DATASET_ROWS + 1)).is_err()
        );
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_DATASET_BYTES as u64 + 1)
            .unwrap();
        assert!(dataset_digest(&path).is_err());
        assert!(read_pinned_dataset(&cfg).is_err());
    }

    fn fixture_verified() -> VerifiedEvaluation {
        let counts = EvaluationCounts {
            in_domain: 7,
            out_of_domain: 3,
            correct: 5,
            incorrect: 1,
            abstentions: 1,
            false_accepts: 1,
            false_rejects: 1,
        };
        let metrics = metrics_from_counts(
            &counts,
            &EvidenceMetrics {
                ece: 0.12345678901234567,
                brier: 0.23456789012345678,
                nll: 1.2345678901234567,
                ..Default::default()
            },
        );
        let mut e = VerifiedEvaluation {
            format_version: EVIDENCE_FORMAT_VERSION,
            artifact_sha256: "a".repeat(64),
            dataset_id: "fixture".into(),
            dataset_sha256: "b".repeat(64),
            split: "validation".into(),
            evaluator_id: "e".into(),
            evaluator_revision: "1".into(),
            implementation: EVIDENCE_IMPLEMENTATION.into(),
            configuration_sha256: "c".repeat(64),
            counts,
            metrics,
            calibration_samples: 7,
            evaluated_at: "now".into(),
            evidence_mode: "reevaluated".into(),
            evidence_digest: String::new(),
        };
        e.recompute_digest();
        e
    }

    #[test]
    fn c68_counts_and_metrics_reject_overflow_and_invalid_values() {
        let e = fixture_verified();
        assert_eq!(e.verify_integrity().unwrap(), 10);
        let mut c = e.counts.clone();
        c.in_domain = usize::MAX;
        assert!(c.checked_total().is_err());
        c = e.counts.clone();
        c.correct = usize::MAX;
        assert!(c.checked_total().is_err());
        c = e.counts.clone();
        c.false_accepts = 4;
        assert!(c.checked_total().is_err());
        c = e.counts.clone();
        c.false_rejects = 2;
        assert!(c.checked_total().is_err());
        c = e.counts.clone();
        c.abstentions = 0;
        assert!(c.checked_total().is_err());
        for m in [
            EvidenceMetrics {
                accuracy: 1.0,
                ..e.metrics.clone()
            },
            EvidenceMetrics {
                ece: f64::NAN,
                ..e.metrics.clone()
            },
            EvidenceMetrics {
                brier: 1.01,
                ..e.metrics.clone()
            },
            EvidenceMetrics {
                nll: -0.1,
                ..e.metrics.clone()
            },
        ] {
            assert!(validate_measurement(&e.counts, &m).is_err());
        }
    }

    #[test]
    fn c68_verified_digest_survives_json_round_trip_and_detects_changes() {
        let original = fixture_verified();
        let raw = serde_json::to_vec_pretty(&original).unwrap();
        let mut parsed: VerifiedEvaluation = serde_json::from_slice(&raw).unwrap();
        assert_eq!(parsed.verify_integrity().unwrap(), 10);
        assert_eq!(parsed.canonical(), original.canonical());
        parsed.metrics.ece = 0.5;
        assert!(parsed.verify_integrity().is_err());
    }

    #[test]
    fn c68_signed_authority_rejects_key_rotation_and_changed_mode() {
        let mut e = fixture_verified();
        e.evidence_mode = "signed".into();
        e.recompute_digest();
        let mut original = SubmittedEvidence {
            format_version: e.format_version,
            artifact_sha256: e.artifact_sha256.clone(),
            dataset_sha256: e.dataset_sha256.clone(),
            split: e.split.clone(),
            evaluator_id: e.evaluator_id.clone(),
            evaluator_revision: e.evaluator_revision.clone(),
            configuration_sha256: e.configuration_sha256.clone(),
            counts: e.counts.clone(),
            metrics: e.metrics.clone(),
            calibration_samples: e.calibration_samples,
            evaluated_at: e.evaluated_at.clone(),
            signature: None,
        };
        let mut evaluator = EvaluatorConfig {
            evaluator_id: "e".into(),
            revision: "1".into(),
            key: "fixture-secret-only-123".into(),
        };
        sign(&mut original, &evaluator.key);
        let raw = serde_json::to_value(&original).unwrap();
        assert!(verify_current_authority(
            &e,
            Some(&raw),
            &[evaluator.clone()],
            EvidenceMode::Either
        )
        .is_ok());
        assert!(verify_current_authority(
            &e,
            Some(&raw),
            &[evaluator.clone()],
            EvidenceMode::Reevaluate
        )
        .is_err());
        assert!(verify_current_authority(&e, Some(&raw), &[], EvidenceMode::Signed).is_err());
        evaluator.key = "rotated-fixture-secret-456".into();
        assert!(
            verify_current_authority(&e, Some(&raw), &[evaluator], EvidenceMode::Signed).is_err()
        );
    }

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
