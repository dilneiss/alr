//! Governed per-capability evaluation verification for `Choice`, `Noul`, and `Score`.
//!
//! Ensures every semantic capability earns independent evaluation evidence bound to
//! `(artifact_sha256, tenant, domain, capability, task_profile, policy_digest, eval_dataset_digest)`
//! on a trusted held-out dataset before governance approval or activation.

use crate::config::{CapabilityPolicyConfig, ServeConfig};
use crate::decision::DecisionRuntime;
use crate::evidence::{
    hmac_sha256, EvaluationDatasetConfig, EvaluatorConfig, EvidenceError, EvidenceMode,
};
use alr_models::dynamic_choice::{Candidate, DynamicChoiceOptions};
use alr_models::dynamic_score::{parse_rubric, Rubric};
use alr_models::jev_playground::JevQuestionInput;
use alr_models::knowledge_artifact::{sha256_hex, KnowledgeArtifact};
use alr_models::semantic_v94::{evaluate_score_v94, evaluate_score_v94_sts_pair};
use alr_models::semantic_v95::{evaluate_score_v95, evaluate_score_v95_sts_pair};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Validated runtime operating point measured for one capability.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CapabilityOperatingPoint {
    pub samples: usize,
    pub known_samples: usize,
    pub ood_samples: usize,
    pub accepted: usize,
    pub accuracy: f64,
    pub far: f64,
    pub exact_agreement: f64,
    pub mae: f64,
    pub ece: f64,
    pub ood_abstention: f64,
    pub coverage: f64,
}

impl CapabilityOperatingPoint {
    fn validate_structure(&self) -> Result<(), EvidenceError> {
        if self.samples == 0
            || self.known_samples.checked_add(self.ood_samples) != Some(self.samples)
            || self.accepted > self.samples
        {
            return Err(EvidenceError::Invalid(
                "invalid capability operating point sample counts".into(),
            ));
        }
        for (name, value) in [
            ("accuracy", self.accuracy),
            ("far", self.far),
            ("exact_agreement", self.exact_agreement),
            ("mae", self.mae),
            ("ece", self.ece),
            ("ood_abstention", self.ood_abstention),
            ("coverage", self.coverage),
        ] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                return Err(EvidenceError::Invalid(format!(
                    "capability operating point {name} must be finite and in [0, 1]"
                )));
            }
        }
        Ok(())
    }

    /// Reconstruct the integer observation count underlying a reported ratio.
    /// Allow only floating-point arithmetic noise, not fractional observations.
    fn ratio_count(name: &str, ratio: f64, denominator: usize) -> Result<usize, EvidenceError> {
        let raw = ratio * denominator as f64;
        let rounded = raw.round();
        if (denominator == 0 && ratio != 0.0)
            || (raw - rounded).abs() > 1e-8
            || rounded > denominator as f64
        {
            return Err(EvidenceError::Invalid(format!(
                "capability {name} is inconsistent with its observation count"
            )));
        }
        Ok(rounded as usize)
    }

    fn validate_consistency(&self, capability: &str) -> Result<(), EvidenceError> {
        self.validate_structure()?;
        let invalid = |reason: &str| {
            EvidenceError::Invalid(format!("{capability} operating point: {reason}"))
        };
        let near = |a: f64, b: f64| (a - b).abs() <= 1e-12;
        let false_accepts = Self::ratio_count("FAR", self.far, self.ood_samples)?;
        if false_accepts > self.accepted
            || !near(self.ood_abstention, 1.0 - self.far)
            || !near(self.accuracy, self.exact_agreement)
        {
            return Err(invalid(
                "FAR, abstention, agreement or accepted counts disagree",
            ));
        }
        match capability {
            "choice" | "score" => {
                let accepted_known =
                    Self::ratio_count("coverage", self.coverage, self.known_samples)?;
                if accepted_known.checked_add(false_accepts) != Some(self.accepted) {
                    return Err(invalid(
                        "coverage and FAR do not reconstruct accepted count",
                    ));
                }
                if capability == "choice" {
                    let correct = Self::ratio_count("accuracy", self.accuracy, self.known_samples)?;
                    if correct > accepted_known || !near(self.mae, 1.0 - self.accuracy) {
                        return Err(invalid(
                            "correct resolutions exceed accepted known samples or MAE disagrees",
                        ));
                    }
                } else {
                    Self::ratio_count("exact agreement", self.exact_agreement, accepted_known)?;
                    if accepted_known == 0 && !near(self.mae, 1.0) {
                        return Err(invalid(
                            "Score with no accepted known samples requires MAE of one",
                        ));
                    }
                }
            }
            "noul" => {
                // Conflict predictions are accepted, but are not false affirmations.
                let accepted = Self::ratio_count("coverage", self.coverage, self.samples)?;
                let correct = Self::ratio_count("accuracy", self.accuracy, self.samples)?;
                if accepted != self.accepted
                    || correct > self.samples - false_accepts
                    || correct > self.accepted.saturating_add(self.ood_samples)
                    || !near(self.mae, 1.0 - self.accuracy)
                {
                    return Err(invalid(
                        "Noul accuracy, coverage, accepted count or MAE disagree",
                    ));
                }
            }
            _ => return Err(invalid("unsupported capability")),
        }
        Ok(())
    }
}

/// Request/attestation bundle submitted to validate a single capability of an artifact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubmittedCapabilityEvidence {
    pub artifact_sha256: String,
    pub tenant: String,
    pub domain: String,
    pub capability: String,
    #[serde(default = "default_task_profile")]
    pub task_profile: String,
    pub dataset_id: String,
    pub split: String,
    pub evaluator_id: String,
    pub evaluator_revision: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operating_point: Option<CapabilityOperatingPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rubric: Option<Value>,
    #[serde(default)]
    pub signature_hex: String,
}

fn default_task_profile() -> String {
    "default".to_string()
}

/// Verified capability evaluation record bound to exact digests and policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedCapabilityEvaluation {
    pub capability: String,
    pub tenant: String,
    pub domain: String,
    pub task_profile: String,
    pub policy_digest: String,
    pub artifact_sha256: String,
    pub dataset_id: String,
    pub dataset_sha256: String,
    pub split: String,
    pub evaluator_id: String,
    pub evaluator_revision: String,
    pub evaluator_kind: String,
    pub verified_mode: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub verified_signature_hex: String,
    pub evidence_digest: String,
    pub operating_point: CapabilityOperatingPoint,
    pub passed_policy: bool,
    pub policy_failures: Vec<String>,
    pub evaluated_by: String,
    pub evaluated_at: String,
}

impl VerifiedCapabilityEvaluation {
    fn proof_digest(&self) -> String {
        let proof = json!({
            "schema": "alr-capability-eval-proof-v4",
            "capability": self.capability,
            "tenant": self.tenant,
            "domain": self.domain,
            "task_profile": self.task_profile,
            "policy_digest": self.policy_digest,
            "artifact_sha256": self.artifact_sha256,
            "dataset_id": self.dataset_id,
            "dataset_sha256": self.dataset_sha256,
            "split": self.split,
            "evaluator_id": self.evaluator_id,
            "evaluator_revision": self.evaluator_revision,
            "verified_mode": self.verified_mode,
            "verified_signature_hex": self.verified_signature_hex,
            "operating_point": self.operating_point,
        });
        sha256_hex(proof.to_string().as_bytes())
    }

