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
use alr_models::knowledge_artifact::{sha256_hex, KnowledgeArtifact};
use anyhow::{bail, Context, Result};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// Validation evidence produced by the offline harness.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationEvidence {
    pub artifact_sha256: String,
    pub accuracy: f64,
    pub far: f64,
    pub coverage: f64,
    pub samples: usize,
    pub split: String,
    pub evaluator: String,
    #[serde(default)]
    pub notes: Option<String>,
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
    pub evidence: Option<ValidationEvidence>,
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
}

impl ArtifactError {
    pub fn status(&self) -> axum::http::StatusCode {
        match self {
            Self::Invalid(_) => axum::http::StatusCode::BAD_REQUEST,
            Self::NotFound(_) => axum::http::StatusCode::NOT_FOUND,
            Self::Governance(_) => axum::http::StatusCode::FORBIDDEN,
            Self::Io(_) => axum::http::StatusCode::INTERNAL_SERVER_ERROR,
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
        let registry: RegistryFile = if registry_path.exists() {
            let raw = std::fs::read(&registry_path)?;
            serde_json::from_slice(&raw).unwrap_or_default()
        } else {
            RegistryFile::default()
        };
        let generation = registry.generation;
        let service = Self {
            tenant: config.tenant.clone(),
            root,
            inbox,
            profile: config.artifact_profile,
            max_bytes: config.artifact_max_bytes,
            min_accuracy: config.artifact_min_accuracy as f64,
            max_far: config.artifact_max_far as f64,
            decision,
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
            if let Some(record) = record {
                let path = service.artifact_path(&record.sha256);
                match std::fs::read(&path)
                    .map_err(anyhow::Error::from)
                    .and_then(|raw| KnowledgeArtifact::from_bytes(&raw))
                {
                    Ok(artifact) => {
                        *service.active.write() = Some(Active {
                            artifact_id: record.artifact_id,
                            sha256: record.sha256,
                            artifact: Arc::new(artifact),
                        });
                    }
                    Err(error) => {
                        tracing::warn!(
                            "active artifact {} could not be reloaded: {error}",
                            record.artifact_id
                        );
                    }
                }
            }
        }
        Ok(service)
    }

    pub fn profile(&self) -> ArtifactProfile {
        self.profile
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
        let tmp = self.root.join("registry.json.tmp");
        std::fs::write(&tmp, bytes)?;
        std::fs::rename(&tmp, self.registry_path())?;
        Ok(())
    }

    /// Import an artifact dropped into `artifacts/inbox/`.
    pub fn import(&self, actor: &str, body: &Value) -> Result<Value, ArtifactError> {
        let _guard = self.access.lock();
        let raw_path = body
            .get("path")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ArtifactError::Invalid("`path` is required".to_string()))?;
        let evidence: Option<ValidationEvidence> = body
            .get("evidence")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|e| ArtifactError::Invalid(format!("invalid evidence: {e}")))?;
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
            .unwrap_or_else(|| format!("{}-{}", artifact.provenance.dataset_id, &sha[..12]));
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
        std::fs::write(self.artifact_path(&sha), &raw)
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
            evidence,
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
        let evidence = record.evidence.clone().ok_or_else(|| {
            ArtifactError::Governance(
                "validation requires evidence bound to the artifact digest".to_string(),
            )
        })?;
        let digest_ok = evidence.artifact_sha256 == recomputed;
        let split_ok = !evidence.split.to_ascii_lowercase().contains("train");
        let samples_ok = evidence.samples >= 100;
        let accuracy_ok = evidence.accuracy >= self.min_accuracy;
        let far_ok = evidence.far <= self.max_far;
        let accepted = digest_ok
            && split_ok
            && samples_ok
            && accuracy_ok
            && far_ok
            && recomputed == record.sha256;
        if accepted {
            if let Some(entry) = self
                .registry
                .write()
                .records
                .iter_mut()
                .find(|r| r.artifact_id == artifact_id)
            {
                entry.state = ArtifactState::Validated;
                entry.validator = Some(actor.to_string());
                entry.validated_at = Some(alr_models::knowledge_artifact::now_iso8601());
            }
            self.persist()
                .map_err(|e| ArtifactError::Io(e.to_string()))?;
        }
        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": artifact_id,
            "sha256": recomputed,
            "integrity_ok": recomputed == record.sha256,
            "digest_bound": digest_ok,
            "split_ok": split_ok,
            "samples": evidence.samples,
            "accuracy": evidence.accuracy,
            "far": evidence.far,
            "coverage": evidence.coverage,
            "min_accuracy": self.min_accuracy,
            "max_far": self.max_far,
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
        let target = self
            .registry
            .read()
            .previous_active
            .clone()
            .ok_or_else(|| {
                ArtifactError::Governance("no previous artifact to restore".to_string())
            })?;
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
        let active = self.active.read().clone().ok_or_else(|| {
            ArtifactError::NotFound("no active artifact; import and promote one first".to_string())
        })?;
        let decision = active.artifact.decide(text);
        Ok(json!({
            "tenant": self.tenant,
            "artifact_id": active.artifact_id,
            "artifact_sha256": active.sha256,
            "generation": self.generation.load(Ordering::SeqCst),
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
        })
    }

    pub fn active_artifact(&self) -> Option<Arc<KnowledgeArtifact>> {
        self.active.read().as_ref().map(|a| a.artifact.clone())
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

/// Parse a validation evidence file (used by the offline harness and tests).
pub fn parse_evidence(raw: &[u8]) -> Result<ValidationEvidence> {
    let evidence: ValidationEvidence = serde_json::from_slice(raw)?;
    if evidence.samples == 0 {
        bail!("evidence declares zero samples");
    }
    if !(0.0..=1.0).contains(&evidence.accuracy) || !(0.0..=1.0).contains(&evidence.far) {
        bail!("evidence metrics must be probabilities");
    }
    Ok(evidence)
}
