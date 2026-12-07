//! Governed lifecycle for unified `ALRKA1` knowledge artifacts.
//!
//! ```text
//! inbox file -> import (integrity + parse) -> validate (independent principal,
//! evidence bound to the artifact digest) -> promote (atomic activation) ->
//! rollback / revoke
//! ```
//!
//! Rules enforced here:
//! * The artifact is parsed by the bounded `ALRKA1` reader before it is stored.
//! * Import and promotion are different permissions held by different principals.
//! * Validation requires evidence whose `artifact_sha256` equals the stored file,
//!   and whose split is not the training split.
//! * An `open_world` serving profile refuses a closed-world artifact; a
//!   closed-world profile refuses nothing but records the choice.
//! * Activation swaps the in-memory artifact under a write lock, persists the
//!   registry first, and bumps the decision cache epoch.
//! * Revocation clears the active artifact and documents the snapshot boundary.

use crate::capability_evidence::{
    verify_capability_evaluation, CapabilityOperatingPoint, SubmittedCapabilityEvidence,
    VerifiedCapabilityEvaluation,
};
use crate::config::{
    ArtifactProfile, CapabilityFallbackPolicy, CapabilityGovernanceMode, ServeConfig,
};
use crate::decision::DecisionRuntime;
use crate::evidence::{
    self, dataset_digest, hmac_sha256, EvaluationDatasetConfig, EvaluatorConfig, EvidenceMode,
    EvidencePolicy, SubmittedEvidence, VerifiedEvaluation,
};
use alr_models::knowledge_artifact::{read_artifact_bounded, sha256_hex, KnowledgeArtifact};
use anyhow::{bail, Context, Result};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// One ledger entry preventing evidence from being replayed against another
/// artifact.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceUse {
    pub evidence_digest: String,
    pub artifact_sha256: String,
    pub artifact_id: String,
    pub verified_at: String,
}

/// Trust tier of an evaluation dataset (V8.6 SEC-V86-3).
///
/// Disjoint partitions prove that a candidate did not train on the rows it is
/// measured on; they do not prove that the *labels* were produced outside the
/// candidate pipeline. Only an operator-pinned configuration or an independent
/// approval makes a dataset usable as trusted evaluation evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DatasetTrust {
    /// Pinned by the operator in `ALR_EVALUATION_DATASETS`.
    OperatorPinned,
    /// Registered by a producer and approved by a different authorized actor.
    OperatorApproved,
    /// Registered by the producing pipeline; not usable for promotion.
    SelfDeclared,
}

impl DatasetTrust {
    pub fn is_trusted(self) -> bool {
        matches!(self, Self::OperatorPinned | Self::OperatorApproved)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OperatorPinned => "operator_pinned",
            Self::OperatorApproved => "operator_approved",
            Self::SelfDeclared => "self_declared",
        }
    }
}

/// Provenance of a registered evaluation dataset.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetTrustRecord {
    pub dataset_id: String,
    pub trust: DatasetTrust,
    /// Actor or service that registered the dataset.
    pub registrant: Option<String>,
    /// Actor that independently approved it, when one did.
    pub approved_by: Option<String>,
    pub approved_at: Option<String>,
}

/// Only dynamic registrations with an authenticated local authority key are
/// durable. Operator-pinned config remains an independent source of trust.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DurableDatasetRegistration {
    dataset: EvaluationDatasetConfig,
    trust: DatasetTrustRecord,
    hmac_sha256: String,
}