    /// Recheck persisted authority before approval or authorization. A legacy
    /// proof cannot establish whether an `either` evaluation was signed.
    pub(crate) fn verify_current_authority(
        &self,
        evaluators: &[EvaluatorConfig],
        mode: EvidenceMode,
    ) -> Result<(), EvidenceError> {
        self.operating_point
            .validate_consistency(&self.capability)?;
        if self.proof_digest() != self.evidence_digest {
            return Err(EvidenceError::Invalid(
                "capability evaluation proof is stale or changed; re-validate capability".into(),
            ));
        }
        match self.verified_mode.as_str() {
            "reevaluated"
                if mode != EvidenceMode::Signed && self.verified_signature_hex.is_empty() =>
            {
                Ok(())
            }
            "signed" if mode != EvidenceMode::Reevaluate => {
                let evaluator = evaluators
                    .iter()
                    .find(|e| {
                        e.evaluator_id == self.evaluator_id && e.revision == self.evaluator_revision
                    })
                    .ok_or_else(|| EvidenceError::UntrustedEvaluator(self.evaluator_id.clone()))?;
                let original = SubmittedCapabilityEvidence {
                    artifact_sha256: self.artifact_sha256.clone(),
                    tenant: self.tenant.clone(),
                    domain: self.domain.clone(),
                    capability: self.capability.clone(),
                    task_profile: self.task_profile.clone(),
                    dataset_id: self.dataset_id.clone(),
                    split: self.split.clone(),
                    evaluator_id: self.evaluator_id.clone(),
                    evaluator_revision: self.evaluator_revision.clone(),
                    operating_point: Some(self.operating_point.clone()),
                    rubric: None,
                    signature_hex: self.verified_signature_hex.clone(),
                };
                verify_capability_signature(
                    &original,
                    &self.dataset_sha256,
                    &self.policy_digest,
                    &evaluator.key,
                )
            }
            _ => Err(EvidenceError::Invalid(
                "capability evidence mode no longer authorized".into(),
            )),
        }
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

// V2 binds the exact IEEE-754 binary64 values used by policy comparisons.
// Six-decimal rounding allowed different values to share a valid signature.
fn canonical_signature_message(
    evidence: &SubmittedCapabilityEvidence,
    dataset_sha256: &str,
    policy_digest: &str,
    op: &CapabilityOperatingPoint,
) -> Vec<u8> {
    json!({
        "schema": "alr-capability-evidence-v2",
        "artifact_sha256": evidence.artifact_sha256,
        "tenant": evidence.tenant,
        "domain": evidence.domain,
        "capability": evidence.capability,
        "task_profile": evidence.task_profile,
        "policy_digest": policy_digest,
        "dataset_id": evidence.dataset_id,
        "dataset_sha256": dataset_sha256,
        "split": evidence.split,
        "evaluator_id": evidence.evaluator_id,
        "evaluator_revision": evidence.evaluator_revision,
        "operating_point": {
            "samples": op.samples,
            "known_samples": op.known_samples,
            "ood_samples": op.ood_samples,
            "accepted": op.accepted,
            "accuracy": format!("{:016x}", op.accuracy.to_bits()),
            "far": format!("{:016x}", op.far.to_bits()),
            "exact_agreement": format!("{:016x}", op.exact_agreement.to_bits()),
            "mae": format!("{:016x}", op.mae.to_bits()),
            "ece": format!("{:016x}", op.ece.to_bits()),
            "ood_abstention": format!("{:016x}", op.ood_abstention.to_bits()),
            "coverage": format!("{:016x}", op.coverage.to_bits()),
        }
    })
    .to_string()
    .into_bytes()
}

/// Sign a [`SubmittedCapabilityEvidence`] payload with an evaluator's HMAC-SHA256 secret.
pub fn sign_capability_evidence(
    evidence: &mut SubmittedCapabilityEvidence,
    dataset_sha256: &str,
    policy_digest: &str,
    key: &str,
) -> Result<(), EvidenceError> {
    let op = evidence.operating_point.as_ref().ok_or_else(|| {
        EvidenceError::Invalid("`operating_point` is required to sign capability evidence".into())
    })?;
    let msg = canonical_signature_message(evidence, dataset_sha256, policy_digest, op);
    let mac = hmac_sha256(key.as_bytes(), &msg);
    evidence.signature_hex = hex::encode(mac);
    Ok(())
}

fn verify_capability_signature(
    evidence: &SubmittedCapabilityEvidence,
    dataset_sha256: &str,
    policy_digest: &str,
    key: &str,
) -> Result<(), EvidenceError> {
    let op = evidence
        .operating_point
        .as_ref()
        .ok_or_else(|| EvidenceError::Signature("signed mode requires `operating_point`".into()))?;
    let sig_hex = evidence.signature_hex.trim();
    let provided = hex::decode(sig_hex).map_err(|_| {
        EvidenceError::Signature("capability evidence `signature_hex` is not valid hex".into())
    })?;
    if provided.len() != 32 {
        return Err(EvidenceError::Signature(
            "capability evidence `signature_hex` must be 32-byte HMAC-SHA256".into(),
        ));
    }
    let msg = canonical_signature_message(evidence, dataset_sha256, policy_digest, op);
    let expected = hmac_sha256(key.as_bytes(), &msg);
    if !constant_time_eq(&provided, &expected) {
        return Err(EvidenceError::Signature(
            "capability evidence HMAC signature verification failed (binding mismatch or tampered metrics)".into(),
        ));
    }
    Ok(())
}

mod hex {
    const TABLE: &[u8; 16] = b"0123456789abcdef";

    pub fn encode(bytes: [u8; 32]) -> String {
        let mut out = String::with_capacity(64);
        for b in bytes {
            out.push(TABLE[(b >> 4) as usize] as char);
            out.push(TABLE[(b & 0x0f) as usize] as char);
        }
        out
    }

    pub fn decode(hex_str: &str) -> Result<Vec<u8>, &'static str> {
        let b = hex_str.as_bytes();
        if !b.len().is_multiple_of(2) {
            return Err("odd hex length");
        }
        let mut out = Vec::with_capacity(b.len() / 2);
        for pair in b.as_chunks::<2>().0 {
            let hi = val(pair[0])?;
            let lo = val(pair[1])?;
            out.push((hi << 4) | lo);
        }
        Ok(out)
    }

    fn val(c: u8) -> Result<u8, &'static str> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err("non-hex digit"),
        }
    }
}

fn normalize_noul_label(raw: &str) -> String {
    match raw.trim().to_ascii_uppercase().as_str() {
        "TRUE" | "ENTAILMENT" | "ENTAILS" => "TRUE".to_string(),
        "FALSE" | "CONTRADICTION" | "CONTRADICTS" => "FALSE".to_string(),
        "CONFLICTING_EVIDENCE" | "CONFLICT" => "CONFLICTING_EVIDENCE".to_string(),
        _ => "UNKNOWN".to_string(),
    }
}

