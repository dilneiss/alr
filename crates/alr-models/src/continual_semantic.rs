//! Persistent, governed CPU-only continual semantic learning (`ALR V9.7`).
//!
//! Turns frozen-backbone non-parametric prototype adaptation into a persistent,
//! bounded-memory, governance-enforced continual learning lifecycle bound to:
//! `(tenant, domain, capability, encoder_digest)`.
//!
//! Safety and governance properties:
//! * Pure-Rust CPU execution only (zero GPU/ONNX/PyTorch dependencies).
//! * Explicit separation between `Train` and held-out `Validation` partitions.
//! * Contradictory labels quarantine the observation instead of corrupting
//!   active prototypes.
//! * Distinct proposer vs validator authority before promotion to `Active`.
//! * Integrity-sealed snapshots (`bank_sha256`) persisted atomically and
//!   reloaded cleanly across restarts, with atomic `rollback` and `revoke`.
//! * Probabilistic decisions never authorize actions (`action_authorized == false`)
//!   and never override negated-command / prompt-injection structural guards.

use crate::intent_representation::{extract_intent_representation, fold_text, IntentPolarity};
use crate::knowledge_artifact::sha256_hex;
use crate::learner::mask_entities_selective;
use crate::learning::{Partition, BACKGROUND_LABEL};
use crate::semantic_compiler::{
    SemanticChoiceOutcome, SemanticCompilerModel, SemanticScoredCandidate, NUM_PAIRWISE_FEATURES,
};
use crate::semantic_v95::decide_v95_choice;
use crate::teacher::SupervisionSource;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