impl DurableDatasetRegistration {
    fn mac(&self, tenant: &str, key: &str) -> Result<String> {
        let bytes = serde_json::to_vec(&(
            "alr-evaluation-dataset-registration-v1",
            tenant,
            &self.dataset,
            &self.trust,
        ))?;
        Ok(hmac_sha256(key.as_bytes(), &bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect())
    }

    fn verify(&self, tenant: &str, key: &str) -> Result<()> {
        let d = &self.dataset;
        let t = &self.trust;
        let registrant = t
            .registrant
            .as_deref()
            .filter(|v| !v.trim().is_empty())
            .context("missing dataset registrant")?;
        let valid_trust = match t.trust {
            DatasetTrust::SelfDeclared => t.approved_by.is_none() && t.approved_at.is_none(),
            DatasetTrust::OperatorApproved => {
                t.approved_by
                    .as_deref()
                    .is_some_and(|v| !v.trim().is_empty() && v != registrant)
                    && t.approved_at
                        .as_deref()
                        .is_some_and(|v| !v.trim().is_empty())
            }
            DatasetTrust::OperatorPinned => false,
        };
        if d.dataset_id.trim().is_empty()
            || t.dataset_id != d.dataset_id
            || !valid_blob_digest(&d.sha256)
            || d.split.trim().is_empty()
            || d.split.to_ascii_lowercase().contains("train")
            || !valid_trust
            || self.hmac_sha256 != self.mac(tenant, key)?
        {
            bail!(
                "invalid durable dataset registration or HMAC: {}",
                d.dataset_id
            );
        }
        Ok(())
    }
}

fn dataset_inventory_digest(
    registrations: &[DurableDatasetRegistration],
) -> Result<Option<String>> {
    if registrations.is_empty() {
        return Ok(None);
    }
    let mut ordered: Vec<_> = registrations.iter().collect();
    ordered.sort_by(|a, b| a.dataset.dataset_id.cmp(&b.dataset.dataset_id));
    Ok(Some(sha256_hex(&serde_json::to_vec(&(
        "alr-dataset-inventory-v1",
        ordered,
    ))?)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtifactState {
    Candidate,
    Validated,
    Active,
    RolledBack,
    Revoked,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactRecord {
    pub artifact_id: String,
    pub sha256: String,
    pub bytes: usize,
    pub state: ArtifactState,
    pub importer: String,
    pub imported_at: String,
    pub validator: Option<String>,
    pub validated_at: Option<String>,
    /// Evidence supplied at import time. Untrusted: it is audited but never used
    /// as the source of accepted metrics.
    #[serde(default)]
    pub submitted_evidence: Option<Value>,
    /// Evidence produced or authenticated by the validator.
    #[serde(default)]
    pub verified_evidence: Option<VerifiedEvaluation>,
    pub activated_at: Option<String>,
    pub revoked_at: Option<String>,
    pub revoke_reason: Option<String>,
    pub supersedes: Option<String>,
    pub dataset_id: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityEvidenceUse {
    pub evidence_digest: String,
    pub artifact_sha256: String,
    pub capability: String,
    pub domain: String,
    pub task_profile: String,
    pub verified_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapabilityGrant {
    pub artifact_id: String,
    pub artifact_sha256: String,
    pub tenant: String,
    pub domain: String,
    pub capability: String,
    pub task_profile: String,
    pub policy_digest: String,
    pub eval_dataset_id: String,
    pub eval_dataset_sha256: String,
    pub evidence_digest: String,
    pub evaluator_id: String,
    pub operating_point: CapabilityOperatingPoint,
    pub active_generation: u64,
    pub approved_by: String,
    pub approved_at: String,
    #[serde(default)]
    pub revoked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revoked_reason: Option<String>,
    pub grant_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hmac_sha256: Option<String>,
}

impl CapabilityGrant {
    fn compute_seal_sha256(&self) -> String {
        let canonical = json!({
            "schema": "alr-capability-grant-v1",
            "artifact_id": self.artifact_id,
            "artifact_sha256": self.artifact_sha256,
            "tenant": self.tenant,
            "domain": self.domain,
            "capability": self.capability,
            "task_profile": self.task_profile,
            "policy_digest": self.policy_digest,
            "eval_dataset_id": self.eval_dataset_id,
            "eval_dataset_sha256": self.eval_dataset_sha256,
            "evidence_digest": self.evidence_digest,
            "evaluator_id": self.evaluator_id,
            "operating_point": {
                "samples": self.operating_point.samples,
                "known_samples": self.operating_point.known_samples,
                "ood_samples": self.operating_point.ood_samples,
                "accepted": self.operating_point.accepted,
                "accuracy": format!("{:.6}", self.operating_point.accuracy),
                "far": format!("{:.6}", self.operating_point.far),
                "exact_agreement": format!("{:.6}", self.operating_point.exact_agreement),
                "mae": format!("{:.6}", self.operating_point.mae),
                "ece": format!("{:.6}", self.operating_point.ece),
                "ood_abstention": format!("{:.6}", self.operating_point.ood_abstention),
                "coverage": format!("{:.6}", self.operating_point.coverage),
            },
            "active_generation": self.active_generation,
            "approved_by": self.approved_by,
            "approved_at": self.approved_at,
            "revoked": self.revoked,
            "revoked_reason": self.revoked_reason,
        });
        sha256_hex(canonical.to_string().as_bytes())
    }

    pub fn seal(&mut self, hmac_key: Option<&str>) {
        self.grant_sha256 = self.compute_seal_sha256();
        self.hmac_sha256 = hmac_key.map(|k| {
            let mac = hmac_sha256(k.as_bytes(), self.grant_sha256.as_bytes());
            let mut out = String::with_capacity(64);
            for b in mac {
                out.push_str(&format!("{b:02x}"));
            }
            out
        });
    }

    pub fn verify_seal(&self, hmac_key: Option<&str>) -> Result<(), String> {
        let expected = self.compute_seal_sha256();
        if self.grant_sha256 != expected {
            return Err(format!(
                "capability grant SHA-256 mismatch for `{}` ({}/{}/{})",
                self.artifact_id, self.capability, self.domain, self.task_profile
            ));
        }
        if let Some(k) = hmac_key {
            let mac = hmac_sha256(k.as_bytes(), expected.as_bytes());
            let mut expected_hmac = String::with_capacity(64);
            for b in mac {
                expected_hmac.push_str(&format!("{b:02x}"));
            }
            let provided = self.hmac_sha256.as_deref().ok_or_else(|| {
                "capability grant missing required HMAC integrity tag".to_string()
            })?;
            if provided != expected_hmac {
                return Err(format!(
                    "capability grant HMAC verification failed for `{}`",
                    self.artifact_id
                ));
            }
        }
        Ok(())
    }
}

/// Complete four-state capability authorization status returned for status APIs and requests.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityAuthorizationView {
    pub capability: String,
    pub domain: String,
    pub task_profile: String,
    pub governance_mode: String,
    pub fallback_policy: CapabilityFallbackPolicy,
    pub supported: bool,
    pub evaluated: bool,
    pub passed_policy: bool,
    pub approved: bool,
    pub authorized: bool,
    pub active_generation: u64,
    pub artifact_id: Option<String>,
    pub artifact_sha256: Option<String>,
    pub policy_digest: String,
    pub eval_dataset_id: Option<String>,
    pub eval_dataset_sha256: Option<String>,
    pub evidence_digest: Option<String>,
    pub revocation_state: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct RegistryFile {
    #[serde(default)]
    tenant: Option<String>,
    generation: u64,
    active: Option<String>,
    previous_active: Option<String>,
    records: Vec<ArtifactRecord>,
    #[serde(default)]
    evidence_ledger: Vec<EvidenceUse>,
    #[serde(default)]
    capability_evaluations: Vec<VerifiedCapabilityEvaluation>,
    #[serde(default)]
    capability_grants: Vec<CapabilityGrant>,
    #[serde(default)]
    capability_evidence_ledger: Vec<CapabilityEvidenceUse>,
    #[serde(default)]
    dynamic_datasets: Vec<DurableDatasetRegistration>,
}

const MAX_REGISTRY_BYTES: usize = 64 * 1024 * 1024;

fn valid_artifact_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 96
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl RegistryFile {
    fn validate_structure(&self) -> Result<()> {
        if self.generation == u64::MAX {
            bail!("artifact registry generation exhausted");
        }
        let mut ids = BTreeMap::new();
        for r in &self.records {
            if !valid_artifact_id(&r.artifact_id)
                || !valid_blob_digest(&r.sha256)
                || r.bytes == 0
                || r.bytes > alr_models::knowledge_artifact::MAX_ARTIFACT_BYTES
                || ids.insert(r.artifact_id.as_str(), r).is_some()
            {
                bail!("invalid or duplicate artifact registry record");
            }
            if let Some(e) = &r.verified_evidence {
                e.verify_integrity()
                    .with_context(|| format!("invalid persisted evidence for {}", r.artifact_id))?;
                if e.artifact_sha256 != r.sha256
                    || e.dataset_id != r.dataset_id
                    || !valid_blob_digest(&e.evidence_digest)
                    || !valid_blob_digest(&e.dataset_sha256.to_ascii_lowercase())
                    || !valid_blob_digest(&e.configuration_sha256)
                {
                    bail!(
                        "artifact registry evidence binding mismatch for {}",
                        r.artifact_id
                    );
                }
            }
            if matches!(
                r.state,
                ArtifactState::Validated | ArtifactState::Active | ArtifactState::RolledBack
            ) {
                let e = r
                    .verified_evidence
                    .as_ref()
                    .context("accepted artifact lacks validation evidence")?;
                if r.validator
                    .as_deref()
                    .is_none_or(|v| v.trim().is_empty() || v == r.importer)
                    || r.validated_at.is_none()
                    || e.split.to_ascii_lowercase().contains("train")
                {
                    bail!(
                        "accepted artifact lacks independent validation: {}",
                        r.artifact_id
                    );
                }
                let digest = match &r.submitted_evidence {
                    Some(v) => serde_json::from_value::<SubmittedEvidence>(v.clone())?.digest(),
                    None => e.evidence_digest.clone(),
                };
                if !self
                    .evidence_ledger
                    .iter()
                    .any(|l| l.evidence_digest == digest && l.artifact_sha256 == r.sha256)
                {
                    bail!(
                        "accepted artifact lacks bound evidence ledger entry: {}",
                        r.artifact_id
                    );
                }
            }
        }
        let active: Vec<_> = self
            .records
            .iter()
            .filter(|r| r.state == ArtifactState::Active)
            .collect();
        match (self.active.as_deref(), active.as_slice()) {
            (None, []) => {}
            (Some(id), [r]) if id == r.artifact_id && self.generation > 0 => {}
            _ => bail!("artifact registry active pointer/state mismatch"),
        }
        if let Some(prev) = self.previous_active.as_deref() {
            if self.active.as_deref() == Some(prev)
                || !ids.get(prev).is_some_and(|r| {
                    matches!(
                        r.state,
                        ArtifactState::Validated | ArtifactState::RolledBack
                    )
                })
            {
                bail!("invalid previous artifact registry pointer");
            }
        }
        Ok(())
    }
}

/// Digests from persisted registry data are filenames, not arbitrary paths.
fn valid_blob_digest(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn read_bound_blob(path: &Path, record: &ArtifactRecord, limit: usize) -> Result<Vec<u8>> {
    let raw = read_artifact_bounded(path, limit.min(record.bytes))?;
    if raw.len() != record.bytes || sha256_hex(&raw) != record.sha256 {
        bail!("stored artifact no longer matches its registered length or digest");
    }
    Ok(raw)
}

fn pin_artifact_runtime(artifact: &KnowledgeArtifact) {
    if let Some(v95) = artifact
        .semantic_representation()
        .and_then(|m| m.spec.v95.as_ref())
    {
        v95.pin_runtime_memory_mode();
    }
}

#[derive(Debug, Clone)]
struct Active {
    artifact_id: String,
    sha256: String,
    generation: u64,
    commit_epoch: u64,
    artifact: Arc<KnowledgeArtifact>,
}

#[derive(Debug, Clone)]
struct ServedState {
    generation: u64,
    commit_epoch: u64,
    quarantined: bool,
    active: Option<Active>,
}

/// Atomic immutable snapshot of the currently served artifact generation.
#[derive(Debug, Clone)]
pub struct ActiveArtifactSnapshot {
    pub artifact_id: String,
    pub sha256: String,
    pub generation: u64,
    pub commit_epoch: u64,
    pub artifact: Arc<KnowledgeArtifact>,
}

/// Governance and generation provenance returned alongside governed dynamic choices.
#[derive(Debug, Clone, Serialize)]
pub struct DynamicChoiceArtifactProvenance {
    pub tenant: String,
    pub artifact_id: Option<String>,
    pub artifact_sha256: Option<String>,
    pub generation: u64,
    pub commit_epoch: u64,
    pub revocation_seq: u64,
    pub restore_generation: u64,
    pub consistency: &'static str,
    pub semantic_representation_used: bool,
}

/// Deterministic concurrency boundary markers used by generation-linearizability tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RaceBoundary {
    BeforeSnapshot,
    AfterSnapshot,
    DuringInference,
    AfterInference,
    BeforeValidation,
    AfterValidationBeforeCommit,
    DuringCachePublication,
    BeforeMutationCommit,
}

/// Test synchronization hook installed explicitly to force deterministic race interleavings.
pub trait ConcurrencyHook: Send + Sync {
    fn on_point(&self, point: RaceBoundary);
}

#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Governance(String),
    #[error("{0}")]
    Io(String),
    /// The active knowledge generation changed while a strongly consistent
    /// decision was being computed. The caller may retry against the new
    /// generation; publishing the old answer would cross the revocation boundary.
    #[error("{0}")]
    Conflict(String),
    /// Restore or revocation integrity verification failed closed; restored
    /// knowledge stays inactive until an Admin runs restore reconciliation.
    #[error("{0}")]
    Quarantined(String),
}

impl ArtifactError {
    pub fn status(&self) -> axum::http::StatusCode {
        match self {
            Self::Invalid(_) => axum::http::StatusCode::BAD_REQUEST,
            Self::NotFound(_) => axum::http::StatusCode::NOT_FOUND,
            Self::Governance(_) => axum::http::StatusCode::FORBIDDEN,
            Self::Io(_) => axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Self::Conflict(_) => axum::http::StatusCode::CONFLICT,
            Self::Quarantined(_) => axum::http::StatusCode::LOCKED,
        }
    }
}

/// One artifact store per process.
pub struct ArtifactService {
    tenant: String,
    root: PathBuf,
    inbox: PathBuf,
    profile: ArtifactProfile,
    max_bytes: usize,
    min_accuracy: f64,
    max_far: f64,
    decision: Arc<DecisionRuntime>,
    engine_version: String,
    datasets: RwLock<Vec<EvaluationDatasetConfig>>,
    dataset_trust: RwLock<std::collections::BTreeMap<String, DatasetTrustRecord>>,
    evaluators: Vec<EvaluatorConfig>,
    evidence_mode: EvidenceMode,
    serve_config: ServeConfig,
    registry: RwLock<RegistryFile>,
    served: RwLock<ServedState>,
    revocation: Arc<crate::revocation::RevocationGuard>,
    cache_invalidators: RwLock<Vec<Arc<dyn Fn() + Send + Sync>>>,
    has_hook: AtomicBool,
    uncertain_commit: AtomicBool,
    hook: RwLock<Option<Arc<dyn ConcurrencyHook>>>,
    access: Mutex<()>,
}

impl ArtifactService {
    pub fn open(config: &ServeConfig, decision: Arc<DecisionRuntime>) -> Result<Self> {
        let root = config.artifact_root();
        let inbox = root.join("inbox");
        std::fs::create_dir_all(&inbox)
            .with_context(|| format!("create artifact inbox {}", inbox.display()))?;
        let registry_path = root.join("registry.json");
        // A corrupt registry is a startup failure, not an empty registry. Silently
        // discarding it would forget revoked artifacts and the generation counter,
        // which is exactly the state a recovery must never invent.
        let mut registry: RegistryFile = if registry_path.try_exists()? {
            let raw = read_artifact_bounded(&registry_path, MAX_REGISTRY_BYTES)?;
            serde_json::from_slice(&raw).with_context(|| {
                format!(
                    "artifact registry {} is not valid JSON; refusing to start with an empty registry",
                    registry_path.display()
                )
            })?
        } else {
            RegistryFile::default()
        };
        registry.validate_structure()?;
        let generation = registry.generation;
        // Datasets declared by the operator are the only ones trusted without a
        // separate approval step.
        let mut dataset_trust = std::collections::BTreeMap::new();
        let mut datasets = config.evaluation_datasets.clone();
        for dataset in &config.evaluation_datasets {
            dataset_trust.insert(
                dataset.dataset_id.clone(),
                DatasetTrustRecord {
                    dataset_id: dataset.dataset_id.clone(),
                    trust: DatasetTrust::OperatorPinned,
                    registrant: Some("operator".to_string()),
                    approved_by: None,
                    approved_at: None,
                },
            );
        }
        if !registry.dynamic_datasets.is_empty() {
            let key = config
                .revocation_hmac_key
                .as_deref()
                .filter(|k| !k.is_empty())
                .context("durable dataset registrations require the original authority HMAC key")?;
            let mut seen = BTreeSet::new();
            for registration in &registry.dynamic_datasets {
                registration.verify(&config.tenant, key)?;
                let ds = &registration.dataset;
                if !seen.insert(ds.dataset_id.clone()) {
                    bail!("duplicate durable dataset registration: {}", ds.dataset_id);
                }
                if let Some(pinned) = datasets.iter().find(|v| v.dataset_id == ds.dataset_id) {
                    if !pinned.sha256.eq_ignore_ascii_case(&ds.sha256)
                        || pinned.split != ds.split
                        || pinned.path != ds.path
                    {
                        bail!(
                            "operator dataset conflicts with durable registration: {}",
                            ds.dataset_id
                        );
                    }
                    // Explicit matching operator pin is authoritative.
                    continue;
                }
                datasets.push(ds.clone());
                dataset_trust.insert(ds.dataset_id.clone(), registration.trust.clone());
            }
        }

        let active_record = registry
            .active
            .as_ref()
            .and_then(|active_id| {
                registry
                    .records
                    .iter()
                    .find(|r| &r.artifact_id == active_id)
            })
            .cloned();
        let prev_record = registry
            .previous_active
            .as_ref()
            .and_then(|prev_id| registry.records.iter().find(|r| &r.artifact_id == prev_id))
            .cloned();

        let mut blob_errors = Vec::new();
        for rec in &registry.records {
            if matches!(
                rec.state,
                ArtifactState::Candidate | ArtifactState::Validated
            ) {
                let blob_path = root.join(format!("{}.alrka", rec.sha256));
                match read_bound_blob(&blob_path, rec, config.artifact_max_bytes) {
                    Ok(_) => {}
                    Err(_) => {
                        blob_errors.push(format!(
                            "missing, oversized or corrupted blob for imported artifact `{}` (`{}`)",
                            rec.artifact_id, rec.sha256
                        ));
                    }
                }
            }
        }

        let ctx = crate::revocation::StartupContext {
            tenant: &config.tenant,
            registry_tenant: registry.tenant.as_deref(),
            registry_generation: registry.generation,
            registry_has_prior_state: registry.generation > 0
                || !registry.records.is_empty()
                || !registry.dynamic_datasets.is_empty(),
            active_artifact_id: registry.active.as_deref(),
            active_artifact_sha256: active_record.as_ref().map(|r| r.sha256.as_str()),
            previous_artifact_id: registry.previous_active.as_deref(),
            previous_artifact_sha256: prev_record.as_ref().map(|r| r.sha256.as_str()),
            blob_integrity_errors: &blob_errors,
            active_skill_ids: &[],
            active_learning_candidate_ids: &[],
        };

        let revocation = Arc::new(crate::revocation::RevocationGuard::open(
            &root,
            config.revocation_authority_dir.clone(),
            config.revocation_require_authority,
            config.revocation_authority_id.clone(),
            config.revocation_hmac_key.clone(),
            &ctx,
        ));
        let inventory = dataset_inventory_digest(&registry.dynamic_datasets)?;
        revocation
            .verify_dataset_inventory(inventory.as_deref())
            .map_err(anyhow::Error::msg)?;
        let quarantined = revocation.is_quarantined();
        let initial_restore_gen = revocation.restore_generation();
        if registry.tenant.is_none() && !registry_path.exists() {
            registry.tenant = Some(config.tenant.clone());
        }

        let service = Self {
            tenant: config.tenant.clone(),
            root,
            inbox,
            profile: config.artifact_profile,
            max_bytes: config.artifact_max_bytes,
            min_accuracy: config.artifact_min_accuracy as f64,
            max_far: config.artifact_max_far as f64,
            decision: decision.clone(),
            engine_version: config.engine_version.clone(),
            datasets: RwLock::new(datasets),
            dataset_trust: RwLock::new(dataset_trust),
            evaluators: config.evaluators.clone(),
            evidence_mode: config.evidence_mode,
            serve_config: config.clone(),
            registry: RwLock::new(registry.clone()),
            served: RwLock::new(ServedState {
                generation,
                commit_epoch: if quarantined { 1 } else { 0 },
                quarantined,
                active: None,
            }),
            revocation,
            cache_invalidators: RwLock::new(Vec::new()),
            has_hook: AtomicBool::new(false),
            uncertain_commit: AtomicBool::new(false),
            hook: RwLock::new(None),
            access: Mutex::new(()),
        };
        if quarantined {
            // Quarantine invalidates all caches and never loads any active artifact.
            decision.bump_skill_bank();
            return Ok(service);
        }
        // Verify tamper-evident integrity of persisted capability grants and sync ledger revocations.
        for grant in &registry.capability_grants {
            if let Err(err) = grant.verify_seal(config.revocation_hmac_key.as_deref()) {
                service.revocation.flag_quarantine(format!(
                    "tampered capability grant detected in artifact registry: {err}"
                ));
                service.sync_quarantine_state();
                return Ok(service);
            }
            if !grant.revoked
                && service
                    .revocation
                    .check_capability_revoked(
                        &grant.artifact_sha256,
                        &grant.capability,
                        &grant.domain,
                        &grant.task_profile,
                    )
                    .is_some()
            {
                service.revocation.flag_quarantine(format!(
                    "restored capability grant `{}` ({}/{}/{}) conflicts with persistent revocation ledger",
                    grant.artifact_id, grant.capability, grant.domain, grant.task_profile
                ));
                service.sync_quarantine_state();
                return Ok(service);
            }
        }
        let _ = initial_restore_gen;
        if let Some(active_id) = registry.active.clone() {
            let record = active_record.ok_or_else(|| {
                anyhow::anyhow!(
                    "artifact registry names active artifact `{active_id}` but has no record for it; \
                     refusing to start"
                )
            })?;
            let path = service.artifact_path(&record.sha256);
            let raw = read_bound_blob(&path, &record, service.max_bytes).with_context(|| {
                format!(
                    "active artifact {} is missing at {}; refusing to start without the committed generation",
                    record.artifact_id,
                    path.display()
                )
            })?;
            let artifact = KnowledgeArtifact::from_bytes(&raw).with_context(|| {
                format!(
                    "active artifact {} is corrupt at {}; refusing to start without the committed generation",
                    record.artifact_id,
                    path.display()
                )
            })?;
            service.check_profile(&artifact, "restore")?;
            if let Err(error) = service.check_current_evidence(&record) {
                service
                    .revocation
                    .flag_quarantine(format!("stale active artifact evidence: {error}"));
                service.sync_quarantine_state();
                return Ok(service);
            }
            pin_artifact_runtime(&artifact);
            service.served.write().active = Some(Active {
                artifact_id: record.artifact_id,
                sha256: record.sha256,
                generation,
                commit_epoch: 0,
                artifact: Arc::new(artifact),
            });
        }
        Ok(service)
    }

    pub fn revocation(&self) -> &Arc<crate::revocation::RevocationGuard> {
        &self.revocation
    }

    pub fn is_quarantined(&self) -> bool {
        self.revocation.is_quarantined() || self.served.read().quarantined
    }

    /// Synchronize service quarantine state when another subsystem (e.g. Knowledge or Learning)
    /// flags a restored revocation violation at startup, clearing active state and caches cleanly.
    pub fn sync_quarantine_state(&self) {
        if self.revocation.is_quarantined() {
            let mut served = self.served.write();
            served.quarantined = true;
            served.active = None;
            served.commit_epoch += 1;
            drop(served);
            self.invalidate_caches();
        }
    }

    pub fn register_cache_invalidator(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        self.cache_invalidators.write().push(cb);
    }

    pub fn bump_commit_epoch_and_invalidate(&self) {
        self.served.write().commit_epoch += 1;
        self.invalidate_caches();
    }

    pub fn serve_config(&self) -> &crate::config::ServeConfig {
        &self.serve_config
    }

    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    pub fn invalidate_caches(&self) {
        self.decision.bump_skill_bank();
        for cb in self.cache_invalidators.read().iter() {
            cb();
        }
    }

    pub fn set_concurrency_hook(&self, hook: Option<Arc<dyn ConcurrencyHook>>) {
        let installed = hook.is_some();
        *self.hook.write() = hook;
        self.has_hook.store(installed, Ordering::Release);
    }

    pub fn fire_hook(&self, point: RaceBoundary) {
        if self.has_hook.load(Ordering::Acquire) {
            let maybe = self.hook.read().clone();
            if let Some(hook) = maybe {
                hook.on_point(point);
            }
        }
    }

    fn ensure_not_quarantined(&self) -> Result<(), ArtifactError> {
        if self.is_quarantined() {
            let reasons = self.revocation.quarantine_reasons();
            return Err(ArtifactError::Quarantined(format!(
                "runtime is quarantined awaiting Admin restore reconciliation: {}",
                reasons.join("; ")
            )));
        }
        Ok(())
    }

    pub fn profile(&self) -> ArtifactProfile {
        self.profile
    }

    /// Register a held-out dataset produced by the learning service. The digest
    /// is recomputed from the file, never taken from the caller's claim, and a
    /// training split is refused exactly as for configured datasets.
    ///
    /// The registration is recorded as `self_declared`: the pipeline that built
    /// the candidate cannot also establish that its evaluation labels are
    /// trustworthy. Promotion requires an independent `approve_dataset` call.
    pub fn register_evaluation_dataset(
        &self,
        registrant: &str,
        mut dataset: EvaluationDatasetConfig,
    ) -> Result<(), ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;
        if dataset.dataset_id.trim().is_empty() || registrant.trim().is_empty() {
            return Err(ArtifactError::Invalid(
                "a registered dataset needs a non-empty id".to_string(),
            ));
        }
        if dataset.split.trim().is_empty() || dataset.split.to_ascii_lowercase().contains("train") {
            return Err(ArtifactError::Governance(
                "a learning validation split cannot be a training split".to_string(),
            ));
        }
        let actual = evidence::dataset_digest(&dataset.path)
            .map_err(|error| ArtifactError::Invalid(error.to_string()))?;
        if !dataset.sha256.is_empty() && !dataset.sha256.eq_ignore_ascii_case(&actual) {
            return Err(ArtifactError::Invalid(format!(
                "dataset `{}` digest {} does not match the pinned {}",
                dataset.dataset_id, actual, dataset.sha256
            )));
        }
        dataset.sha256 = actual;
        let datasets = self.datasets.read();
        if let Some(existing) = datasets
            .iter()
            .find(|existing| existing.dataset_id == dataset.dataset_id)
        {
            if !existing.sha256.eq_ignore_ascii_case(&dataset.sha256)
                || existing.split != dataset.split
                || existing.path != dataset.path
            {
                return Err(ArtifactError::Governance(format!(
                    "dataset `{}` is already pinned to another identity",
                    dataset.dataset_id
                )));
            }
            return Ok(());
        }
        let dataset_id = dataset.dataset_id.clone();
        let trust = DatasetTrustRecord {
            dataset_id: dataset_id.clone(),
            trust: DatasetTrust::SelfDeclared,
            registrant: Some(registrant.to_string()),
            approved_by: None,
            approved_at: None,
        };
        drop(datasets);
        self.persist_dataset_registration(&dataset, &trust)?;
        self.datasets.write().push(dataset);
        self.dataset_trust.write().insert(dataset_id, trust);
        Ok(())
    }

    /// Independently approve a self-declared evaluation dataset. The approver
    /// must not be the registrant, and the file digest is re-verified from disk
    /// before the trust tier changes.
    pub fn approve_dataset(&self, actor: &str, dataset_id: &str) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;
        let dataset = self
            .datasets
            .read()
            .iter()
            .find(|dataset| dataset.dataset_id == dataset_id)
            .cloned()
            .ok_or_else(|| {
                ArtifactError::NotFound(format!("unknown evaluation dataset `{dataset_id}`"))
            })?;
        let existing = self.dataset_trust.read().get(dataset_id).cloned();
        if actor.trim().is_empty() {
            return Err(ArtifactError::Governance(
                "dataset approval requires an identified actor".into(),
            ));
        }
        let actual = evidence::dataset_digest(&dataset.path)
            .map_err(|error| ArtifactError::Invalid(error.to_string()))?;
        if !actual.eq_ignore_ascii_case(&dataset.sha256) {
            return Err(ArtifactError::Governance(format!(
                "dataset `{dataset_id}` no longer matches its pinned digest; approval refused"
            )));
        }
        if let Some(record) = &existing {
            if record.registrant.as_deref() == Some(actor) {
                return Err(ArtifactError::Governance(format!(
                    "`{actor}` registered `{dataset_id}` and cannot approve its own evaluation data"
                )));
            }
            if record.trust.is_trusted() {
                return Ok(json!({
                    "dataset_id": dataset_id,
                    "trust": record.trust.as_str(),
                    "approved_by": record.approved_by,
                    "already_trusted": true,
                }));
            }
        }
        let record = DatasetTrustRecord {
            dataset_id: dataset_id.to_string(),
            trust: DatasetTrust::OperatorApproved,
            registrant: existing.and_then(|record| record.registrant),
            approved_by: Some(actor.to_string()),
            approved_at: Some(alr_models::knowledge_artifact::now_iso8601()),
        };
        self.persist_dataset_registration(&dataset, &record)?;
        self.dataset_trust
            .write()
            .insert(dataset_id.to_string(), record.clone());
        Ok(json!({
            "dataset_id": record.dataset_id,
            "trust": record.trust.as_str(),
            "approved_by": record.approved_by,
            "approved_at": record.approved_at,
            "sha256": actual,
            "split": dataset.split,
            "already_trusted": false,
        }))
    }

    pub fn dataset_trust(&self, dataset_id: &str) -> Option<DatasetTrustRecord> {
        self.dataset_trust.read().get(dataset_id).cloned()
    }

    /// Called with the lifecycle lock held. With no configured HMAC key the
    /// approval is intentionally session-local; never persist unsigned trust.
    fn persist_dataset_registration(
        &self,
        dataset: &EvaluationDatasetConfig,
        trust: &DatasetTrustRecord,
    ) -> Result<(), ArtifactError> {
        let Some(key) = self
            .serve_config
            .revocation_hmac_key
            .as_deref()
            .filter(|k| !k.is_empty())
        else {
            return Ok(());
        };
        let mut registration = DurableDatasetRegistration {
            dataset: dataset.clone(),
            trust: trust.clone(),
            hmac_sha256: String::new(),
        };
        registration.hmac_sha256 = registration
            .mac(&self.tenant, key)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        registration
            .verify(&self.tenant, key)
            .map_err(|e| ArtifactError::Governance(e.to_string()))?;
        let (old, updated, new, prepared) = {
            let registry = self.registry.read();
            let old = dataset_inventory_digest(&registry.dynamic_datasets)
                .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
            let mut updated = registry.dynamic_datasets.clone();
            updated.retain(|r| r.dataset.dataset_id != dataset.dataset_id);
            updated.push(registration);
            let new = dataset_inventory_digest(&updated)
                .map_err(|e| ArtifactError::Invalid(e.to_string()))?
                .expect("nonempty inventory");
            // Retain the exact proposed registry bytes before advancing the
            // authority. Recovery never needs to reconstruct approval times
            // or signatures. Startup does not automatically apply this file.
            let mut snapshot = registry.clone();
            snapshot.tenant = Some(self.tenant.clone());
            snapshot.dynamic_datasets = updated.clone();
            snapshot
                .validate_structure()
                .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
            let prepared = serde_json::to_vec_pretty(&snapshot)
                .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
            if prepared.len() > MAX_REGISTRY_BYTES {
                return Err(ArtifactError::Invalid(
                    "prepared registry exceeds size ceiling".into(),
                ));
            }
            (old, updated, new, prepared)
        };
        let prepared_path = self.root.join("dataset-inventory-prepared.json");
        if prepared_path
            .try_exists()
            .map_err(|e| ArtifactError::Io(e.to_string()))?
        {
            return Err(ArtifactError::Conflict(
                "previous dataset inventory preparation requires operator inspection".into(),
            ));
        }
        alr_models::durable::write_atomic(&prepared_path, &prepared)
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        if let Err(error) = self.revocation.bind_dataset_inventory(
            old.as_deref(),
            &new,
            trust
                .approved_by
                .as_deref()
                .or(trust.registrant.as_deref())
                .unwrap_or("unknown"),
        ) {
            self.quarantine_uncertain_commit(error.clone());
            return Err(ArtifactError::Io(error));
        }
        {
            let mut registry = self.registry.write();
            registry.dynamic_datasets = updated;
        }
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        // The committed registry is authoritative. A failed cleanup must not
        // turn a committed approval into an apparent failure; the retained
        // preparation blocks the next change until inspected by an operator.
        let _ = std::fs::remove_file(&prepared_path);
        Ok(())
    }

    pub fn dataset_trust_records(&self) -> Vec<DatasetTrustRecord> {
        self.dataset_trust.read().values().cloned().collect()
    }

    pub fn evaluation_datasets(&self) -> Vec<EvaluationDatasetConfig> {
        self.datasets.read().clone()
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn artifact_path(&self, sha: &str) -> PathBuf {
        self.root.join(format!("{sha}.alrka"))
    }

    fn registry_path(&self) -> PathBuf {
        self.root.join("registry.json")
    }

    fn persist(&self) -> Result<()> {
        let result: Result<()> = (|| {
            let mut snapshot = self.registry.read().clone();
            snapshot.tenant = Some(self.tenant.clone());
            snapshot.validate_structure()?;
            let bytes = serde_json::to_vec_pretty(&snapshot)?;
            if bytes.len() > MAX_REGISTRY_BYTES {
                bail!("artifact registry exceeds size ceiling");
            }
            alr_models::durable::write_atomic(&self.registry_path(), &bytes)
                .context("persist artifact registry")?;
            Ok(())
        })();
        if let Err(ref error) = result {
            self.quarantine_uncertain_commit(error.to_string());
        }
        result
    }

    pub(crate) fn quarantine_uncertain_commit(&self, reason: String) {
        self.uncertain_commit.store(true, Ordering::Release);
        self.revocation
            .flag_quarantine(format!("uncertain artifact registry commit: {reason}"));
        self.sync_quarantine_state();
    }

    /// Serialize continual activation with artifact/capability lifecycle changes.
    pub(crate) fn with_lifecycle_lock<T>(&self, f: impl FnOnce() -> T) -> T {
        let _guard = self.access.lock();
        f()
    }

    fn evidence_policy(&self) -> EvidencePolicy {
        EvidencePolicy {
            min_accuracy: self.min_accuracy,
            max_far: self.max_far,
            min_samples: evidence::MIN_EVALUATION_SAMPLES,
            artifact_profile: self.profile.as_str().to_string(),
            engine_version: self.engine_version.clone(),
            tenant: self.tenant.clone(),
        }
    }

    /// Accepted evidence is historical, not a perpetual activation grant.
    /// Recheck the current policy, evaluator authority and actual dataset bytes.
    fn check_current_evidence(&self, record: &ArtifactRecord) -> Result<(), ArtifactError> {
        let reject = |reason: &str| {
            ArtifactError::Governance(format!(
                "artifact `{}` requires current independent validation: {reason}",
                record.artifact_id
            ))
        };
        let e = record
            .verified_evidence
            .as_ref()
            .ok_or_else(|| reject("missing evidence"))?;
        let total = e
            .verify_integrity()
            .map_err(|err| reject(&err.to_string()))?;
        let policy = self.evidence_policy();
        if e.artifact_sha256 != record.sha256
            || e.dataset_id != record.dataset_id
            || e.configuration_sha256 != policy.digest()
            || total < policy.min_samples
            || e.metrics.accuracy < policy.min_accuracy
            || e.metrics.far > policy.max_far
        {
            return Err(reject("artifact or evaluation policy mismatch"));
        }
        if !self
            .dataset_trust
            .read()
            .get(&e.dataset_id)
            .is_some_and(|t| t.trust.is_trusted())
        {
            return Err(reject("dataset is not currently trusted"));
        }
        let dataset = self
            .datasets
            .read()
            .iter()
            .find(|d| d.dataset_id == e.dataset_id)
            .cloned()
            .ok_or_else(|| reject("dataset is no longer configured"))?;
        if !dataset.sha256.eq_ignore_ascii_case(&e.dataset_sha256)
            || dataset.split != e.split
            || e.split.to_ascii_lowercase().contains("train")
            || dataset_digest(&dataset.path).map_err(|err| reject(&err.to_string()))?
                != dataset.sha256.to_ascii_lowercase()
        {
            return Err(reject("dataset digest or split changed"));
        }
        evidence::verify_current_authority(
            e,
            record.submitted_evidence.as_ref(),
            &self.evaluators,
            self.evidence_mode,
        )
        .map_err(|err| reject(&err.to_string()))?;
        Ok(())
    }

    /// Import an artifact dropped into `artifacts/inbox/`.
    pub fn import(&self, actor: &str, body: &Value) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;
        let raw_path = body
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ArtifactError::Invalid("`path` is required".to_string()))?;
        // Evidence is stored for audit only. A typed bundle is parsed here so a
        // malformed one fails at import; the metrics are never trusted until the
        // validator recomputes or authenticates them.
        let submitted_evidence: Option<Value> = body.get("evidence").cloned();
        if let Some(value) = &submitted_evidence {
            if value.get("format_version").is_some() {
                serde_json::from_value::<SubmittedEvidence>(value.clone())
                    .map_err(|e| ArtifactError::Invalid(format!("invalid evidence bundle: {e}")))?;
            }
        }
        let path = self.resolve_inbox_path(raw_path)?;
        let raw = read_artifact_bounded(&path, self.max_bytes)
            .map_err(|e| ArtifactError::Invalid(format!("artifact read rejected: {e}")))?;
        let artifact = KnowledgeArtifact::from_bytes(&raw)
            .map_err(|e| ArtifactError::Invalid(format!("artifact rejected: {e}")))?;
        self.check_profile(&artifact, "import")?;
        let sha = sha256_hex(&raw);
        let artifact_id = body
            .get("artifact_id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| {
                // Dataset ids may be namespaced (`learning:banking`), which is not a
                // valid artifact id. Fold every disallowed character to `-`.
                let tag: String = artifact
                    .provenance
                    .dataset_id
                    .chars()
                    .map(|ch| {
                        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.') {
                            ch
                        } else {
                            '-'
                        }
                    })
                    .collect();
                format!("{tag}-{}", &sha[..12])
            });
        if !valid_artifact_id(&artifact_id) {
            return Err(ArtifactError::Invalid(
                "`artifact_id` must be 1..=96 characters of [A-Za-z0-9-_.]".to_string(),
            ));
        }
        if let Some(reason) = self
            .revocation
            .check_digest_or_id_revoked(Some(&artifact_id), Some(&sha))
        {
            return Err(ArtifactError::Conflict(reason));
        }
        let digest_previously_revoked = self
            .registry
            .read()
            .records
            .iter()
            .any(|r| r.sha256 == sha && r.state == ArtifactState::Revoked);
        if digest_previously_revoked {
            return Err(ArtifactError::Conflict(format!(
                "artifact digest `{sha}` is marked revoked in registry and cannot be re-imported"
            )));
        }
        if let Some(existing) = self
            .registry
            .read()
            .records
            .iter()
            .find(|r| r.artifact_id == artifact_id)
        {
            if existing.sha256 != sha {
                return Err(ArtifactError::Governance(format!(
                    "artifact id `{artifact_id}` already exists with a different digest"
                )));
            }
            return Ok(json!({
                "artifact_id": existing.artifact_id,
                "sha256": existing.sha256,
                "state": existing.state,
                "duplicate": true,
            }));
        }
        self.revocation
            .begin_import_intent(&artifact_id, &sha)
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        if let Err(e) = alr_models::durable::write_atomic(&self.artifact_path(&sha), &raw) {
            self.revocation.finish_import_intent();
            return Err(ArtifactError::Io(e.to_string()));
        }
        let record = ArtifactRecord {
            artifact_id: artifact_id.clone(),
            sha256: sha.clone(),
            bytes: raw.len(),
            state: ArtifactState::Candidate,
            importer: actor.to_string(),
            imported_at: alr_models::knowledge_artifact::now_iso8601(),
            validator: None,
            validated_at: None,
            submitted_evidence,
            verified_evidence: None,
            activated_at: None,
            revoked_at: None,
            revoke_reason: None,
            supersedes: self.registry.read().active.clone(),
            dataset_id: artifact.provenance.dataset_id.clone(),
            capabilities: artifact
                .capabilities
                .iter()
                .map(|c| c.as_str().to_string())
                .collect(),
        };
        self.registry.write().records.push(record.clone());
        if let Err(e) = self.persist() {
            // Preserve the pending import marker for restart reconciliation.
            return Err(ArtifactError::Io(e.to_string()));
        }
        self.revocation.finish_import_intent();
        Ok(json!({
            "artifact_id": record.artifact_id,
            "sha256": record.sha256,
            "bytes": record.bytes,
            "state": record.state,
            "tenant": self.tenant,
            "summary": artifact.summary(),
        }))
    }

    /// Independent validation. The validator must not be the importer.
    pub fn validate(&self, actor: &str, artifact_id: &str) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;
        let record = self.record(artifact_id)?;
        if record.state == ArtifactState::Revoked {
            return Err(ArtifactError::Conflict(format!(
                "artifact `{artifact_id}` was revoked and cannot be re-validated"
            )));
        }
        if record.state == ArtifactState::Active {
            return Err(ArtifactError::Conflict(
                "active artifact cannot be revalidated in place".to_string(),
            ));
        }
        if let Some(reason) = self
            .revocation
            .check_digest_or_id_revoked(Some(&record.artifact_id), Some(&record.sha256))
        {
            return Err(ArtifactError::Conflict(reason));
        }
        if record.importer == actor {
            return Err(ArtifactError::Governance(format!(
                "`{actor}` imported `{artifact_id}` and cannot validate it"
            )));
        }
        let raw = read_bound_blob(&self.artifact_path(&record.sha256), &record, self.max_bytes)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        let recomputed = sha256_hex(&raw);
        let artifact = KnowledgeArtifact::from_bytes(&raw)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        self.check_profile(&artifact, "validate")?;
        let policy = self.evidence_policy();
        let submitted: Option<SubmittedEvidence> = record
            .submitted_evidence
            .clone()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| ArtifactError::Invalid(format!("invalid evidence bundle: {e}")))?;
        // This is the trust boundary: metrics are derived from a real run over a
        // pinned dataset, or taken from a bundle whose HMAC verifies against a
        // configured independent evaluator. Importer-provided numbers are never
        // promoted on their own.
        let verified = evidence::verify_evaluation(
            &artifact,
            &recomputed,
            submitted.as_ref(),
            &self.datasets.read(),
            &self.evaluators,
            self.evidence_mode,
            &policy,
        )
        .map_err(|e| ArtifactError::Governance(e.to_string()))?;