fn validate_dataset_rows(
    capability: &str,
    task_profile: &str,
    rows: &[Value],
) -> Result<(), EvidenceError> {
    use crate::limits::{
        DEFAULT_MAX_CANDIDATES, DEFAULT_MAX_CANDIDATE_BYTES, DEFAULT_MAX_PROPOSITION_BYTES,
        DEFAULT_MAX_RUBRIC_LEVELS, DEFAULT_MAX_TEXT_BYTES,
    };
    fn text_field<'a>(row: &'a Value, aliases: &[&str], limit: usize) -> Result<&'a str, String> {
        let mut selected = None;
        for name in aliases {
            if let Some(value) = row.get(*name) {
                let text = value
                    .as_str()
                    .filter(|s| !s.trim().is_empty() && s.len() <= limit)
                    .ok_or_else(|| format!("invalid or oversized {name}"))?;
                if selected.is_some_and(|prior| prior != text) {
                    return Err(format!("conflicting aliases for {}", aliases[0]));
                }
                selected = Some(text);
            }
        }
        selected.ok_or_else(|| format!("missing {}", aliases[0]))
    }
    fn alias<'a>(row: &'a Value, first: &str, second: &str) -> Result<Option<&'a Value>, String> {
        match (row.get(first), row.get(second)) {
            (Some(a), Some(b)) if a != b => Err(format!("conflicting {first}/{second}")),
            (a, b) => Ok(a.or(b)),
        }
    }
    fn validate_row(capability: &str, task_profile: &str, row: &Value) -> Result<(), String> {
        if !row.is_object() {
            return Err("expected a JSON object".into());
        }
        match capability {
            "choice" => {
                text_field(row, &["state", "query", "text"], DEFAULT_MAX_TEXT_BYTES)?;
                let raw = row
                    .get("candidates")
                    .and_then(Value::as_array)
                    .ok_or("missing candidates array")?;
                if raw.is_empty() || raw.len() > DEFAULT_MAX_CANDIDATES {
                    return Err("invalid candidate count".into());
                }
                let mut labels = std::collections::HashSet::new();
                for candidate in raw {
                    let (label, description) = if let Some(s) = candidate.as_str() {
                        (s, s)
                    } else {
                        let label = text_field(candidate, &["label"], 128)?;
                        let description = if candidate.get("description").is_some() {
                            text_field(candidate, &["description"], DEFAULT_MAX_CANDIDATE_BYTES)?
                        } else {
                            label
                        };
                        (label, description)
                    };
                    if label.trim().is_empty()
                        || label != label.trim()
                        || label.len() > 128
                        || description.trim().is_empty()
                        || description.len() > DEFAULT_MAX_CANDIDATE_BYTES
                        || !labels.insert(label)
                    {
                        return Err("invalid or duplicate candidate label/description".into());
                    }
                }
                match alias(row, "gold_label", "label")? {
                    Some(Value::Null) => {}
                    Some(Value::String(label)) if labels.contains(label.as_str()) => {}
                    _ => {
                        return Err(
                            "gold label must explicitly be null (OOD) or a valid candidate".into(),
                        )
                    }
                }
            }
            "noul" => {
                text_field(row, &["state", "text"], DEFAULT_MAX_TEXT_BYTES)?;
                text_field(row, &["proposition"], DEFAULT_MAX_PROPOSITION_BYTES)?;
                let label = alias(row, "gold_label", "label")?
                    .and_then(Value::as_str)
                    .ok_or("missing Noul label")?;
                if !matches!(
                    label.trim().to_ascii_uppercase().as_str(),
                    "TRUE"
                        | "ENTAILMENT"
                        | "ENTAILS"
                        | "FALSE"
                        | "CONTRADICTION"
                        | "CONTRADICTS"
                        | "CONFLICTING_EVIDENCE"
                        | "CONFLICT"
                        | "UNKNOWN"
                        | "NEUTRAL"
                ) {
                    return Err("unrecognized Noul label".into());
                }
            }
            "score" => {
                if task_profile == "sts_pair" {
                    text_field(row, &["premise"], DEFAULT_MAX_TEXT_BYTES)?;
                    text_field(row, &["hypothesis"], DEFAULT_MAX_TEXT_BYTES)?;
                } else {
                    text_field(row, &["state", "text"], DEFAULT_MAX_TEXT_BYTES)?;
                }
                let raw = alias(row, "rubric", "criteria")?.ok_or("missing pinned Score rubric")?;
                let rubric = parse_rubric(raw).map_err(|e| format!("invalid Score rubric: {e}"))?;
                if rubric.levels.len() > DEFAULT_MAX_RUBRIC_LEVELS
                    || rubric
                        .levels
                        .iter()
                        .any(|l| l.description.len() > DEFAULT_MAX_CANDIDATE_BYTES)
                {
                    return Err("oversized Score rubric".into());
                }
                let ood = match row.get("ood") {
                    None => false,
                    Some(Value::Bool(v)) => *v,
                    _ => return Err("OOD flag must be boolean".into()),
                };
                if ood {
                    if row.get("target_norm").is_some() || row.get("target_score").is_some() {
                        return Err("OOD Score target must be absent".into());
                    }
                } else {
                    score_target_ordinal(row, &rubric).map_err(|e| e.to_string())?;
                }
            }
            _ => return Err("unsupported capability".into()),
        }
        Ok(())
    }
    let mut seen = std::collections::HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        validate_row(capability, task_profile, row).map_err(|error| {
            EvidenceError::Invalid(format!(
                "{capability} evaluation row {}: {error}",
                index + 1
            ))
        })?;
        // Use the actual evaluation inputs rather than row IDs, metadata or gold
        // labels. A repeated input must not receive additional statistical weight.
        let (identity, target) = dataset_observation_identity(capability, task_profile, row)?;
        if let Some((previous, previous_target)) =
            seen.insert(identity, (index + 1, target.clone()))
        {
            let kind = if previous_target == target {
                "duplicate"
            } else {
                "conflicting"
            };
            return Err(EvidenceError::Invalid(format!(
                "{capability} evaluation row {}: {kind} observation also present at row {previous}",
                index + 1
            )));
        }
    }
    Ok(())
}

/// Called after schema validation. Normalize transport aliases and metadata,
/// preserve text case/punctuation, and keep ordered STS pairs distinct.
fn dataset_observation_identity(
    capability: &str,
    task_profile: &str,
    row: &Value,
) -> Result<(String, Value), EvidenceError> {
    let text = |fields: &[&str]| -> String {
        fields
            .iter()
            .find_map(|f| row.get(*f).and_then(Value::as_str))
            .unwrap_or_default()
            .trim()
            .to_string()
    };
    let gold = || {
        row.get("gold_label")
            .or_else(|| row.get("label"))
            .cloned()
            .unwrap_or(Value::Null)
    };
    let (input, target) = match capability {
        "choice" => {
            let mut candidates = candidates_from_value(&row["candidates"])?;
            candidates.sort_by(|a, b| a.label.cmp(&b.label));
            (
                json!([text(&["state", "query", "text"]), candidates]),
                gold(),
            )
        }
        "noul" => (
            json!([
                text(&["state", "text"]),
                text(&["proposition"]),
                row.get("criteria")
            ]),
            json!(normalize_noul_label(gold().as_str().unwrap_or_default())),
        ),
        "score" => {
            let rubric = parse_rubric(
                row.get("rubric")
                    .or_else(|| row.get("criteria"))
                    .ok_or_else(|| EvidenceError::Invalid("missing pinned Score rubric".into()))?,
            )
            .map_err(|e| EvidenceError::Invalid(format!("invalid Score rubric: {e}")))?;
            let input = if task_profile == "sts_pair" {
                json!([text(&["premise"]), text(&["hypothesis"]), rubric])
            } else {
                json!([text(&["state", "text"]), rubric])
            };
            let target = if row.get("ood").and_then(Value::as_bool).unwrap_or(false) {
                Value::Null
            } else {
                json!(score_target_ordinal(row, &rubric)?)
            };
            (input, target)
        }
        _ => {
            return Err(EvidenceError::Invalid(
                "unsupported capability inventory".into(),
            ))
        }
    };
    Ok((sha256_hex(input.to_string().as_bytes()), target))
}

/// Targets use the same ordinal coordinate as `RubricScoreOutcome::normalized`.
fn score_target_ordinal(row: &Value, rubric: &Rubric) -> Result<f64, EvidenceError> {
    let target = match (row.get("target_norm"), row.get("target_score")) {
        (Some(value), None) => value.as_f64().filter(|n| (0.0..=1.0).contains(n)),
        (None, Some(value)) => value.as_f64().and_then(|s| rubric.ordinal_from_scale(s)),
        _ => None,
    };
    target
        .map(|n| if n == 0.0 { 0.0 } else { n })
        .ok_or_else(|| {
            EvidenceError::Invalid("invalid, ambiguous or out-of-range Score ordinal target".into())
        })
}

fn candidates_from_value(val: &Value) -> Result<Vec<Candidate>, EvidenceError> {
    let arr = val.as_array().ok_or_else(|| {
        EvidenceError::Invalid("choice dataset row `candidates` must be an array".into())
    })?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(s) = item.as_str() {
            out.push(Candidate::new(s, s));
        } else if let Some(obj) = item.as_object() {
            let label = obj
                .get("label")
                .and_then(Value::as_str)
                .ok_or_else(|| EvidenceError::Invalid("candidate object missing `label`".into()))?;
            let description = obj
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or(label);
            out.push(Candidate::new(label, description));
        } else {
            return Err(EvidenceError::Invalid(
                "choice candidate must be string or object".into(),
            ));
        }
    }
    if out.is_empty() {
        return Err(EvidenceError::Invalid(
            "choice dataset row must provide at least one candidate".into(),
        ));
    }
    Ok(out)
}