pub const CONTINUAL_SEMANTIC_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinualMechanism {
    /// Zero-shot frozen backbone only (`L0`).
    FrozenZeroShot,
    /// Single normalized centroid per label blended with description vector (`L1`/`L2`).
    CentroidEma,
    /// Multi-prototype angularly diverse memory (`M` sub-prototypes per label) (`L3`).
    MultiPrototype,
    /// Multi-prototype + explicit hard-negative / conflict repulsion + OOD gate (`L4`..`L7`).
    MultiPrototypeHardNeg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContinualAdapterState {
    Candidate,
    Shadow,
    Validated,
    Active,
    RolledBack,
    Revoked,
}

impl ContinualAdapterState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Candidate => "candidate",
            Self::Shadow => "shadow",
            Self::Validated => "validated",
            Self::Active => "active",
            Self::RolledBack => "rolled_back",
            Self::Revoked => "revoked",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_task_profile() -> String {
    "default".to_string()
}

fn default_min_val_samples() -> usize {
    2
}

fn default_min_ood_samples() -> usize {
    1
}

/// Canonical family fingerprint shared across train and validation partition checks
/// so minor formatting, casing, accent, punctuation or numeric edits cannot disguise
/// a training example as independent validation evidence.
pub fn canonical_semantic_family_key(text: &str) -> String {
    let folded = fold_text(text);
    let masked = mask_entities_selective(&folded).to_ascii_lowercase();
    let tokens: Vec<&str> = masked
        .split(|c: char| !c.is_alphanumeric() && c != '<' && c != '>' && c != '_')
        .filter(|s| !s.is_empty())
        .collect();
    let canonical = if tokens.is_empty() {
        folded.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        tokens.join(" ")
    };
    sha256_hex(canonical.as_bytes())
}

/// Deterministic SHA-256 digest of a dynamic candidate set `(label, description)`.
pub fn canonical_candidate_set_digest(candidates: &[(String, String)]) -> String {
    let mut sorted = candidates.to_vec();
    sorted.sort();
    let mut h = Sha256::new();
    h.update((sorted.len() as u64).to_le_bytes());
    for (lbl, desc) in &sorted {
        h.update((lbl.len() as u64).to_le_bytes());
        h.update(lbl.as_bytes());
        h.update((desc.len() as u64).to_le_bytes());
        h.update(desc.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

// Exact description identity is deliberately stricter than fuzzy semantic
// similarity. Canonical collisions are also rejected as ambiguous.
pub fn check_binding_candidates(candidates: &[(String, String)]) -> Result<()> {
    let mut labels = BTreeSet::new();
    let mut descriptions = BTreeSet::new();
    if candidates.len() < 2 {
        bail!("candidate binding requires at least two candidates");
    }
    for (label, description) in candidates {
        let canonical = crate::dynamic_choice::canonical_description(description);
        if label.trim().is_empty()
            || canonical.is_empty()
            || !labels.insert(label.as_str())
            || !descriptions.insert(canonical)
        {
            bail!("empty or ambiguous candidate binding");
        }
    }
    Ok(())
}

/// Fail-closed validation requirements for promoting a continual semantic adapter.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SemanticValidationPolicy {
    #[serde(default = "default_min_val_samples")]
    pub min_validation_samples: usize,
    #[serde(default = "default_min_ood_samples")]
    pub min_ood_samples: usize,
    pub min_accuracy: f64,
    pub max_ood_far: f64,
    #[serde(default = "default_true")]
    pub require_full_runtime_eval: bool,
    #[serde(default = "default_true")]
    pub forbid_replay: bool,
    #[serde(default = "default_true")]
    pub enforce_train_val_disjoint_families: bool,
}

impl Default for SemanticValidationPolicy {
    fn default() -> Self {
        Self {
            min_validation_samples: default_min_val_samples(),
            min_ood_samples: default_min_ood_samples(),
            min_accuracy: 0.50,
            max_ood_far: 0.20,
            require_full_runtime_eval: true,
            forbid_replay: true,
            enforce_train_val_disjoint_families: true,
        }
    }
}

impl SemanticValidationPolicy {
    /// Reject zero-sample, non-finite or out-of-range thresholds before evaluation.
    pub fn validate(&self) -> Result<()> {
        if self.min_validation_samples == 0 {
            bail!("validation policy requires `min_validation_samples >= 1`");
        }
        if self.min_ood_samples == 0 {
            bail!("validation policy requires `min_ood_samples >= 1`");
        }
        if !self.min_accuracy.is_finite() || !(0.0..=1.0).contains(&self.min_accuracy) {
            bail!(
                "invalid validation policy `min_accuracy`: {} (must be finite in 0.0..=1.0)",
                self.min_accuracy
            );
        }
        if !self.max_ood_far.is_finite() || !(0.0..=1.0).contains(&self.max_ood_far) {
            bail!(
                "invalid validation policy `max_ood_far`: {} (must be finite in 0.0..=1.0)",
                self.max_ood_far
            );
        }
        Ok(())
    }

    pub fn policy_digest(&self, capability: &str, domain: &str, task_profile: &str) -> String {
        let canonical = serde_json::json!({
            "schema": 2,
            "capability": capability,
            "domain": domain,
            "task_profile": task_profile,
            "min_validation_samples": self.min_validation_samples,
            "min_ood_samples": self.min_ood_samples,
            "min_accuracy": format!("{:.6}", self.min_accuracy),
            "max_ood_far": format!("{:.6}", self.max_ood_far),
            "require_full_runtime_eval": self.require_full_runtime_eval,
            "forbid_replay": self.forbid_replay,
            "enforce_train_val_disjoint_families": self.enforce_train_val_disjoint_families,
        });
        sha256_hex(canonical.to_string().as_bytes())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticAdapterConfig {
    pub mechanism: ContinualMechanism,
    pub max_labels: usize,
    pub max_prototypes_per_label: usize,
    pub max_neg_prototypes_per_label: usize,
    pub max_memory_bytes: usize,
    pub max_observations: usize,
    pub diversity_cos_threshold: f32,
    pub reliability_prior_k: f64,
    pub proto_logit_weight: f64,
    pub hard_neg_penalty: f64,
    pub proto_accept_floor: f64,
    pub min_margin_floor: f64,
    pub validation_every: u64,
    #[serde(default)]
    pub validation_policy: SemanticValidationPolicy,
}

impl Default for SemanticAdapterConfig {
    fn default() -> Self {
        Self {
            mechanism: ContinualMechanism::MultiPrototypeHardNeg,
            max_labels: 512,
            max_prototypes_per_label: 4,
            max_neg_prototypes_per_label: 4,
            max_memory_bytes: 4 * 1024 * 1024,
            max_observations: 10_000,
            diversity_cos_threshold: 0.88,
            reliability_prior_k: 2.0,
            proto_logit_weight: 3.4,
            hard_neg_penalty: 1.65,
            proto_accept_floor: 0.58,
            min_margin_floor: 0.055,
            validation_every: 5,
            validation_policy: SemanticValidationPolicy::default(),
        }
    }
}

impl SemanticAdapterConfig {
    /// Bind every configurable operand of score_with_bank_core, plus the
    /// explicitly versioned implementation contract. Training budgets are
    /// not scoring operands and do not invalidate qualified inference.
    pub fn scoring_digest(&self) -> Result<String> {
        let values = [
            self.reliability_prior_k,
            self.proto_logit_weight,
            self.hard_neg_penalty,
            self.proto_accept_floor,
            self.min_margin_floor,
        ];
        if values.iter().any(|x| !x.is_finite() || *x < 0.0)
            || self.reliability_prior_k == 0.0
            || self.proto_accept_floor > 1.0
            || self.min_margin_floor > 1.0
        {
            bail!("invalid continual scoring configuration");
        }
        let mut h = Sha256::new();
        h.update(b"ALR-continual-scoring-v1\0");
        for value in values {
            h.update(value.to_bits().to_le_bytes());
        }
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// Held-out external validation item sourced from an independently approved dataset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationSampleInput {
    pub text: String,
    pub label: String,
    #[serde(default)]
    pub is_ood: bool,
}

/// Precomputed full-runtime replay probe allowing privacy-mode evaluation without retaining
/// raw PII text while proving exact equivalence to `score_with_bank`.
#[derive(Debug, Clone)]
pub struct TrustedRuntimeReplayProbe {
    encoder_digest: String,
    candidate_set_sha256: String,
    text_sha256: String,
    family_sha256: String,
    intent_polarity: IntentPolarity,
    base_outcome: SemanticChoiceOutcome,
    query_vec: Vec<f32>,
    candidate_desc_vecs: BTreeMap<String, Vec<f32>>,
    label: Option<String>,
    is_ood: bool,
}

impl TrustedRuntimeReplayProbe {
    fn verify_inventory(&self, candidates: &[(String, String)]) -> Result<()> {
        check_binding_candidates(candidates)?;
        let labels: BTreeSet<&str> = candidates.iter().map(|(label, _)| label.as_str()).collect();
        let valid_vec = |v: &[f32]| {
            !v.is_empty() && v.len() == self.query_vec.len() && v.iter().all(|x| x.is_finite())
        };
        if self.candidate_set_sha256 != canonical_candidate_set_digest(candidates)
            || self.candidate_desc_vecs.len() != labels.len()
            || !valid_vec(&self.query_vec)
            || self
                .candidate_desc_vecs
                .iter()
                .any(|(label, v)| !labels.contains(label.as_str()) || !valid_vec(v))
            || (!self.is_ood && !self.label.as_deref().is_some_and(|l| labels.contains(l)))
            || self
                .base_outcome
                .choice
                .as_deref()
                .is_some_and(|l| !labels.contains(l))
            || self
                .base_outcome
                .ranking
                .iter()
                .any(|r| !labels.contains(r.label.as_str()))
        {
            bail!("runtime replay probe inventory mismatch");
        }
        Ok(())
    }
}

/// Capture a deterministic `TrustedRuntimeReplayProbe` executing the exact full runtime
/// preprocessing path for `(model, query, candidates)`.
pub fn capture_runtime_replay_probe(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
    label: Option<&str>,
    is_ood: bool,
) -> TrustedRuntimeReplayProbe {
    let norm = query.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut ordered = candidates.to_vec();
    ordered.sort();
    let candidates = ordered.as_slice();
    let base_outcome = if model.spec.v95.is_some() {
        decide_v95_choice(model, query, candidates)
    } else {
        model.decide(query, candidates)
    };
    let intent_polarity = extract_intent_representation(query).polarity;
    let query_vec = encode_query_vec_cpu(model, query);
    let mut candidate_desc_vecs = BTreeMap::new();
    for (lbl, desc) in candidates {
        candidate_desc_vecs.insert(lbl.clone(), encode_query_vec_cpu(model, desc));
    }
    TrustedRuntimeReplayProbe {
        encoder_digest: encoder_digest_of(model),
        candidate_set_sha256: canonical_candidate_set_digest(candidates),
        text_sha256: sha256_hex(norm.to_ascii_lowercase().as_bytes()),
        family_sha256: canonical_semantic_family_key(&norm),
        intent_polarity,
        base_outcome,
        query_vec,
        candidate_desc_vecs,
        label: label.map(str::to_string),
        is_ood,
    }
}

/// Input record parameters for `ContinualSemanticStore::ingest_observation`.
#[derive(Debug, Clone, Copy)]
pub struct SemanticObservationInput<'a> {
    pub domain: &'a str,
    pub text: &'a str,
    pub label: Option<&'a str>,
    pub wrong_label: Option<&'a str>,
    pub source: SupervisionSource,
    pub actor: &'a str,
    pub explicit_partition: Option<Partition>,
    pub persist_preview: bool,
}

/// Validation parameters for `ContinualSemanticStore::validate_candidate`.
#[derive(Debug, Clone)]
pub struct SemanticValidationRequest<'a> {
    pub domain: &'a str,
    pub adapter_id: &'a str,
    pub validator: &'a str,
    pub task_profile: &'a str,
    pub dataset_id: &'a str,
    pub dataset_sha256: &'a str,
    pub split: &'a str,
    pub evaluator_id: &'a str,
    pub evaluator_revision: &'a str,
    pub candidate_descs: &'a [(String, String)],
    pub external_val_rows: &'a [ValidationSampleInput],
    pub heldout_ood: &'a [String],
    pub replay_probes: &'a [TrustedRuntimeReplayProbe],
    pub requested_min_accuracy: Option<f64>,
    pub requested_max_ood_far: Option<f64>,
    pub policy_override: Option<SemanticValidationPolicy>,
    pub external_policy_digest: Option<&'a str>,
}

impl<'a> SemanticValidationRequest<'a> {
    /// Construct a validation request bound to a specific held-out dataset/policy identity.
    #[allow(clippy::too_many_arguments)]
    pub fn bound(
        domain: &'a str,
        adapter_id: &'a str,
        validator: &'a str,
        task_profile: &'a str,
        dataset_id: &'a str,
        dataset_sha256: &'a str,
        split: &'a str,
        evaluator_id: &'a str,
        evaluator_revision: &'a str,
        candidate_descs: &'a [(String, String)],
    ) -> Self {
        Self {
            domain,
            adapter_id,
            validator,
            task_profile,
            dataset_id,
            dataset_sha256,
            split,
            evaluator_id,
            evaluator_revision,
            candidate_descs,
            external_val_rows: &[],
            heldout_ood: &[],
            replay_probes: &[],
            requested_min_accuracy: None,
            requested_max_ood_far: None,
            policy_override: None,
            external_policy_digest: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticObservationRecord {
    pub obs_id: String,
    pub domain: String,
    pub encoder_digest: String,
    pub text_sha256: String,
    #[serde(default)]
    pub family_sha256: String,
    /// Masked/optional raw text when retention permits; `Train` compilation works from `vec`
    /// even when text retention is off, while `Validation` requires full runtime equivalence.
    pub text_preview: Option<String>,
    pub label: Option<String>,
    pub wrong_label: Option<String>,
    pub source: SupervisionSource,
    pub actor: String,
    pub partition: Partition,
    pub quarantined: bool,
    pub quarantine_reason: Option<String>,
    pub contradictions: Vec<String>,
    pub vec: Vec<f32>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticLabelMemory {
    pub label: String,
    pub support_count: usize,
    pub neg_count: usize,
    pub centroid: Vec<f32>,
    pub sub_prototypes: Vec<Vec<f32>>,
    pub hard_negatives: Vec<Vec<f32>>,
    #[serde(default)]
    pub intra_p15_cos: f32,
    #[serde(default)]
    pub intra_mean_cos: f32,
}

impl SemanticLabelMemory {
    pub fn estimated_bytes(&self) -> usize {
        self.label.len()
            + (self.centroid.len()
                + self.sub_prototypes.iter().map(Vec::len).sum::<usize>()
                + self.hard_negatives.iter().map(Vec::len).sum::<usize>())
                * std::mem::size_of::<f32>()
            + 64
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdapterValidationEvidence {
    #[serde(default)]
    pub adapter_id: String,
    #[serde(default)]
    pub adapter_content_digest: String,
    #[serde(default)]
    pub tenant: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default)]
    pub capability: String,
    #[serde(default = "default_task_profile")]
    pub task_profile: String,
    #[serde(default)]
    pub encoder_digest: String,
    #[serde(default)]
    pub dataset_id: String,
    #[serde(default)]
    pub dataset_sha256: String,
    #[serde(default)]
    pub split: String,
    #[serde(default)]
    pub candidate_set_sha256: String,
    /// Exact validated label/description inventory. Legacy evidence lacks this
    /// preimage and cannot authorize identifier-independent adapter scoring.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_candidates: Option<Vec<(String, String)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scoring_digest: Option<String>,
    #[serde(default)]
    pub policy_digest: String,
    /// Explicit effective thresholds for reconstructing the existing policy
    /// digest. Older evidence may omit this and must match the base policy.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effective_policy: Option<SemanticValidationPolicy>,
    pub validator: String,
    #[serde(default)]
    pub evaluator_id: String,
    #[serde(default)]
    pub evaluator_revision: String,
    #[serde(default)]
    pub evaluation_mode: String,
    pub evaluated_at: String,
    #[serde(default)]
    pub applicable_generation: u64,
    #[serde(default)]
    pub min_validation_samples_required: usize,
    #[serde(default)]
    pub min_ood_samples_required: usize,
    pub samples: usize,
    #[serde(default)]
    pub ood_samples: usize,
    #[serde(default)]
    pub vector_only_skipped: usize,
    pub accuracy: f64,
    pub coverage: f64,
    pub selective_accuracy: f64,
    pub ood_far: f64,
    pub passed: bool,
    #[serde(default)]
    pub qualification_status: String,
    #[serde(default)]
    pub rejection_reasons: Vec<String>,
    pub evidence_digest: String,
}

impl AdapterValidationEvidence {
    pub fn compute_evidence_digest(&self) -> String {
        let mut canonical = serde_json::json!({
            "schema": 2,
            "adapter_id": self.adapter_id,
            "adapter_content_digest": self.adapter_content_digest,
            "tenant": self.tenant,
            "domain": self.domain,
            "capability": self.capability,
            "task_profile": self.task_profile,
            "encoder_digest": self.encoder_digest,
            "dataset_id": self.dataset_id,
            "dataset_sha256": self.dataset_sha256,
            "split": self.split,
            "candidate_set_sha256": self.candidate_set_sha256,
            "policy_digest": self.policy_digest,
            "validator": self.validator,
            "evaluator_id": self.evaluator_id,
            "evaluator_revision": self.evaluator_revision,
            "evaluation_mode": self.evaluation_mode,
            "applicable_generation": self.applicable_generation,
            "min_validation_samples_required": self.min_validation_samples_required,
            "min_ood_samples_required": self.min_ood_samples_required,
            "samples": self.samples,
            "ood_samples": self.ood_samples,
            "vector_only_skipped": self.vector_only_skipped,
            "accuracy": format!("{:.9}", self.accuracy),
            "coverage": format!("{:.9}", self.coverage),
            "selective_accuracy": format!("{:.9}", self.selective_accuracy),
            "ood_far": format!("{:.9}", self.ood_far),
            "passed": self.passed,
            "qualification_status": self.qualification_status,
            "rejection_reasons": self.rejection_reasons,
        });
        if self.bound_candidates.is_some() {
            canonical["candidate_binding"] = serde_json::json!("exact-description-v1");
        }
        if let Some(digest) = &self.scoring_digest {
            canonical["scoring_digest"] = serde_json::json!(digest);
        }
        sha256_hex(canonical.to_string().as_bytes())
    }

    pub fn verify_candidate_binding(&self) -> Result<()> {
        if let Some(candidates) = &self.bound_candidates {
            check_binding_candidates(candidates)?;
            if !candidates.windows(2).all(|p| p[0] < p[1]) {
                bail!("noncanonical candidate binding order");
            }
            if canonical_candidate_set_digest(candidates) != self.candidate_set_sha256 {
                bail!("validated candidate binding digest mismatch");
            }
            if self.compute_evidence_digest() != self.evidence_digest {
                bail!("validated candidate binding evidence mismatch");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticAdapterBank {
    #[serde(default = "legacy_bank_digest_version")]
    pub digest_version: u8,
    pub adapter_id: String,
    pub tenant: String,
    pub domain: String,
    pub capability: String,
    #[serde(default = "default_task_profile")]
    pub task_profile: String,
    pub encoder_digest: String,
    pub mechanism: ContinualMechanism,
    pub generation: u64,
    pub proposer: String,
    pub state: ContinualAdapterState,
    pub created_at: String,
    pub updated_at: String,
    pub train_samples: usize,
    pub hard_neg_samples: usize,
    #[serde(default)]
    pub adapter_content_digest: String,
    pub validation_evidence: Option<AdapterValidationEvidence>,
    pub entries: BTreeMap<String, SemanticLabelMemory>,
    pub ood_negatives: Vec<Vec<f32>>,
    pub bank_sha256: String,
}

fn legacy_bank_digest_version() -> u8 {
    1
}

const EXACT_BANK_DIGEST_VERSION: u8 = 2;

impl SemanticAdapterBank {
    pub fn has_exact_digest(&self) -> bool {
        self.digest_version == EXACT_BANK_DIGEST_VERSION
    }

    fn check_exact_numeric_content(&self) -> Result<()> {
        let mut dimension = None;
        for (label, mem) in &self.entries {
            if label.is_empty()
                || label != &mem.label
                || mem.support_count == 0
                || mem.neg_count != mem.hard_negatives.len()
                || !mem.intra_p15_cos.is_finite()
                || !mem.intra_mean_cos.is_finite()
            {
                bail!("invalid adapter label memory");
            }
            for v in std::iter::once(&mem.centroid)
                .chain(&mem.sub_prototypes)
                .chain(&mem.hard_negatives)
            {
                let dim = *dimension.get_or_insert(v.len());
                if dim == 0 || v.len() != dim || v.iter().any(|x| !x.is_finite()) {
                    bail!("invalid adapter vector");
                }
            }
        }
        for v in &self.ood_negatives {
            let dim = *dimension.get_or_insert(v.len());
            if dim == 0 || v.len() != dim || v.iter().any(|x| !x.is_finite()) {
                bail!("invalid adapter OOD vector");
            }
        }
        Ok(())
    }

    /// Digest binding the adapter's content and identity prior to validation/promotion.
    pub fn compute_content_digest(&self) -> Result<String> {
        let mut h = Sha256::new();
        let push_str = |h: &mut Sha256, s: &str| {
            h.update((s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        };
        if !matches!(self.digest_version, 1 | EXACT_BANK_DIGEST_VERSION) {
            bail!("unsupported continual adapter digest version");
        }
        let exact = self.has_exact_digest();
        if exact {
            self.check_exact_numeric_content()?;
            h.update(b"ALR-continual-bank-content-v2\0");
        }
        let push_f32_q = |h: &mut Sha256, x: f32| {
            if exact {
                h.update(x.to_bits().to_le_bytes());
            } else {
                let q = (f64::from(x) * 1_000_000.0).round() as i64;
                h.update(q.to_le_bytes());
            }
        };

        push_str(&mut h, &self.adapter_id);
        push_str(&mut h, &self.tenant);
        push_str(&mut h, &self.domain);
        push_str(&mut h, &self.capability);
        push_str(&mut h, &self.task_profile);
        push_str(&mut h, &self.encoder_digest);
        let mech_bytes = serde_json::to_vec(&self.mechanism)?;
        h.update((mech_bytes.len() as u64).to_le_bytes());
        h.update(&mech_bytes);
        push_str(&mut h, &self.proposer);
        h.update((self.train_samples as u64).to_le_bytes());
        h.update((self.hard_neg_samples as u64).to_le_bytes());
        h.update((self.entries.len() as u64).to_le_bytes());
        for (lbl, mem) in &self.entries {
            push_str(&mut h, lbl);
            push_str(&mut h, &mem.label);
            h.update((mem.support_count as u64).to_le_bytes());
            h.update((mem.neg_count as u64).to_le_bytes());
            if exact {
                push_f32_q(&mut h, mem.intra_p15_cos);
                push_f32_q(&mut h, mem.intra_mean_cos);
            }
            h.update((mem.centroid.len() as u64).to_le_bytes());
            for &x in &mem.centroid {
                push_f32_q(&mut h, x);
            }
            h.update((mem.sub_prototypes.len() as u64).to_le_bytes());
            for p in &mem.sub_prototypes {
                h.update((p.len() as u64).to_le_bytes());
                for &x in p {
                    push_f32_q(&mut h, x);
                }
            }
            h.update((mem.hard_negatives.len() as u64).to_le_bytes());
            for n in &mem.hard_negatives {
                h.update((n.len() as u64).to_le_bytes());
                for &x in n {
                    push_f32_q(&mut h, x);
                }
            }
        }
        h.update((self.ood_negatives.len() as u64).to_le_bytes());
        for v in &self.ood_negatives {
            h.update((v.len() as u64).to_le_bytes());
            for &x in v {
                push_f32_q(&mut h, x);
            }
        }
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn compute_digest(&self) -> Result<String> {
        let content_dig = self.compute_content_digest()?;
        self.compute_digest_from_content(&content_dig)
    }

    // Private: callers must supply the digest computed from this exact bank.
    fn compute_digest_from_content(&self, content_dig: &str) -> Result<String> {
        let mut h = Sha256::new();
        let push_str = |h: &mut Sha256, s: &str| {
            h.update((s.len() as u64).to_le_bytes());
            h.update(s.as_bytes());
        };
        let exact = self.has_exact_digest();
        if exact {
            h.update(b"ALR-continual-bank-state-v2\0");
        }
        let push_f64_q = |h: &mut Sha256, x: f64| {
            if exact {
                h.update(x.to_bits().to_le_bytes());
            } else {
                let q = (x * 1_000_000_000.0).round() as i64;
                h.update(q.to_le_bytes());
            }
        };

        push_str(&mut h, content_dig);
        push_str(&mut h, &self.adapter_content_digest);
        h.update(self.generation.to_le_bytes());
        push_str(&mut h, self.state.as_str());
        push_str(&mut h, &self.created_at);
        push_str(&mut h, &self.updated_at);
        match &self.validation_evidence {
            None => h.update([0u8]),
            Some(ev) => {
                if exact {
                    if [ev.accuracy, ev.coverage, ev.selective_accuracy, ev.ood_far]
                        .iter()
                        .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
                    {
                        bail!("invalid adapter evidence metrics");
                    }
                    if let Some(policy) = &ev.effective_policy {
                        policy.validate()?;
                    }
                    let policy = serde_json::to_vec(&ev.effective_policy)?;
                    h.update((policy.len() as u64).to_le_bytes());
                    h.update(policy);
                }
                h.update([1u8]);
                push_str(&mut h, &ev.adapter_id);
                push_str(&mut h, &ev.adapter_content_digest);
                push_str(&mut h, &ev.tenant);
                push_str(&mut h, &ev.domain);
                push_str(&mut h, &ev.capability);
                push_str(&mut h, &ev.task_profile);
                push_str(&mut h, &ev.encoder_digest);
                push_str(&mut h, &ev.dataset_id);
                push_str(&mut h, &ev.dataset_sha256);
                push_str(&mut h, &ev.split);
                push_str(&mut h, &ev.candidate_set_sha256);
                push_str(&mut h, &ev.policy_digest);
                push_str(&mut h, &ev.validator);
                push_str(&mut h, &ev.evaluator_id);
                push_str(&mut h, &ev.evaluator_revision);
                push_str(&mut h, &ev.evaluation_mode);
                push_str(&mut h, &ev.evaluated_at);
                h.update(ev.applicable_generation.to_le_bytes());
                h.update((ev.min_validation_samples_required as u64).to_le_bytes());
                h.update((ev.min_ood_samples_required as u64).to_le_bytes());
                h.update((ev.samples as u64).to_le_bytes());
                h.update((ev.ood_samples as u64).to_le_bytes());
                h.update((ev.vector_only_skipped as u64).to_le_bytes());
                push_f64_q(&mut h, ev.accuracy);
                push_f64_q(&mut h, ev.coverage);
                push_f64_q(&mut h, ev.selective_accuracy);
                push_f64_q(&mut h, ev.ood_far);
                h.update([u8::from(ev.passed)]);
                push_str(&mut h, &ev.qualification_status);
                h.update((ev.rejection_reasons.len() as u64).to_le_bytes());
                for r in &ev.rejection_reasons {
                    push_str(&mut h, r);
                }
                push_str(&mut h, &ev.evidence_digest);
                if ev.bound_candidates.is_some() {
                    push_str(&mut h, "exact-description-v1");
                }
            }
        }
        Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
    }

    pub fn seal(&mut self) -> Result<()> {
        let content = self.compute_content_digest()?;
        self.adapter_content_digest = content;
        self.bank_sha256 = self.compute_digest_from_content(&self.adapter_content_digest)?;
        Ok(())
    }

    pub fn verify_integrity(&self) -> Result<()> {
        if let Some(ev) = &self.validation_evidence {
            ev.verify_candidate_binding()?;
        }
        let actual_content = self.compute_content_digest()?;
        if (self.has_exact_digest() || !self.adapter_content_digest.is_empty())
            && actual_content != self.adapter_content_digest
        {
            bail!(
                "continual semantic adapter content digest mismatch (expected {}, got {actual_content})",
                self.adapter_content_digest
            );
        }
        let actual = self.compute_digest_from_content(&actual_content)?;
        if actual != self.bank_sha256 {
            bail!(
                "continual semantic adapter integrity mismatch (expected {}, got {actual})",
                self.bank_sha256
            );
        }
        Ok(())
    }

    pub fn estimated_bytes(&self) -> usize {
        self.entries
            .values()
            .map(SemanticLabelMemory::estimated_bytes)
            .sum::<usize>()
            + self.ood_negatives.iter().map(Vec::len).sum::<usize>() * 4
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContinualAuditEntry {
    pub at: String,
    pub action: String,
    pub actor: String,
    pub domain: String,
    pub subject: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedContinualState {
    version: u32,
    tenant: String,
    generation: u64,
    sequence: u64,
    observations: Vec<SemanticObservationRecord>,
    /// Candidate/validated adapters staged before promotion (`domain -> Vec<Bank>`).
    candidates: BTreeMap<String, Vec<SemanticAdapterBank>>,
    /// Active promoted adapter per domain (`domain -> Bank`).
    active: BTreeMap<String, SemanticAdapterBank>,
    /// Prior active adapter per domain for atomic rollback (`domain -> Bank`).
    previous_active: BTreeMap<String, SemanticAdapterBank>,
    /// Revoked bank SHA-256 digests (`bank_sha256` -> reason).
    revoked_digests: BTreeMap<String, String>,
    /// Revoked adapter identifiers (`adapter_id` -> reason).
    #[serde(default)]
    revoked_adapter_ids: BTreeMap<String, String>,
    /// Consumed validation evidence digests preventing replay across candidates (`evidence_digest` -> `adapter_id`).
    #[serde(default)]
    used_evidence_digests: BTreeMap<String, String>,
    ledger: Vec<ContinualAuditEntry>,
}

impl PersistedContinualState {
    fn empty(tenant: &str) -> Self {
        Self {
            version: CONTINUAL_SEMANTIC_VERSION,
            tenant: tenant.to_string(),
            generation: 0,
            sequence: 0,
            observations: Vec::new(),
            candidates: BTreeMap::new(),
            active: BTreeMap::new(),
            previous_active: BTreeMap::new(),
            revoked_digests: BTreeMap::new(),
            revoked_adapter_ids: BTreeMap::new(),
            used_evidence_digests: BTreeMap::new(),
            ledger: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TeacherCallLedger {
    /// Actual synchronous external/LLM teacher invocations executed during live operation or training.
    pub actual_teacher_calls: u64,
    /// Total labeled observations ingested into continual store (may include human/cached labels).
    pub supervised_observations: u64,
    /// Holdout/runtime queries that required escalation (`abstained || confidence < threshold`).
    pub escalation_demand: u64,
    /// Queries resolved locally above confidence floor.
    pub local_resolved: u64,
    /// Queries resolved with abstention locally.
    pub local_abstained: u64,
}

impl TeacherCallLedger {
    pub fn record_executed_teacher_call(&mut self) {
        self.actual_teacher_calls += 1;
    }

    pub fn record_supervised_observation(&mut self) {
        self.supervised_observations += 1;
    }

    pub fn record_outcome(&mut self, out: &ContinualDecisionOutcome, conf_floor: f64) {
        if out.abstained {
            self.local_abstained += 1;
            self.escalation_demand += 1;
        } else if out.confidence < conf_floor {
            self.escalation_demand += 1;
        } else {
            self.local_resolved += 1;
        }
    }

    pub fn total_evaluated(&self) -> u64 {
        self.local_resolved + self.escalation_demand
    }

    pub fn escalation_demand_rate(&self) -> f64 {
        let tot = self.total_evaluated();
        if tot == 0 {
            0.0
        } else {
            self.escalation_demand as f64 / tot as f64
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ContinualDecisionOutcome {
    pub choice: Option<String>,
    pub abstained: bool,
    pub reason: String,
    pub confidence: f64,
    pub margin: f64,
    pub missing_candidate: bool,
    pub ambiguous: bool,
    pub adapted: bool,
    pub adapter_id: Option<String>,
    pub adapter_generation: u64,
    pub base_choice: Option<String>,
    pub base_abstained: bool,
    pub matched_proto_cos: f64,
    pub hard_neg_penalty_applied: f64,
    pub ranking: Vec<SemanticScoredCandidate>,
    pub action_authorized: bool,
}

fn now_iso8601() -> String {
    crate::knowledge_artifact::now_iso8601()
}

fn cosine_f32(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot = crate::semantic_v95::dot_f32(a, b);
    let na = crate::semantic_v95::dot_f32(a, a);
    let nb = crate::semantic_v95::dot_f32(b, b);
    let d = (na.sqrt() * nb.sqrt()).max(1e-8);
    (dot / d).clamp(-1.0, 1.0)
}

fn l2_normalize_vec(v: &mut [f32]) {
    let n = v.iter().map(|&x| x * x).sum::<f32>().sqrt();
    if n > 1e-8 {
        for x in v.iter_mut() {
            *x /= n;
        }
    }
}

pub fn encoder_digest_of(model: &SemanticCompilerModel) -> String {
    let mut h = Sha256::new();
    h.update(b"ALR-continual-encoder-v2\0");
    h.update(model.content_identity());
    h.update([
        match model.spec.v95.as_ref().map(|v| v.runtime_memory_mode()) {
            None => 0,
            Some(crate::semantic_v95::SemanticRuntimeMemoryMode::F32Dequantized) => 1,
            Some(crate::semantic_v95::SemanticRuntimeMemoryMode::Int8Compact) => 2,
        },
    ]);
    // Encode all bytes in one allocation, preserving the v2 lowercase digest.
    hex::encode(h.finalize())
}

pub fn encode_query_vec_cpu(model: &SemanticCompilerModel, text: &str) -> Vec<f32> {
    if model.spec.v95.is_some() {
        let (raw, cent) = encode_candidate_centered_vec(model, text);
        cent.unwrap_or(raw)
    } else {
        model.encode_pooled_query(text)
    }
}

fn encode_candidate_centered_vec(
    model: &SemanticCompilerModel,
    text: &str,
) -> (Vec<f32>, Option<Vec<f32>>) {
    if let Some(v95) = &model.spec.v95 {
        let enc = v95.encode_text_cached(model, text);
        let raw = enc.sent_vec.to_vec();
        let cent = v95.v96.as_ref().map(|g| {
            let mut d: Vec<f32> = raw
                .iter()
                .zip(g.sent_mean.iter())
                .map(|(&x, &m)| x - m)
                .collect();
            l2_normalize_vec(&mut d);
            d
        });
        (raw, cent)
    } else {
        (model.encode_pooled_candidate(text), None)
    }
}

pub struct ContinualSemanticStore {
    root: PathBuf,
    tenant: String,
    config: SemanticAdapterConfig,
    state: parking_lot::RwLock<PersistedContinualState>,
    access: parking_lot::Mutex<()>,
    uncertain_commit: AtomicBool,
}

impl ContinualSemanticStore {
    pub fn open(
        root: impl AsRef<Path>,
        tenant: &str,
        config: SemanticAdapterConfig,
    ) -> Result<Self> {
        let tenant = tenant.trim();
        config.scoring_digest()?;
        if tenant.is_empty() {
            bail!("tenant must not be empty");
        }
        let dir = root.as_ref().join("semantic_continual").join(tenant);
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("state.json");
        let mut state: PersistedContinualState = if path.try_exists()? {
            let raw = crate::knowledge_artifact::read_artifact_bounded(&path, 64 * 1024 * 1024)?;
            let parsed: PersistedContinualState = serde_json::from_slice(&raw)?;
            if parsed.version != CONTINUAL_SEMANTIC_VERSION {
                bail!(
                    "unsupported continual semantic store version {}",
                    parsed.version
                );
            }
            if parsed.tenant != tenant {
                bail!("tenant mismatch in persisted continual store");
            }
            for (domain, bank) in parsed.active.iter().chain(parsed.previous_active.iter()) {
                bank.verify_integrity()?;
                if bank.tenant != tenant
                    || bank.domain != *domain
                    || bank.generation > parsed.generation
                {
                    bail!("tenant mismatch in persisted semantic adapter");
                }
            }
            let mut candidate_ids = BTreeSet::new();
            for (domain, banks) in &parsed.candidates {
                for bank in banks {
                    bank.verify_integrity()?;
                    if bank.tenant != tenant
                        || bank.domain != *domain
                        || !candidate_ids.insert(bank.adapter_id.as_str())
                        || bank.generation > parsed.generation.saturating_add(1)
                    {
                        bail!("invalid or duplicate persisted continual candidate");
                    }
                    if let Some(ev) = &bank.validation_evidence {
                        if ev.compute_evidence_digest() != ev.evidence_digest
                            || ev.adapter_id != bank.adapter_id
                            || ev.tenant != bank.tenant
                            || ev.domain != bank.domain
                            || ev.adapter_content_digest != bank.adapter_content_digest
                            || ev.task_profile != bank.task_profile
                            || ev.encoder_digest != bank.encoder_digest
                            || ev.capability != bank.capability
                        {
                            bail!("persisted continual candidate evidence binding mismatch");
                        }
                    } else if bank.state == ContinualAdapterState::Validated
                        || bank.state == ContinualAdapterState::Active
                    {
                        bail!("persisted qualified candidate lacks evidence");
                    }
                }
            }
            parsed
        } else {
            PersistedContinualState::empty(tenant)
        };
        let mut observation_ids = BTreeSet::new();
        for obs in &mut state.observations {
            if obs.obs_id.is_empty()
                || obs.domain.trim().is_empty()
                || !observation_ids.insert(obs.obs_id.clone())
                || obs.vec.is_empty()
                || obs.vec.iter().any(|v| !v.is_finite())
            {
                bail!("invalid or duplicate persisted continual observation");
            }
            if let Some(preview) = &obs.text_preview {
                if sha256_hex(preview.to_ascii_lowercase().as_bytes()) != obs.text_sha256 {
                    bail!("persisted observation preview digest mismatch");
                }
            }
            if obs.family_sha256.is_empty() {
                obs.family_sha256 = obs
                    .text_preview
                    .as_deref()
                    .map(canonical_semantic_family_key)
                    .unwrap_or_else(|| obs.text_sha256.clone());
            }
        }
        // IDs consumed by prior validations/tombstones also reserve their
        // sequence, even if the candidate itself is no longer retained.
        for id in state
            .candidates
            .values()
            .flatten()
            .chain(state.active.values())
            .chain(state.previous_active.values())
            .map(|b| &b.adapter_id)
            .chain(state.revoked_adapter_ids.keys())
            .chain(state.used_evidence_digests.values())
        {
            if let Some(seq) = id
                .rsplit_once("-s")
                .and_then(|(_, n)| n.parse::<u64>().ok())
            {
                state.sequence = state.sequence.max(seq);
            }
        }
        Ok(Self {
            root: dir,
            tenant: tenant.to_string(),
            config,
            state: parking_lot::RwLock::new(state),
            access: parking_lot::Mutex::new(()),
            uncertain_commit: AtomicBool::new(false),
        })
    }

    pub fn config(&self) -> &SemanticAdapterConfig {
        &self.config
    }

    pub fn verify_scoring_binding(&self, bank: &SemanticAdapterBank) -> Result<()> {
        let expected = self.config.scoring_digest()?;
        if bank
            .validation_evidence
            .as_ref()
            .and_then(|ev| ev.scoring_digest.as_deref())
            != Some(expected.as_str())
        {
            bail!("continual scoring configuration differs from validation or is unbound; rebuild and validate");
        }
        Ok(())
    }

    fn persist(&self) -> Result<()> {
        let snap = self.state.read().clone();
        let bytes = serde_json::to_vec(&snap)?;
        if bytes.len() > 64 * 1024 * 1024 {
            bail!("continual state exceeds byte ceiling");
        }
        crate::durable::write_atomic(&self.root.join("state.json"), &bytes)?;
        Ok(())
    }

    fn append_audit(&self, action: &str, actor: &str, domain: &str, subject: &str, detail: &str) {
        let entry = ContinualAuditEntry {
            at: now_iso8601(),
            action: action.to_string(),
            actor: actor.to_string(),
            domain: domain.to_string(),
            subject: subject.to_string(),
            detail: detail.to_string(),
        };
        if let Ok(line) = serde_json::to_string(&entry) {
            let _ = crate::durable::append_line(&self.root.join("audit.jsonl"), &line);
        }
        let mut st = self.state.write();
        st.ledger.push(entry);
        if st.ledger.len() > 1000 {
            let d = st.ledger.len() - 1000;
            st.ledger.drain(0..d);
        }
    }

    fn partition_for(&self, domain: &str, text_sha: &str) -> Partition {
        let dig = sha256_hex(format!("v97|{}|{}|{}", self.tenant, domain, text_sha).as_bytes());
        let bucket = u64::from_str_radix(&dig[..8], 16).unwrap_or(0);
        if bucket.is_multiple_of(self.config.validation_every.max(2)) {
            Partition::Validation
        } else {
            Partition::Train
        }
    }

    /// Record a verified or teacher-supervised observation for continual adaptation.
    /// Contradictory labels quarantine cleanly rather than silently overwriting history.
    pub fn ingest_observation(
        &self,
        model: &SemanticCompilerModel,
        input: SemanticObservationInput<'_>,
    ) -> Result<(String, Partition, bool)> {
        model.validate()?;
        let SemanticObservationInput {
            domain,
            text,
            label,
            wrong_label,
            source,
            actor,
            explicit_partition,
            persist_preview,
        } = input;
        let _guard = self.access.lock();
        if self.commit_uncertain() {
            bail!("continual commit outcome uncertain; restart required");
        }
        let domain = domain.trim();
        let norm_text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if domain.is_empty() || norm_text.is_empty() {
            bail!("domain and non-empty text are required");
        }
        if !source.is_trainable() {
            bail!("unverified observations cannot enter continual semantic memory");
        }
        let enc_digest = encoder_digest_of(model);
        let text_sha = sha256_hex(norm_text.to_ascii_lowercase().as_bytes());
        let family_sha = canonical_semantic_family_key(&norm_text);
        let vec = encode_query_vec_cpu(model, &norm_text);

        let mut st = self.state.write();
        let target_partition =
            explicit_partition.unwrap_or_else(|| self.partition_for(domain, &text_sha));
        if self
            .config
            .validation_policy
            .enforce_train_val_disjoint_families
            && st.observations.iter().any(|o| {
                o.domain == domain
                    && (o.text_sha256 == text_sha
                        || (!o.family_sha256.is_empty() && o.family_sha256 == family_sha))
                    && o.partition != target_partition
            })
        {
            bail!(
                "cross-partition contamination blocked: text or semantic family already exists in the opposite partition of `{domain}`"
            );
        }
        if let Some(pos) = st.observations.iter().position(|o| {
            o.domain == domain && o.text_sha256 == text_sha && o.encoder_digest == enc_digest
        }) {
            let existing = &mut st.observations[pos];
            if let (Some(prev), Some(new_l)) = (existing.label.clone(), label) {
                if prev != new_l {
                    if source.rank() > existing.source.rank() && wrong_label.is_some() {
                        // Explicit higher-authority correction: demote previous wrong label to hard negative & update.
                        let new_owned = new_l.to_string();
                        existing.wrong_label = Some(prev.clone());
                        existing.label = Some(new_owned.clone());
                        existing.source = source;
                        existing.actor = actor.to_string();
                        existing.quarantined = false;
                        existing.quarantine_reason = None;
                        let oid = existing.obs_id.clone();
                        let part = existing.partition;
                        drop(st);
                        self.append_audit(
                            "correction",
                            actor,
                            domain,
                            &oid,
                            &format!("{prev}->{new_owned}"),
                        );
                        self.persist()?;
                        return Ok((oid, part, false));
                    }
                    // Unresolved disagreement -> quarantine strictly.
                    let new_owned = new_l.to_string();
                    existing.quarantined = true;
                    existing.quarantine_reason =
                        Some(format!("conflicting label `{new_owned}` vs `{prev}`"));
                    existing.contradictions.push(format!("{actor}:{new_owned}"));
                    let oid = existing.obs_id.clone();
                    let part = existing.partition;
                    drop(st);
                    self.append_audit(
                        "quarantine_conflict",
                        actor,
                        domain,
                        &oid,
                        &format!("{prev} vs {new_owned}"),
                    );
                    self.persist()?;
                    return Ok((oid, part, true));
                } else if existing.quarantined && source.rank() > existing.source.rank() {
                    if let Some(wl) = wrong_label {
                        existing.wrong_label = Some(wl.to_string());
                    }
                    existing.source = source;
                    existing.actor = actor.to_string();
                    existing.quarantined = false;
                    existing.quarantine_reason = None;
                    let oid = existing.obs_id.clone();
                    let part = existing.partition;
                    drop(st);
                    self.append_audit(
                        "quarantine_resolved",
                        actor,
                        domain,
                        &oid,
                        &format!("confirmed={prev}"),
                    );
                    self.persist()?;
                    return Ok((oid, part, false));
                }
            }
            return Ok((
                existing.obs_id.clone(),
                existing.partition,
                existing.quarantined,
            ));
        }

        st.sequence = st
            .sequence
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("continual sequence exhausted"))?;
        let seq = st.sequence;
        let part = target_partition;
        let oid = format!(
            "semobs-{}",
            &sha256_hex(format!("{}|{}|{}|{}", self.tenant, domain, text_sha, seq).as_bytes())
                [..16]
        );
        let rec = SemanticObservationRecord {
            obs_id: oid.clone(),
            domain: domain.to_string(),
            encoder_digest: enc_digest,
            text_sha256: text_sha,
            family_sha256: family_sha,
            text_preview: persist_preview.then_some(norm_text),
            label: label.map(str::to_string),
            wrong_label: wrong_label.map(str::to_string),
            source,
            actor: actor.to_string(),
            partition: part,
            quarantined: false,
            quarantine_reason: None,
            contradictions: Vec::new(),
            vec,
            created_at: now_iso8601(),
        };
        st.observations.push(rec);
        while st.observations.len() > self.config.max_observations {
            st.observations.remove(0);
        }
        drop(st);
        self.append_audit(
            "ingest",
            actor,
            domain,
            &oid,
            &format!("label={} part={}", label.unwrap_or("none"), part.as_str()),
        );
        self.persist()?;
        Ok((oid, part, false))
    }

    /// Compile non-quarantined `Train` observations into a shadow adapter bank bound
    /// strictly to `(tenant, domain, encoder_digest)`.
    pub fn compile_shadow_candidate(
        &self,
        model: &SemanticCompilerModel,
        domain: &str,
        proposer: &str,
        mechanism_override: Option<ContinualMechanism>,
    ) -> Result<SemanticAdapterBank> {
        model.validate()?;
        let _guard = self.access.lock();
        if self.commit_uncertain() {
            bail!("continual commit outcome uncertain; restart required");
        }
        let domain = domain.trim();
        let enc_digest = encoder_digest_of(model);
        let mech = mechanism_override.unwrap_or(self.config.mechanism);

        let st = self.state.read();
        let rows: Vec<SemanticObservationRecord> = st
            .observations
            .iter()
            .filter(|o| {
                o.domain == domain
                    && o.encoder_digest == enc_digest
                    && o.partition == Partition::Train
                    && !o.quarantined
                    && o.source.is_trainable()
            })
            .cloned()
            .collect();
        drop(st);

        let mut pos_by_lbl: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
        let mut neg_by_lbl: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
        let mut ood_negs: Vec<Vec<f32>> = Vec::new();
        let mut train_n = 0usize;
        let mut neg_n = 0usize;

        for r in &rows {
            if let Some(lbl) = &r.label {
                if lbl == BACKGROUND_LABEL {
                    if ood_negs.len() < 128 {
                        ood_negs.push(r.vec.clone());
                    }
                    continue;
                }
                pos_by_lbl
                    .entry(lbl.clone())
                    .or_default()
                    .push(r.vec.clone());
                train_n += 1;
            }
            if let Some(wlbl) = &r.wrong_label {
                neg_by_lbl
                    .entry(wlbl.clone())
                    .or_default()
                    .push(r.vec.clone());
                neg_n += 1;
            }
        }
        if pos_by_lbl.is_empty() {
            bail!("no trainable observations in domain `{domain}` for encoder `{enc_digest}`");
        }

        let mut entries: BTreeMap<String, SemanticLabelMemory> = BTreeMap::new();
        for (lbl, vecs) in pos_by_lbl {
            let dim = vecs[0].len();
            let mut centroid = vec![0.0_f32; dim];
            for v in &vecs {
                for (dst, &x) in centroid.iter_mut().zip(v.iter()) {
                    *dst += x;
                }
            }
            l2_normalize_vec(&mut centroid);

            let mut intra_cos: Vec<f32> = vecs
                .iter()
                .map(|v| cosine_f32(v.as_slice(), centroid.as_slice()))
                .collect();
            intra_cos.sort_by(|a, b| a.total_cmp(b));
            let intra_mean_cos = intra_cos.iter().sum::<f32>() / intra_cos.len().max(1) as f32;
            let p15_idx = ((intra_cos.len() as f32) * 0.15) as usize;
            let intra_p15_cos = intra_cos
                .get(p15_idx.min(intra_cos.len().saturating_sub(1)))
                .copied()
                .unwrap_or(0.58);

            let mut sub_prototypes: Vec<Vec<f32>> = Vec::new();
            if matches!(
                mech,
                ContinualMechanism::MultiPrototype | ContinualMechanism::MultiPrototypeHardNeg
            ) {
                for v in &vecs {
                    if sub_prototypes.len() >= self.config.max_prototypes_per_label {
                        break;
                    }
                    // Skip extreme outlier points from becoming permanent sub-prototype magnets.
                    if vecs.len() > 2 && cosine_f32(v.as_slice(), centroid.as_slice()) < 0.45 {
                        continue;
                    }
                    let max_sim = sub_prototypes
                        .iter()
                        .map(|p| cosine_f32(p.as_slice(), v.as_slice()))
                        .fold(f32::NEG_INFINITY, f32::max);
                    if sub_prototypes.is_empty() || max_sim < self.config.diversity_cos_threshold {
                        sub_prototypes.push(v.clone());
                    }
                }
                if sub_prototypes.is_empty() {
                    sub_prototypes.push(centroid.clone());
                }
            } else if mech == ContinualMechanism::CentroidEma {
                sub_prototypes.push(centroid.clone());
            }

            let mut hard_negatives: Vec<Vec<f32>> = Vec::new();
            if mech == ContinualMechanism::MultiPrototypeHardNeg {
                if let Some(nvs) = neg_by_lbl.get(&lbl) {
                    for nv in nvs {
                        if hard_negatives.len() >= self.config.max_neg_prototypes_per_label {
                            break;
                        }
                        let max_sim = hard_negatives
                            .iter()
                            .map(|p| cosine_f32(p.as_slice(), nv.as_slice()))
                            .fold(f32::NEG_INFINITY, f32::max);
                        if hard_negatives.is_empty()
                            || max_sim < self.config.diversity_cos_threshold
                        {
                            hard_negatives.push(nv.clone());
                        }
                    }
                }
            }

            entries.insert(
                lbl.clone(),
                SemanticLabelMemory {
                    label: lbl,
                    support_count: vecs.len(),
                    neg_count: hard_negatives.len(),
                    centroid,
                    sub_prototypes,
                    hard_negatives,
                    intra_p15_cos,
                    intra_mean_cos,
                },
            );
        }

        // Enforce strict label & byte budgets by evicting lowest-support classes first.
        while entries.len() > self.config.max_labels
            || entries
                .values()
                .map(SemanticLabelMemory::estimated_bytes)
                .sum::<usize>()
                > self.config.max_memory_bytes
        {
            let Some(drop_lbl) = entries
                .values()
                .min_by_key(|m| (m.support_count, m.label.clone()))
                .map(|m| m.label.clone())
            else {
                break;
            };
            entries.remove(&drop_lbl);
        }

        let mut st = self.state.write();
        st.sequence = st
            .sequence
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("continual sequence exhausted"))?;
        let seq = st.sequence;
        let now = now_iso8601();
        let adapter_id = format!("semadp-{domain}-s{seq}");
        let mut bank = SemanticAdapterBank {
            digest_version: EXACT_BANK_DIGEST_VERSION,
            adapter_id: adapter_id.clone(),
            tenant: self.tenant.clone(),
            domain: domain.to_string(),
            capability: "choice".to_string(),
            task_profile: default_task_profile(),
            encoder_digest: enc_digest,
            mechanism: mech,
            generation: st
                .generation
                .checked_add(1)
                .ok_or_else(|| anyhow::anyhow!("continual generation exhausted"))?,
            proposer: proposer.to_string(),
            state: ContinualAdapterState::Shadow,
            created_at: now.clone(),
            updated_at: now,
            train_samples: train_n,
            hard_neg_samples: neg_n,
            adapter_content_digest: String::new(),
            validation_evidence: None,
            entries,
            ood_negatives: ood_negs,
            bank_sha256: String::new(),
        };
        bank.seal()?;
        st.candidates
            .entry(domain.to_string())
            .or_default()
            .push(bank.clone());
        drop(st);
        self.append_audit(
            "compile_shadow",
            proposer,
            domain,
            &adapter_id,
            &format!(
                "labels={} bytes={}",
                bank.entries.len(),
                bank.estimated_bytes()
            ),
        );
        self.persist()?;
        Ok(bank)
    }

    /// Validate a shadow adapter against held-out Validation items, trusted dataset rows, or
    /// runtime-equivalent replay probes under strict policy, leakage, replay, and parity checks.
    pub fn validate_candidate(
        &self,
        model: &SemanticCompilerModel,
        req: SemanticValidationRequest<'_>,
    ) -> Result<SemanticAdapterBank> {
        model.validate()?;
        let SemanticValidationRequest {
            domain,
            adapter_id,
            validator,
            task_profile,
            dataset_id,
            dataset_sha256,
            split,
            evaluator_id,
            evaluator_revision,
            candidate_descs,
            external_val_rows,
            heldout_ood,
            replay_probes,
            requested_min_accuracy,
            requested_max_ood_far,
            policy_override,
            external_policy_digest,
        } = req;
        let domain = domain.trim();
        let validator = validator.trim();
        let task_profile = task_profile.trim();
        let dataset_id = dataset_id.trim();
        let dataset_sha256 = dataset_sha256.trim();
        let split = split.trim();
        if domain.is_empty() || domain == "*" {
            bail!("validation requires a concrete non-wildcard `domain`");
        }
        if validator.is_empty() || task_profile.is_empty() {
            bail!("validation requires non-empty `validator` and `task_profile`");
        }
        if dataset_id.is_empty() || dataset_sha256.is_empty() || split.is_empty() {
            bail!("validation requires pinned `dataset_id`, `dataset_sha256`, and `split`");
        }
        if split.to_ascii_lowercase().contains("train") {
            bail!("training split `{split}` is forbidden for continual validation");
        }
        if candidate_descs.len() < 2 {
            bail!("validation requires at least two candidate descriptions");
        }

        let policy = policy_override.unwrap_or_else(|| self.config.validation_policy.clone());
        policy.validate()?;

        if let Some(req_acc) = requested_min_accuracy {
            if !req_acc.is_finite() || !(0.0..=1.0).contains(&req_acc) {
                bail!("invalid `min_accuracy`: {req_acc} (must be finite in 0.0..=1.0)");
            }
            if req_acc + 1e-12 < policy.min_accuracy {
                bail!(
                    "caller `min_accuracy` ({req_acc:.4}) cannot weaken mandatory policy minimum ({:.4})",
                    policy.min_accuracy
                );
            }
        }
        if let Some(req_far) = requested_max_ood_far {
            if !req_far.is_finite() || !(0.0..=1.0).contains(&req_far) {
                bail!("invalid `max_ood_far`: {req_far} (must be finite in 0.0..=1.0)");
            }
            if req_far - 1e-12 > policy.max_ood_far {
                bail!(
                    "caller `max_ood_far` ({req_far:.4}) cannot weaken mandatory policy maximum ({:.4})",
                    policy.max_ood_far
                );
            }
        }

        let eff_policy = SemanticValidationPolicy {
            min_accuracy: requested_min_accuracy
                .map_or(policy.min_accuracy, |v| policy.min_accuracy.max(v)),
            max_ood_far: requested_max_ood_far
                .map_or(policy.max_ood_far, |v| policy.max_ood_far.min(v)),
            ..policy.clone()
        };
        let policy_digest = match external_policy_digest {
            Some(ext) if !ext.trim().is_empty() => sha256_hex(
                format!(
                    "{}|{}",
                    ext.trim(),
                    eff_policy.policy_digest("choice", domain, task_profile)
                )
                .as_bytes(),
            ),
            _ => eff_policy.policy_digest("choice", domain, task_profile),
        };
        check_binding_candidates(candidate_descs)?;
        let mut ordered_candidates = candidate_descs.to_vec();
        ordered_candidates.sort();
        let candidate_descs = ordered_candidates.as_slice();
        let cand_digest = canonical_candidate_set_digest(candidate_descs);

        let _guard = self.access.lock();
        if self.commit_uncertain() {
            bail!("continual commit outcome uncertain; restart required");
        }
        let enc_digest = encoder_digest_of(model);
        let mut st = self.state.write();

        // Collect all training fingerprints in this domain to block train->val relabeling or contamination.
        let mut train_text_shas: BTreeSet<String> = BTreeSet::new();
        let mut train_family_shas: BTreeSet<String> = BTreeSet::new();
        for obs in &st.observations {
            if obs.domain == domain && obs.partition == Partition::Train {
                train_text_shas.insert(obs.text_sha256.clone());
                if !obs.family_sha256.is_empty() {
                    train_family_shas.insert(obs.family_sha256.clone());
                } else if let Some(prev) = &obs.text_preview {
                    train_family_shas.insert(canonical_semantic_family_key(prev));
                }
            }
        }

        // Gather validation rows from external dataset OR stored held-out Validation observations.
        let use_external_dataset = !external_val_rows.is_empty();
        let val_obs_rows: Vec<(String, String, Option<String>, String, String, String)> =
            if !use_external_dataset && replay_probes.is_empty() {
                st.observations
                    .iter()
                    .filter(|o| {
                        o.domain == domain
                            && o.encoder_digest == enc_digest
                            && o.partition == Partition::Validation
                            && !o.quarantined
                            && o.source.is_trainable()
                            && o.label.as_deref().is_some_and(|l| l != BACKGROUND_LABEL)
                    })
                    .filter_map(|o| {
                        let fam = if o.family_sha256.is_empty() {
                            o.text_preview
                                .as_deref()
                                .map(canonical_semantic_family_key)
                                .unwrap_or_else(|| o.text_sha256.clone())
                        } else {
                            o.family_sha256.clone()
                        };
                        Some((
                            o.obs_id.clone(),
                            o.label.clone()?,
                            o.text_preview.clone(),
                            o.text_sha256.clone(),
                            fam,
                            o.actor.clone(),
                        ))
                    })
                    .collect()
            } else {
                Vec::new()
            };

        let store_gen = st.generation;
        let cand_pos = st
            .candidates
            .get(domain)
            .and_then(|v| v.iter().position(|b| b.adapter_id == adapter_id))
            .ok_or_else(|| {
                anyhow::anyhow!("adapter `{adapter_id}` not found in domain `{domain}`")
            })?;

        // Check state, digest, revocation & distinct principal before evaluating.
        {
            let bank_ref = &st.candidates.get(domain).unwrap()[cand_pos];
            if bank_ref.state != ContinualAdapterState::Shadow && eff_policy.forbid_replay {
                bail!(
                    "validation replay rejected: adapter `{adapter_id}` is already in state `{}`",
                    bank_ref.state.as_str()
                );
            }
            if bank_ref.proposer == validator {
                bail!(
                    "validator `{validator}` must be distinct from proposer `{}`",
                    bank_ref.proposer
                );
            }
            if bank_ref.encoder_digest != enc_digest {
                bail!("adapter encoder_digest mismatch against active model");
            }
            if st.revoked_digests.contains_key(&bank_ref.bank_sha256)
                || st.revoked_adapter_ids.contains_key(&bank_ref.adapter_id)
            {
                bail!("revoked adapter `{adapter_id}` cannot be validated");
            }
            bank_ref.verify_integrity()?;
            if !bank_ref.has_exact_digest() {
                bail!("legacy adapter must be rebuilt before validation");
            }
        }

        // Verify zero train/validation contamination or proposer authorship on validation rows.
        let check_no_leak = |txt: &str, kind: &str| -> Result<()> {
            if !eff_policy.enforce_train_val_disjoint_families {
                return Ok(());
            }
            let norm = txt.split_whitespace().collect::<Vec<_>>().join(" ");
            let t_sha = sha256_hex(norm.to_ascii_lowercase().as_bytes());
            let f_sha = canonical_semantic_family_key(&norm);
            if train_text_shas.contains(&t_sha) || train_family_shas.contains(&f_sha) {
                bail!(
                    "train/validation contamination detected in {kind}: overlaps training family"
                );
            }
            Ok(())
        };

        for row in external_val_rows {
            check_no_leak(
                &row.text,
                if row.is_ood {
                    "external OOD"
                } else {
                    "external validation"
                },
            )?;
        }
        for ood_q in heldout_ood {
            check_no_leak(ood_q, "held-out OOD")?;
        }
        let bank_proposer = st.candidates.get(domain).unwrap()[cand_pos]
            .proposer
            .clone();
        for (obs_id, _lbl, _prev, t_sha, f_sha, obs_actor) in &val_obs_rows {
            if eff_policy.enforce_train_val_disjoint_families
                && (train_text_shas.contains(t_sha) || train_family_shas.contains(f_sha))
            {
                bail!("train/validation contamination detected on observation `{obs_id}`");
            }
            if *obs_actor == bank_proposer {
                bail!(
                    "validation observation `{obs_id}` was submitted by adapter proposer `{bank_proposer}`"
                );
            }
        }
        let mut replay_texts = BTreeSet::new();
        for probe in replay_probes {
            probe.verify_inventory(candidate_descs)?;
            if !replay_texts.insert(probe.text_sha256.as_str()) {
                bail!("duplicate runtime replay probe");
            }
            if probe.encoder_digest != enc_digest {
                bail!("replay probe encoder_digest does not match active encoder");
            }
            if probe.candidate_set_sha256 != cand_digest {
                bail!("replay probe candidate_set_sha256 does not match supplied candidate set");
            }
            if eff_policy.enforce_train_val_disjoint_families
                && (train_text_shas.contains(&probe.text_sha256)
                    || train_family_shas.contains(&probe.family_sha256))
            {
                bail!("train/validation contamination detected on runtime replay probe");
            }
        }

        let mut bank_clone = st.candidates.get(domain).unwrap()[cand_pos].clone();
        bank_clone.task_profile = task_profile.to_string();
        bank_clone.seal()?;

        // Execute FULL production runtime policy across all validation & OOD items (never centroid shortcut!).
        let mut id_samples = 0usize;
        let mut id_cov = 0usize;
        let mut id_ok = 0usize;
        let mut vector_only_skipped = 0usize;
        let mut ood_samples = 0usize;
        let mut ood_fa = 0usize;

        for row in external_val_rows {
            if row.is_ood {
                ood_samples += 1;
                let out =
                    self.score_with_bank(model, Some(&bank_clone), &row.text, candidate_descs);
                if !out.abstained {
                    ood_fa += 1;
                }
            } else {
                id_samples += 1;
                let out =
                    self.score_with_bank(model, Some(&bank_clone), &row.text, candidate_descs);
                if !out.abstained {
                    id_cov += 1;
                    if out.choice.as_deref() == Some(row.label.as_str()) {
                        id_ok += 1;
                    }
                }
            }
        }
        for (_, gold, preview, _, _, _) in &val_obs_rows {
            if let Some(txt) = preview {
                id_samples += 1;
                let out = self.score_with_bank(model, Some(&bank_clone), txt, candidate_descs);
                if !out.abstained {
                    id_cov += 1;
                    if out.choice.as_deref() == Some(gold.as_str()) {
                        id_ok += 1;
                    }
                }
            } else {
                // Vector-only observations lack token/text/guard parity with runtime: refuse fallback!
                vector_only_skipped += 1;
            }
        }
        for probe in replay_probes {
            let out = self.score_with_bank_from_probe(Some(&bank_clone), probe, candidate_descs);
            if probe.is_ood {
                ood_samples += 1;
                if !out.abstained {
                    ood_fa += 1;
                }
            } else if let Some(gold) = &probe.label {
                id_samples += 1;
                if !out.abstained {
                    id_cov += 1;
                    if out.choice.as_deref() == Some(gold.as_str()) {
                        id_ok += 1;
                    }
                }
            }
        }
        for q in heldout_ood {
            ood_samples += 1;
            let out = self.score_with_bank(model, Some(&bank_clone), q, candidate_descs);
            if !out.abstained {
                ood_fa += 1;
            }
        }

        let acc = if id_samples > 0 {
            id_ok as f64 / id_samples as f64
        } else {
            0.0
        };
        let coverage = if id_samples > 0 {
            id_cov as f64 / id_samples as f64
        } else {
            0.0
        };
        let sel_acc = if id_cov > 0 {
            id_ok as f64 / id_cov as f64
        } else {
            0.0
        };
        // Missing OOD evidence must NEVER be treated as verified 0.0 FAR (fail closed = 1.0).
        let far = if ood_samples > 0 {
            ood_fa as f64 / ood_samples as f64
        } else {
            1.0
        };

        let mut rejection_reasons = Vec::new();
        if vector_only_skipped > 0 && eff_policy.require_full_runtime_eval {
            rejection_reasons.push(format!(
                "unqualified_runtime_equivalence_unverified: {vector_only_skipped} privacy vector-only items lack runtime replay probes"
            ));
        }
        if id_samples == 0 {
            rejection_reasons.push(
                "unqualified_empty_validation: zero runtime-equivalent ID validation samples"
                    .to_string(),
            );
        } else if id_samples < eff_policy.min_validation_samples {
            rejection_reasons.push(format!(
                "unqualified_insufficient_validation: {id_samples} < required minimum {}",
                eff_policy.min_validation_samples
            ));
        }
        if ood_samples == 0 {
            rejection_reasons.push(
                "unqualified_missing_ood_evidence: zero held-out OOD samples cannot establish FAR"
                    .to_string(),
            );
        } else if ood_samples < eff_policy.min_ood_samples {
            rejection_reasons.push(format!(
                "unqualified_insufficient_ood: {ood_samples} < required minimum {}",
                eff_policy.min_ood_samples
            ));
        }
        if id_samples >= eff_policy.min_validation_samples && acc < eff_policy.min_accuracy {
            rejection_reasons.push(format!(
                "unqualified_accuracy_below_minimum: {acc:.4} < {:.4}",
                eff_policy.min_accuracy
            ));
        }
        if ood_samples >= eff_policy.min_ood_samples && far > eff_policy.max_ood_far {
            rejection_reasons.push(format!(
                "unqualified_ood_far_exceeded: {far:.4} > {:.4}",
                eff_policy.max_ood_far
            ));
        }

        let passed = rejection_reasons.is_empty();
        let qualification_status = if passed {
            "qualified".to_string()
        } else if vector_only_skipped > 0 && id_samples < eff_policy.min_validation_samples {
            "unqualified_runtime_equivalence_unverified".to_string()
        } else if id_samples == 0 {
            "unqualified_empty_validation".to_string()
        } else if ood_samples == 0 {
            "unqualified_missing_ood_evidence".to_string()
        } else if id_samples < eff_policy.min_validation_samples
            || ood_samples < eff_policy.min_ood_samples
        {
            "unqualified_insufficient_evidence".to_string()
        } else {
            "unqualified_failed_thresholds".to_string()
        };

        let eval_mode = if !external_val_rows.is_empty() && replay_probes.is_empty() {
            "full_runtime_trusted_dataset"
        } else if !replay_probes.is_empty()
            && external_val_rows.is_empty()
            && val_obs_rows.is_empty()
        {
            "full_runtime_replay_probes"
        } else if vector_only_skipped > 0 && id_samples == 0 {
            "vector_only_refused"
        } else {
            "full_runtime_text"
        };

        let mut ev = AdapterValidationEvidence {
            adapter_id: bank_clone.adapter_id.clone(),
            adapter_content_digest: bank_clone.adapter_content_digest.clone(),
            tenant: self.tenant.clone(),
            domain: domain.to_string(),
            capability: bank_clone.capability.clone(),
            task_profile: task_profile.to_string(),
            encoder_digest: enc_digest,
            dataset_id: dataset_id.to_string(),
            dataset_sha256: dataset_sha256.to_string(),
            split: split.to_string(),
            candidate_set_sha256: cand_digest,
            bound_candidates: Some(candidate_descs.to_vec()),
            scoring_digest: Some(self.config.scoring_digest()?),
            policy_digest,
            effective_policy: Some(eff_policy.clone()),
            validator: validator.to_string(),
            evaluator_id: evaluator_id.to_string(),
            evaluator_revision: evaluator_revision.to_string(),
            evaluation_mode: eval_mode.to_string(),
            evaluated_at: now_iso8601(),
            applicable_generation: store_gen,
            min_validation_samples_required: eff_policy.min_validation_samples,
            min_ood_samples_required: eff_policy.min_ood_samples,
            samples: id_samples,
            ood_samples,
            vector_only_skipped,
            accuracy: acc,
            coverage,
            selective_accuracy: sel_acc,
            ood_far: far,
            passed,
            qualification_status: qualification_status.clone(),
            rejection_reasons: rejection_reasons.clone(),
            evidence_digest: String::new(),
        };
        ev.evidence_digest = ev.compute_evidence_digest();

        if eff_policy.forbid_replay {
            if let Some(prev_adp) = st.used_evidence_digests.get(&ev.evidence_digest) {
                if prev_adp != adapter_id {
                    bail!(
                        "validation evidence digest `{}` already consumed by `{prev_adp}`; replay rejected",
                        ev.evidence_digest
                    );
                }
            }
        }

        let bank = &mut st.candidates.get_mut(domain).unwrap()[cand_pos];
        bank.task_profile = task_profile.to_string();
        bank.validation_evidence = Some(ev.clone());
        bank.state = if passed {
            ContinualAdapterState::Validated
        } else {
            ContinualAdapterState::RolledBack
        };
        bank.updated_at = now_iso8601();
        bank.seal()?;
        let out_bank = bank.clone();
        if passed {
            st.used_evidence_digests
                .insert(ev.evidence_digest.clone(), adapter_id.to_string());
        }
        drop(st);
        self.append_audit(
            "validate_shadow",
            validator,
            domain,
            adapter_id,
            &format!(
                "passed={passed} status={qualification_status} acc={acc:.4} far={far:.4} samples={id_samples} ood={ood_samples}"
            ),
        );
        self.persist()?;
        Ok(out_bank)
    }

    pub fn promote_candidate(
        &self,
        domain: &str,
        adapter_id: &str,
        actor: &str,
    ) -> Result<SemanticAdapterBank> {
        self.promote_candidate_checked(domain, adapter_id, actor, None)
    }

    pub fn promote_candidate_checked(
        &self,
        domain: &str,
        adapter_id: &str,
        actor: &str,
        expected_encoder_digest: Option<&str>,
    ) -> Result<SemanticAdapterBank> {
        self.promote_candidate_guarded(
            domain,
            adapter_id,
            actor,
            expected_encoder_digest,
            |_| Ok(()),
            |_| Ok(()),
        )
    }

    /// Guard and authority callbacks run under the store lifecycle lock.
    /// Callbacks must not re-enter this store. Publish only after both durable
    /// writes succeed; uncertainty requires restart/reconciliation.
    pub fn promote_candidate_guarded(
        &self,
        domain: &str,
        adapter_id: &str,
        actor: &str,
        expected_encoder_digest: Option<&str>,
        preflight: impl FnOnce(&SemanticAdapterBank) -> Result<()>,
        commit_authority: impl FnOnce(u64) -> Result<()>,
    ) -> Result<SemanticAdapterBank> {
        let _guard = self.access.lock();
        if self.commit_uncertain() {
            bail!("continual commit outcome uncertain; restart required");
        }
        let mut live = self.state.write();
        let mut st = live.clone();
        let store_gen = st.generation;
        let pos = st
            .candidates
            .get(domain)
            .and_then(|v| v.iter().position(|b| b.adapter_id == adapter_id))
            .ok_or_else(|| anyhow::anyhow!("adapter `{adapter_id}` not found in `{domain}`"))?;
        let mut bank = st.candidates.get(domain).unwrap()[pos].clone();
        bank.verify_integrity()?;
        if !bank.has_exact_digest() {
            bail!("legacy adapter must be rebuilt before promotion");
        }
        self.verify_scoring_binding(&bank)?;
        if bank.state != ContinualAdapterState::Validated {
            bail!(
                "adapter `{adapter_id}` must be Validated before promotion (currently `{}`)",
                bank.state.as_str()
            );
        }
        if st.revoked_digests.contains_key(&bank.bank_sha256)
            || st.revoked_adapter_ids.contains_key(&bank.adapter_id)
        {
            bail!(
                "revoked adapter `{}` digest `{}` cannot be promoted",
                bank.adapter_id,
                bank.bank_sha256
            );
        }
        if let Some(exp_enc) = expected_encoder_digest {
            if bank.encoder_digest != exp_enc {
                bail!(
                    "adapter `{adapter_id}` encoder digest `{}` changed after validation (active `{exp_enc}`)",
                    bank.encoder_digest
                );
            }
        }
        if bank.proposer == actor {
            bail!("proposer `{actor}` cannot promote its own continual adapter `{adapter_id}`");
        }

        let ev = bank.validation_evidence.as_ref().ok_or_else(|| {
            anyhow::anyhow!("adapter `{adapter_id}` cannot be promoted without validation evidence")
        })?;
        if ev.validator == actor {
            bail!(
                "validator `{actor}` cannot promote continual adapter `{adapter_id}` it validated"
            );
        }
        if !ev.passed || ev.qualification_status != "qualified" {
            bail!(
                "adapter `{adapter_id}` failed qualification ({})",
                ev.qualification_status
            );
        }
        if ev.samples == 0
            || ev.samples < ev.min_validation_samples_required
            || ev.ood_samples == 0
            || ev.ood_samples < ev.min_ood_samples_required
        {
            bail!(
                "adapter `{adapter_id}` evidence has insufficient validation/OOD samples (id={}, ood={})",
                ev.samples,
                ev.ood_samples
            );
        }
        if ev.adapter_id != bank.adapter_id
            || ev.tenant != bank.tenant
            || ev.domain != bank.domain
            || ev.capability != bank.capability
            || ev.task_profile != bank.task_profile
            || ev.encoder_digest != bank.encoder_digest
            || (!bank.adapter_content_digest.is_empty()
                && ev.adapter_content_digest != bank.adapter_content_digest)
        {
            bail!("adapter `{adapter_id}` validation evidence binding mismatch");
        }
        if ev.applicable_generation != store_gen {
            bail!(
                "adapter `{adapter_id}` validation generation ({}) is stale relative to store generation ({store_gen})",
                ev.applicable_generation
            );
        }
        if ev.compute_evidence_digest() != ev.evidence_digest {
            bail!("adapter `{adapter_id}` validation evidence digest tampered");
        }
        preflight(&bank)?;
        if let Some(prev) = st.active.remove(domain) {
            let mut demoted = prev;
            demoted.state = ContinualAdapterState::RolledBack;
            demoted.updated_at = now_iso8601();
            demoted.seal()?;
            st.previous_active.insert(domain.to_string(), demoted);
        }
        st.generation = st
            .generation
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("continual generation exhausted"))?;
        bank.generation = st.generation;
        bank.state = ContinualAdapterState::Active;
        bank.updated_at = now_iso8601();
        bank.seal()?;
        st.candidates.get_mut(domain).unwrap()[pos] = bank.clone();
        st.active.insert(domain.to_string(), bank.clone());
        self.commit_transition(
            &mut live,
            st,
            ContinualAuditEntry {
                at: now_iso8601(),
                action: "promote".into(),
                actor: actor.into(),
                domain: domain.into(),
                subject: adapter_id.into(),
                detail: format!("gen={}", bank.generation),
            },
            commit_authority,
        )?;
        Ok(bank)
    }

    pub fn rollback_domain(
        &self,
        domain: &str,
        actor: &str,
    ) -> Result<Option<SemanticAdapterBank>> {
        self.rollback_domain_guarded(domain, actor, |_| Ok(()), |_| Ok(()))
    }

    pub fn rollback_domain_guarded(
        &self,
        domain: &str,
        actor: &str,
        preflight: impl FnOnce(&SemanticAdapterBank) -> Result<()>,
        commit_authority: impl FnOnce(u64) -> Result<()>,
    ) -> Result<Option<SemanticAdapterBank>> {
        let _guard = self.access.lock();
        if self.commit_uncertain() {
            bail!("continual commit outcome uncertain; restart required");
        }
        let mut live = self.state.write();
        let mut st = live.clone();
        st.generation = st
            .generation
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("continual generation exhausted"))?;
        st.active.remove(domain);
        let restored = if let Some(mut prev) = st.previous_active.remove(domain) {
            if st.revoked_digests.contains_key(&prev.bank_sha256)
                || st.revoked_adapter_ids.contains_key(&prev.adapter_id)
            {
                None
            } else {
                prev.verify_integrity()?;
                if !prev.has_exact_digest() {
                    bail!("legacy adapter cannot be restored; rebuild required");
                }
                self.verify_scoring_binding(&prev)?;
                preflight(&prev)?;
                prev.generation = st.generation;
                prev.state = ContinualAdapterState::Active;
                prev.updated_at = now_iso8601();
                prev.seal()?;
                st.active.insert(domain.to_string(), prev.clone());
                Some(prev)
            }
        } else {
            None
        };
        self.commit_transition(
            &mut live,
            st,
            ContinualAuditEntry {
                at: now_iso8601(),
                action: "rollback".into(),
                actor: actor.into(),
                domain: domain.into(),
                subject: domain.into(),
                detail: if restored.is_some() {
                    "restored_previous"
                } else {
                    "cleared_to_zero_shot"
                }
                .into(),
            },
            commit_authority,
        )?;
        Ok(restored)
    }

    fn commit_transition(
        &self,
        live: &mut PersistedContinualState,
        mut staged: PersistedContinualState,
        entry: ContinualAuditEntry,
        commit_authority: impl FnOnce(u64) -> Result<()>,
    ) -> Result<()> {
        staged.ledger.push(entry.clone());
        if staged.ledger.len() > 1000 {
            staged.ledger.drain(0..staged.ledger.len() - 1000);
        }
        let bytes = serde_json::to_vec(&staged)?;
        if bytes.len() > 64 * 1024 * 1024 {
            bail!("continual state exceeds byte ceiling");
        }
        // Advance authority first: a crash before the local write leaves the
        // durable store BEHIND its checkpoint, which startup detects.
        let result = commit_authority(staged.generation).and_then(|_| {
            crate::durable::write_atomic(&self.root.join("state.json"), &bytes)
                .map_err(anyhow::Error::from)
        });
        if let Err(error) = result {
            self.uncertain_commit.store(true, Ordering::Release);
            return Err(error);
        }
        *live = staged;
        // The durable state ledger is authoritative. This secondary diagnostic
        // log does not determine the commit result.
        if let Ok(line) = serde_json::to_string(&entry) {
            let _ = crate::durable::append_line(&self.root.join("audit.jsonl"), &line);
        }
        Ok(())
    }

    pub fn commit_uncertain(&self) -> bool {
        self.uncertain_commit.load(Ordering::Acquire)
    }

    pub fn candidate_task_profile(&self, domain: &str, adapter_id: &str) -> Option<String> {
        self.state
            .read()
            .candidates
            .get(domain)?
            .iter()
            .find(|b| b.adapter_id == adapter_id)
            .map(|b| b.task_profile.clone())
    }

    pub fn previous_task_profile(&self, domain: &str) -> Option<String> {
        self.state
            .read()
            .previous_active
            .get(domain)
            .map(|b| b.task_profile.clone())
    }

    pub fn revoke_domain(
        &self,
        domain: &str,
        actor: &str,
        reason: &str,
    ) -> Result<Vec<(String, String)>> {
        self.revoke_domain_guarded(domain, actor, reason, |_, _| Ok(()))
    }

    /// Record revocation authority before publishing any staged changes.
    pub fn revoke_domain_guarded(
        &self,
        domain: &str,
        actor: &str,
        reason: &str,
        commit_authority: impl FnOnce(u64, &[(String, String)]) -> Result<()>,
    ) -> Result<Vec<(String, String)>> {
        let _guard = self.access.lock();
        if self.commit_uncertain() {
            bail!("continual commit outcome uncertain; restart required");
        }
        let mut live = self.state.write();
        let mut st = live.clone();
        let mut revoked_pairs: Vec<(String, String)> = Vec::new();
        if let Some(mut act) = st.active.remove(domain) {
            revoked_pairs.push((act.adapter_id.clone(), act.bank_sha256.clone()));
            st.revoked_digests
                .insert(act.bank_sha256.clone(), reason.to_string());
            st.revoked_adapter_ids
                .insert(act.adapter_id.clone(), reason.to_string());
            act.state = ContinualAdapterState::Revoked;
            act.updated_at = now_iso8601();
            act.seal()?;
        }
        if let Some(prev) = st.previous_active.remove(domain) {
            revoked_pairs.push((prev.adapter_id.clone(), prev.bank_sha256.clone()));
            st.revoked_digests
                .insert(prev.bank_sha256, reason.to_string());
            st.revoked_adapter_ids
                .insert(prev.adapter_id, reason.to_string());
        }
        let mut extra_revokes: Vec<(String, String)> = Vec::new();
        if let Some(cands) = st.candidates.get_mut(domain) {
            for b in cands
                .iter_mut()
                .filter(|b| b.state == ContinualAdapterState::Active)
            {
                extra_revokes.push((b.adapter_id.clone(), b.bank_sha256.clone()));
                b.state = ContinualAdapterState::Revoked;
                b.seal()?;
            }
        }
        for (aid, dig) in extra_revokes {
            revoked_pairs.push((aid.clone(), dig.clone()));
            st.revoked_digests.insert(dig, reason.to_string());
            st.revoked_adapter_ids.insert(aid, reason.to_string());
        }
        revoked_pairs.sort();
        revoked_pairs.dedup();
        st.generation = st
            .generation
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("continual generation exhausted"))?;
        self.commit_transition(
            &mut live,
            st,
            ContinualAuditEntry {
                at: now_iso8601(),
                action: "revoke".into(),
                actor: actor.into(),
                domain: domain.into(),
                subject: domain.into(),
                detail: reason.into(),
            },
            |generation| commit_authority(generation, &revoked_pairs),
        )?;
        Ok(revoked_pairs)
    }

    /// Recovery deliberately does not reactivate old banks or staged
    /// validations. Preserve observations and revocation tombstones, advance
    /// past the authority floor, and require a fresh compile/validation.
    pub fn reconcile_guarded(
        &self,
        revoked_digests: &BTreeSet<String>,
        revoked_ids: &BTreeSet<String>,
        generation_floor: u64,
        actor: &str,
        commit_authority: impl FnOnce(u64) -> Result<()>,
    ) -> Result<(usize, usize)> {
        let _guard = self.access.lock();
        if self.commit_uncertain() {
            bail!("continual commit outcome uncertain; restart required");
        }
        let mut live = self.state.write();
        let mut st = live.clone();
        let banks: Vec<_> = st
            .active
            .values()
            .chain(st.previous_active.values())
            .chain(st.candidates.values().flatten())
            .collect();
        let discarded = banks
            .iter()
            .map(|b| b.adapter_id.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        let revoked = banks
            .iter()
            .filter(|b| {
                revoked_digests.contains(&b.bank_sha256)
                    || revoked_ids.contains(&b.adapter_id)
                    || st.revoked_digests.contains_key(&b.bank_sha256)
                    || st.revoked_adapter_ids.contains_key(&b.adapter_id)
            })
            .map(|b| b.adapter_id.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        for d in revoked_digests {
            st.revoked_digests
                .entry(d.clone())
                .or_insert_with(|| "reconciled_revocation".into());
        }
        for id in revoked_ids {
            st.revoked_adapter_ids
                .entry(id.clone())
                .or_insert_with(|| "reconciled_revocation".into());
        }
        st.active.clear();
        st.previous_active.clear();
        st.candidates.clear();
        // Avoid reissuing IDs known to the independent authority after restoring
        // a backup whose local sequence is older than the revoked adapter.
        for id in st.revoked_adapter_ids.keys() {
            if let Some(seq) = id
                .rsplit_once("-s")
                .and_then(|(_, n)| n.parse::<u64>().ok())
            {
                st.sequence = st.sequence.max(seq);
            }
        }
        st.generation = st
            .generation
            .max(generation_floor)
            .checked_add(1)
            .ok_or_else(|| anyhow::anyhow!("continual generation exhausted"))?;
        self.commit_transition(
            &mut live,
            st,
            ContinualAuditEntry {
                at: now_iso8601(),
                action: "restore_reconcile".into(),
                actor: actor.into(),
                domain: "*".into(),
                subject: "continual_store".into(),
                detail: format!("discarded={discarded} revoked={revoked}"),
            },
            commit_authority,
        )?;
        Ok((revoked, discarded))
    }

    pub fn active_banks(&self) -> Vec<SemanticAdapterBank> {
        self.state.read().active.values().cloned().collect()
    }

    /// Purge any active or rollback adapters matching revoked digests/ids during restore reconciliation.
    pub fn purge_revoked(
        &self,
        revoked_digests: &BTreeSet<String>,
        revoked_ids: &BTreeSet<String>,
    ) -> Result<usize> {
        let _guard = self.access.lock();
        if self.commit_uncertain() {
            bail!("continual commit outcome uncertain; restart required");
        }
        let mut st = self.state.write();
        let mut purged = 0usize;
        for d in revoked_digests {
            st.revoked_digests
                .entry(d.clone())
                .or_insert_with(|| "reconciled_revocation".to_string());
        }
        for id in revoked_ids {
            st.revoked_adapter_ids
                .entry(id.clone())
                .or_insert_with(|| "reconciled_revocation".to_string());
        }
        let active_drop: Vec<String> = st
            .active
            .iter()
            .filter(|(_, b)| {
                st.revoked_digests.contains_key(&b.bank_sha256)
                    || st.revoked_adapter_ids.contains_key(&b.adapter_id)
                    || b.verify_integrity().is_err()
            })
            .map(|(dom, _)| dom.clone())
            .collect();
        for dom in active_drop {
            if let Some(b) = st.active.remove(&dom) {
                st.revoked_digests
                    .insert(b.bank_sha256, "reconciled_revocation".to_string());
                st.revoked_adapter_ids
                    .insert(b.adapter_id, "reconciled_revocation".to_string());
                purged += 1;
            }
        }
        let prev_drop: Vec<String> = st
            .previous_active
            .iter()
            .filter(|(_, b)| {
                st.revoked_digests.contains_key(&b.bank_sha256)
                    || st.revoked_adapter_ids.contains_key(&b.adapter_id)
                    || b.verify_integrity().is_err()
            })
            .map(|(dom, _)| dom.clone())
            .collect();
        for dom in prev_drop {
            st.previous_active.remove(&dom);
            purged += 1;
        }
        if purged > 0 {
            st.generation += 1;
            drop(st);
            self.persist()?;
        }
        Ok(purged)
    }

    pub fn store_generation(&self) -> u64 {
        self.state.read().generation
    }

    pub fn has_persisted_state(&self) -> bool {
        let st = self.state.read();
        st.generation > 0 || !st.active.is_empty() || !st.candidates.is_empty()
    }

    pub fn active_adapters_summary(&self) -> Vec<(String, String, String, u64)> {
        self.state
            .read()
            .active
            .iter()
            .map(|(dom, b)| {
                (
                    dom.clone(),
                    b.adapter_id.clone(),
                    b.bank_sha256.clone(),
                    b.generation,
                )
            })
            .collect()
    }

    pub fn active_bank_snapshot(
        &self,
        domain: &str,
        encoder_digest: &str,
    ) -> Option<(SemanticAdapterBank, u64)> {
        let st = self.state.read();
        if self.commit_uncertain() {
            return None;
        }
        let bank = st.active.get(domain)?;
        if bank.state != ContinualAdapterState::Active
            || bank.tenant != self.tenant
            || bank.encoder_digest != encoder_digest
            || st.revoked_digests.contains_key(&bank.bank_sha256)
            || st.revoked_adapter_ids.contains_key(&bank.adapter_id)
            || bank.verify_integrity().is_err()
        {
            return None;
        }
        Some((bank.clone(), st.generation))
    }

    pub fn active_bank_for(
        &self,
        domain: &str,
        encoder_digest: &str,
    ) -> Option<SemanticAdapterBank> {
        let st = self.state.read();
        if self.commit_uncertain() {
            return None;
        }
        let bank = st.active.get(domain)?;
        if bank.state != ContinualAdapterState::Active
            || bank.tenant != self.tenant
            || bank.encoder_digest != encoder_digest
            || st.revoked_digests.contains_key(&bank.bank_sha256)
            || st.revoked_adapter_ids.contains_key(&bank.adapter_id)
            || bank.verify_integrity().is_err()
        {
            return None;
        }
        Some(bank.clone())
    }

    pub fn status(&self) -> serde_json::Value {
        let st = self.state.read();
        let quarantined_count = st.observations.iter().filter(|o| o.quarantined).count();
        let train_count = st
            .observations
            .iter()
            .filter(|o| !o.quarantined && o.partition == Partition::Train)
            .count();
        let val_count = st
            .observations
            .iter()
            .filter(|o| !o.quarantined && o.partition == Partition::Validation)
            .count();
        let active_summary: BTreeMap<String, serde_json::Value> = st
            .active
            .iter()
            .map(|(dom, b)| {
                (
                    dom.clone(),
                    serde_json::json!({
                        "adapter_id": b.adapter_id,
                        "generation": b.generation,
                        "encoder_digest": &b.encoder_digest[..12.min(b.encoder_digest.len())],
                        "labels": b.entries.len(),
                        "bytes": b.estimated_bytes(),
                        "mechanism": b.mechanism,
                        "bank_sha256": &b.bank_sha256[..12.min(b.bank_sha256.len())],
                    }),
                )
            })
            .collect();
        serde_json::json!({
            "tenant": self.tenant,
            "generation": st.generation,
            "observations_total": st.observations.len(),
            "train_observations": train_count,
            "validation_observations": val_count,
            "quarantined_contradictions": quarantined_count,
            "active_domains": active_summary,
            "revoked_digests_count": st.revoked_digests.len(),
        })
    }

    /// Evaluate Choice over `candidates` using the frozen `SemanticCompilerModel` plus
    /// any verified/active `SemanticAdapterBank`, preserving structural & OOD guards.
    pub fn decide_with_active(
        &self,
        model: &SemanticCompilerModel,
        domain: &str,
        query: &str,
        candidates: &[(String, String)],
    ) -> ContinualDecisionOutcome {
        let enc_digest = encoder_digest_of(model);
        let bank = self.active_bank_for(domain, &enc_digest);
        match bank.as_ref() {
            Some(bank) => self.score_governed_bank(model, bank, query, candidates),
            None => self.score_with_bank(model, None, query, candidates),
        }
    }

    pub fn score_with_bank(
        &self,
        model: &SemanticCompilerModel,
        bank: Option<&SemanticAdapterBank>,
        query: &str,
        candidates: &[(String, String)],
    ) -> ContinualDecisionOutcome {
        let mut ordered = candidates.to_vec();
        ordered.sort();
        let candidates = ordered.as_slice();
        let base: SemanticChoiceOutcome = if model.spec.v95.is_some() {
            decide_v95_choice(model, query, candidates)
        } else {
            model.decide(query, candidates)
        };
        let polarity = extract_intent_representation(query).polarity;
        let q_vec = encode_query_vec_cpu(model, query);
        let desc_vecs: BTreeMap<String, Vec<f32>> = candidates
            .iter()
            .map(|(lbl, desc)| (lbl.clone(), encode_query_vec_cpu(model, desc)))
            .collect();
        self.score_with_bank_core(bank, polarity, &q_vec, base, &desc_vecs, candidates)
    }

    /// Score using only the exact independently validated description inventory.
    /// Caller labels are output aliases, never keys into learned memory. The
    /// raw label-based scorer remains the validation/replay primitive.
    pub fn score_bound_bank(
        &self,
        model: &SemanticCompilerModel,
        bank: &SemanticAdapterBank,
        query: &str,
        candidates: &[(String, String)],
    ) -> Option<ContinualDecisionOutcome> {
        if bank.state != ContinualAdapterState::Active
            || !bank.has_exact_digest()
            || bank.tenant != self.tenant
            || bank.encoder_digest != encoder_digest_of(model)
            || bank.verify_integrity().is_err()
            || self.verify_scoring_binding(bank).is_err()
        {
            return None;
        }
        let evidence = bank.validation_evidence.as_ref()?;
        if !evidence.passed
            || evidence.adapter_id != bank.adapter_id
            || evidence.adapter_content_digest != bank.adapter_content_digest
            || evidence.tenant != bank.tenant
            || evidence.domain != bank.domain
            || evidence.task_profile != bank.task_profile
            || evidence.encoder_digest != bank.encoder_digest
            || evidence.capability != bank.capability
        {
            return None;
        }
        let trusted = evidence.bound_candidates.as_ref()?;
        check_binding_candidates(candidates).ok()?;
        if candidates.len() != trusted.len() {
            return None;
        }
        let aliases: BTreeMap<&str, &str> = candidates
            .iter()
            .map(|(label, desc)| (desc.as_str(), label.as_str()))
            .collect();
        let output_labels: BTreeMap<&str, &str> = trusted
            .iter()
            .map(|(label, desc)| Some((label.as_str(), *aliases.get(desc.as_str())?)))
            .collect::<Option<_>>()?;
        // Use the identical inventory and order that passed validation.
        let mut out = self.score_with_bank(model, Some(bank), query, trusted);
        if let Some(label) = out.choice.as_mut() {
            *label = output_labels.get(label.as_str())?.to_string();
        }
        if let Some(label) = out.base_choice.as_mut() {
            *label = output_labels.get(label.as_str())?.to_string();
        }
        for item in &mut out.ranking {
            item.label = output_labels.get(item.label.as_str())?.to_string();
        }
        Some(out)
    }

    /// The active adapter's qualification covers only its bound inventory.
    /// An unmatched inventory must not bypass its abstention/negation guards
    /// by silently falling back to a less restrictive evaluator.
    pub fn score_governed_bank(
        &self,
        model: &SemanticCompilerModel,
        bank: &SemanticAdapterBank,
        query: &str,
        candidates: &[(String, String)],
    ) -> ContinualDecisionOutcome {
        self.score_bound_bank(model, bank, query, candidates)
            .unwrap_or_else(|| {
                let negated =
                    extract_intent_representation(query).polarity == IntentPolarity::ActionNegated;
                ContinualDecisionOutcome {
                    choice: None,
                    abstained: true,
                    reason: if negated {
                        "command_negation_guard"
                    } else {
                        "adapter_candidate_binding_unverified"
                    }
                    .to_string(),
                    confidence: 0.0,
                    margin: 0.0,
                    missing_candidate: true,
                    ambiguous: false,
                    adapted: false,
                    adapter_id: None,
                    adapter_generation: 0,
                    base_choice: None,
                    base_abstained: true,
                    matched_proto_cos: 0.0,
                    hard_neg_penalty_applied: 0.0,
                    ranking: Vec::new(),
                    action_authorized: false,
                }
            })
    }

    /// Evaluate the exact same full production policy from a precomputed `TrustedRuntimeReplayProbe`.
    pub fn score_with_bank_from_probe(
        &self,
        bank: Option<&SemanticAdapterBank>,
        probe: &TrustedRuntimeReplayProbe,
        candidates: &[(String, String)],
    ) -> ContinualDecisionOutcome {
        if probe.verify_inventory(candidates).is_err()
            || bank.is_some_and(|b| b.encoder_digest != probe.encoder_digest)
        {
            return ContinualDecisionOutcome {
                choice: None,
                abstained: true,
                reason: "runtime_replay_binding_unverified".into(),
                confidence: 0.0,
                margin: 0.0,
                missing_candidate: true,
                ambiguous: false,
                adapted: false,
                adapter_id: None,
                adapter_generation: 0,
                base_choice: None,
                base_abstained: true,
                matched_proto_cos: 0.0,
                hard_neg_penalty_applied: 0.0,
                ranking: Vec::new(),
                action_authorized: false,
            };
        }
        let mut ordered = candidates.to_vec();
        ordered.sort();
        self.score_with_bank_core(
            bank,
            probe.intent_polarity,
            &probe.query_vec,
            probe.base_outcome.clone(),
            &probe.candidate_desc_vecs,
            &ordered,
        )
    }

    fn score_with_bank_core(
        &self,
        bank: Option<&SemanticAdapterBank>,
        polarity: IntentPolarity,
        q_vec: &[f32],
        base: SemanticChoiceOutcome,
        desc_vecs: &BTreeMap<String, Vec<f32>>,
        candidates: &[(String, String)],
    ) -> ContinualDecisionOutcome {
        let Some(bank) = bank else {
            return ContinualDecisionOutcome {
                choice: base.choice,
                abstained: base.abstained,
                reason: base.reason,
                confidence: base.confidence,
                margin: base.margin,
                missing_candidate: base.missing_candidate,
                ambiguous: base.ambiguous,
                adapted: false,
                adapter_id: None,
                adapter_generation: 0,
                base_choice: None,
                base_abstained: base.abstained,
                matched_proto_cos: 0.0,
                hard_neg_penalty_applied: 0.0,
                ranking: base.ranking,
                action_authorized: false,
            };
        };

        // Never bypass prompt-injection / negated-command safety guards.
        if polarity == IntentPolarity::ActionNegated || base.reason == "command_negation_guard" {
            return ContinualDecisionOutcome {
                choice: None,
                abstained: true,
                reason: "command_negation_guard".to_string(),
                confidence: 0.99,
                margin: base.margin,
                missing_candidate: false,
                ambiguous: false,
                adapted: false,
                adapter_id: Some(bank.adapter_id.clone()),
                adapter_generation: bank.generation,
                base_choice: base.choice,
                base_abstained: base.abstained,
                matched_proto_cos: 0.0,
                hard_neg_penalty_applied: 0.0,
                ranking: base.ranking,
                action_authorized: false,
            };
        }

        let ood_neg_max = bank
            .ood_negatives
            .iter()
            .map(|v| f64::from(cosine_f32(q_vec, v)))
            .fold(f64::NEG_INFINITY, f64::max);

        // Compute base logit & metadata lookup for candidate labels.
        let mut scored: Vec<(String, f64, f64, f64, f64)> = Vec::with_capacity(candidates.len());
        let mut base_score_map: BTreeMap<String, f64> = BTreeMap::new();
        let mut base_meta_map: BTreeMap<String, &SemanticScoredCandidate> = BTreeMap::new();
        for (idx, r) in base.ranking.iter().enumerate() {
            // Preserve base preference ordering monotonically when prototypes don't cover a class.
            let base_val = r.compatibility_prob.clamp(0.0, 1.0)
                + 0.15 * r.raw_logit.clamp(-2.0, 2.0)
                + (candidates.len().saturating_sub(idx)) as f64 * 1e-4;
            base_score_map.insert(r.label.clone(), base_val);
            base_meta_map.insert(r.label.clone(), r);
        }

        let mut any_adapted = false;
        for (lbl, _desc) in candidates {
            let base_s = base_score_map.get(lbl).copied().unwrap_or(0.0);
            let d_sim = desc_vecs
                .get(lbl)
                .map_or(0.0, |dv| f64::from(cosine_f32(q_vec, dv)));
            let prior_s = base_s + 0.35 * d_sim;
            if let Some(mem) = bank.entries.get(lbl) {
                any_adapted = true;
                let n = mem.support_count as f64;
                let rel_w = (n / (n + self.config.reliability_prior_k)).clamp(0.15, 0.95);
                let cent_sim = f64::from(cosine_f32(q_vec, &mem.centroid));
                let sub_sim = mem
                    .sub_prototypes
                    .iter()
                    .map(|p| f64::from(cosine_f32(q_vec, p)))
                    .fold(cent_sim, f64::max);
                let proto_sim = 0.50 * cent_sim + 0.50 * sub_sim;
                let neg_sim = mem
                    .hard_negatives
                    .iter()
                    .map(|nv| f64::from(cosine_f32(q_vec, nv)))
                    .fold(0.0_f64, f64::max)
                    .max(0.0);
                let neg_pen = if neg_sim > 0.58 {
                    self.config.hard_neg_penalty * (neg_sim - 0.58)
                } else {
                    0.0
                };
                // Gate continual boost against partial domain coverage so unobserved classes keep zero-shot prior rank.
                let cov_ratio =
                    (bank.entries.len() as f64 / candidates.len().max(1) as f64).clamp(0.0, 1.0);
                let cov_gap = (1.0 - cov_ratio).max(0.0);
                let boost_floor = if cov_gap > 0.05 {
                    self.config.proto_accept_floor + 0.16 * cov_gap
                } else {
                    0.15
                };
                let act_sim = (proto_sim - boost_floor).max(0.0);
                let delta = self.config.proto_logit_weight * rel_w * act_sim - neg_pen;
                scored.push((lbl.clone(), prior_s + delta, proto_sim, cent_sim, neg_pen));
            } else {
                // Zero-shot description fallback stays on exact shared `prior_s` scale without collapse.
                scored.push((lbl.clone(), prior_s, d_sim, d_sim, 0.0));
            }
        }
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let Some((top_lbl, top_score, top_proto_cos, top_cent_cos, top_neg_pen)) =
            scored.first().cloned()
        else {
            return ContinualDecisionOutcome {
                choice: None,
                abstained: true,
                reason: "empty_candidates".to_string(),
                confidence: 0.0,
                margin: 0.0,
                missing_candidate: true,
                ambiguous: false,
                adapted: false,
                adapter_id: Some(bank.adapter_id.clone()),
                adapter_generation: bank.generation,
                base_choice: base.choice,
                base_abstained: base.abstained,
                matched_proto_cos: 0.0,
                hard_neg_penalty_applied: 0.0,
                ranking: Vec::new(),
                action_authorized: false,
            };
        };

        let second_score = scored.get(1).map(|x| x.1).unwrap_or(top_score - 1.0);
        let raw_margin = (top_score - second_score).max(0.0);
        let second_proto_cos = scored
            .iter()
            .skip(1)
            .map(|x| x.2)
            .fold(f64::NEG_INFINITY, f64::max);
        let proto_margin = if second_proto_cos.is_finite() {
            top_proto_cos - second_proto_cos
        } else {
            top_proto_cos
        };
        let max_s = top_score;
        let exps: Vec<f64> = scored
            .iter()
            .map(|s| ((s.1 - max_s) / 0.25).exp())
            .collect();
        let sum_e: f64 = exps.iter().sum::<f64>().max(1e-9);
        let top_prob = exps[0] / sum_e;
        let second_prob = exps.get(1).copied().unwrap_or(0.0) / sum_e;
        let prob_margin = (top_prob - second_prob).max(0.0);

        let ranking: Vec<SemanticScoredCandidate> = scored
            .iter()
            .zip(exps.iter())
            .map(|((lbl, sc, p_sim, _c_sim, n_pen), e)| {
                let meta = base_meta_map.get(lbl).copied();
                SemanticScoredCandidate {
                    label: lbl.clone(),
                    description_sha256: meta
                        .map(|m| m.description_sha256.clone())
                        .unwrap_or_else(|| sha256_hex(lbl.as_bytes())),
                    raw_logit: *sc,
                    compatibility_prob: e / sum_e,
                    dense_cosine: *p_sim,
                    maxsim_coverage: meta.map_or(0.0, |m| m.maxsim_coverage),
                    lexical_support: meta.map_or(0.0, |m| m.lexical_support),
                    role_penalty: *n_pen,
                    features: meta.map_or([0.0; NUM_PAIRWISE_FEATURES], |m| m.features),
                }
            })
            .collect();

        // Reliability & OOD safety check:
        // Accept adapted prediction only if centroid and sub-prototype similarity clear explicit
        // compactness floors, inter-class prototype margin separates from sibling clusters, and
        // query is closer to class memory than explicit OOD negatives.
        let ood_blocked = !bank.ood_negatives.is_empty() && ood_neg_max >= top_proto_cos - 0.04;
        let proto_covers_top = bank.entries.contains_key(&top_lbl);
        let cov_ratio =
            (bank.entries.len() as f64 / candidates.len().max(1) as f64).clamp(0.0, 1.0);
        let cov_gap = (1.0 - cov_ratio).max(0.0);
        let base_floor = if proto_covers_top && bank.entries[&top_lbl].support_count >= 3 {
            self.config.proto_accept_floor
        } else {
            self.config.proto_accept_floor + 0.04
        };
        let eff_floor = base_floor + 0.16 * cov_gap;
        let accepted = if !any_adapted {
            !base.abstained
        } else if proto_covers_top {
            let mem = &bank.entries[&top_lbl];
            let dense_domain_adapted = cov_ratio >= 0.80 && mem.support_count >= 5;
            let adapted_floor = if dense_domain_adapted {
                let intra_floor = if mem.intra_p15_cos > 0.0 {
                    (f64::from(mem.intra_p15_cos) - 0.04).clamp(0.54, 0.72)
                } else {
                    eff_floor
                };
                eff_floor
                    .max(intra_floor)
                    .max(if base.abstained { 0.64 } else { 0.61 })
            } else {
                eff_floor
            };
            let min_proto_sep = if dense_domain_adapted { 0.095 } else { -1.0 };
            !ood_blocked
                && top_proto_cos >= adapted_floor
                && top_cent_cos >= adapted_floor * 0.84
                && proto_margin >= min_proto_sep
                && raw_margin >= self.config.min_margin_floor
                && top_neg_pen < 0.35
        } else {
            !base.abstained && !ood_blocked && raw_margin >= self.config.min_margin_floor
        };

        let confidence = if accepted {
            let proto_excess = ((top_proto_cos - eff_floor) / 0.22).clamp(0.0, 1.0);
            let margin_strength = (raw_margin / 0.45).clamp(0.0, 1.0);
            let proto_conf = (0.48 + 0.34 * proto_excess + 0.17 * margin_strength).clamp(0.0, 0.99);
            (0.40 * top_prob + 0.60 * proto_conf).clamp(0.0, 0.99)
        } else {
            (1.0 - top_proto_cos.clamp(0.0, 0.95)).clamp(0.4, 0.99)
        };

        let reason = if accepted {
            if base.abstained || base.choice.as_deref() != Some(top_lbl.as_str()) {
                "continual_semantic_adapted".to_string()
            } else {
                base.reason
            }
        } else if ood_blocked {
            "continual_ood_negative_blocked".to_string()
        } else {
            "continual_semantic_abstained".to_string()
        };

        ContinualDecisionOutcome {
            choice: accepted.then_some(top_lbl),
            abstained: !accepted,
            reason,
            confidence,
            margin: prob_margin,
            missing_candidate: !accepted,
            ambiguous: !accepted && raw_margin < self.config.min_margin_floor,
            adapted: any_adapted && proto_covers_top,
            adapter_id: Some(bank.adapter_id.clone()),
            adapter_generation: bank.generation,
            base_choice: base.choice,
            base_abstained: base.abstained,
            matched_proto_cos: top_proto_cos,
            hard_neg_penalty_applied: top_neg_pen,
            ranking,
            action_authorized: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic_compiler::{train_semantic_model, ContrastiveGroup, SemanticTrainConfig};

    fn test_temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "alr_continual_sem_{tag}_{}_{}",
            std::process::id(),
            &sha256_hex(now_iso8601().as_bytes())[..8]
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    #[test]
    fn c72_continual_store_rejects_foreign_tenant_and_oversize_snapshot() {
        let root = test_temp_dir("c72-bounds");
        let dir = root.join("semantic_continual").join("tenant-a");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        let foreign = PersistedContinualState::empty("tenant-b");
        std::fs::write(&path, serde_json::to_vec(&foreign).unwrap()).unwrap();
        assert!(
            ContinualSemanticStore::open(&root, "tenant-a", SemanticAdapterConfig::default())
                .is_err()
        );
        let valid = serde_json::to_vec(&PersistedContinualState::empty("tenant-a")).unwrap();
        std::fs::write(&path, &valid).unwrap();
        assert!(
            ContinualSemanticStore::open(&root, "tenant-a", SemanticAdapterConfig::default())
                .is_ok()
        );
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap();
        assert!(
            ContinualSemanticStore::open(&root, "tenant-a", SemanticAdapterConfig::default())
                .is_err()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn c73_persisted_candidate_observation_and_sequence_integrity() {
        let root = test_temp_dir("c73-inventory");
        let cfg = SemanticAdapterConfig::default();
        let store = ContinualSemanticStore::open(&root, "tenant-a", cfg.clone()).unwrap();
        let model = mini_model(73);
        for text in [
            "block stolen bank card",
            "freeze lost physical card",
            "disable stolen plastic immediately",
        ] {
            store
                .ingest_observation(
                    &model,
                    SemanticObservationInput {
                        domain: "banking",
                        text,
                        label: Some("freeze_card"),
                        wrong_label: None,
                        source: SupervisionSource::RealTeacher,
                        actor: "teacher",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .unwrap();
        }
        let bank = store
            .compile_shadow_candidate(&model, "banking", "proposer", None)
            .unwrap();
        let path = root.join("semantic_continual/tenant-a/state.json");
        let original = std::fs::read(&path).unwrap();
        drop(store);
        for mutation in 0..4 {
            let mut state: PersistedContinualState = serde_json::from_slice(&original).unwrap();
            match mutation {
                0 => state.candidates.get_mut("banking").unwrap()[0].bank_sha256 = "broken".into(),
                1 => state
                    .candidates
                    .get_mut("banking")
                    .unwrap()
                    .push(bank.clone()),
                2 => state.observations.push(state.observations[0].clone()),
                _ => state.observations[0].text_preview = Some("tampered".into()),
            }
            std::fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
            assert!(ContinualSemanticStore::open(&root, "tenant-a", cfg.clone()).is_err());
        }
        let mut state: PersistedContinualState = serde_json::from_slice(&original).unwrap();
        state.sequence = 0;
        state
            .used_evidence_digests
            .insert("historical-evidence".into(), "semadp-banking-s999".into());
        std::fs::write(&path, serde_json::to_vec(&state).unwrap()).unwrap();
        let store = ContinualSemanticStore::open(&root, "tenant-a", cfg).unwrap();
        let next = store
            .compile_shadow_candidate(&model, "banking", "proposer", None)
            .unwrap();
        assert_eq!(next.adapter_id, "semadp-banking-s1000");
        drop(store);
        std::fs::remove_dir_all(root).unwrap();
    }

    fn mini_model(seed: u64) -> SemanticCompilerModel {
        let groups = vec![
            ContrastiveGroup {
                query: "two duplicate charges appeared on my debit statement".into(),
                candidate_descriptions: vec![
                    "Customer reports duplicate charge on card statement".into(),
                    "Customer asks to reset online portal password".into(),
                ],
                positive_index: Some(0),
                teacher_probs: None,
            },
            ContrastiveGroup {
                query: "cannot log in portal says password invalid".into(),
                candidate_descriptions: vec![
                    "Customer reports duplicate charge on card statement".into(),
                    "Customer asks to reset online portal password".into(),
                ],
                positive_index: Some(1),
                teacher_probs: None,
            },
            ContrastiveGroup {
                query: "transfer funds to another account immediately".into(),
                candidate_descriptions: vec![
                    "Customer wants to send an outgoing bank transfer".into(),
                    "Customer asks to inspect account statements".into(),
                ],
                positive_index: Some(0),
                teacher_probs: None,
            },
        ];
        train_semantic_model(
            &groups,
            None,
            &[],
            &SemanticTrainConfig {
                dim: 32,
                epochs: 6,
                subword_buckets: 256,
                seed,
                ..SemanticTrainConfig::default()
            },
        )
        .expect("train test semantic model")
    }

    #[test]
    fn c88_scoring_digest_binds_all_five_operands_not_training_budgets() {
        let cfg = SemanticAdapterConfig::default();
        let digest = cfg.scoring_digest().unwrap();
        for i in 0..5 {
            let mut altered = cfg.clone();
            let operand = match i {
                0 => &mut altered.reliability_prior_k,
                1 => &mut altered.proto_logit_weight,
                2 => &mut altered.hard_neg_penalty,
                3 => &mut altered.proto_accept_floor,
                _ => &mut altered.min_margin_floor,
            };
            *operand = f64::from_bits(operand.to_bits() ^ 1);
            assert_ne!(altered.scoring_digest().unwrap(), digest);
        }
        let mut budgets = cfg.clone();
        budgets.max_labels += 1;
        budgets.max_observations += 1;
        assert_eq!(budgets.scoring_digest().unwrap(), digest);
        for invalid in [f64::NAN, f64::INFINITY, -0.01, 1.01] {
            let mut altered = cfg.clone();
            altered.proto_accept_floor = invalid;
            assert!(altered.scoring_digest().is_err());
        }
    }

    #[test]
    fn continual_semantic_governed_lifecycle_persistence_and_rollback() {
        let root = test_temp_dir("lifecycle");
        let model = mini_model(7);
        let cfg = SemanticAdapterConfig {
            proto_accept_floor: 0.52,
            min_margin_floor: 0.005,
            ..SemanticAdapterConfig::default()
        };
        let store = ContinualSemanticStore::open(&root, "tenant-a", cfg.clone()).expect("open");

        let cands = vec![
            (
                "freeze_card".to_string(),
                "Freeze lost physical credit card".to_string(),
            ),
            (
                "wire_hold".to_string(),
                "Incoming international wire transfer on hold".to_string(),
            ),
        ];

        // Train items + Validation items for two distinct classes
        for txt in [
            "lock my plastic card someone stole my wallet",
            "block lost credit card right away",
            "freeze stolen mastercard immediately",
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
                        actor: "teacher-1",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .expect("ingest freeze train");
        }
        for txt in [
            "overseas remittance payment stuck pending clearance",
            "international wire stuck awaiting compliance release",
            "cross border bank transfer held in verification",
        ] {
            store
                .ingest_observation(
                    &model,
                    SemanticObservationInput {
                        domain: "banking",
                        text: txt,
                        label: Some("wire_hold"),
                        wrong_label: None,
                        source: SupervisionSource::RealTeacher,
                        actor: "teacher-1",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .expect("ingest wire train");
        }
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "banking",
                    text: "lock stolen plastic card today",
                    label: Some("freeze_card"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "reviewer-1",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: true,
                },
            )
            .expect("ingest val 1");
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "banking",
                    text: "overseas bank remittance stuck in hold",
                    label: Some("wire_hold"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "reviewer-1",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: true,
                },
            )
            .expect("ingest val 2");

        let shadow = store
            .compile_shadow_candidate(&model, "banking", "proposer-alice", None)
            .expect("compile shadow");
        assert_eq!(shadow.state, ContinualAdapterState::Shadow);
        // Active is still empty while only Shadow exists
        assert!(store
            .active_bank_for("banking", &encoder_digest_of(&model))
            .is_none());
        // Cannot skip Validation -> Active directly
        assert!(store
            .promote_candidate("banking", &shadow.adapter_id, "promoter-carol")
            .is_err());
        // Same principal cannot self-validate
        assert!(store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    heldout_ood: &["weather forecast sunshine clouds".to_string()],
                    requested_min_accuracy: Some(0.5),
                    requested_max_ood_far: Some(0.2),
                    ..SemanticValidationRequest::bound(
                        "banking",
                        &shadow.adapter_id,
                        "proposer-alice",
                        "default",
                        "val-banking",
                        "sha-banking",
                        "validation",
                        "eval-1",
                        "rev-1",
                        &cands,
                    )
                },
            )
            .is_err());

        let validated = store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    heldout_ood: &[
                        "weather forecast sunshine thunderstorm clouds tomorrow".to_string()
                    ],
                    requested_min_accuracy: Some(0.5),
                    requested_max_ood_far: Some(0.0),
                    ..SemanticValidationRequest::bound(
                        "banking",
                        &shadow.adapter_id,
                        "validator-bob",
                        "default",
                        "val-banking",
                        "sha-banking",
                        "validation",
                        "eval-1",
                        "rev-1",
                        &cands,
                    )
                },
            )
            .expect("validate shadow");
        assert_eq!(
            validated.state,
            ContinualAdapterState::Validated,
            "unexpected validation evidence: {:?}",
            validated.validation_evidence
        );
        let ev = validated.validation_evidence.as_ref().unwrap();
        assert_eq!(ev.qualification_status, "qualified");
        assert_eq!(ev.ood_samples, 1);

        // Reopen the persisted validated candidate with a one-bit change in
        // scoring policy. Promotion must not consume a generation or write.
        let mut drift = cfg.clone();
        drift.min_margin_floor = f64::from_bits(drift.min_margin_floor.to_bits() ^ 1);
        let stale = ContinualSemanticStore::open(&root, "tenant-a", drift.clone()).unwrap();
        let before = std::fs::read(root.join("semantic_continual/tenant-a/state.json")).unwrap();
        assert!(stale
            .promote_candidate("banking", &shadow.adapter_id, "promoter-carol")
            .is_err());
        assert_eq!(
            std::fs::read(root.join("semantic_continual/tenant-a/state.json")).unwrap(),
            before
        );
        drop(stale);

        let active = store
            .promote_candidate("banking", &shadow.adapter_id, "promoter-carol")
            .expect("promote validated");
        assert_eq!(active.state, ContinualAdapterState::Active);
        // C89: neither governed memory nor a replay probe can cross a
        // model identity after changing a byte beyond the old prefix hash.
        let mut other_encoder = model.clone();
        assert!(other_encoder.subword_q.len() > 256);
        *other_encoder.subword_q.last_mut().unwrap() ^= 1;
        assert_ne!(encoder_digest_of(&other_encoder), encoder_digest_of(&model));
        assert!(store
            .score_bound_bank(
                &other_encoder,
                &active,
                "lock stolen credit card right away",
                &cands
            )
            .is_none());
        let incompatible_probe = capture_runtime_replay_probe(
            &other_encoder,
            "lock stolen credit card right away",
            &cands,
            Some("freeze_card"),
            false,
        );
        let incompatible =
            store.score_with_bank_from_probe(Some(&active), &incompatible_probe, &cands);
        assert!(incompatible.abstained && !incompatible.action_authorized);
        let stale = ContinualSemanticStore::open(&root, "tenant-a", drift).unwrap();
        let rejected = stale.decide_with_active(
            &model,
            "banking",
            "lock stolen credit card right away",
            &cands,
        );
        assert!(rejected.abstained && !rejected.action_authorized && rejected.adapter_id.is_none());
        drop(stale);
        let mut unbound = active.clone();
        let ev = unbound.validation_evidence.as_mut().unwrap();
        ev.scoring_digest = None;
        ev.evidence_digest = ev.compute_evidence_digest();
        unbound.seal().unwrap();
        assert!(unbound.verify_integrity().is_ok());
        assert!(store.verify_scoring_binding(&unbound).is_err());
        assert!(store
            .score_bound_bank(
                &model,
                &unbound,
                "lock stolen credit card right away",
                &cands
            )
            .is_none());
        let mut altered = active.clone();
        altered.validation_evidence.as_mut().unwrap().scoring_digest = Some("0".repeat(64));
        assert!(altered.verify_integrity().is_err());

        // C87: all score-affecting numeric fields are exact, not rounded.
        assert!(active.has_exact_digest());
        let next_bit = |x: f32| f32::from_bits(x.to_bits() ^ 1);
        for mutation in 0..9 {
            let mut changed = active.clone();
            let memory = changed.entries.values_mut().next().unwrap();
            match mutation {
                0 => memory.centroid[0] = next_bit(memory.centroid[0]),
                1 => memory.intra_p15_cos = next_bit(memory.intra_p15_cos),
                2 => memory.intra_mean_cos = next_bit(memory.intra_mean_cos),
                3 => memory.sub_prototypes[0][0] = next_bit(memory.sub_prototypes[0][0]),
                4 => memory.centroid[0] = f32::NAN,
                5 => {
                    memory.centroid.pop();
                }
                6 => changed.digest_version = 1,
                7 => changed.digest_version = 255,
                _ => changed.adapter_content_digest.clear(),
            }
            assert!(changed.verify_integrity().is_err(), "mutation {mutation}");
        }
        for mutation in 0..2 {
            let mut changed = active.clone();
            let ev = changed.validation_evidence.as_mut().unwrap();
            if mutation == 0 {
                ev.accuracy = f64::from_bits(ev.accuracy.to_bits() ^ 1);
            } else {
                let p = ev.effective_policy.as_mut().unwrap();
                p.min_accuracy = f64::from_bits(p.min_accuracy.to_bits() ^ 1);
            }
            assert!(changed.verify_integrity().is_err());
        }
        let roundtrip: SemanticAdapterBank =
            serde_json::from_slice(&serde_json::to_vec(&active).unwrap()).unwrap();
        roundtrip.verify_integrity().unwrap();
        assert_eq!(roundtrip.bank_sha256, active.bank_sha256);
        // Legacy digests are readable but cannot activate governed scoring.
        // Manufacture a version-1 fixture, not a migration of persisted data.
        let mut old = active.clone();
        old.digest_version = 1;
        old.adapter_content_digest = old.compute_content_digest().unwrap();
        let ev = old.validation_evidence.as_mut().unwrap();
        ev.adapter_content_digest = old.adapter_content_digest.clone();
        ev.evidence_digest = ev.compute_evidence_digest();
        old.seal().unwrap();
        let mut legacy_json = serde_json::to_value(&old).unwrap();
        legacy_json
            .as_object_mut()
            .unwrap()
            .remove("digest_version");
        let old: SemanticAdapterBank = serde_json::from_value(legacy_json).unwrap();
        old.verify_integrity().unwrap();
        assert!(!old.has_exact_digest());
        assert!(store
            .score_bound_bank(&model, &old, "lock stolen credit card right away", &cands)
            .is_none());
        let denied =
            store.score_governed_bank(&model, &old, "lock stolen credit card right away", &cands);
        assert!(denied.abstained && !denied.action_authorized);

        let out_before = store.decide_with_active(
            &model,
            "banking",
            "lock stolen credit card right away",
            &cands,
        );
        assert_eq!(out_before.choice.as_deref(), Some("freeze_card"));
        assert!(out_before.adapted);
        assert!(!out_before.action_authorized);

        // C86: actual adaptation survives arbitrary aliases, including
        // swapping the original labels, and reversing the supplied order.
        let query = "lock stolen credit card right away";
        let renamed: Vec<_> = cands
            .iter()
            .rev()
            .enumerate()
            .map(|(i, (_, desc))| (format!("opaque_{i}"), desc.clone()))
            .collect();
        let mapped = store
            .score_bound_bank(&model, &active, query, &renamed)
            .unwrap();
        let winning_description = cands
            .iter()
            .find(|(label, _)| Some(label.as_str()) == out_before.choice.as_deref())
            .unwrap()
            .1
            .as_str();
        let alias = renamed
            .iter()
            .find(|(_, desc)| desc == winning_description)
            .unwrap()
            .0
            .as_str();
        assert_eq!(mapped.choice.as_deref(), Some(alias));
        assert!(mapped.adapted);
        assert_eq!(mapped.confidence.to_bits(), out_before.confidence.to_bits());
        assert_eq!(mapped.margin.to_bits(), out_before.margin.to_bits());
        assert!(!mapped.action_authorized);
        let mut changed = cands.clone();
        changed[0].1.push_str(" but not stolen");
        assert!(store
            .score_bound_bank(&model, &active, query, &changed)
            .is_none());
        assert!(store
            .score_bound_bank(&model, &active, query, &cands[..1])
            .is_none());
        let mut duplicate = cands.clone();
        duplicate[1].1 = duplicate[0].1.to_uppercase();
        assert!(store
            .score_bound_bank(&model, &active, query, &duplicate)
            .is_none());
        let mut tampered = active.clone();
        tampered
            .validation_evidence
            .as_mut()
            .unwrap()
            .bound_candidates
            .as_mut()
            .unwrap()[0]
            .1
            .push('!');
        assert!(tampered.verify_integrity().is_err());
        assert!(store
            .score_bound_bank(&model, &tampered, query, &cands)
            .is_none());
        let mut legacy = active.clone();
        let ev = legacy.validation_evidence.as_mut().unwrap();
        ev.bound_candidates = None;
        ev.evidence_digest = ev.compute_evidence_digest();
        legacy.seal().unwrap();
        assert!(legacy.verify_integrity().is_ok());
        assert!(store
            .score_bound_bank(&model, &legacy, query, &cands)
            .is_none());

        // Simulated restart from disk
        drop(store);
        let reopened = ContinualSemanticStore::open(&root, "tenant-a", cfg).expect("reopen");
        let reloaded_bank = reopened
            .active_bank_for("banking", &encoder_digest_of(&model))
            .expect("active reloaded after restart");
        assert_eq!(reloaded_bank.adapter_id, active.adapter_id);
        let out_after = reopened.decide_with_active(
            &model,
            "banking",
            "lock stolen credit card right away",
            &cands,
        );
        assert_eq!(out_after.choice, out_before.choice);
        assert_eq!(out_after.adapter_id, out_before.adapter_id);
        let after_alias = reopened
            .score_bound_bank(&model, &reloaded_bank, query, &renamed)
            .unwrap();
        assert_eq!(after_alias.choice, mapped.choice);
        assert_eq!(
            after_alias.confidence.to_bits(),
            mapped.confidence.to_bits()
        );

        // Atomic rollback clears active back to zero-shot when no prior active exists
        let restored = reopened
            .rollback_domain("banking", "promoter-carol")
            .expect("rollback");
        assert!(restored.is_none());
        assert!(reopened
            .active_bank_for("banking", &encoder_digest_of(&model))
            .is_none());

        // Promote a new candidate, then revoke and verify re-promotion fails
        let shadow2 = reopened
            .compile_shadow_candidate(&model, "banking", "proposer-alice", None)
            .expect("compile 2");
        reopened
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    heldout_ood: &["quantum gravity telescope calibration".to_string()],
                    requested_min_accuracy: Some(0.5),
                    requested_max_ood_far: Some(0.2),
                    ..SemanticValidationRequest::bound(
                        "banking",
                        &shadow2.adapter_id,
                        "validator-bob",
                        "default",
                        "val-banking",
                        "sha-banking",
                        "validation",
                        "eval-1",
                        "rev-1",
                        &cands,
                    )
                },
            )
            .expect("validate 2");
        let act2 = reopened
            .promote_candidate("banking", &shadow2.adapter_id, "promoter-carol")
            .expect("promote 2");
        let revoked_pairs = reopened
            .revoke_domain("banking", "sec-admin", "stale policy")
            .expect("revoke");
        assert!(!revoked_pairs.is_empty());
        assert!(reopened
            .active_bank_for("banking", &encoder_digest_of(&model))
            .is_none());
        assert!(reopened
            .promote_candidate("banking", &act2.adapter_id, "promoter-carol")
            .is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn continual_semantic_conflict_quarantine_correction_and_hard_negatives() {
        let root = test_temp_dir("quarantine");
        let model = mini_model(13);
        let store =
            ContinualSemanticStore::open(&root, "tenant-b", SemanticAdapterConfig::default())
                .expect("open");

        let (id1, _, q1) = store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "support",
                    text: "my package box arrived crushed and broken",
                    label: Some("damaged_parcel"),
                    wrong_label: None,
                    source: SupervisionSource::RealTeacher,
                    actor: "teacher-1",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .expect("ingest 1");
        assert!(!q1);

        // Conflicting label at same authority rank quarantines cleanly rather than overwriting
        let (id2, _, q2) = store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "support",
                    text: "my package box arrived crushed and broken",
                    label: Some("billing_refund"),
                    wrong_label: None,
                    source: SupervisionSource::RealTeacher,
                    actor: "teacher-2",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .expect("ingest conflict");
        assert_eq!(id1, id2);
        assert!(q2);

        // Compiling must exclude quarantined rows -> fails when only quarantined observation exists
        assert!(store
            .compile_shadow_candidate(&model, "support", "proposer-a", None)
            .is_err());

        // Explicit higher-authority human correction with `wrong_label` resolves quarantine and stores hard negative
        let (_, _, q3) = store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "support",
                    text: "my package box arrived crushed and broken",
                    label: Some("packaging_claim"),
                    wrong_label: Some("damaged_parcel"),
                    source: SupervisionSource::HumanVerified,
                    actor: "human-supervisor",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .expect("explicit correction");
        assert!(!q3);

        // Also seed a genuine `damaged_parcel` positive so the demoted wrong_label populates hard_negatives
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "support",
                    text: "shipment water damage ruined electronics inside",
                    label: Some("damaged_parcel"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "human-supervisor",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .expect("ingest genuine damaged_parcel");

        let bank = store
            .compile_shadow_candidate(&model, "support", "proposer-a", None)
            .expect("compile after correction");
        assert!(bank.entries.contains_key("packaging_claim"));
        assert_eq!(bank.entries["damaged_parcel"].hard_negatives.len(), 1);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn continual_semantic_isolation_budget_and_command_negation_guard() {
        let root = test_temp_dir("isolation_budget");
        let model_a = mini_model(19);
        let model_b = mini_model(99);
        let cfg = SemanticAdapterConfig {
            max_labels: 2,
            proto_accept_floor: 0.25,
            min_margin_floor: 0.001,
            ..SemanticAdapterConfig::default()
        };
        let store = ContinualSemanticStore::open(&root, "tenant-c", cfg).expect("open");

        for (lbl, txt, rep) in [
            ("alpha", "alpha issue invoice receipt", 3usize),
            ("beta", "beta issue shipping delay", 1usize),
            ("gamma", "gamma issue coupon code", 2usize),
        ] {
            for i in 0..rep {
                let sample = format!("{txt} sample {i}");
                store
                    .ingest_observation(
                        &model_a,
                        SemanticObservationInput {
                            domain: "commerce",
                            text: &sample,
                            label: Some(lbl),
                            wrong_label: None,
                            source: SupervisionSource::HumanVerified,
                            actor: "auditor",
                            explicit_partition: Some(Partition::Train),
                            persist_preview: true,
                        },
                    )
                    .expect("ingest budget class");
            }
        }

        let bank = store
            .compile_shadow_candidate(&model_a, "commerce", "proposer-1", None)
            .expect("compile budgeted bank");
        // Budget cap max_labels=2 kept alpha(3) & gamma(2) and evicted beta(1)
        assert_eq!(bank.entries.len(), 2);
        assert!(bank.entries.contains_key("alpha"));
        assert!(bank.entries.contains_key("gamma"));
        assert!(!bank.entries.contains_key("beta"));

        let cands = vec![
            (
                "alpha".to_string(),
                "Alpha billing invoice receipt".to_string(),
            ),
            (
                "gamma".to_string(),
                "Gamma discount coupon code".to_string(),
            ),
        ];
        // Empty held-out validation + empty OOD must FAIL closed (cannot authorize promotion).
        let rejected = store
            .validate_candidate(
                &model_a,
                SemanticValidationRequest::bound(
                    "commerce",
                    &bank.adapter_id,
                    "validator-2",
                    "default",
                    "ds-empty",
                    "sha-empty",
                    "validation",
                    "eval-1",
                    "rev-1",
                    &cands,
                ),
            )
            .expect("returns explicit unqualified result");
        assert_eq!(rejected.state, ContinualAdapterState::RolledBack);
        assert!(
            !rejected.validation_evidence.as_ref().unwrap().passed,
            "empty validation must never pass"
        );
        assert!(
            store
                .promote_candidate("commerce", &bank.adapter_id, "promoter-3")
                .is_err(),
            "failed candidate must not promote"
        );

        // Compile fresh shadow adapter and validate with genuine external held-out validation & OOD.
        let bank2 = store
            .compile_shadow_candidate(&model_a, "commerce", "proposer-1", None)
            .expect("compile second bank");
        let ext_val = vec![
            ValidationSampleInput {
                text: "alpha billing receipt invoice problem".into(),
                label: "alpha".into(),
                is_ood: false,
            },
            ValidationSampleInput {
                text: "gamma voucher coupon discount inquiry".into(),
                label: "gamma".into(),
                is_ood: false,
            },
        ];
        let val_ok = store
            .validate_candidate(
                &model_a,
                SemanticValidationRequest {
                    external_val_rows: &ext_val,
                    heldout_ood: &["volcanic eruption seismology observatory report".to_string()],
                    requested_min_accuracy: Some(0.5),
                    requested_max_ood_far: Some(0.2),
                    ..SemanticValidationRequest::bound(
                        "commerce",
                        &bank2.adapter_id,
                        "validator-2",
                        "default",
                        "commerce-val",
                        "sha-commerce-val",
                        "validation",
                        "eval-1",
                        "rev-1",
                        &cands,
                    )
                },
            )
            .expect("validate with genuine heldout");
        assert_eq!(val_ok.state, ContinualAdapterState::Validated);
        store
            .promote_candidate("commerce", &bank2.adapter_id, "promoter-3")
            .expect("promote");

        // Domain & encoder_digest isolation
        assert!(store
            .active_bank_for("other_domain", &encoder_digest_of(&model_a))
            .is_none());
        assert!(store
            .active_bank_for("commerce", &encoder_digest_of(&model_b))
            .is_none());
        assert!(store
            .active_bank_for("commerce", &encoder_digest_of(&model_a))
            .is_some());

        // Negated command protection never bypassed even with active continual adapter
        let guarded = store.decide_with_active(
            &model_a,
            "commerce",
            "please do not cancel my subscription",
            &[
                (
                    "cancel_plan".into(),
                    "Permanently cancel user subscription".into(),
                ),
                (
                    "keep_plan".into(),
                    "Preserve active user subscription".into(),
                ),
            ],
        );
        assert!(guarded.abstained);
        assert_eq!(guarded.reason, "command_negation_guard");
        assert!(!guarded.action_authorized);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn p0_security_empty_val_missing_ood_vector_only_weak_policy_replay_and_contamination() {
        let root = test_temp_dir("p0_core_security");
        let model = mini_model(7);
        let cfg = SemanticAdapterConfig {
            proto_accept_floor: 0.52,
            min_margin_floor: 0.005,
            validation_policy: SemanticValidationPolicy {
                min_validation_samples: 2,
                min_ood_samples: 2,
                min_accuracy: 0.60,
                max_ood_far: 0.15,
                require_full_runtime_eval: true,
                forbid_replay: true,
                enforce_train_val_disjoint_families: true,
            },
            ..SemanticAdapterConfig::default()
        };
        let store = ContinualSemanticStore::open(&root, "tenant-sec", cfg).expect("open");

        let cands = vec![
            (
                "freeze_card".to_string(),
                "Freeze lost physical credit card".to_string(),
            ),
            (
                "wire_hold".to_string(),
                "Incoming international wire transfer held".to_string(),
            ),
        ];

        for txt in [
            "lock my stolen plastic card right away",
            "freeze lost mastercard debit immediately",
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
                        actor: "proposer-1",
                        explicit_partition: Some(Partition::Train),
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
                    text: "overseas bank remittance transfer stuck in hold",
                    label: Some("wire_hold"),
                    wrong_label: None,
                    source: SupervisionSource::RealTeacher,
                    actor: "proposer-1",
                    explicit_partition: Some(Partition::Train),
                    persist_preview: true,
                },
            )
            .unwrap();

        // 1. Train -> Val relabeling / family contamination blocked
        assert!(store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "banking",
                    text: "LOCK MY STOLEN PLASTIC CARD RIGHT AWAY!",
                    label: Some("freeze_card"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "validator-2",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: true,
                },
            )
            .is_err());

        // 2. Weak caller threshold & invalid NaN rejected
        let sh1 = store
            .compile_shadow_candidate(&model, "banking", "proposer-1", None)
            .unwrap();
        assert!(store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    requested_min_accuracy: Some(0.10),
                    ..SemanticValidationRequest::bound(
                        "banking",
                        &sh1.adapter_id,
                        "validator-2",
                        "default",
                        "ds1",
                        "sha1",
                        "val",
                        "e",
                        "r",
                        &cands,
                    )
                },
            )
            .is_err());
        assert!(store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    requested_max_ood_far: Some(f64::NAN),
                    ..SemanticValidationRequest::bound(
                        "banking",
                        &sh1.adapter_id,
                        "validator-2",
                        "default",
                        "ds1",
                        "sha1",
                        "val",
                        "e",
                        "r",
                        &cands,
                    )
                },
            )
            .is_err());

        // 3. Vector-only validation without preview or runtime replay probe refused!
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "banking",
                    text: "block misplaced credit card debit urgently",
                    label: Some("freeze_card"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "validator-2",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: false,
                },
            )
            .unwrap();
        store
            .ingest_observation(
                &model,
                SemanticObservationInput {
                    domain: "banking",
                    text: "foreign remittance transfer awaiting compliance desk",
                    label: Some("wire_hold"),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "validator-2",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: false,
                },
            )
            .unwrap();
        let vec_only_fail = store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    heldout_ood: &[
                        "mountain glacier skiing snowfall conditions".to_string(),
                        "orchestra symphonic violin concert rehearsal".to_string(),
                    ],
                    ..SemanticValidationRequest::bound(
                        "banking",
                        &sh1.adapter_id,
                        "validator-2",
                        "default",
                        "ds1",
                        "sha1",
                        "val",
                        "e",
                        "r",
                        &cands,
                    )
                },
            )
            .unwrap();
        assert_eq!(vec_only_fail.state, ContinualAdapterState::RolledBack);
        assert_eq!(
            vec_only_fail
                .validation_evidence
                .as_ref()
                .unwrap()
                .qualification_status,
            "unqualified_runtime_equivalence_unverified"
        );
        // Validation replay on sh1 must also be rejected cleanly
        assert!(store
            .validate_candidate(
                &model,
                SemanticValidationRequest::bound(
                    "banking",
                    &sh1.adapter_id,
                    "validator-2",
                    "default",
                    "ds1",
                    "sha1",
                    "val",
                    "e",
                    "r",
                    &cands,
                ),
            )
            .is_err());

        // 4. TrustedRuntimeReplayProbe matches score_with_bank bit-for-bit without storing raw text!
        let sh2 = store
            .compile_shadow_candidate(&model, "banking", "proposer-1", None)
            .unwrap();
        let probes = vec![
            capture_runtime_replay_probe(
                &model,
                "lock stolen plastic card today",
                &cands,
                Some("freeze_card"),
                false,
            ),
            capture_runtime_replay_probe(
                &model,
                "overseas bank remittance stuck in hold today",
                &cands,
                Some("wire_hold"),
                false,
            ),
            capture_runtime_replay_probe(
                &model,
                "weather forecast sunshine thunderstorm clouds tomorrow",
                &cands,
                None,
                true,
            ),
            capture_runtime_replay_probe(
                &model,
                "classical piano concerto symphony hall recital",
                &cands,
                None,
                true,
            ),
        ];
        let direct_first =
            store.score_with_bank(&model, Some(&sh2), "lock stolen plastic card today", &cands);
        let probe_first = store.score_with_bank_from_probe(Some(&sh2), &probes[0], &cands);
        assert_eq!(direct_first.choice, probe_first.choice);
        assert_eq!(direct_first.abstained, probe_first.abstained);
        assert!((direct_first.confidence - probe_first.confidence).abs() < 1e-9);
        // Exact raw query preprocessing and canonical candidate order, even
        // for negated, multiline, whitespace and OOD cases.
        let reversed = cands.iter().cloned().rev().collect::<Vec<_>>();
        for query in [
            " lock   stolen\tplastic card today ",
            "do not\nfreeze my card",
            "weather forecast\r\ntomorrow",
            "lock stolen plastic card today",
        ] {
            let probe =
                capture_runtime_replay_probe(&model, query, &reversed, Some("freeze_card"), false);
            let direct = store.score_with_bank(&model, Some(&sh2), query, &cands);
            let replay = store.score_with_bank_from_probe(Some(&sh2), &probe, &reversed);
            assert_eq!(
                serde_json::to_vec(&direct).unwrap(),
                serde_json::to_vec(&replay).unwrap()
            );
            let mut changed = cands.clone();
            changed[0].1.push('!');
            assert!(
                store
                    .score_with_bank_from_probe(Some(&sh2), &probe, &changed)
                    .abstained
            );
        }
        let duplicate = vec![probes[0].clone(), probes[0].clone()];
        assert!(store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    replay_probes: &duplicate,
                    ..SemanticValidationRequest::bound(
                        "banking",
                        &sh2.adapter_id,
                        "validator-2",
                        "default",
                        "duplicate-ds",
                        "sha-duplicate",
                        "validation",
                        "eval-1",
                        "rev-1",
                        &cands
                    )
                }
            )
            .is_err());

        let val_probe = store
            .validate_candidate(
                &model,
                SemanticValidationRequest {
                    replay_probes: &probes,
                    ..SemanticValidationRequest::bound(
                        "banking",
                        &sh2.adapter_id,
                        "validator-2",
                        "default",
                        "replay-ds",
                        "sha-replay-ds",
                        "validation",
                        "eval-1",
                        "rev-1",
                        &cands,
                    )
                },
            )
            .unwrap();
        assert_eq!(
            val_probe.state,
            ContinualAdapterState::Validated,
            "unexpected probe validation result: {:?}",
            val_probe.validation_evidence
        );
        store
            .promote_candidate_checked(
                "banking",
                &sh2.adapter_id,
                "promoter-3",
                Some(&encoder_digest_of(&model)),
            )
            .expect("promote validated via replay probes");

        let _ = std::fs::remove_dir_all(&root);
    }
}