        let total_samples = verified
            .counts
            .checked_total()
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        let samples_ok = total_samples >= policy.min_samples;
        let accuracy_ok = verified.metrics.accuracy >= self.min_accuracy;
        let far_ok = verified.metrics.far <= self.max_far;
        let trust = self
            .dataset_trust
            .read()
            .get(&verified.dataset_id)
            .cloned()
            .unwrap_or(DatasetTrustRecord {
                dataset_id: verified.dataset_id.clone(),
                trust: DatasetTrust::SelfDeclared,
                registrant: None,
                approved_by: None,
                approved_at: None,
            });
        let trust_ok = trust.trust.is_trusted();
        let accepted =
            samples_ok && accuracy_ok && far_ok && trust_ok && recomputed == record.sha256;

        let ledger_digest = submitted
            .as_ref()
            .map(SubmittedEvidence::digest)
            .unwrap_or_else(|| verified.evidence_digest.clone());
        if accepted {
            let mut registry = self.registry.write();
            if let Some(existing) = registry
                .evidence_ledger
                .iter()
                .find(|entry| entry.evidence_digest == ledger_digest)
            {
                if existing.artifact_sha256 != recomputed {
                    return Err(ArtifactError::Governance(format!(
                        "this evidence bundle was already used for artifact `{}` and cannot be \
                         replayed for another artifact",
                        existing.artifact_id
                    )));
                }
            } else {
                registry.evidence_ledger.push(EvidenceUse {
                    evidence_digest: ledger_digest.clone(),
                    artifact_sha256: recomputed.clone(),
                    artifact_id: artifact_id.to_string(),
                    verified_at: alr_models::knowledge_artifact::now_iso8601(),
                });
            }
            if let Some(entry) = registry
                .records
                .iter_mut()
                .find(|r| r.artifact_id == artifact_id)
            {
                entry.state = ArtifactState::Validated;
                entry.validator = Some(actor.to_string());
                entry.validated_at = Some(alr_models::knowledge_artifact::now_iso8601());
                entry.verified_evidence = Some(verified.clone());
            }
            drop(registry);
            self.persist()
                .map_err(|e| ArtifactError::Io(e.to_string()))?;
        } else {
            // A completed failed evaluation supersedes activation eligibility.
            // Retain replay ledger history but remove the previous rollback target.
            // The write guard must be released before persisting: `persist` takes a
            // read guard on the same lock, and holding a write guard across it
            // deadlocks the validator thread.
            {
                let mut registry = self.registry.write();
                if registry.previous_active.as_deref() == Some(artifact_id) {
                    registry.previous_active = None;
                }
                if let Some(entry) = registry
                    .records
                    .iter_mut()
                    .find(|r| r.artifact_id == artifact_id)
                {
                    entry.state = ArtifactState::Candidate;
                    entry.validator = None;
                    entry.validated_at = None;
                    entry.verified_evidence = Some(verified.clone());
                }
            }
            self.persist()
                .map_err(|e| ArtifactError::Io(e.to_string()))?;
        }
        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": artifact_id,
            "sha256": recomputed,
            "integrity_ok": recomputed == record.sha256,
            "digest_bound": verified.artifact_sha256 == recomputed,
            "split_ok": !verified.split.to_ascii_lowercase().contains("train"),
            "samples": total_samples,
            "in_domain": verified.counts.in_domain,
            "out_of_domain": verified.counts.out_of_domain,
            "correct": verified.counts.correct,
            "incorrect": verified.counts.incorrect,
            "abstentions": verified.counts.abstentions,
            "false_accepts": verified.counts.false_accepts,
            "false_rejects": verified.counts.false_rejects,
            "accuracy": verified.metrics.accuracy,
            "far": verified.metrics.far,
            "coverage": verified.metrics.coverage,
            "selective_accuracy": verified.metrics.selective_accuracy,
            "ece": verified.metrics.ece,
            "metric_source": verified.evidence_mode,
            "dataset_id": verified.dataset_id,
            "dataset_sha256": verified.dataset_sha256,
            "evaluator_id": verified.evaluator_id,
            "evaluator_revision": verified.evaluator_revision,
            "evidence_digest": verified.evidence_digest,
            "min_accuracy": self.min_accuracy,
            "max_far": self.max_far,
            "dataset_trust": trust.trust.as_str(),
            "dataset_registrant": trust.registrant,
            "dataset_approved_by": trust.approved_by,
            "trust_ok": trust_ok,
            "rejection_reason": if !trust_ok {
                Some(
                    "the evaluation dataset is self-declared by the producing pipeline; \
                     an independent actor must approve it before its evidence can support promotion"
                        .to_string(),
                )
            } else if !samples_ok {
                Some(format!("evaluation has {total_samples} samples, below {}", policy.min_samples))
            } else if !accuracy_ok {
                Some(format!("accuracy {:.4} is below {:.4}", verified.metrics.accuracy, self.min_accuracy))
            } else if !far_ok {
                Some(format!("false acceptance rate {:.4} exceeds {:.4}", verified.metrics.far, self.max_far))
            } else {
                None
            },
            "accepted": accepted,
            "validator": actor,
            "importer": record.importer,
            "independent_validator": record.importer != actor,
        }))
    }

    /// Atomic activation.
    pub fn promote(&self, actor: &str, artifact_id: &str) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;
        let record = self.record(artifact_id)?;
        if record.state == ArtifactState::Revoked {
            return Err(ArtifactError::Conflict(format!(
                "`{artifact_id}` was revoked and cannot be promoted"
            )));
        }
        if let Some(reason) = self
            .revocation
            .check_digest_or_id_revoked(Some(&record.artifact_id), Some(&record.sha256))
        {
            return Err(ArtifactError::Conflict(reason));
        }
        if record.validator.is_none() || record.state != ArtifactState::Validated {
            return Err(ArtifactError::Governance(format!(
                "`{artifact_id}` has not been validated; promotion requires an accepted validation"
            )));
        }
        if record.validator.as_deref() == Some(actor) {
            return Err(ArtifactError::Governance(format!(
                "`{actor}` validated `{artifact_id}` and cannot also promote it"
            )));
        }
        if record.importer == actor {
            return Err(ArtifactError::Governance(format!(
                "`{actor}` imported `{artifact_id}` and cannot promote it"
            )));
        }
        let raw = read_bound_blob(&self.artifact_path(&record.sha256), &record, self.max_bytes)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        let artifact = KnowledgeArtifact::from_bytes(&raw)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        self.check_profile(&artifact, "promote")?;
        self.check_current_evidence(&record)?;

        let (previous, generation) = {
            let mut registry = self.registry.write();
            let previous = registry.active.clone();
            registry.previous_active = previous.clone();
            registry.active = Some(artifact_id.to_string());
            for entry in registry.records.iter_mut() {
                if entry.artifact_id == artifact_id {
                    entry.state = ArtifactState::Active;
                    entry.activated_at = Some(alr_models::knowledge_artifact::now_iso8601());
                } else if entry.state == ArtifactState::Active {
                    entry.state = ArtifactState::Validated;
                }
            }
            registry.generation += 1;
            (previous, registry.generation)
        };
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        self.revocation
            .record_generation_transition(
                generation,
                Some(artifact_id),
                Some(&record.sha256),
                actor,
            )
            .map_err(|e| {
                self.quarantine_uncertain_commit(e.clone());
                ArtifactError::Io(e)
            })?;
        self.fire_hook(RaceBoundary::BeforeMutationCommit);
        pin_artifact_runtime(&artifact);
        let arc_artifact = Arc::new(artifact);
        {
            let mut served = self.served.write();
            served.generation = generation;
            served.commit_epoch += 1;
            let commit_epoch = served.commit_epoch;
            served.active = Some(Active {
                artifact_id: artifact_id.to_string(),
                sha256: record.sha256.clone(),
                generation,
                commit_epoch,
                artifact: arc_artifact,
            });
        }
        self.invalidate_caches();

        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": artifact_id,
            "sha256": record.sha256,
            "approved": true,
            "generation": generation,
            "previous_active": previous,
            "cache_invalidated": true,
            "profile": self.profile.as_str(),
            "action_authorized": false,
        }))
    }

    /// Restore the previously active artifact.
    pub fn rollback(&self, actor: &str) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;
        let Some(target) = self.registry.read().previous_active.clone() else {
            // No previous known-good generation exists. Restoring nothing is the only
            // safe rollback: deactivate the current artifact instead of leaving it live.
            let (deactivated, generation) = {
                let mut registry = self.registry.write();
                let active = registry.active.clone().ok_or_else(|| {
                    ArtifactError::Governance("no active artifact to roll back".to_string())
                })?;
                for entry in registry.records.iter_mut() {
                    if entry.artifact_id == active {
                        entry.state = ArtifactState::RolledBack;
                    }
                }
                registry.active = None;
                registry.previous_active = None;
                registry.generation += 1;
                (active, registry.generation)
            };
            self.persist()
                .map_err(|e| ArtifactError::Io(e.to_string()))?;
            self.revocation
                .record_generation_transition(generation, None, None, actor)
                .map_err(|e| {
                    self.quarantine_uncertain_commit(e.clone());
                    ArtifactError::Io(e)
                })?;
            self.fire_hook(RaceBoundary::BeforeMutationCommit);
            {
                let mut served = self.served.write();
                served.generation = generation;
                served.commit_epoch += 1;
                served.active = None;
            }
            self.invalidate_caches();
            return Ok(json!({
                "tenant": self.tenant,
                "artifact_id": Value::Null,
                "deactivated": deactivated,
                "rolled_back_by": actor,
                "generation": generation,
                "cache_invalidated": true,
            }));
        };
        let record = self.record(&target)?;
        if record.state == ArtifactState::Revoked {
            return Err(ArtifactError::Conflict(format!(
                "cannot roll back to revoked artifact `{target}`"
            )));
        }
        if let Some(reason) = self
            .revocation
            .check_digest_or_id_revoked(Some(&record.artifact_id), Some(&record.sha256))
        {
            return Err(ArtifactError::Conflict(reason));
        }
        let raw = read_bound_blob(&self.artifact_path(&record.sha256), &record, self.max_bytes)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        let artifact = KnowledgeArtifact::from_bytes(&raw)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        self.check_profile(&artifact, "rollback")?;
        self.check_current_evidence(&record)?;
        let generation = {
            let mut registry = self.registry.write();
            let current = registry.active.clone();
            registry.previous_active = current;
            registry.active = Some(target.clone());
            for entry in registry.records.iter_mut() {
                if entry.artifact_id == target {
                    entry.state = ArtifactState::Active;
                } else if entry.state == ArtifactState::Active {
                    entry.state = ArtifactState::RolledBack;
                }
            }
            registry.generation += 1;
            registry.generation
        };
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        self.revocation
            .record_generation_transition(generation, Some(&target), Some(&record.sha256), actor)
            .map_err(|e| {
                self.quarantine_uncertain_commit(e.clone());
                ArtifactError::Io(e)
            })?;
        self.fire_hook(RaceBoundary::BeforeMutationCommit);
        pin_artifact_runtime(&artifact);
        let arc_artifact = Arc::new(artifact);
        {
            let mut served = self.served.write();
            served.generation = generation;
            served.commit_epoch += 1;
            let commit_epoch = served.commit_epoch;
            served.active = Some(Active {
                artifact_id: target.clone(),
                sha256: record.sha256,
                generation,
                commit_epoch,
                artifact: arc_artifact,
            });
        }
        self.invalidate_caches();
        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": target,
            "rolled_back_by": actor,
            "generation": generation,
            "cache_invalidated": true,
        }))
    }

    /// Revoke the active artifact with a linearizable commit boundary and
    /// external tamper-evident tombstone persistence.
    pub fn revoke(&self, actor: &str, reason: &str) -> Result<Value, ArtifactError> {
        if reason.trim().is_empty() {
            return Err(ArtifactError::Invalid("`reason` is required".to_string()));
        }
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;
        let current =
            self.served.read().active.clone().ok_or_else(|| {
                ArtifactError::Governance("no active artifact to revoke".to_string())
            })?;

        self.revocation
            .begin_revocation_intent(
                crate::revocation::RevocationKind::Artifact,
                &current.artifact_id,
                Some(&current.sha256),
                current.generation,
                actor,
                reason,
            )
            .map_err(|e| ArtifactError::Io(e.to_string()))?;

        let new_generation = {
            let mut registry = self.registry.write();
            registry.active = None;
            if registry.previous_active.as_ref().is_some_and(|prev| {
                registry
                    .records
                    .iter()
                    .any(|r| &r.artifact_id == prev && r.sha256 == current.sha256)
            }) {
                registry.previous_active = None;
            }
            for entry in registry.records.iter_mut() {
                if entry.artifact_id == current.artifact_id || entry.sha256 == current.sha256 {
                    entry.state = ArtifactState::Revoked;
                    entry.revoked_at = Some(alr_models::knowledge_artifact::now_iso8601());
                    entry.revoke_reason = Some(reason.to_string());
                }
            }
            registry.generation += 1;
            registry.generation
        };
        if let Err(err) = self.persist() {
            return Err(ArtifactError::Io(err.to_string()));
        }
        let entry = self
            .revocation
            .record_revocation(
                crate::revocation::RevocationKind::Artifact,
                &current.artifact_id,
                Some(&current.artifact_id),
                Some(&current.sha256),
                None,
                None,
                new_generation,
                None,
                None,
                actor,
                reason,
            )
            .map_err(|e| {
                self.quarantine_uncertain_commit(e.clone());
                ArtifactError::Io(e)
            })?;

        self.fire_hook(RaceBoundary::BeforeMutationCommit);
        {
            let mut served = self.served.write();
            served.active = None;
            served.generation = new_generation;
            served.commit_epoch += 1;
        }
        self.invalidate_caches();
        self.revocation.finish_revocation_intent();
        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": current.artifact_id,
            "sha256": current.sha256,
            "revoked": true,
            "revoked_by": actor,
            "reason": reason,
            "generation": new_generation,
            "revocation_seq": entry.seq,
            "cache_invalidated": true,
            "consistency": "linearizable_commit_boundary",
            "action_authorized": false,
        }))
    }

    /// Decide with the active artifact.
    pub fn decide(&self, text: &str) -> Result<Value, ArtifactError> {
        self.decide_with_consistency(text, false)
    }

    /// Decide with the active artifact under either `snapshot` or `strong` consistency.
    ///
    /// - `snapshot`: atomically acquires `(artifact, generation, commit_epoch)` together and
    ///   finishes scoring against that consistent immutable snapshot.
    /// - `strong`: validates under the read-commit lock that the generation is still current
    ///   and unquarantined and holds the read-commit lock through response construction, so
    ///   any decision committed after a revocation linearization point cannot use the revoked
    ///   generation (returns HTTP 409 Conflict instead). Bytes already written to network
    ///   buffers before revocation are outside server recall; callers requiring action-time
    ///   guarantees should re-check `/v1/artifacts/freshness`.
    pub fn decide_with_consistency(
        &self,
        text: &str,
        strong: bool,
    ) -> Result<Value, ArtifactError> {
        self.fire_hook(RaceBoundary::BeforeSnapshot);
        let snap = {
            let state = self.served.read();
            if state.quarantined || self.revocation.is_quarantined() {
                return Err(ArtifactError::Quarantined(format!(
                    "runtime is quarantined awaiting Admin restore reconciliation: {}",
                    self.revocation.quarantine_reasons().join("; ")
                )));
            }
            state.active.clone().ok_or_else(|| {
                ArtifactError::NotFound(
                    "no active artifact; import and promote one first".to_string(),
                )
            })?
        };
        let rev_seq_before = self.revocation.revocation_seq();
        let restore_before = self.revocation.restore_generation();
        self.fire_hook(RaceBoundary::AfterSnapshot);
        self.fire_hook(RaceBoundary::DuringInference);
        let decision = snap.artifact.decide(text);
        self.fire_hook(RaceBoundary::AfterInference);

        if strong {
            self.fire_hook(RaceBoundary::BeforeValidation);
            // Serialize with durable authority mutations, not just served publication.
            let _lifecycle = self.access.lock();
            let commit_guard = self.served.read();
            if commit_guard.quarantined || self.revocation.is_quarantined() {
                return Err(ArtifactError::Quarantined(
                    "runtime entered restore quarantine before decision commit".to_string(),
                ));
            }
            let unchanged = commit_guard.generation == snap.generation
                && commit_guard.commit_epoch == snap.commit_epoch
                && self.revocation.revocation_seq() == rev_seq_before
                && self.revocation.restore_generation() == restore_before
                && self
                    .revocation
                    .check_digest_or_id_revoked(Some(&snap.artifact_id), Some(&snap.sha256))
                    .is_none()
                && commit_guard.active.as_ref().is_some_and(|current| {
                    current.artifact_id == snap.artifact_id
                        && current.sha256 == snap.sha256
                        && current.generation == snap.generation
                });
            if !unchanged {
                return Err(ArtifactError::Conflict(format!(
                    "active knowledge generation changed from {} to {} \
                     while the decision was computed; retry against the new generation",
                    snap.generation, commit_guard.generation
                )));
            }
            self.fire_hook(RaceBoundary::AfterValidationBeforeCommit);
            self.verify_commit_authority(rev_seq_before, restore_before)?;
            let payload = json!({
                "tenant": self.tenant,
                "artifact_id": snap.artifact_id,
                "artifact_sha256": snap.sha256,
                "generation": snap.generation,
                "commit_epoch": commit_guard.commit_epoch,
                "revocation_seq": rev_seq_before,
                "restore_generation": restore_before,
                "consistency": "strong",
                "decision": decision,
                "action_authorized": false,
            });
            drop(commit_guard);
            return Ok(payload);
        }

        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": snap.artifact_id,
            "artifact_sha256": snap.sha256,
            "generation": snap.generation,
            "commit_epoch": snap.commit_epoch,
            "revocation_seq": rev_seq_before,
            "restore_generation": restore_before,
            "consistency": "snapshot",
            "decision": decision,
            "action_authorized": false,
        }))
    }

    /// Execute a request-time dynamic-choice evaluation against an atomic snapshot of any active
    /// `SemanticRepresentation` (`ALRSR1`) artifact, falling back cleanly to `None` (`R0`) when
    /// no semantic artifact is active, while enforcing quarantine and `strong` consistency.
    /// Inspect whether a capability is authorized for `(domain, task_profile)` against the
    /// currently active artifact under the configured governance mode and policies.
    pub fn capability_authorization_state(
        &self,
        capability: &str,
        domain: &str,
        task_profile: &str,
    ) -> CapabilityAuthorizationView {
        let (quarantined, snap_active, snap_gen) = {
            let s = self.served.read();
            (s.quarantined, s.active.clone(), s.generation)
        };
        self.compute_capability_authorization(
            quarantined,
            snap_active.as_ref(),
            snap_gen,
            capability,
            domain,
            task_profile,
        )
    }

    fn compute_capability_authorization(
        &self,
        served_quarantined: bool,
        snap_active: Option<&Active>,
        snap_gen: u64,
        capability: &str,
        domain: &str,
        task_profile: &str,
    ) -> CapabilityAuthorizationView {
        let policy = self
            .serve_config
            .capability_policies
            .for_capability(capability)
            .cloned()
            .unwrap_or_else(crate::config::CapabilityPolicyConfig::default_choice);
        let policy_digest = policy.digest(capability);
        let gov_mode = self.serve_config.capability_governance;

        let mut view = CapabilityAuthorizationView {
            capability: capability.to_string(),
            domain: domain.to_string(),
            task_profile: task_profile.to_string(),
            governance_mode: gov_mode.as_str().to_string(),
            fallback_policy: policy.fallback_policy,
            supported: false,
            evaluated: false,
            passed_policy: false,
            approved: false,
            authorized: false,
            active_generation: snap_gen,
            artifact_id: snap_active.map(|a| a.artifact_id.clone()),
            artifact_sha256: snap_active.map(|a| a.sha256.clone()),
            policy_digest: policy_digest.clone(),
            eval_dataset_id: None,
            eval_dataset_sha256: None,
            evidence_digest: None,
            revocation_state: "unrevoked".to_string(),
            reason: "no_active_artifact".to_string(),
        };

        if served_quarantined || self.revocation.is_quarantined() {
            view.revocation_state = "quarantined".to_string();
            view.reason = "runtime_quarantined".to_string();
            return view;
        }
        let Some(active) = snap_active else {
            return view;
        };

        let explicit_supported = match capability {
            "choice" => active.artifact.supports_semantic_choice(),
            "noul" => active.artifact.supports_semantic_noul(),
            "score" => active.artifact.supports_semantic_score(),
            _ => false,
        };
        let legacy_supported = gov_mode == CapabilityGovernanceMode::LegacyArtifactBundle
            && match capability {
                "choice" => active.artifact.semantic_representation().is_some(),
                "noul" => active
                    .artifact
                    .semantic_representation()
                    .is_some_and(|r| r.spec.v93.is_some()),
                "score" => explicit_supported,
                _ => false,
            };
        let supported = explicit_supported || legacy_supported;
        view.supported = explicit_supported;
        if !supported {
            view.reason = format!("artifact_does_not_support_semantic_{capability}");
            return view;
        }

        if let Some(rev_reason) = self.revocation.check_capability_revoked(
            &active.sha256,
            capability,
            domain,
            task_profile,
        ) {
            view.revocation_state = "revoked".to_string();
            view.reason = rev_reason;
            return view;
        }

        // Legacy compatibility path: only entered when explicitly configured via
        // `ALR_CAPABILITY_GOVERNANCE=legacy_artifact_bundle` (off by default).
        if gov_mode == CapabilityGovernanceMode::LegacyArtifactBundle {
            view.authorized = true;
            view.reason = "authorized_legacy_artifact_bundle_opt_in".to_string();
            return view;
        }

        // Strict governed activation checks: policy scope, independent verified evaluation,
        // distinct governance approval, integrity seal, active generation, policy digest,
        // pinned dataset digest, and unrevoked status.
        if !policy
            .allowed_domains
            .iter()
            .any(|d| d == "*" || d == domain)
        {
            view.reason = format!("domain `{domain}` not allowed by capability policy");
            return view;
        }
        if !policy
            .allowed_task_profiles
            .iter()
            .any(|p| p == task_profile)
        {
            view.reason = format!("task_profile `{task_profile}` not allowed by capability policy");
            return view;
        }

        let reg = self.registry.read();
        let eval_opt = reg
            .capability_evaluations
            .iter()
            .rev()
            .find(|e| {
                e.artifact_sha256 == active.sha256
                    && e.tenant == self.tenant
                    && e.domain == domain
                    && e.capability == capability
                    && e.task_profile == task_profile
            })
            .cloned();
        let grant_opt = reg
            .capability_grants
            .iter()
            .rev()
            .find(|g| {
                g.artifact_sha256 == active.sha256
                    && g.tenant == self.tenant
                    && g.domain == domain
                    && g.capability == capability
                    && g.task_profile == task_profile
            })
            .cloned();
        drop(reg);

        if let Some(ev) = &eval_opt {
            view.evaluated = true;
            view.passed_policy = ev.passed_policy && ev.policy_digest == policy_digest;
            view.eval_dataset_id = Some(ev.dataset_id.clone());
            view.eval_dataset_sha256 = Some(ev.dataset_sha256.clone());
            view.evidence_digest = Some(ev.evidence_digest.clone());
            if let Err(error) =
                ev.verify_current_authority(&self.evaluators, self.serve_config.evidence_mode)
            {
                view.passed_policy = false;
                view.reason = format!("capability evaluation authority changed: {error}");
                return view;
            }
        } else {
            view.reason = format!(
                "capability `{capability}` not independently evaluated for domain `{domain}` task_profile `{task_profile}`"
            );
            return view;
        }

        let Some(grant) = grant_opt else {
            view.reason = if view.passed_policy {
                format!(
                    "capability `{capability}` evaluated for domain `{domain}` task_profile `{task_profile}` but awaiting explicit approval"
                )
            } else {
                format!(
                    "capability `{capability}` failed policy thresholds or policy changed after evaluation"
                )
            };
            return view;
        };

        if let Err(err) = grant.verify_seal(self.serve_config.revocation_hmac_key.as_deref()) {
            view.revocation_state = "tampered_grant".to_string();
            view.reason = format!("capability grant integrity check failed: {err}");
            return view;
        }
        if grant.revoked {
            view.revocation_state = "revoked".to_string();
            view.reason = grant
                .revoked_reason
                .clone()
                .unwrap_or_else(|| "capability_grant_revoked".to_string());
            return view;
        }
        view.approved = true;

        if grant.active_generation != snap_gen {
            view.reason = format!(
                "capability grant active_generation ({}) does not match active serving generation ({snap_gen})",
                grant.active_generation
            );
            return view;
        }
        if grant.policy_digest != policy_digest {
            view.reason = format!(
                "capability policy digest changed ({} != {}) since grant approval",
                grant.policy_digest, policy_digest
            );
            return view;
        }
        let Some(ev) = eval_opt else {
            return view;
        };
        if !ev.passed_policy || ev.evidence_digest != grant.evidence_digest {
            view.reason = "matching passed evaluation evidence missing for grant".to_string();
            return view;
        }
        if ev.policy_digest != policy_digest {
            view.reason = "evaluation policy digest is stale relative to active policy".to_string();
            return view;
        }
        if !crate::capability_evidence::check_policy_thresholds(
            capability,
            &policy,
            &grant.operating_point,
        )
        .is_empty()
        {
            view.reason =
                "approved operating point does not satisfy active policy thresholds".to_string();
            return view;
        }

        // Re-verify pinned evaluation dataset trust and live digest on disk.
        let ds_ok = {
            let trust_ok = self
                .dataset_trust(&grant.eval_dataset_id)
                .is_some_and(|t| t.trust.is_trusted());
            let ds_cfg = self
                .datasets
                .read()
                .iter()
                .find(|d| d.dataset_id == grant.eval_dataset_id)
                .cloned();
            if !trust_ok {
                Err(format!(
                    "evaluation dataset `{}` is no longer trusted",
                    grant.eval_dataset_id
                ))
            } else if let Some(ds) = ds_cfg {
                match dataset_digest(&ds.path) {
                    Ok(actual) if actual == grant.eval_dataset_sha256 && ds.sha256 == actual => {
                        Ok(())
                    }
                    Ok(actual) => Err(format!(
                        "evaluation dataset `{}` digest mismatch (grant {} vs live {actual})",
                        grant.eval_dataset_id, grant.eval_dataset_sha256
                    )),
                    Err(e) => Err(format!(
                        "cannot hash evaluation dataset `{}`: {e}",
                        grant.eval_dataset_id
                    )),
                }
            } else {
                Err(format!(
                    "pinned evaluation dataset `{}` missing from configuration",
                    grant.eval_dataset_id
                ))
            }
        };
        if let Err(err) = ds_ok {
            view.reason = err;
            return view;
        }

        view.authorized = true;
        view.reason = format!(
            "authorized_governed_grant:gen={snap_gen}:dataset={}",
            grant.eval_dataset_id
        );
        view
    }

    /// Independently validate one semantic capability (`choice`, `noul`, `score`) of an imported
    /// artifact against a trusted held-out dataset and active capability policy.
    pub fn validate_capability(
        &self,
        actor: &str,
        evaluator_kind: &str,
        mut evidence: SubmittedCapabilityEvidence,
    ) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;

        let cap = evidence.capability.trim().to_ascii_lowercase();
        let domain = evidence.domain.trim().to_string();
        let task_profile = evidence.task_profile.trim().to_string();
        if domain == "*" || domain.is_empty() {
            return Err(ArtifactError::Governance(
                "capability validation requires an explicit concrete `domain` (wildcards are forbidden)"
                    .to_string(),
            ));
        }
        evidence.capability = cap.clone();
        evidence.domain = domain.clone();
        evidence.task_profile = task_profile.clone();

        let rec = {
            let reg = self.registry.read();
            reg.records
                .iter()
                .find(|r| r.sha256 == evidence.artifact_sha256)
                .cloned()
                .ok_or_else(|| {
                    ArtifactError::NotFound(format!(
                        "no imported artifact with sha256 `{}`",
                        evidence.artifact_sha256
                    ))
                })?
        };
        if rec.state == ArtifactState::Revoked {
            return Err(ArtifactError::Conflict(format!(
                "artifact `{}` is revoked",
                rec.artifact_id
            )));
        }
        if let Some(reason) = self
            .revocation
            .check_digest_or_id_revoked(Some(&rec.artifact_id), Some(&rec.sha256))
        {
            return Err(ArtifactError::Conflict(reason));
        }
        let raw = read_bound_blob(&self.artifact_path(&rec.sha256), &rec, self.max_bytes)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        let artifact = KnowledgeArtifact::from_bytes(&raw)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;

        let trust_ok = self
            .dataset_trust(&evidence.dataset_id)
            .is_some_and(|t| t.trust.is_trusted());
        let datasets = self.datasets.read().clone();
        let evaluated_at = alr_models::knowledge_artifact::now_iso8601();

        let verified = verify_capability_evaluation(
            &self.serve_config,
            &artifact,
            &self.decision,
            &rec.sha256,
            evaluator_kind,
            actor,
            &evaluated_at,
            &evidence,
            &datasets,
            &self.evaluators,
            trust_ok,
        )
        .map_err(|err| ArtifactError::Governance(err.to_string()))?;

        {
            let mut reg = self.registry.write();
            if let Some(prev) = reg
                .capability_evidence_ledger
                .iter()
                .find(|u| u.evidence_digest == verified.evidence_digest)
            {
                if prev.artifact_sha256 != verified.artifact_sha256
                    || prev.capability != verified.capability
                    || prev.domain != verified.domain
                    || prev.task_profile != verified.task_profile
                {
                    return Err(ArtifactError::Governance(format!(
                        "capability evidence digest `{}` cannot be replayed across artifacts, capabilities, domains, or task profiles",
                        verified.evidence_digest
                    )));
                }
            } else {
                reg.capability_evidence_ledger.push(CapabilityEvidenceUse {
                    evidence_digest: verified.evidence_digest.clone(),
                    artifact_sha256: verified.artifact_sha256.clone(),
                    capability: verified.capability.clone(),
                    domain: verified.domain.clone(),
                    task_profile: verified.task_profile.clone(),
                    verified_at: evaluated_at.clone(),
                });
            }
            reg.capability_evaluations.retain(|e| {
                !(e.artifact_sha256 == verified.artifact_sha256
                    && e.tenant == verified.tenant
                    && e.domain == verified.domain
                    && e.capability == verified.capability
                    && e.task_profile == verified.task_profile)
            });
            reg.capability_evaluations.push(verified.clone());
        }
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;

        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": rec.artifact_id,
            "artifact_sha256": rec.sha256,
            "capability": verified.capability,
            "domain": verified.domain,
            "task_profile": verified.task_profile,
            "supported": true,
            "evaluated": true,
            "passed_policy": verified.passed_policy,
            "approved": false,
            "authorized": false,
            "policy_digest": verified.policy_digest,
            "policy_failures": verified.policy_failures,
            "evaluation": verified,
        }))
    }

    /// Explicitly approve a validated capability of the currently active artifact for one
    /// `(domain, task_profile)` scope under the active serving generation and policy digest.
    pub fn approve_capability(&self, actor: &str, body: &Value) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;

        let capability = body
            .get("capability")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .ok_or_else(|| ArtifactError::Invalid("`capability` is required".to_string()))?;
        if !matches!(capability.as_str(), "choice" | "noul" | "score") {
            return Err(ArtifactError::Invalid(format!(
                "unsupported capability `{capability}`"
            )));
        }
        let domain = body
            .get("domain")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "*")
            .ok_or_else(|| {
                ArtifactError::Governance(
                    "concrete non-wildcard `domain` is required for capability approval"
                        .to_string(),
                )
            })?
            .to_string();
        let task_profile = body
            .get("task_profile")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("default")
            .to_string();

        let (active_id, active_sha, active_gen) = {
            let served = self.served.read();
            let active = served.active.as_ref().ok_or_else(|| {
                ArtifactError::Governance(
                    "an artifact must be active before approving capability grants".to_string(),
                )
            })?;
            (
                active.artifact_id.clone(),
                active.sha256.clone(),
                served.generation,
            )
        };
        if let Some(req_id) = body.get("artifact_id").and_then(Value::as_str) {
            if req_id != active_id {
                return Err(ArtifactError::Conflict(format!(
                    "requested artifact_id `{req_id}` is not the currently active artifact `{active_id}`"
                )));
            }
        }
        if let Some(req_sha) = body.get("artifact_sha256").and_then(Value::as_str) {
            if req_sha != active_sha {
                return Err(ArtifactError::Conflict(format!(
                    "requested artifact_sha256 `{req_sha}` does not match active `{active_sha}`"
                )));
            }
        }

        if let Some(rev) = self.revocation.check_capability_revoked(
            &active_sha,
            &capability,
            &domain,
            &task_profile,
        ) {
            return Err(ArtifactError::Conflict(rev));
        }

        let policy = self
            .serve_config
            .capability_policies
            .for_capability(&capability)
            .ok_or_else(|| ArtifactError::Invalid("missing policy for capability".to_string()))?;
        let policy_digest = policy.digest(&capability);

        let eval = {
            let reg = self.registry.read();
            reg.capability_evaluations
                .iter()
                .rev()
                .find(|e| {
                    e.artifact_sha256 == active_sha
                        && e.tenant == self.tenant
                        && e.domain == domain
                        && e.capability == capability
                        && e.task_profile == task_profile
                })
                .cloned()
                .ok_or_else(|| {
                    ArtifactError::Governance(format!(
                        "capability `{capability}` for domain `{domain}` task_profile `{task_profile}` \
                         has not been independently evaluated for active artifact `{active_id}`"
                    ))
                })?
        };
        if !eval.passed_policy {
            return Err(ArtifactError::Governance(format!(
                "cannot approve capability `{capability}` because policy checks failed: {}",
                eval.policy_failures.join("; ")
            )));
        }
        if eval.policy_digest != policy_digest {
            return Err(ArtifactError::Governance(
                "capability evaluation policy_digest does not match current active policy; re-validate capability"
                    .to_string(),
            ));
        }
        eval.verify_current_authority(&self.evaluators, self.serve_config.evidence_mode)
            .map_err(|error| {
                ArtifactError::Governance(format!(
                    "capability evaluation authority changed: {error}"
                ))
            })?;
        if !crate::capability_evidence::check_policy_thresholds(
            &capability,
            policy,
            &eval.operating_point,
        )
        .is_empty()
        {
            return Err(ArtifactError::Governance(
                "capability evaluation no longer passes active policy".into(),
            ));
        }
        if policy.require_distinct_approver
            && (actor == eval.evaluated_by || actor == eval.evaluator_id)
        {
            return Err(ArtifactError::Governance(format!(
                "separate accountability forbids `{actor}` from approving a capability evaluation they executed"
            )));
        }

        // Re-verify live dataset trust & digest before granting approval.
        let ds_trusted = self
            .dataset_trust(&eval.dataset_id)
            .is_some_and(|t| t.trust.is_trusted());
        let ds_live_sha = self
            .datasets
            .read()
            .iter()
            .find(|d| d.dataset_id == eval.dataset_id)
            .and_then(|d| dataset_digest(&d.path).ok());
        if !ds_trusted || ds_live_sha.as_deref() != Some(eval.dataset_sha256.as_str()) {
            return Err(ArtifactError::Governance(format!(
                "evaluation dataset `{}` trust or digest changed since validation",
                eval.dataset_id
            )));
        }

        let mut grant = CapabilityGrant {
            artifact_id: active_id.clone(),
            artifact_sha256: active_sha.clone(),
            tenant: self.tenant.clone(),
            domain: domain.clone(),
            capability: capability.clone(),
            task_profile: task_profile.clone(),
            policy_digest,
            eval_dataset_id: eval.dataset_id.clone(),
            eval_dataset_sha256: eval.dataset_sha256.clone(),
            evidence_digest: eval.evidence_digest.clone(),
            evaluator_id: eval.evaluator_id.clone(),
            operating_point: eval.operating_point.clone(),
            active_generation: active_gen,
            approved_by: actor.to_string(),
            approved_at: alr_models::knowledge_artifact::now_iso8601(),
            revoked: false,
            revoked_reason: None,
            grant_sha256: String::new(),
            hmac_sha256: None,
        };
        grant.seal(self.serve_config.revocation_hmac_key.as_deref());

        {
            let mut reg = self.registry.write();
            reg.capability_grants.retain(|g| {
                !(g.artifact_sha256 == grant.artifact_sha256
                    && g.tenant == grant.tenant
                    && g.domain == grant.domain
                    && g.capability == grant.capability
                    && g.task_profile == grant.task_profile)
            });
            reg.capability_grants.push(grant.clone());
        }
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        self.invalidate_caches();

        let view = self.capability_authorization_state(&capability, &domain, &task_profile);
        Ok(json!({
            "tenant": self.tenant,
            "grant": grant,
            "capability_state": view,
        }))
    }

    /// Revoke only a specific capability scope (`(capability, domain, task_profile)`)
    /// without disabling unrelated capabilities on the active artifact.
    pub fn revoke_capability(&self, actor: &str, body: &Value) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        self.ensure_not_quarantined()?;

        let capability = body
            .get("capability")
            .and_then(Value::as_str)
            .map(|s| s.trim().to_ascii_lowercase())
            .ok_or_else(|| ArtifactError::Invalid("`capability` is required".to_string()))?;
        if !matches!(capability.as_str(), "choice" | "noul" | "score") {
            return Err(ArtifactError::Invalid(format!(
                "unsupported capability `{capability}`"
            )));
        }
        let domain = body
            .get("domain")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("default")
            .to_string();
        let task_profile = body
            .get("task_profile")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("default")
            .to_string();
        let reason = body
            .get("reason")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ArtifactError::Invalid("`reason` is required".to_string()))?
            .to_string();

        let (active_id, active_sha, active_gen) = {
            let s = self.served.read();
            let a = s.active.as_ref().ok_or_else(|| {
                ArtifactError::Governance(
                    "no active artifact for capability revocation".to_string(),
                )
            })?;
            (a.artifact_id.clone(), a.sha256.clone(), s.generation)
        };
        let target_sha = body
            .get("artifact_sha256")
            .and_then(Value::as_str)
            .unwrap_or(&active_sha)
            .to_string();

        let entry = self
            .revocation
            .record_capability_revocation(
                actor,
                &active_id,
                &target_sha,
                &capability,
                &domain,
                &task_profile,
                active_gen,
                &reason,
            )
            .map_err(ArtifactError::Io)?;

        {
            let hmac_key = self.serve_config.revocation_hmac_key.as_deref();
            let mut reg = self.registry.write();
            for grant in reg.capability_grants.iter_mut() {
                if grant.artifact_sha256 == target_sha
                    && grant.capability == capability
                    && grant.domain == domain
                    && grant.task_profile == task_profile
                {
                    grant.revoked = true;
                    grant.revoked_reason = Some(reason.clone());
                    grant.seal(hmac_key);
                }
            }
        }
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        self.served.write().commit_epoch += 1;
        self.invalidate_caches();

        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": active_id,
            "artifact_sha256": target_sha,
            "capability": capability,
            "domain": domain,
            "task_profile": task_profile,
            "revoked": true,
            "revoked_by": actor,
            "reason": reason,
            "revocation_seq": entry.seq,
        }))
    }

    /// Structured per-capability governance status across `choice`, `noul`, and `score`.
    pub fn capability_status_summary(
        &self,
        domain: Option<&str>,
        task_profile: Option<&str>,
    ) -> Value {
        let domain_str = domain.unwrap_or("default");
        let profile_str = task_profile.unwrap_or("default");
        let (quarantined, snap_active, snap_gen) = {
            let s = self.served.read();
            (s.quarantined, s.active.clone(), s.generation)
        };
        let mut matrix = serde_json::Map::new();
        for cap in ["choice", "noul", "score"] {
            let view = self.compute_capability_authorization(
                quarantined,
                snap_active.as_ref(),
                snap_gen,
                cap,
                domain_str,
                profile_str,
            );
            matrix.insert(cap.to_string(), json!(view));
        }
        let reg = self.registry.read();
        json!({
            "tenant": self.tenant,
            "governance_mode": self.serve_config.capability_governance.as_str(),
            "domain": domain_str,
            "task_profile": profile_str,
            "active_generation": snap_gen,
            "capabilities": matrix,
            "evaluations": reg.capability_evaluations,
            "grants": reg.capability_grants,
            "revocations": self.revocation.revoked_capability_entries(),
        })
    }

    /// Execute one dynamic request (`choice`, `noul`, `score`) through a unified governed gate.
    ///
    /// Semantic weights are forwarded to `f` ONLY when `CapabilityAuthorizationView.authorized`
    /// is `true` for `(capability, domain, task_profile)`. Unqualified, stale, wrong-domain,
    /// policy-invalidated, or revoked capabilities are never passed as active semantic models.
    pub fn evaluate_capability_with_consistency<T>(
        &self,
        capability: &str,
        domain: &str,
        task_profile: &str,
        strong: bool,
        f: impl FnOnce(
            Option<&alr_models::semantic_compiler::SemanticCompilerModel>,
            &CapabilityAuthorizationView,
        ) -> Result<T, ArtifactError>,
        build_payload: impl FnOnce(
            T,
            DynamicChoiceArtifactProvenance,
            CapabilityAuthorizationView,
        ) -> Value,
    ) -> Result<Value, ArtifactError> {
        self.fire_hook(RaceBoundary::BeforeSnapshot);
        let (quarantined, snap_active, snap_gen, snap_epoch) = {
            let state = self.served.read();
            if state.quarantined || self.revocation.is_quarantined() {
                return Err(ArtifactError::Quarantined(format!(
                    "runtime is quarantined awaiting Admin restore reconciliation: {}",
                    self.revocation.quarantine_reasons().join("; ")
                )));
            }
            (
                state.quarantined,
                state.active.clone(),
                state.generation,
                state.commit_epoch,
            )
        };
        let rev_seq_before = self.revocation.revocation_seq();
        let restore_before = self.revocation.restore_generation();
        let auth_before = self.compute_capability_authorization(
            quarantined,
            snap_active.as_ref(),
            snap_gen,
            capability,
            domain,
            task_profile,
        );
        self.fire_hook(RaceBoundary::AfterSnapshot);
        self.fire_hook(RaceBoundary::DuringInference);

        let repr = if auth_before.authorized {
            snap_active
                .as_ref()
                .and_then(|a| a.artifact.semantic_representation())
        } else {
            None
        };
        let outcome = f(repr, &auth_before)?;
        self.fire_hook(RaceBoundary::AfterInference);

        if strong {
            self.fire_hook(RaceBoundary::BeforeValidation);
            // All governed artifact, capability and continual mutations take
            // this lock before changing authority or served state.
            let _lifecycle = self.access.lock();
            let commit_guard = self.served.read();
            let (c_quar, c_active, c_gen, c_epoch) = {
                if commit_guard.quarantined || self.revocation.is_quarantined() {
                    return Err(ArtifactError::Quarantined(
                        "runtime entered restore quarantine before decision commit".to_string(),
                    ));
                }
                let same_active = match (&commit_guard.active, &snap_active) {
                    (None, None) => true,
                    (Some(cur), Some(prev)) => {
                        cur.artifact_id == prev.artifact_id
                            && cur.sha256 == prev.sha256
                            && cur.generation == prev.generation
                    }
                    _ => false,
                };
                if commit_guard.generation != snap_gen
                    || commit_guard.commit_epoch != snap_epoch
                    || !same_active
                {
                    return Err(ArtifactError::Conflict(format!(
                        "active knowledge generation or epoch changed ({}:{} -> {}:{}) while dynamic `{capability}` was computed; retry against the new generation",
                        snap_gen, snap_epoch, commit_guard.generation, commit_guard.commit_epoch
                    )));
                }
                (
                    commit_guard.quarantined,
                    commit_guard.active.clone(),
                    commit_guard.generation,
                    commit_guard.commit_epoch,
                )
            };
            let rev_seq_after = self.revocation.revocation_seq();
            if rev_seq_after != rev_seq_before {
                return Err(ArtifactError::Conflict(format!(
                    "revocation sequence changed from {rev_seq_before} to {rev_seq_after} while dynamic `{capability}` was computed; retry against the updated state"
                )));
            }
            let auth_after = self.compute_capability_authorization(
                c_quar,
                c_active.as_ref(),
                c_gen,
                capability,
                domain,
                task_profile,
            );
            if auth_after != auth_before {
                return Err(ArtifactError::Conflict(format!(
                    "capability `{capability}` authorization changed during strong evaluation ({} -> {})",
                    auth_before.reason, auth_after.reason
                )));
            }
            self.fire_hook(RaceBoundary::AfterValidationBeforeCommit);
            self.verify_commit_authority(rev_seq_before, restore_before)?;
            let prov = DynamicChoiceArtifactProvenance {
                tenant: self.tenant.clone(),
                artifact_id: snap_active.as_ref().map(|a| a.artifact_id.clone()),
                artifact_sha256: snap_active.as_ref().map(|a| a.sha256.clone()),
                generation: snap_gen,
                commit_epoch: c_epoch,
                revocation_seq: rev_seq_after,
                restore_generation: restore_before,
                consistency: "strong",
                semantic_representation_used: repr.is_some(),
            };
            return Ok(build_payload(outcome, prov, auth_after));
        }

        let prov = DynamicChoiceArtifactProvenance {
            tenant: self.tenant.clone(),
            artifact_id: snap_active.as_ref().map(|a| a.artifact_id.clone()),
            artifact_sha256: snap_active.as_ref().map(|a| a.sha256.clone()),
            generation: snap_gen,
            commit_epoch: snap_epoch,
            revocation_seq: rev_seq_before,
            restore_generation: restore_before,
            consistency: "snapshot",
            semantic_representation_used: repr.is_some(),
        };
        Ok(build_payload(outcome, prov, auth_before))
    }

    pub fn evaluate_dynamic_with_consistency<T>(
        &self,
        strong: bool,
        f: impl FnOnce(
            Option<&alr_models::semantic_compiler::SemanticCompilerModel>,
        ) -> Result<T, ArtifactError>,
        build_payload: impl FnOnce(T, DynamicChoiceArtifactProvenance) -> Value,
    ) -> Result<Value, ArtifactError> {
        self.evaluate_capability_with_consistency(
            "choice",
            "default",
            "default",
            strong,
            |repr, _| f(repr),
            |outcome, prov, _| build_payload(outcome, prov),
        )
    }

    /// Execute a request-time dynamic `Score` evaluation under strict capability governance.
    pub fn evaluate_dynamic_score_with_consistency<T>(
        &self,
        strong: bool,
        f: impl FnOnce(
            Option<&alr_models::semantic_compiler::SemanticCompilerModel>,
        ) -> Result<T, ArtifactError>,
        build_payload: impl FnOnce(T, DynamicChoiceArtifactProvenance, bool) -> Value,
    ) -> Result<Value, ArtifactError> {
        self.evaluate_capability_with_consistency(
            "score",
            "default",
            "default",
            strong,
            |repr, _| f(repr),
            |outcome, prov, auth| build_payload(outcome, prov, auth.authorized),
        )
    }
}