fn evaluate_choice_capability(
    artifact: &KnowledgeArtifact,
    decision: &DecisionRuntime,
    rows: &[Value],
) -> Result<CapabilityOperatingPoint, EvidenceError> {
    let repr = artifact.semantic_representation.as_ref().ok_or_else(|| {
        EvidenceError::Invalid("artifact lacks embedded semantic_representation".into())
    })?;
    let mut known_samples = 0usize;
    let mut known_correct = 0usize;
    let mut accepted_known = 0usize;
    let mut ood_samples = 0usize;
    let mut ood_fa = 0usize;
    let mut ece_confs = Vec::new();
    let mut ece_hits = Vec::new();

    for row in rows {
        let state = row
            .get("state")
            .or_else(|| row.get("query"))
            .or_else(|| row.get("text"))
            .and_then(Value::as_str)
            .ok_or_else(|| EvidenceError::Invalid("choice row missing `state`/`query`".into()))?;
        let cands_val = row
            .get("candidates")
            .ok_or_else(|| EvidenceError::Invalid("choice row missing `candidates`".into()))?;
        let cands = candidates_from_value(cands_val)?;
        let criteria = Value::Array(
            cands
                .iter()
                .map(|c| {
                    json!({
                        "label": c.label,
                        "description": c.description,
                    })
                })
                .collect(),
        );
        let q = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: None,
            proposition: None,
            criteria: Some(criteria),
            threshold: None,
        };
        let outcome = decision
            .dynamic_choice_with_representation(
                state,
                &q,
                Some(repr),
                &DynamicChoiceOptions::default(),
            )
            .map_err(|e| EvidenceError::Invalid(format!("choice evaluation error: {e}")))?;

        let gold = row
            .get("gold_label")
            .or_else(|| row.get("label"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty());

        let accepted = !outcome.abstained;
        if let Some(gold_label) = gold {
            known_samples += 1;
            if accepted {
                accepted_known += 1;
            }
            let hit = outcome.choice.as_deref() == Some(gold_label) && accepted;
            if hit {
                known_correct += 1;
            }
            ece_confs.push(outcome.confidence.clamp(0.0, 1.0));
            ece_hits.push(hit);
        } else {
            ood_samples += 1;
            if accepted {
                ood_fa += 1;
            }
            ece_confs.push(outcome.confidence.clamp(0.0, 1.0));
            ece_hits.push(!accepted);
        }
    }

    let far = if ood_samples > 0 {
        ood_fa as f64 / ood_samples as f64
    } else {
        0.0
    };
    let accuracy = if known_samples > 0 {
        known_correct as f64 / known_samples as f64
    } else {
        0.0
    };
    let coverage = if known_samples > 0 {
        accepted_known as f64 / known_samples as f64
    } else {
        0.0
    };
    Ok(CapabilityOperatingPoint {
        samples: rows.len(),
        known_samples,
        ood_samples,
        accepted: accepted_known + ood_fa,
        accuracy,
        far,
        exact_agreement: accuracy,
        mae: 1.0 - accuracy,
        ece: simple_ece(&ece_confs, &ece_hits),
        ood_abstention: 1.0 - far,
        coverage,
    })
}

fn evaluate_noul_capability(
    artifact: &KnowledgeArtifact,
    decision: &DecisionRuntime,
    rows: &[Value],
) -> Result<CapabilityOperatingPoint, EvidenceError> {
    let repr = artifact.semantic_representation.as_ref().ok_or_else(|| {
        EvidenceError::Invalid("artifact lacks embedded semantic_representation".into())
    })?;
    let mut correct = 0usize;
    let mut non_unknown_total = 0usize;
    let mut unknown_or_conflict = 0usize;
    let mut false_affirm = 0usize;
    let mut accepted = 0usize;
    let mut confs = Vec::new();
    let mut hits = Vec::new();

    for row in rows {
        let state = row
            .get("state")
            .or_else(|| row.get("text"))
            .and_then(Value::as_str)
            .ok_or_else(|| EvidenceError::Invalid("noul row missing `state`".into()))?;
        let proposition = row
            .get("proposition")
            .and_then(Value::as_str)
            .ok_or_else(|| EvidenceError::Invalid("noul row missing `proposition`".into()))?;
        let gold = row
            .get("gold_label")
            .or_else(|| row.get("label"))
            .and_then(Value::as_str)
            .ok_or_else(|| EvidenceError::Invalid("noul row missing `label`".into()))?;
        let gold_norm = normalize_noul_label(gold);

        let q = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: None,
            proposition: Some(proposition.to_string()),
            criteria: row.get("criteria").cloned(),
            threshold: None,
        };
        let out = decision.dynamic_noul_with_representation(state, &q, Some(repr));
        let pred_norm = match out.assessment.decision_state() {
            alr_models::jev_playground::NoulDecisionState::True => "TRUE".to_string(),
            alr_models::jev_playground::NoulDecisionState::False => "FALSE".to_string(),
            alr_models::jev_playground::NoulDecisionState::ConflictingEvidence => {
                "CONFLICTING_EVIDENCE".to_string()
            }
            alr_models::jev_playground::NoulDecisionState::Unknown => "UNKNOWN".to_string(),
        };
        let hit = pred_norm == gold_norm;
        if hit {
            correct += 1;
        }
        if pred_norm != "UNKNOWN" {
            accepted += 1;
        }
        if gold_norm == "UNKNOWN" || gold_norm == "CONFLICTING_EVIDENCE" {
            unknown_or_conflict += 1;
            if pred_norm == "TRUE" || pred_norm == "FALSE" {
                false_affirm += 1;
            }
        } else {
            non_unknown_total += 1;
        }
        let conf = out
            .v93_reasoning
            .as_ref()
            .map(|r| r.confidence.clamp(0.0, 1.0))
            .unwrap_or_else(|| {
                (0.5 + (f64::from(out.assessment.p_true) - 0.5).abs()).clamp(0.0, 1.0)
            });
        confs.push(conf);
        hits.push(hit);
    }

    let far = if unknown_or_conflict > 0 {
        false_affirm as f64 / unknown_or_conflict as f64
    } else {
        0.0
    };
    let acc = correct as f64 / rows.len().max(1) as f64;
    Ok(CapabilityOperatingPoint {
        samples: rows.len(),
        known_samples: non_unknown_total,
        ood_samples: unknown_or_conflict,
        accepted,
        accuracy: acc,
        far,
        exact_agreement: acc,
        mae: 1.0 - acc,
        ece: simple_ece(&confs, &hits),
        ood_abstention: 1.0 - far,
        coverage: accepted as f64 / rows.len().max(1) as f64,
    })
}

fn evaluate_score_capability(
    artifact: &KnowledgeArtifact,
    rows: &[Value],
    task_profile: &str,
    default_rubric: Option<&Value>,
) -> Result<CapabilityOperatingPoint, EvidenceError> {
    let repr = artifact.semantic_representation.as_ref().ok_or_else(|| {
        EvidenceError::Invalid("artifact lacks embedded semantic_representation".into())
    })?;
    let mut known_samples = 0usize;
    let mut ood_samples = 0usize;
    let mut ood_abstained = 0usize;
    let mut ood_fa = 0usize;
    let mut accepted_known = 0usize;
    let mut exact_hits = 0usize;
    let mut mae_sum = 0.0f64;
    let mut confs = Vec::new();
    let mut hits = Vec::new();

    for row in rows {
        let rubric_val = row
            .get("rubric")
            .or_else(|| row.get("criteria"))
            .or(default_rubric)
            .ok_or_else(|| {
                EvidenceError::Invalid("score row missing `rubric`/`criteria`".into())
            })?;
        let rubric: Rubric = parse_rubric(rubric_val)
            .map_err(|e| EvidenceError::Invalid(format!("invalid score rubric: {e}")))?;
        let outcome = if task_profile == "sts_pair" {
            let prem = row.get("premise").and_then(Value::as_str).ok_or_else(|| {
                EvidenceError::Invalid("score sts_pair row missing `premise`".into())
            })?;
            let hyp = row
                .get("hypothesis")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    EvidenceError::Invalid("score sts_pair row missing `hypothesis`".into())
                })?;
            if repr.spec.v95.is_some() {
                evaluate_score_v95_sts_pair(repr, prem, hyp, &rubric)
            } else {
                evaluate_score_v94_sts_pair(repr, prem, hyp, &rubric)
            }
        } else {
            let state = row
                .get("state")
                .or_else(|| row.get("text"))
                .and_then(Value::as_str)
                .ok_or_else(|| EvidenceError::Invalid("score row missing `state`".into()))?;
            if repr.spec.v95.is_some() {
                evaluate_score_v95(repr, state, &rubric)
            } else {
                evaluate_score_v94(repr, state, &rubric)
            }
        };

        let is_ood = row.get("ood").and_then(Value::as_bool).unwrap_or(false);
        if is_ood {
            ood_samples += 1;
            if outcome.abstained {
                ood_abstained += 1;
            } else {
                ood_fa += 1;
            }
            confs.push(outcome.confidence.clamp(0.0, 1.0));
            hits.push(outcome.abstained);
            continue;
        }

        known_samples += 1;
        let target_norm = score_target_ordinal(row, &rubric)?;
        if !outcome.abstained {
            accepted_known += 1;
            let err = (outcome.normalized - target_norm).abs();
            mae_sum += err;
            let l_cnt = rubric.levels.len().max(2) as f64;
            let exact_tol = 0.5 / (l_cnt - 1.0);
            let hit = err <= exact_tol + 1e-6;
            if hit {
                exact_hits += 1;
            }
            confs.push(outcome.confidence.clamp(0.0, 1.0));
            hits.push(hit);
        } else {
            confs.push(outcome.confidence.clamp(0.0, 1.0));
            hits.push(false);
        }
    }

    let exact_agreement = if accepted_known > 0 {
        exact_hits as f64 / accepted_known as f64
    } else {
        0.0
    };
    let mae = if accepted_known > 0 {
        mae_sum / accepted_known as f64
    } else {
        1.0
    };
    let ood_abstention = if ood_samples > 0 {
        ood_abstained as f64 / ood_samples as f64
    } else {
        1.0
    };
    let far = if ood_samples > 0 {
        ood_fa as f64 / ood_samples as f64
    } else {
        0.0
    };
    Ok(CapabilityOperatingPoint {
        samples: rows.len(),
        known_samples,
        ood_samples,
        accepted: accepted_known + ood_fa,
        accuracy: exact_agreement,
        far,
        exact_agreement,
        mae,
        ece: simple_ece(&confs, &hits),
        ood_abstention,
        coverage: if known_samples > 0 {
            accepted_known as f64 / known_samples as f64
        } else {
            0.0
        },
    })
}

