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

use crate::config::{ArtifactProfile, ServeConfig};
use crate::decision::DecisionRuntime;
use crate::evidence::{
    self, EvaluationDatasetConfig, EvaluatorConfig, EvidenceMode, EvidencePolicy,
    SubmittedEvidence, VerifiedEvaluation,
};
use alr_models::knowledge_artifact::{sha256_hex, KnowledgeArtifact};
use anyhow::{bail, Context, Result};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct RegistryFile {
    generation: u64,
    active: Option<String>,
    previous_active: Option<String>,
    records: Vec<ArtifactRecord>,
    #[serde(default)]
    evidence_ledger: Vec<EvidenceUse>,
}

#[derive(Debug, Clone)]
struct Active {
    artifact_id: String,
    sha256: String,
    artifact: Arc<KnowledgeArtifact>,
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
}

impl ArtifactError {
    pub fn status(&self) -> axum::http::StatusCode {
        match self {
            Self::Invalid(_) => axum::http::StatusCode::BAD_REQUEST,
            Self::NotFound(_) => axum::http::StatusCode::NOT_FOUND,
            Self::Governance(_) => axum::http::StatusCode::FORBIDDEN,
            Self::Io(_) => axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Self::Conflict(_) => axum::http::StatusCode::CONFLICT,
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
    registry: RwLock<RegistryFile>,
    active: RwLock<Option<Active>>,
    generation: AtomicU64,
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
        let registry: RegistryFile = if registry_path.exists() {
            let raw = std::fs::read(&registry_path)?;
            serde_json::from_slice(&raw).with_context(|| {
                format!(
                    "artifact registry {} is not valid JSON; refusing to start with an empty registry",
                    registry_path.display()
                )
            })?
        } else {
            RegistryFile::default()
        };
        let generation = registry.generation;
        // Datasets declared by the operator are the only ones trusted without a
        // separate approval step.
        let mut dataset_trust = std::collections::BTreeMap::new();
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
        let service = Self {
            tenant: config.tenant.clone(),
            root,
            inbox,
            profile: config.artifact_profile,
            max_bytes: config.artifact_max_bytes,
            min_accuracy: config.artifact_min_accuracy as f64,
            max_far: config.artifact_max_far as f64,
            decision,
            engine_version: config.engine_version.clone(),
            datasets: RwLock::new(config.evaluation_datasets.clone()),
            dataset_trust: RwLock::new(dataset_trust),
            evaluators: config.evaluators.clone(),
            evidence_mode: config.evidence_mode,
            registry: RwLock::new(registry.clone()),
            active: RwLock::new(None),
            generation: AtomicU64::new(generation),
            access: Mutex::new(()),
        };
        if let Some(active_id) = registry.active.clone() {
            let record = registry
                .records
                .iter()
                .find(|r| r.artifact_id == active_id)
                .cloned();
            // A committed active generation that cannot be loaded is a startup
            // failure. Starting with no active artifact would silently downgrade a
            // deployment that believes it serves that generation.
            let record = record.ok_or_else(|| {
                anyhow::anyhow!(
                    "artifact registry names active artifact `{active_id}` but has no record for it; 
                     refusing to start"
                )
            })?;
            let path = service.artifact_path(&record.sha256);
            let raw = std::fs::read(&path).with_context(|| {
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
            *service.active.write() = Some(Active {
                artifact_id: record.artifact_id,
                sha256: record.sha256,
                artifact: Arc::new(artifact),
            });
        }
        Ok(service)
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
        if dataset.dataset_id.trim().is_empty() {
            return Err(ArtifactError::Invalid(
                "a registered dataset needs a non-empty id".to_string(),
            ));
        }
        if dataset.split.to_ascii_lowercase().contains("train") {
            return Err(ArtifactError::Governance(
                "a learning validation split cannot be a training split".to_string(),
            ));
        }
        let actual = evidence::dataset_digest(&dataset.path)
            .map_err(|error| ArtifactError::Invalid(error.to_string()))?;
        if !dataset.sha256.is_empty() && dataset.sha256 != actual {
            return Err(ArtifactError::Invalid(format!(
                "dataset `{}` digest {} does not match the pinned {}",
                dataset.dataset_id, actual, dataset.sha256
            )));
        }
        dataset.sha256 = actual;
        let mut datasets = self.datasets.write();
        if let Some(existing) = datasets
            .iter()
            .find(|existing| existing.dataset_id == dataset.dataset_id)
        {
            if existing.sha256 != dataset.sha256 {
                return Err(ArtifactError::Governance(format!(
                    "dataset `{}` is already pinned to another digest",
                    dataset.dataset_id
                )));
            }
            return Ok(());
        }
        let dataset_id = dataset.dataset_id.clone();
        datasets.push(dataset);
        drop(datasets);
        self.dataset_trust
            .write()
            .entry(dataset_id.clone())
            .or_insert(DatasetTrustRecord {
                dataset_id,
                trust: DatasetTrust::SelfDeclared,
                registrant: Some(registrant.to_string()),
                approved_by: None,
                approved_at: None,
            });
        Ok(())
    }

    /// Independently approve a self-declared evaluation dataset. The approver
    /// must not be the registrant, and the file digest is re-verified from disk
    /// before the trust tier changes.
    pub fn approve_dataset(&self, actor: &str, dataset_id: &str) -> Result<Value, ArtifactError> {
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
        let actual = evidence::dataset_digest(&dataset.path)
            .map_err(|error| ArtifactError::Invalid(error.to_string()))?;
        if actual != dataset.sha256 {
            return Err(ArtifactError::Governance(format!(
                "dataset `{dataset_id}` no longer matches its pinned digest; approval refused"
            )));
        }
        let record = DatasetTrustRecord {
            dataset_id: dataset_id.to_string(),
            trust: DatasetTrust::OperatorApproved,
            registrant: existing.and_then(|record| record.registrant),
            approved_by: Some(actor.to_string()),
            approved_at: Some(alr_models::knowledge_artifact::now_iso8601()),
        };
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
        let snapshot = self.registry.read().clone();
        let bytes = serde_json::to_vec_pretty(&snapshot)?;
        alr_models::durable::write_atomic(&self.registry_path(), &bytes)
            .map_err(|error| anyhow::anyhow!("persist artifact registry: {error}"))?;
        Ok(())
    }

    /// Import an artifact dropped into `artifacts/inbox/`.
    pub fn import(&self, actor: &str, body: &Value) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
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
        let metadata = std::fs::metadata(&path)
            .map_err(|e| ArtifactError::Invalid(format!("cannot stat `{raw_path}`: {e}")))?;
        if metadata.len() as usize > self.max_bytes {
            return Err(ArtifactError::Invalid(format!(
                "artifact is {} bytes, above ALR_ARTIFACT_MAX_BYTES {}",
                metadata.len(),
                self.max_bytes
            )));
        }
        let raw = std::fs::read(&path).map_err(|e| ArtifactError::Io(e.to_string()))?;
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
        if artifact_id.is_empty()
            || artifact_id.len() > 96
            || !artifact_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(ArtifactError::Invalid(
                "`artifact_id` must be 1..=96 characters of [A-Za-z0-9-_.]".to_string(),
            ));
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
        alr_models::durable::write_atomic(&self.artifact_path(&sha), &raw)
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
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
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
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
        let record = self.record(artifact_id)?;
        if record.importer == actor {
            return Err(ArtifactError::Governance(format!(
                "`{actor}` imported `{artifact_id}` and cannot validate it"
            )));
        }
        let raw = std::fs::read(self.artifact_path(&record.sha256))
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        let recomputed = sha256_hex(&raw);
        let artifact = KnowledgeArtifact::from_bytes(&raw)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        self.check_profile(&artifact, "validate")?;
        let policy = EvidencePolicy {
            min_accuracy: self.min_accuracy,
            max_far: self.max_far,
            min_samples: evidence::MIN_EVALUATION_SAMPLES,
            artifact_profile: self.profile.as_str().to_string(),
            engine_version: self.engine_version.clone(),
            tenant: self.tenant.clone(),
        };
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

        let total_samples = verified.counts.in_domain + verified.counts.out_of_domain;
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
            // Keep the measurement for audit even when it does not clear policy.
            // The write guard must be released before persisting: `persist` takes a
            // read guard on the same lock, and holding a write guard across it
            // deadlocks the validator thread.
            {
                let mut registry = self.registry.write();
                if let Some(entry) = registry
                    .records
                    .iter_mut()
                    .find(|r| r.artifact_id == artifact_id)
                {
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
        let record = self.record(artifact_id)?;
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
        let raw = std::fs::read(self.artifact_path(&record.sha256))
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        if sha256_hex(&raw) != record.sha256 {
            return Err(ArtifactError::Invalid(
                "stored artifact no longer matches its digest".to_string(),
            ));
        }
        let artifact = KnowledgeArtifact::from_bytes(&raw)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        self.check_profile(&artifact, "promote")?;

        let previous = {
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
            previous
        };
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut registry = self.registry.write();
            registry.generation = generation;
        }
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        *self.active.write() = Some(Active {
            artifact_id: artifact_id.to_string(),
            sha256: record.sha256.clone(),
            artifact: Arc::new(artifact),
        });
        self.decision.bump_skill_bank();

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
        let Some(target) = self.registry.read().previous_active.clone() else {
            // No previous known-good generation exists. Restoring nothing is the only
            // safe rollback: deactivate the current artifact instead of leaving it live.
            let deactivated = {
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
                active
            };
            self.persist()
                .map_err(|e| ArtifactError::Io(e.to_string()))?;
            let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
            *self.active.write() = None;
            self.decision.bump_skill_bank();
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
        let raw = std::fs::read(self.artifact_path(&record.sha256))
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        let artifact = KnowledgeArtifact::from_bytes(&raw)
            .map_err(|e| ArtifactError::Invalid(e.to_string()))?;
        {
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
        }
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        *self.active.write() = Some(Active {
            artifact_id: target.clone(),
            sha256: record.sha256,
            artifact: Arc::new(artifact),
        });
        self.decision.bump_skill_bank();
        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": target,
            "rolled_back_by": actor,
            "generation": generation,
            "cache_invalidated": true,
        }))
    }

    /// Revoke the active artifact. Generation-scoped, not barrier-synchronised:
    /// a decision that already acquired the previous snapshot may complete on it.
    pub fn revoke(&self, actor: &str, reason: &str) -> Result<Value, ArtifactError> {
        if reason.trim().is_empty() {
            return Err(ArtifactError::Invalid("`reason` is required".to_string()));
        }
        let _guard = self.access.lock();
        let active = self.active.write().take();
        let Some(active) = active else {
            return Err(ArtifactError::Governance(
                "no active artifact to revoke".to_string(),
            ));
        };
        {
            let mut registry = self.registry.write();
            registry.active = None;
            for entry in registry.records.iter_mut() {
                if entry.artifact_id == active.artifact_id {
                    entry.state = ArtifactState::Revoked;
                    entry.revoked_at = Some(alr_models::knowledge_artifact::now_iso8601());
                    entry.revoke_reason = Some(reason.to_string());
                }
            }
            registry.generation += 1;
        }
        self.persist()
            .map_err(|e| ArtifactError::Io(e.to_string()))?;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.decision.bump_skill_bank();
        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": active.artifact_id,
            "revoked": true,
            "revoked_by": actor,
            "reason": reason,
            "generation": generation,
            "cache_invalidated": true,
            "consistency": "generation_scoped_snapshot_boundary",
        }))
    }

    /// Decide with the active artifact.
    pub fn decide(&self, text: &str) -> Result<Value, ArtifactError> {
        self.decide_with_consistency(text, false)
    }

    /// Decide with the active artifact.
    ///
    /// `strong` re-reads the active identity and generation after the scoring
    /// work and refuses to return a decision computed from a generation that has
    /// since been replaced or revoked. The check is the linearization point: a
    /// revocation that lands after it can still precede the socket write, which is
    /// why the response reports the generation it was computed against instead of
    /// claiming an end-to-end guarantee.
    pub fn decide_with_consistency(
        &self,
        text: &str,
        strong: bool,
    ) -> Result<Value, ArtifactError> {
        let active = self.active.read().clone().ok_or_else(|| {
            ArtifactError::NotFound("no active artifact; import and promote one first".to_string())
        })?;
        let generation = self.generation.load(Ordering::SeqCst);
        let decision = active.artifact.decide(text);
        if strong {
            let after = self.active.read().clone();
            let after_generation = self.generation.load(Ordering::SeqCst);
            let unchanged = after.as_ref().is_some_and(|current| {
                current.artifact_id == active.artifact_id && current.sha256 == active.sha256
            }) && after_generation == generation;
            if !unchanged {
                return Err(ArtifactError::Conflict(format!(
                    "active knowledge generation changed from {generation} to {after_generation} 
                     while the decision was computed; retry against the new generation"
                )));
            }
        }
        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": active.artifact_id,
            "artifact_sha256": active.sha256,
            "generation": generation,
            "consistency": if strong { "strong" } else { "snapshot" },
            "decision": decision,
            "action_authorized": false,
        }))
    }

    pub fn status(&self) -> Value {
        let registry = self.registry.read().clone();
        let active = self.active.read().clone();
        json!({
            "tenant": self.tenant,
            "profile": self.profile.as_str(),
            "generation": self.generation.load(Ordering::SeqCst),
            "active": active.map(|a| json!({
                "artifact_id": a.artifact_id,
                "sha256": a.sha256,
                "summary": a.artifact.summary(),
            })),
            "previous_active": registry.previous_active,
            "records": registry.records,
            "max_artifact_bytes": self.max_bytes,
            "min_accuracy": self.min_accuracy,
            "max_far": self.max_far,
            "evaluation_datasets": self.dataset_trust_records(),
        })
    }

    pub fn active_artifact(&self) -> Option<Arc<KnowledgeArtifact>> {
        self.active.read().as_ref().map(|a| a.artifact.clone())
    }

    /// `(artifact_id, sha256, generation)` of the active artifact. The generation
    /// is part of every cascade cache key, so a replacement or revocation cannot
    /// leave a stale verified decision behind.
    pub fn active_identity(&self) -> Option<(String, String, u64)> {
        let active = self.active.read();
        active.as_ref().map(|a| {
            (
                a.artifact_id.clone(),
                a.sha256.clone(),
                self.generation.load(Ordering::SeqCst),
            )
        })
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