/// Per-scope capability authorization snapshot passed into batch ALR Decisions evaluation.
///
/// Semantic weights are only exposed through [`Self::semantic_model_for`] when
/// `(capability, domain, task_profile)` is explicitly authorized in the batch snapshot.
#[derive(Debug, Clone)]
pub struct BatchCapabilityContext<'a> {
    pub artifact_generation: u64,
    pub commit_epoch: u64,
    pub revocation_seq: u64,
    pub restore_generation: u64,
    semantic_representation: Option<&'a alr_models::semantic_compiler::SemanticCompilerModel>,
    authorizations: BTreeMap<(String, String, String), CapabilityAuthorizationView>,
    default_fallbacks: BTreeMap<String, CapabilityFallbackPolicy>,
}

impl<'a> BatchCapabilityContext<'a> {
    pub fn authorization(
        &self,
        capability: &str,
        domain: &str,
        task_profile: &str,
    ) -> Option<&CapabilityAuthorizationView> {
        self.authorizations.get(&(
            capability.to_string(),
            domain.to_string(),
            task_profile.to_string(),
        ))
    }

    pub fn is_authorized(&self, capability: &str, domain: &str, task_profile: &str) -> bool {
        self.authorization(capability, domain, task_profile)
            .is_some_and(|view| view.authorized)
    }