fn simple_ece(confs: &[f64], hits: &[bool]) -> f64 {
    if confs.is_empty() {
        return 0.0;
    }
    const BINS: usize = 5;
    let n = confs.len() as f64;
    let mut ece = 0.0;
    for b in 0..BINS {
        let lo = b as f64 / BINS as f64;
        let hi = (b + 1) as f64 / BINS as f64;
        let mut cnt = 0usize;
        let mut sum_c = 0.0;
        let mut sum_h = 0.0;
        for (&c, &h) in confs.iter().zip(hits.iter()) {
            let in_bin = if b + 1 == BINS {
                c >= lo && c <= hi
            } else {
                c >= lo && c < hi
            };
            if in_bin {
                cnt += 1;
                sum_c += c;
                sum_h += if h { 1.0 } else { 0.0 };
            }
        }
        if cnt > 0 {
            ece += (cnt as f64 / n) * ((sum_h / cnt as f64) - (sum_c / cnt as f64)).abs();
        }
    }
    ece
}

fn validate_signed_inventory(
    capability: &str,
    op: &CapabilityOperatingPoint,
    rows: &[Value],
) -> Result<(), EvidenceError> {
    op.validate_structure()?;
    let mut known = 0usize;
    for row in rows {
        let is_known = match capability {
            "choice" => row
                .get("gold_label")
                .or_else(|| row.get("label"))
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty()),
            "noul" => {
                let label = row
                    .get("gold_label")
                    .or_else(|| row.get("label"))
                    .and_then(Value::as_str)
                    .ok_or_else(|| EvidenceError::Invalid("noul row missing label".into()))?;
                matches!(normalize_noul_label(label).as_str(), "TRUE" | "FALSE")
            }
            "score" => !row.get("ood").and_then(Value::as_bool).unwrap_or(false),
            _ => {
                return Err(EvidenceError::Invalid(
                    "unsupported capability inventory".into(),
                ))
            }
        };
        known += usize::from(is_known);
    }
    if op.samples != rows.len() || op.known_samples != known || op.ood_samples != rows.len() - known
    {
        return Err(EvidenceError::Invalid(
            "signed capability counts do not match pinned dataset inventory".into(),
        ));
    }
    if known == 0 || op.ood_samples == 0 {
        return Err(EvidenceError::Invalid(
            "signed capability evidence requires known and OOD samples".into(),
        ));
    }
    Ok(())
}

pub fn check_policy_thresholds(
    capability: &str,
    policy: &CapabilityPolicyConfig,
    op: &CapabilityOperatingPoint,
) -> Vec<String> {
    if let Err(error) = op.validate_consistency(capability) {
        return vec![error.to_string()];
    }
    let mut failures = Vec::new();
    if op.accuracy < policy.min_accuracy {
        failures.push(format!(
            "{capability} accuracy {:.4} is below policy minimum {:.4}",
            op.accuracy, policy.min_accuracy
        ));
    }
    if op.far > policy.max_far {
        failures.push(format!(
            "{capability} FAR {:.4} exceeds policy maximum {:.4}",
            op.far, policy.max_far
        ));
    }
    if op.ece > policy.max_ece {
        failures.push(format!(
            "{capability} ECE {:.4} exceeds policy maximum {:.4}",
            op.ece, policy.max_ece
        ));
    }
    if capability == "score" {
        if op.exact_agreement < policy.min_exact_agreement {
            failures.push(format!(
                "score exact_agreement {:.4} is below policy minimum {:.4}",
                op.exact_agreement, policy.min_exact_agreement
            ));
        }
        if op.mae > policy.max_mae {
            failures.push(format!(
                "score MAE {:.4} exceeds policy maximum {:.4}",
                op.mae, policy.max_mae
            ));
        }
        if op.ood_abstention < policy.min_ood_abstention {
            failures.push(format!(
                "score OOD abstention {:.4} is below policy minimum {:.4}",
                op.ood_abstention, policy.min_ood_abstention
            ));
        }
    }
    failures
}

/// Verify capability evaluation evidence against trusted datasets/evaluators and active policies.
#[allow(clippy::too_many_arguments)]
pub fn verify_capability_evaluation(
    config: &ServeConfig,
    artifact: &KnowledgeArtifact,
    decision: &DecisionRuntime,
    expected_sha256: &str,
    evaluator_kind: &str,
    evaluated_by: &str,
    evaluated_at: &str,
    evidence: &SubmittedCapabilityEvidence,
    datasets: &[EvaluationDatasetConfig],
    evaluators: &[EvaluatorConfig],
    dataset_trusted: bool,
) -> Result<VerifiedCapabilityEvaluation, EvidenceError> {
    let capability = evidence.capability.trim().to_ascii_lowercase();
    if !matches!(capability.as_str(), "choice" | "noul" | "score") {
        return Err(EvidenceError::Invalid(format!(
            "unsupported capability `{}`; expected choice, noul, or score",
            evidence.capability
        )));
    }
    let domain = evidence.domain.trim();
    let task_profile = evidence.task_profile.trim();
    if domain.is_empty() || task_profile.is_empty() {
        return Err(EvidenceError::Invalid(
            "capability validation requires non-empty `domain` and `task_profile`".into(),
        ));
    }
    if evidence.tenant != config.tenant {
        return Err(EvidenceError::Invalid(format!(
            "evidence tenant `{}` does not match runtime tenant `{}`",
            evidence.tenant, config.tenant
        )));
    }
    if evidence.artifact_sha256 != expected_sha256 {
        return Err(EvidenceError::Invalid(format!(
            "evidence artifact_sha256 `{}` does not match target `{expected_sha256}`",
            evidence.artifact_sha256
        )));
    }

    // 1. Artifact structural capability check (`supported`)
    let supported = match capability.as_str() {
        "choice" => artifact.supports_semantic_choice(),
        "noul" => artifact.supports_semantic_noul(),
        "score" => artifact.supports_semantic_score(),
        _ => false,
    };
    if !supported {
        return Err(EvidenceError::Invalid(format!(
            "artifact does not structurally support semantic capability `{capability}`"
        )));
    }

    // 2. Policy scope & digest check
    let policy = config
        .capability_policies
        .for_capability(&capability)
        .ok_or_else(|| EvidenceError::Invalid("missing policy for capability".into()))?;
    let policy_digest = policy.digest(&capability);
    let domain_allowed = policy
        .allowed_domains
        .iter()
        .any(|d| d == "*" || d == domain);
    if !domain_allowed {
        return Err(EvidenceError::Invalid(format!(
            "domain `{domain}` is not permitted by `{capability}` policy"
        )));
    }
    if !policy
        .allowed_task_profiles
        .iter()
        .any(|p| p == task_profile)
    {
        return Err(EvidenceError::Invalid(format!(
            "task_profile `{task_profile}` is not permitted by `{capability}` policy"
        )));
    }

    // 3. Trusted held-out dataset check
    if evidence.split.to_ascii_lowercase().contains("train") {
        return Err(EvidenceError::Invalid(format!(
            "training split `{}` is forbidden for capability validation",
            evidence.split
        )));
    }
    if !dataset_trusted {
        return Err(EvidenceError::Invalid(format!(
            "dataset `{}` is not independently approved for capability evaluation",
            evidence.dataset_id
        )));
    }
    let dataset = datasets
        .iter()
        .find(|d| d.dataset_id == evidence.dataset_id)
        .ok_or_else(|| EvidenceError::MissingDataset(evidence.dataset_id.clone()))?;
    if dataset.split.to_ascii_lowercase().contains("train") {
        return Err(EvidenceError::Invalid(format!(
            "pinned dataset `{}` uses training split `{}`",
            dataset.dataset_id, dataset.split
        )));
    }
    if dataset.split != evidence.split {
        return Err(EvidenceError::Invalid(format!(
            "evidence split `{}` does not match pinned dataset split `{}`",
            evidence.split, dataset.split
        )));
    }
    let snapshot = crate::evidence::read_pinned_dataset(dataset)?;
    let actual_ds_sha = sha256_hex(snapshot.as_bytes());
    let rows: Vec<Value> = crate::evidence::parse_pinned_jsonl(&snapshot)?;
    validate_dataset_rows(&capability, task_profile, &rows)?;

    // 4. Evidence mode verification (Signed / Reevaluate / Either)
    let mode = config.evidence_mode;
    let try_signed = matches!(mode, EvidenceMode::Signed)
        || (matches!(mode, EvidenceMode::Either) && !evidence.signature_hex.trim().is_empty());

    let operating_point = if try_signed {
        let eval_cfg = evaluators
            .iter()
            .find(|e| e.evaluator_id == evidence.evaluator_id)
            .ok_or_else(|| EvidenceError::UntrustedEvaluator(evidence.evaluator_id.clone()))?;
        if eval_cfg.revision != evidence.evaluator_revision {
            return Err(EvidenceError::UntrustedEvaluator(format!(
                "evaluator `{}` revision `{}` does not match trusted `{}`",
                evidence.evaluator_id, evidence.evaluator_revision, eval_cfg.revision
            )));
        }
        verify_capability_signature(evidence, &actual_ds_sha, &policy_digest, &eval_cfg.key)?;
        let op = evidence
            .operating_point
            .clone()
            .ok_or_else(|| EvidenceError::Signature("missing capability operating point".into()))?;
        validate_signed_inventory(&capability, &op, &rows)?;
        op
    } else {
        match capability.as_str() {
            "choice" => evaluate_choice_capability(artifact, decision, &rows)?,
            "noul" => evaluate_noul_capability(artifact, decision, &rows)?,
            "score" => {
                evaluate_score_capability(artifact, &rows, task_profile, evidence.rubric.as_ref())?
            }
            _ => unreachable!(),
        }
    };

    operating_point.validate_consistency(&capability)?;
    let policy_failures = check_policy_thresholds(&capability, policy, &operating_point);
    let passed_policy = policy_failures.is_empty();

    let mut verified = VerifiedCapabilityEvaluation {
        capability,
        tenant: evidence.tenant.clone(),
        domain: domain.to_string(),
        task_profile: task_profile.to_string(),
        policy_digest,
        artifact_sha256: expected_sha256.to_string(),
        dataset_id: dataset.dataset_id.clone(),
        dataset_sha256: actual_ds_sha,
        split: dataset.split.clone(),
        evaluator_id: evidence.evaluator_id.clone(),
        evaluator_revision: evidence.evaluator_revision.clone(),
        evaluator_kind: evaluator_kind.to_string(),
        verified_mode: if try_signed { "signed" } else { "reevaluated" }.to_string(),
        verified_signature_hex: if try_signed {
            evidence.signature_hex.trim().to_ascii_lowercase()
        } else {
            String::new()
        },
        evidence_digest: String::new(),
        operating_point,
        passed_policy,
        policy_failures,
        evaluated_by: evaluated_by.to_string(),
        evaluated_at: evaluated_at.to_string(),
    };
    verified.evidence_digest = verified.proof_digest();
    Ok(verified)
}

#[cfg(test)]
mod precision_tests {
    use super::*;

    #[test]
    fn score_targets_respect_direction_and_effective_ordinal_anchors() {
        let descending =
            json!({"min":0,"max":100,"direction":"descending","levels":["high","medium","low"]});
        let rubric = parse_rubric(&descending).unwrap();
        for (score, expected) in [(100.0, 0.0), (75.0, 0.25), (50.0, 0.5), (0.0, 1.0)] {
            assert_eq!(
                score_target_ordinal(&json!({"target_score":score}), &rubric).unwrap(),
                expected
            );
        }
        let tiny = parse_rubric(&json!({"min":0.0,"max":1e-12,"levels":["low","high"]})).unwrap();
        assert_eq!(
            score_target_ordinal(&json!({"target_score":1e-12}), &tiny).unwrap(),
            1.0
        );
        for (direction, anchors) in [("ascending", [10, 20, 90]), ("descending", [90, 20, 10])] {
            let raw = json!({"min":0,"max":100,"direction":direction,"levels":[
                {"label":"a","description":"first","value":anchors[0]},
                {"label":"b","description":"second","value":anchors[1]},
                {"label":"c","description":"third","value":anchors[2]}]});
            let rubric = parse_rubric(&raw).unwrap();
            for (score, expected) in [
                (f64::from(anchors[0]), 0.0),
                (f64::from(anchors[1]), 0.5),
                (f64::from(anchors[2]), 1.0),
                ((f64::from(anchors[0]) + f64::from(anchors[1])) / 2.0, 0.25),
            ] {
                assert_eq!(
                    score_target_ordinal(&json!({"target_score":score}), &rubric).unwrap(),
                    expected
                );
            }
            assert!(score_target_ordinal(&json!({"target_score":0}), &rubric).is_err());
            assert!(score_target_ordinal(&json!({"target_score":100}), &rubric).is_err());
            let a = json!({"state":"sample","rubric":raw,"target_norm":0.5});
            let b = json!({"state":"sample","rubric":raw,"target_score":20});
            assert!(validate_dataset_rows("score", "default", &[a, b])
                .unwrap_err()
                .to_string()
                .contains("duplicate observation"));
        }
    }

    #[test]
    fn repeated_semantic_inputs_cannot_inflate_evaluation_counts() {
        let choice = json!({"state":"sample", "candidates":["a","b"], "gold_label":"a"});
        let duplicate = json!({"id":"different", "query":" sample ", "candidates":[{"label":"b","description":"b"},"a"], "label":"a"});
        let conflict = json!({"text":"sample", "candidates":["b","a"], "gold_label":null});
        let distinct = json!({"state":"sample", "candidates":["a","c"], "gold_label":"a"});
        for (row, expected) in [
            (duplicate, "duplicate observation"),
            (conflict, "conflicting observation"),
        ] {
            let err =
                validate_dataset_rows("choice", "default", &[choice.clone(), row]).unwrap_err();
            assert!(err.to_string().contains(expected), "{err}");
        }
        assert!(validate_dataset_rows("choice", "default", &[choice, distinct]).is_ok());
        let noul = json!({"state":"evidence", "proposition":"claim", "label":"ENTAILMENT"});
        let dup = json!({"text":"evidence", "proposition":"claim", "gold_label":"TRUE"});
        let conflict = json!({"state":"evidence", "proposition":"claim", "label":"FALSE"});
        let distinct = json!({"state":"evidence", "proposition":"another claim", "label":"FALSE"});
        for (row, expected) in [
            (dup, "duplicate observation"),
            (conflict, "conflicting observation"),
        ] {
            let err = validate_dataset_rows("noul", "default", &[noul.clone(), row]).unwrap_err();
            assert!(err.to_string().contains(expected), "{err}");
        }
        assert!(validate_dataset_rows("noul", "default", &[noul, distinct]).is_ok());
        let score = json!({"state":"sample", "rubric":["low","high"], "target_norm":0.5});
        let dup = json!({"text":"sample", "criteria":["low","high"], "target_score":0.5});
        let conflict = json!({"state":"sample", "rubric":["low","high"], "ood":true});
        let distinct = json!({"state":"sample", "rubric":["bad","good"], "target_norm":0.5});
        for (row, expected) in [
            (dup, "duplicate observation"),
            (conflict, "conflicting observation"),
        ] {
            let err = validate_dataset_rows("score", "default", &[score.clone(), row]).unwrap_err();
            assert!(err.to_string().contains(expected), "{err}");
        }
        assert!(validate_dataset_rows("score", "default", &[score, distinct]).is_ok());
        let pair =
            json!({"premise":"a", "hypothesis":"b", "rubric":["low","high"], "target_norm":0.5});
        let reverse =
            json!({"premise":"b", "hypothesis":"a", "rubric":["low","high"], "target_norm":0.5});
        assert!(validate_dataset_rows("score", "sts_pair", &[pair.clone(), reverse]).is_ok());
        assert!(validate_dataset_rows("score", "sts_pair", &[pair.clone(), pair]).is_err());
    }