    pub fn semantic_model_for(
        &self,
        capability: &str,
        domain: &str,
        task_profile: &str,
    ) -> Option<&'a alr_models::semantic_compiler::SemanticCompilerModel> {
        if self.is_authorized(capability, domain, task_profile) {
            self.semantic_representation
        } else {
            None
        }
    }

    pub fn fallback_policy(
        &self,
        capability: &str,
        domain: &str,
        task_profile: &str,
    ) -> CapabilityFallbackPolicy {
        self.authorization(capability, domain, task_profile)
            .map(|view| view.fallback_policy)
            .or_else(|| self.default_fallbacks.get(capability).copied())
            .unwrap_or(CapabilityFallbackPolicy::FallbackToBaseline)
    }
}

impl ArtifactService {
    /// Evaluate a heterogeneous multi-question ALR Decisions batch under a single
    /// consistent snapshot of active artifact, commit epoch, revocation sequence,
    /// and independently resolved per-question `(capability, domain, task_profile)`
    /// authorizations.
    pub fn evaluate_batch_with_consistency<T>(
        &self,
        scopes: &[(String, String, String)],
        strong: bool,
        f: impl FnOnce(&BatchCapabilityContext<'_>) -> Result<T, ArtifactError>,
    ) -> Result<T, ArtifactError> {
        self.fire_hook(RaceBoundary::BeforeSnapshot);
        let (quarantined, snap_active, snap_gen, snap_epoch) = {
            let state = self.served.read();
            if state.quarantined || self.revocation.is_quarantined() {
                return Err(ArtifactError::Quarantined(format!(
                    "runtime is quarantined awaiting Admin restore reconciliation: {}",
                    self.revocation.quarantine_reasons().join("; ")
                )));
            }
            (
                state.quarantined,
                state.active.clone(),
                state.generation,
                state.commit_epoch,
            )
        };
        let rev_seq_before = self.revocation.revocation_seq();
        let restore_before = self.revocation.restore_generation();
        let unique_scopes: BTreeSet<(String, String, String)> = scopes.iter().cloned().collect();
        let mut auth_before_map = BTreeMap::new();
        for (capability, domain, task_profile) in &unique_scopes {
            let view = self.compute_capability_authorization(
                quarantined,
                snap_active.as_ref(),
                snap_gen,
                capability,
                domain,
                task_profile,
            );
            auth_before_map.insert(
                (capability.clone(), domain.clone(), task_profile.clone()),
                view,
            );
        }
        let mut default_fallbacks = BTreeMap::new();
        for cap in ["choice", "noul", "score"] {
            if let Some(policy) = self.serve_config.capability_policies.for_capability(cap) {
                default_fallbacks.insert(cap.to_string(), policy.fallback_policy);
            }
        }
        self.fire_hook(RaceBoundary::AfterSnapshot);
        self.fire_hook(RaceBoundary::DuringInference);

        let batch_ctx = BatchCapabilityContext {
            artifact_generation: snap_gen,
            commit_epoch: snap_epoch,
            revocation_seq: rev_seq_before,
            restore_generation: restore_before,
            semantic_representation: snap_active
                .as_ref()
                .and_then(|a| a.artifact.semantic_representation()),
            authorizations: auth_before_map.clone(),
            default_fallbacks,
        };
        let outcome = f(&batch_ctx)?;
        self.fire_hook(RaceBoundary::AfterInference);

        if strong {
            self.fire_hook(RaceBoundary::BeforeValidation);
            // All governed artifact, capability and continual mutations take
            // this lock before changing authority or served state.
            let _lifecycle = self.access.lock();
            let commit_guard = self.served.read();
            let (c_quar, c_active, c_gen) = {
                if commit_guard.quarantined || self.revocation.is_quarantined() {
                    return Err(ArtifactError::Quarantined(
                        "runtime entered restore quarantine before batch decision commit"
                            .to_string(),
                    ));
                }
                let same_active = match (&commit_guard.active, &snap_active) {
                    (None, None) => true,
                    (Some(cur), Some(prev)) => {
                        cur.artifact_id == prev.artifact_id
                            && cur.sha256 == prev.sha256
                            && cur.generation == prev.generation
                    }
                    _ => false,
                };
                if commit_guard.generation != snap_gen
                    || commit_guard.commit_epoch != snap_epoch
                    || !same_active
                {
                    return Err(ArtifactError::Conflict(format!(
                        "active knowledge generation or epoch changed ({}:{} -> {}:{}) during strong batch decisions; retry against new generation",
                        snap_gen, snap_epoch, commit_guard.generation, commit_guard.commit_epoch
                    )));
                }
                (
                    commit_guard.quarantined,
                    commit_guard.active.clone(),
                    commit_guard.generation,
                )
            };
            let rev_seq_after = self.revocation.revocation_seq();
            if rev_seq_after != rev_seq_before {
                return Err(ArtifactError::Conflict(format!(
                    "revocation sequence changed from {rev_seq_before} to {rev_seq_after} during strong batch decisions"
                )));
            }
            for ((capability, domain, task_profile), auth_before) in &auth_before_map {
                let auth_after = self.compute_capability_authorization(
                    c_quar,
                    c_active.as_ref(),
                    c_gen,
                    capability,
                    domain,
                    task_profile,
                );
                if &auth_after != auth_before {
                    return Err(ArtifactError::Conflict(format!(
                        "capability `{capability}` authorization for domain `{domain}` task_profile `{task_profile}` changed during strong batch evaluation ({} -> {})",
                        auth_before.reason, auth_after.reason
                    )));
                }
            }
            self.fire_hook(RaceBoundary::AfterValidationBeforeCommit);
            self.verify_commit_authority(rev_seq_before, restore_before)?;
        }

        Ok(outcome)
    }

    // The lifecycle lock covers governed mutations in this AppState. Recheck
    // separately managed revocation/quarantine changes before returning.
    fn verify_commit_authority(&self, sequence: u64, restore: u64) -> Result<(), ArtifactError> {
        if self.revocation.is_quarantined() {
            return Err(ArtifactError::Quarantined(
                "runtime entered quarantine before response commit".to_string(),
            ));
        }
        if self.revocation.revocation_seq() != sequence
            || self.revocation.restore_generation() != restore
        {
            return Err(ArtifactError::Conflict(
                "authority changed before response commit; retry against current state".to_string(),
            ));
        }
        Ok(())
    }

    pub fn verify_freshness(
        &self,
        expected_artifact_id: Option<&str>,
        expected_generation: u64,
        expected_revocation_seq: Option<u64>,
    ) -> Value {
        let served = self.served.read();
        let quarantined = served.quarantined || self.revocation.is_quarantined();
        let current_seq = self.revocation.revocation_seq();
        let active_matches = served.active.as_ref().is_some_and(|active| {
            expected_artifact_id
                .map(|id| id == active.artifact_id)
                .unwrap_or(true)
        });
        let seq_matches = expected_revocation_seq
            .map(|seq| seq == current_seq)
            .unwrap_or(true);
        let fresh = !quarantined
            && served.generation == expected_generation
            && seq_matches
            && (expected_artifact_id.is_none() || active_matches);
        json!({
            "tenant": self.tenant,
            "fresh": fresh,
            "quarantined": quarantined,
            "expected_generation": expected_generation,
            "current_generation": served.generation,
            "current_artifact_id": served.active.as_ref().map(|a| a.artifact_id.as_str()),
            "current_sha256": served.active.as_ref().map(|a| a.sha256.as_str()),
            "revocation_seq": current_seq,
            "restore_generation": self.revocation.restore_generation(),
            "action_authorized": false,
        })
    }

    pub fn reconcile_restore(&self, actor: &str, body: &Value) -> Result<Value, ArtifactError> {
        self.reconcile_restore_with(actor, body, |_| Ok(json!({})))
    }

    pub(crate) fn reconcile_restore_with(
        &self,
        actor: &str,
        body: &Value,
        recover: impl FnOnce(&crate::revocation::ReconcileOutcome) -> Result<Value, ArtifactError>,
    ) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        if self.uncertain_commit.load(Ordering::Acquire) {
            return Err(ArtifactError::Quarantined("artifact commit outcome is uncertain; restart and reconcile persisted state before resuming".to_string()));
        }
        let acknowledge = body
            .get("acknowledge_restore")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !acknowledge {
            return Err(ArtifactError::Invalid(
                "`acknowledge_restore: true` is required for Admin restore reconciliation"
                    .to_string(),
            ));
        }
        let reason = body
            .get("reason")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ArtifactError::Invalid(
                    "non-empty `reason` is required for reconciliation".to_string(),
                )
            })?;
        let allow_unavailable_authority = body
            .get("allow_unavailable_authority")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        // Keep serving disabled throughout all recovery steps, even though the
        // authority reconciliation itself may have reached a verified state.
        self.revocation
            .flag_quarantine("restore reconciliation in progress".into());
        self.sync_quarantine_state();
        let reg_gen = self.registry.read().generation;
        let outcome = self
            .revocation
            .reconcile(actor, reason, allow_unavailable_authority, reg_gen)
            .map_err(ArtifactError::Governance)?;

        let inventory = dataset_inventory_digest(&self.registry.read().dynamic_datasets)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        self.revocation
            .verify_dataset_inventory(inventory.as_deref())
            .map_err(|e| {
                self.quarantine_uncertain_commit(e.clone());
                ArtifactError::Governance(e)
            })?;

        {
            let mut registry = self.registry.write();
            registry.tenant = Some(self.tenant.clone());
            registry.active = None;
            registry.generation = outcome.generation;
            for entry in registry.records.iter_mut() {
                if outcome.revoked_artifact_ids.contains(&entry.artifact_id)
                    || outcome.revoked_digests.contains(&entry.sha256)
                {
                    entry.state = ArtifactState::Revoked;
                    if entry.revoked_at.is_none() {
                        entry.revoked_at = Some(alr_models::knowledge_artifact::now_iso8601());
                    }
                    if entry.revoke_reason.is_none() {
                        entry.revoke_reason = Some(format!("reconciled during restore: {reason}"));
                    }
                } else if entry.state == ArtifactState::Active {
                    entry.state = ArtifactState::RolledBack;
                }
            }
            if let Some(prev) = registry.previous_active.clone() {
                let prev_revoked = outcome.revoked_artifact_ids.contains(&prev)
                    || registry.records.iter().any(|r| {
                        r.artifact_id == prev
                            && (r.state == ArtifactState::Revoked
                                || outcome.revoked_digests.contains(&r.sha256))
                    });
                if prev_revoked {
                    registry.previous_active = None;
                }
            }
        }
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;

        let recovered = recover(&outcome).map_err(|error| {
            self.quarantine_uncertain_commit(format!("restore recovery: {error}"));
            error
        })?;

        {
            let mut served = self.served.write();
            served.active = None;
            served.quarantined = false;
            served.generation = outcome.generation;
            served.commit_epoch += 1;
        }
        self.invalidate_caches();

        let mut response = json!({
            "tenant": self.tenant,
            "reconciled": true,
            "reconciled_by": actor,
            "reason": reason,
            "generation": outcome.generation,
            "restore_generation": outcome.restore_generation,
            "revocation_seq": outcome.revocation_seq,
            "authority_mode": outcome.authority_mode.as_str(),
            "active": Value::Null,
            "quarantined": false,
            "cache_invalidated": true,
            "revoked_digests_count": outcome.revoked_digests.len(),
            "revoked_skills_count": outcome.revoked_skill_ids.len(),
            "action_authorized": false,
        });
        if let (Some(target), Some(fields)) = (response.as_object_mut(), recovered.as_object()) {
            for (key, value) in fields {
                target.insert(key.clone(), value.clone());
            }
        }
        Ok(response)
    }

    pub fn status(&self) -> Value {
        let registry = self.registry.read().clone();
        let served = self.served.read().clone();
        let cap_summary = self.capability_status_summary(None, None);
        json!({
            "tenant": self.tenant,
            "profile": self.profile.as_str(),
            "capability_governance": self.serve_config.capability_governance.as_str(),
            "generation": served.generation,
            "commit_epoch": served.commit_epoch,
            "restore": self.revocation.status_json(),
            "active": served.active.map(|a| json!({
                "artifact_id": a.artifact_id,
                "sha256": a.sha256,
                "generation": a.generation,
                "summary": a.artifact.summary(),
            })),
            "previous_active": registry.previous_active,
            "records": registry.records,
            "max_artifact_bytes": self.max_bytes,
            "min_accuracy": self.min_accuracy,
            "max_far": self.max_far,
            "evaluation_datasets": self.dataset_trust_records(),
            "capabilities": cap_summary["capabilities"],
        })
    }

    pub fn active_artifact(&self) -> Option<Arc<KnowledgeArtifact>> {
        let served = self.served.read();
        if served.quarantined || self.revocation.is_quarantined() {
            return None;
        }
        served.active.as_ref().map(|a| a.artifact.clone())
    }

    pub fn active_snapshot(&self) -> Option<ActiveArtifactSnapshot> {
        let served = self.served.read();
        if served.quarantined || self.revocation.is_quarantined() {
            return None;
        }
        served.active.as_ref().map(|a| ActiveArtifactSnapshot {
            artifact_id: a.artifact_id.clone(),
            sha256: a.sha256.clone(),
            generation: a.generation,
            commit_epoch: a.commit_epoch,
            artifact: a.artifact.clone(),
        })
    }

    pub fn is_snapshot_current(&self, artifact_id: &str, sha256: &str, generation: u64) -> bool {
        let served = self.served.read();
        !served.quarantined
            && !self.revocation.is_quarantined()
            && served.generation == generation
            && served
                .active
                .as_ref()
                .is_some_and(|a| a.artifact_id == artifact_id && a.sha256 == sha256)
    }

    /// `(artifact_id, sha256, generation)` of the active artifact. The generation
    /// is atomically bound to the active snapshot, so a replacement or revocation cannot
    /// tear identity against generation.
    pub fn active_identity(&self) -> Option<(String, String, u64)> {
        let served = self.served.read();
        if served.quarantined || self.revocation.is_quarantined() {
            return None;
        }
        served
            .active
            .as_ref()
            .map(|a| (a.artifact_id.clone(), a.sha256.clone(), a.generation))
    }

    fn record(&self, artifact_id: &str) -> Result<ArtifactRecord, ArtifactError> {
        self.registry
            .read()
            .records
            .iter()
            .find(|r| r.artifact_id == artifact_id)
            .cloned()
            .ok_or_else(|| ArtifactError::NotFound(format!("unknown artifact `{artifact_id}`")))
    }

    fn check_profile(
        &self,
        artifact: &KnowledgeArtifact,
        operation: &str,
    ) -> Result<(), ArtifactError> {
        match self.profile {
            ArtifactProfile::Auto => Ok(()),
            ArtifactProfile::OpenWorld => {
                if artifact.rejection.is_none()
                    || !artifact
                        .capabilities
                        .contains(&alr_models::knowledge_artifact::Capability::OpenWorld)
                {
                    return Err(ArtifactError::Governance(format!(
                        "{operation} refused: ALR_ARTIFACT_PROFILE=open_world requires an artifact \
                         with a background rejection head and an open_world capability declaration"
                    )));
                }
                Ok(())
            }
            ArtifactProfile::ClosedWorld => {
                if artifact.rejection.is_some() {
                    Err(ArtifactError::Governance(format!(
                        "{operation} refused: ALR_ARTIFACT_PROFILE=closed_world does not accept an \
                         artifact that claims open-world rejection"
                    )))
                } else {
                    Ok(())
                }
            }
        }
    }

    fn resolve_inbox_path(&self, raw: &str) -> Result<PathBuf, ArtifactError> {
        let candidate = PathBuf::from(raw);
        let candidate = if candidate.is_absolute() {
            candidate
        } else {
            self.inbox.join(candidate)
        };
        let canonical = candidate.canonicalize().map_err(|e| {
            ArtifactError::Invalid(format!("artifact path `{raw}` is not readable: {e}"))
        })?;
        let inbox = self
            .inbox
            .canonicalize()
            .map_err(|e| ArtifactError::Io(format!("artifact inbox is not readable: {e}")))?;
        if !canonical.starts_with(&inbox) {
            return Err(ArtifactError::Governance(format!(
                "artifact path must resolve inside {}",
                inbox.display()
            )));
        }
        if canonical.extension().and_then(|e| e.to_str()) != Some("alrka") {
            return Err(ArtifactError::Invalid(
                "artifact files must use the .alrka extension".to_string(),
            ));
        }
        let _ = self.root.metadata();
        Ok(canonical)
    }

    /// Invoke `f` with a shared borrow of the active artifact's `SemanticCompilerModel`
    /// when one is loaded and the runtime is neither quarantined nor revoked.
    pub fn with_active_semantic_representation<T>(
        &self,
        f: impl FnOnce(Option<&alr_models::semantic_compiler::SemanticCompilerModel>) -> T,
    ) -> T {
        let guard = self.served.read();
        let repr = if guard.quarantined || self.revocation.is_quarantined() {
            None
        } else {
            guard
                .active
                .as_ref()
                .and_then(|a| a.artifact.semantic_representation())
        };
        f(repr)
    }
}

impl ArtifactProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            ArtifactProfile::Auto => "auto",
            ArtifactProfile::OpenWorld => "open_world",
            ArtifactProfile::ClosedWorld => "closed_world",
        }
    }
}

fn _assert_send_sync() {
    fn check<T: Send + Sync>() {}
    check::<ArtifactService>();
}

/// Parse a count-based evidence bundle (used by the offline harness and tests).
pub fn parse_evidence(raw: &[u8]) -> Result<SubmittedEvidence> {
    let evidence: SubmittedEvidence = serde_json::from_slice(raw)?;
    if evidence.counts.in_domain + evidence.counts.out_of_domain == 0 {
        bail!("evidence declares zero samples");
    }
    if !(0.0..=1.0).contains(&evidence.metrics.accuracy)
        || !(0.0..=1.0).contains(&evidence.metrics.far)
    {
        bail!("evidence metrics must be probabilities");
    }
    Ok(evidence)
}