    #[test]
    fn capability_dataset_schema_rejects_ambiguous_and_malformed_rows() {
        let valid_choice = json!({"state":"query", "candidates":["a", "b"], "gold_label":"a"});
        assert!(
            validate_dataset_rows("choice", "default", std::slice::from_ref(&valid_choice)).is_ok()
        );
        let mut ood = valid_choice.clone();
        ood["gold_label"] = Value::Null;
        assert!(validate_dataset_rows("choice", "default", &[ood]).is_ok());
        for row in [
            json!({"state":"query", "candidates":["a","b"]}),
            json!({"state":"query", "candidates":["a","b"], "gold_label":7}),
            json!({"state":"query", "candidates":["a","b"], "gold_label":"c"}),
            json!({"state":"query", "candidates":["a","a"], "gold_label":"a"}),
            json!({"state":"query", "query":"other", "candidates":["a"], "gold_label":"a"}),
            json!({"state":" ", "candidates":["a"], "gold_label":"a"}),
            json!({"state":"query", "candidates":[{"label":"a","description":4}], "gold_label":"a"}),
            json!({"state":"query", "candidates":["a","b"], "gold_label":"a", "label":"b"}),
        ] {
            assert!(
                validate_dataset_rows("choice", "default", std::slice::from_ref(&row)).is_err(),
                "{row}"
            );
        }
        for label in [
            "TRUE",
            "ENTAILMENT",
            "FALSE",
            "CONTRADICTION",
            "NEUTRAL",
            "UNKNOWN",
            "CONFLICT",
        ] {
            assert!(validate_dataset_rows(
                "noul",
                "default",
                &[json!({"state":"evidence", "proposition":"claim", "label":label})]
            )
            .is_ok());
        }
        for label in ["TYPO", "", "unknwon"] {
            assert!(validate_dataset_rows(
                "noul",
                "default",
                &[json!({"state":"evidence", "proposition":"claim", "label":label})]
            )
            .is_err());
        }
        let rubric = json!(["low", "high"]);
        let valid_score = json!({"state":"sample", "rubric":rubric, "target_norm":0.5});
        assert!(validate_dataset_rows("score", "default", &[valid_score]).is_ok());
        assert!(validate_dataset_rows(
            "score",
            "default",
            &[json!({"state":"sample", "rubric":rubric, "ood":true})]
        )
        .is_ok());
        for row in [
            json!({"state":"sample", "rubric":rubric, "target_norm":1.1}),
            json!({"state":"sample", "rubric":rubric, "target_score":-1}),
            json!({"state":"sample", "rubric":rubric, "target_norm":0.5, "target_score":0.5}),
            json!({"state":"sample", "rubric":rubric, "ood":"false", "target_norm":0.5}),
            json!({"state":"sample", "rubric":rubric, "ood":true, "target_norm":0.5}),
            json!({"state":"sample", "target_norm":0.5}),
        ] {
            assert!(
                validate_dataset_rows("score", "default", std::slice::from_ref(&row)).is_err(),
                "{row}"
            );
        }
        assert!(validate_dataset_rows(
            "score",
            "sts_pair",
            &[json!({"premise":"a", "hypothesis":"b", "rubric":rubric, "target_norm":0.5})]
        )
        .is_ok());
        assert!(validate_dataset_rows(
            "score",
            "sts_pair",
            &[json!({"premise":"a", "rubric":rubric, "target_norm":0.5})]
        )
        .is_err());
    }

    #[test]
    fn persisted_capability_authority_rejects_rotation_removal_and_mode_drift() {
        let mut submitted = evidence();
        submitted.operating_point = Some(CapabilityOperatingPoint {
            samples: 4,
            known_samples: 3,
            ood_samples: 1,
            accepted: 3,
            accuracy: 1.0,
            far: 0.0,
            exact_agreement: 1.0,
            mae: 0.0,
            ece: 0.1,
            ood_abstention: 1.0,
            coverage: 1.0,
        });
        sign_capability_evidence(&mut submitted, "dataset-hash", "policy-hash", "old-key").unwrap();
        let mut verified = VerifiedCapabilityEvaluation {
            capability: submitted.capability,
            tenant: submitted.tenant,
            domain: submitted.domain,
            task_profile: submitted.task_profile,
            policy_digest: "policy-hash".into(),
            artifact_sha256: submitted.artifact_sha256,
            dataset_id: submitted.dataset_id,
            dataset_sha256: "dataset-hash".into(),
            split: submitted.split,
            evaluator_id: submitted.evaluator_id,
            evaluator_revision: submitted.evaluator_revision,
            evaluator_kind: "test".into(),
            verified_mode: "signed".into(),
            verified_signature_hex: submitted.signature_hex,
            evidence_digest: String::new(),
            operating_point: submitted.operating_point.unwrap(),
            passed_policy: true,
            policy_failures: vec![],
            evaluated_by: "validator".into(),
            evaluated_at: "test".into(),
        };
        verified.evidence_digest = verified.proof_digest();
        let evaluator = EvaluatorConfig {
            evaluator_id: verified.evaluator_id.clone(),
            revision: verified.evaluator_revision.clone(),
            key: "old-key".into(),
        };
        let restored: VerifiedCapabilityEvaluation =
            serde_json::from_str(&serde_json::to_string(&verified).unwrap()).unwrap();
        assert!(restored
            .verify_current_authority(std::slice::from_ref(&evaluator), EvidenceMode::Either)
            .is_ok());
        assert!(restored
            .verify_current_authority(std::slice::from_ref(&evaluator), EvidenceMode::Signed)
            .is_ok());
        assert!(restored
            .verify_current_authority(std::slice::from_ref(&evaluator), EvidenceMode::Reevaluate)
            .is_err());
        assert!(restored
            .verify_current_authority(&[], EvidenceMode::Either)
            .is_err());
        let rotated = EvaluatorConfig {
            key: "new-key".into(),
            ..evaluator.clone()
        };
        assert!(restored
            .verify_current_authority(&[rotated], EvidenceMode::Either)
            .is_err());
        let revised = EvaluatorConfig {
            revision: "v2".into(),
            ..evaluator.clone()
        };
        assert!(restored
            .verify_current_authority(&[revised], EvidenceMode::Either)
            .is_err());
        let mut forged = restored.clone();
        forged.verified_mode = "reevaluated".into();
        forged.verified_signature_hex.clear();
        assert!(forged
            .verify_current_authority(&[], EvidenceMode::Either)
            .is_err());
        forged.evidence_digest = forged.proof_digest();
        assert!(forged
            .verify_current_authority(&[], EvidenceMode::Either)
            .is_ok());
        assert!(forged
            .verify_current_authority(&[], EvidenceMode::Signed)
            .is_err());
        let mut legacy = restored;
        legacy.verified_mode = "either".into();
        legacy.verified_signature_hex.clear();
        assert!(legacy
            .verify_current_authority(&[evaluator], EvidenceMode::Either)
            .is_err());
    }

    fn evidence() -> SubmittedCapabilityEvidence {
        SubmittedCapabilityEvidence {
            artifact_sha256: "artifact".into(),
            tenant: "tenant".into(),
            domain: "default".into(),
            capability: "choice".into(),
            task_profile: "default".into(),
            dataset_id: "dataset".into(),
            split: "operational_eval".into(),
            evaluator_id: "evaluator".into(),
            evaluator_revision: "v1".into(),
            operating_point: Some(CapabilityOperatingPoint {
                samples: 100,
                known_samples: 80,
                ood_samples: 20,
                accepted: 60,
                accuracy: 0.5,
                far: 0.5,
                exact_agreement: 0.5,
                mae: 0.5,
                ece: 0.5,
                ood_abstention: 0.5,
                coverage: 0.5,
            }),
            rubric: None,
            signature_hex: String::new(),
        }
    }

    #[test]
    fn precision_signature_rejects_single_bit_changes_to_every_metric() {
        let mut signed = evidence();
        sign_capability_evidence(&mut signed, "dataset-hash", "policy-hash", "key").unwrap();
        let roundtrip: SubmittedCapabilityEvidence =
            serde_json::from_str(&serde_json::to_string(&signed).unwrap()).unwrap();
        verify_capability_signature(&roundtrip, "dataset-hash", "policy-hash", "key").unwrap();
        for field in [
            "accuracy",
            "far",
            "exact_agreement",
            "mae",
            "ece",
            "ood_abstention",
            "coverage",
        ] {
            let mut altered = serde_json::to_value(&signed).unwrap();
            altered["operating_point"][field] = json!(0.5_f64.next_up());
            let altered = serde_json::from_value(altered).unwrap();
            assert!(
                verify_capability_signature(&altered, "dataset-hash", "policy-hash", "key")
                    .is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn precision_policy_digest_changes_for_every_threshold() {
        let policy = CapabilityPolicyConfig::default_score();
        let original = policy.digest("score");
        for field in [
            "min_accuracy",
            "max_far",
            "min_exact_agreement",
            "max_mae",
            "max_ece",
            "min_ood_abstention",
        ] {
            let mut altered = serde_json::to_value(&policy).unwrap();
            altered[field] = json!(altered[field].as_f64().unwrap().next_up());
            let altered: CapabilityPolicyConfig = serde_json::from_value(altered).unwrap();
            assert_ne!(original, altered.digest("score"), "{field}");
        }
    }

    #[test]
    fn precision_legacy_signature_cannot_authorize_v2() {
        let mut signed = evidence();
        let bytes = canonical_signature_message(
            &signed,
            "dataset-hash",
            "policy-hash",
            signed.operating_point.as_ref().unwrap(),
        );
        let mut legacy: Value = serde_json::from_slice(&bytes).unwrap();
        legacy["schema"] = json!("alr-capability-evidence-v1");
        for field in [
            "accuracy",
            "far",
            "exact_agreement",
            "mae",
            "ece",
            "ood_abstention",
            "coverage",
        ] {
            legacy["operating_point"][field] = json!("0.500000");
        }
        signed.signature_hex = hex::encode(hmac_sha256(b"key", legacy.to_string().as_bytes()));
        assert!(
            verify_capability_signature(&signed, "dataset-hash", "policy-hash", "key").is_err()
        );
    }

    #[test]
    fn operating_point_rejects_invalid_metrics_and_counts() {
        let valid = evidence().operating_point.unwrap();
        assert!(valid.validate_structure().is_ok());
        for field in [
            "accuracy",
            "far",
            "exact_agreement",
            "mae",
            "ece",
            "ood_abstention",
            "coverage",
        ] {
            for value in [-0.01, 1.01] {
                let mut raw = serde_json::to_value(&valid).unwrap();
                raw[field] = json!(value);
                let invalid: CapabilityOperatingPoint = serde_json::from_value(raw).unwrap();
                assert!(invalid.validate_structure().is_err(), "{field}: {value}");
                assert!(!check_policy_thresholds(
                    "choice",
                    &CapabilityPolicyConfig::default_choice(),
                    &invalid
                )
                .is_empty());
            }
        }
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut invalid = valid.clone();
            invalid.accuracy = value;
            assert!(invalid.validate_structure().is_err());
        }
        for (samples, known, ood, accepted) in [
            (0, 0, 0, 0),
            (100, 79, 20, 60),
            (100, 80, 20, 101),
            (usize::MAX, usize::MAX, 1, 0),
        ] {
            let invalid = CapabilityOperatingPoint {
                samples,
                known_samples: known,
                ood_samples: ood,
                accepted,
                ..valid.clone()
            };
            assert!(invalid.validate_structure().is_err());
        }
    }

    #[test]
    fn signed_inventory_matches_each_capability_and_rejects_missing_partitions() {
        let valid = CapabilityOperatingPoint {
            samples: 2,
            known_samples: 1,
            ood_samples: 1,
            accepted: 1,
            ..evidence().operating_point.unwrap()
        };
        for (capability, rows) in [
            (
                "choice",
                vec![json!({"gold_label":"a"}), json!({"gold_label":null})],
            ),
            (
                "noul",
                vec![
                    json!({"label":"TRUE"}),
                    json!({"label":"CONFLICTING_EVIDENCE"}),
                ],
            ),
            ("score", vec![json!({"ood":false}), json!({"ood":true})]),
        ] {
            assert!(validate_signed_inventory(capability, &valid, &rows).is_ok());
            let inflated = CapabilityOperatingPoint {
                samples: 3,
                known_samples: 2,
                ..valid.clone()
            };
            assert!(validate_signed_inventory(capability, &inflated, &rows).is_err());
            let missing_ood = CapabilityOperatingPoint {
                samples: 1,
                known_samples: 1,
                ood_samples: 0,
                ..valid.clone()
            };
            assert!(validate_signed_inventory(capability, &missing_ood, &rows[..1]).is_err());
            let missing_known = CapabilityOperatingPoint {
                samples: 1,
                known_samples: 0,
                ood_samples: 1,
                ..valid.clone()
            };
            assert!(validate_signed_inventory(capability, &missing_known, &rows[1..]).is_err());
        }
    }

    #[test]
    fn consistent_choice_and_score_reconstruct_integer_observations() {
        let base = CapabilityOperatingPoint {
            samples: 7,
            known_samples: 5,
            ood_samples: 2,
            accepted: 4,
            accuracy: 0.4,
            far: 0.5,
            exact_agreement: 0.4,
            mae: 0.6,
            ece: 0.1,
            ood_abstention: 0.5,
            coverage: 0.6,
        };
        assert!(base.validate_consistency("choice").is_ok());
        let score = CapabilityOperatingPoint {
            accuracy: 2.0 / 3.0,
            exact_agreement: 2.0 / 3.0,
            mae: 0.2,
            ..base.clone()
        };
        assert!(score.validate_consistency("score").is_ok());
        for invalid in [
            CapabilityOperatingPoint {
                accepted: 3,
                ..base.clone()
            },
            CapabilityOperatingPoint {
                coverage: 0.61,
                ..base.clone()
            },
            CapabilityOperatingPoint {
                far: 0.4,
                ood_abstention: 0.6,
                ..base.clone()
            },
            CapabilityOperatingPoint {
                ood_abstention: 0.4,
                ..base.clone()
            },
            CapabilityOperatingPoint {
                accuracy: 0.8,
                exact_agreement: 0.8,
                mae: 0.2,
                ..base.clone()
            },
            CapabilityOperatingPoint {
                mae: 0.1,
                ..base.clone()
            },
        ] {
            assert!(
                invalid.validate_consistency("choice").is_err(),
                "{invalid:?}"
            );
        }
        assert!(CapabilityOperatingPoint {
            accuracy: 0.5,
            exact_agreement: 0.5,
            ..score.clone()
        }
        .validate_consistency("score")
        .is_err());
        let abstained = CapabilityOperatingPoint {
            accepted: 0,
            accuracy: 0.0,
            exact_agreement: 0.0,
            far: 0.0,
            ood_abstention: 1.0,
            coverage: 0.0,
            mae: 1.0,
            ..score
        };
        assert!(abstained.validate_consistency("score").is_ok());
        assert!(CapabilityOperatingPoint {
            mae: 0.0,
            ..abstained
        }
        .validate_consistency("score")
        .is_err());
    }

    #[test]
    fn noul_conflict_and_unknown_have_distinct_acceptance_semantics() {
        let base = CapabilityOperatingPoint {
            samples: 4,
            known_samples: 2,
            ood_samples: 2,
            accepted: 3,
            accuracy: 1.0,
            exact_agreement: 1.0,
            far: 0.0,
            mae: 0.0,
            ece: 0.1,
            ood_abstention: 1.0,
            coverage: 0.75,
        };
        // Two correct known answers, one correct conflict, one correct unknown.
        assert!(base.validate_consistency("noul").is_ok());
        assert!(CapabilityOperatingPoint {
            coverage: 0.5,
            ..base.clone()
        }
        .validate_consistency("noul")
        .is_err());
        assert!(CapabilityOperatingPoint {
            far: 0.5,
            ood_abstention: 0.5,
            ..base.clone()
        }
        .validate_consistency("noul")
        .is_err());
        assert!(CapabilityOperatingPoint {
            accepted: 1,
            coverage: 0.25,
            ..base
        }
        .validate_consistency("noul")
        .is_err());
    }
}
