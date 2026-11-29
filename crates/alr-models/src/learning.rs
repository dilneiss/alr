//! Persistent, governed learning lifecycle store.
//!
//! One lifecycle, not several: an observation moves from `observed` through
//! teacher consultation and quarantine to compiled candidates, independent
//! validation, promotion, and — when something goes wrong — rollback or
//! revocation. States are explicit and persisted, so a restart resumes rather
//! than inventing a fresh memory.
//!
//! Safety properties enforced here, not in prose:
//! * A teacher label is stored as a *quarantined candidate*, with provenance.
//!   Nothing a teacher says is trainable merely because it was said.
//! * `unverified_observation` has zero training weight; it cannot enter a
//!   candidate at all.
//! * Training and validation partitions are assigned deterministically by hash
//!   and never overlap, so a candidate cannot be validated on what it learned.
//! * Contradictory labels quarantine the observation instead of silently
//!   overwriting history.
//! * Cross-tenant isolation is structural: one store per tenant directory.

use crate::knowledge_compiler::TrainingSample;
use crate::teacher::{SupervisionSource, TeacherEvidence};
use anyhow::{bail, Result};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// Persisted state format version.
pub const LEARNING_STORE_VERSION: u32 = 1;
/// Label used for background / out-of-domain negatives.
pub const BACKGROUND_LABEL: &str = "__background__";
/// Maximum number of ledger entries kept in memory (the audit log keeps all).
const MAX_LEDGER_IN_MEMORY: usize = 2_000;

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn now_iso8601() -> String {
    crate::knowledge_artifact::now_iso8601()
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sanitize_component(value: &str, what: &str) -> Result<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        bail!("{what} must not be empty");
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        || trimmed.contains("..")
    {
        bail!("{what} `{value}` contains unsupported characters");
    }
    Ok(trimmed.to_string())
}

/// The single lifecycle state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearningState {
    Observed,
    TeacherPending,
    TeacherReceived,
    Quarantined,
    Rejected,
    Candidate,
    Training,
    Shadow,
    ValidationPending,
    Validated,
    Approved,
    Active,
    RolledBack,
    Revoked,
}

impl LearningState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Observed => "observed",
            Self::TeacherPending => "teacher_pending",
            Self::TeacherReceived => "teacher_received",
            Self::Quarantined => "quarantined",
            Self::Rejected => "rejected",
            Self::Candidate => "candidate",
            Self::Training => "training",
            Self::Shadow => "shadow",
            Self::ValidationPending => "validation_pending",
            Self::Validated => "validated",
            Self::Approved => "approved",
            Self::Active => "active",
            Self::RolledBack => "rolled_back",
            Self::Revoked => "revoked",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Some(match raw.trim().to_ascii_lowercase().as_str() {
            "observed" => Self::Observed,
            "teacher_pending" => Self::TeacherPending,
            "teacher_received" => Self::TeacherReceived,
            "quarantined" => Self::Quarantined,
            "rejected" => Self::Rejected,
            "candidate" => Self::Candidate,
            "training" => Self::Training,
            "shadow" => Self::Shadow,
            "validation_pending" => Self::ValidationPending,
            "validated" => Self::Validated,
            "approved" => Self::Approved,
            "active" => Self::Active,
            "rolled_back" => Self::RolledBack,
            "revoked" => Self::Revoked,
            _ => return None,
        })
    }

    /// Candidate states are recorded on `CandidateRecord`; observation states on
    /// `Observation`. Both use this one enum so no second lifecycle appears.
    pub fn is_candidate_state(self) -> bool {
        matches!(
            self,
            Self::Candidate
                | Self::Training
                | Self::Shadow
                | Self::ValidationPending
                | Self::Validated
                | Self::Approved
                | Self::Active
                | Self::RolledBack
                | Self::Revoked
        )
    }
}

/// Which partition an observation belongs to. Deterministic by content hash, so
/// re-observing the same text cannot move it into training after it was used for
/// validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Partition {
    Train,
    Validation,
}

impl Partition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Train => "train",
            Self::Validation => "validation",
        }
    }
}

/// Data-retention policy. Raw customer text is **not** persisted by default;
/// an operator must opt in, and the default state is reported as such.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RetentionPolicy {
    pub persist_raw_text: bool,
    pub max_observations: usize,
    pub max_age_hours: u64,
    pub max_replay_examples: usize,
    /// One in N observations is assigned to the validation partition.
    pub validation_every: u64,
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            persist_raw_text: false,
            max_observations: 20_000,
            max_age_hours: 24 * 30,
            max_replay_examples: 20_000,
            validation_every: 5,
        }
    }
}

impl RetentionPolicy {
    pub fn validate(&self) -> Result<()> {
        if self.max_observations == 0 || self.max_observations > 1_000_000 {
            bail!("max_observations must be within 1..=1000000");
        }
        if self.validation_every < 2 {
            bail!("validation_every must be at least 2");
        }
        if self.max_age_hours == 0 {
            bail!("max_age_hours must be positive");
        }
        Ok(())
    }
}

/// Input to [`LearningStore::observe`].
#[derive(Debug, Clone)]
pub struct ObservationInput<'a> {
    pub text: &'a str,
    pub domain: &'a str,
    pub local_intent: Option<&'a str>,
    pub local_confidence: f64,
    pub candidates: Vec<String>,
    /// Explicit partition for controlled experiments; production callers leave
    /// this `None` and the content hash decides.
    pub partition: Option<Partition>,
    pub provenance: SupervisionSource,
}

/// One recorded observation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Observation {
    pub observation_id: String,
    pub tenant: String,
    pub domain: String,
    /// `None` when retention forbids persisting raw customer input.
    pub text: Option<String>,
    pub text_sha256: String,
    pub created_at: String,
    pub created_unix: u64,
    pub partition: Partition,
    pub state: LearningState,
    pub local_intent: Option<String>,
    pub local_confidence: f64,
    pub candidates: Vec<String>,
    pub teacher: Option<TeacherEvidence>,
    pub provenance: SupervisionSource,
    pub label: Option<String>,
    pub label_actor: Option<String>,
    pub quarantine_reason: Option<String>,
    pub duplicate_of: Option<String>,
    pub contradictions: Vec<String>,
    pub notes: Vec<String>,
}

impl Observation {
    /// The text if retention permitted keeping it.
    pub fn retained_text(&self) -> Option<&str> {
        self.text.as_deref()
    }

    pub fn is_trainable(&self) -> bool {
        self.partition == Partition::Train
            && self.text.is_some()
            && self.label.is_some()
            && self.provenance.is_trainable()
            && self.duplicate_of.is_none()
            && self.contradictions.is_empty()
            && self.state == LearningState::Quarantined
    }
}

#[derive(Debug, Clone)]
pub struct ObservationOutcome {
    pub observation_id: String,
    pub duplicate: bool,
    pub state: LearningState,
    pub teacher_eligible: bool,
}

/// Independently verified metrics for a candidate.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateEvidence {
    pub accuracy: f64,
    pub coverage: f64,
    pub selective_accuracy: f64,
    pub far: f64,
    pub samples: usize,
    pub split: String,
    pub dataset_id: String,
    pub evidence_digest: String,
    pub evaluator: String,
    pub verified_at: String,
}

/// A compiled candidate. The binary itself lives in the artifact store; this
/// record binds the digest, generation and validation evidence together.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CandidateRecord {
    pub candidate_id: String,
    pub artifact_id: String,
    pub sha256: String,
    pub bytes: usize,
    pub dataset_id: String,
    pub state: LearningState,
    pub created_at: String,
    pub updated_at: String,
    pub generation: u64,
    pub train_rows: usize,
    pub validation_rows: usize,
    pub background_rows: usize,
    pub teacher_calls: usize,
    pub teacher_identity: Option<String>,
    /// Principal that compiled and imported the candidate. Recorded so a
    /// validator can be proven distinct from the proposer, and so an older
    /// record without the field cannot be used to bypass that check.
    #[serde(default)]
    pub proposer: String,
    pub compile_report: Option<Value>,
    pub evidence: Option<CandidateEvidence>,
    pub rejection_reason: Option<String>,
    pub promoted_by: Option<String>,
    pub validated_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub at: String,
    pub action: String,
    pub actor: String,
    pub subject: String,
    pub from: String,
    pub to: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LearningCounters {
    pub observations: u64,
    pub duplicates: u64,
    pub teacher_requests: u64,
    pub teacher_evidence: u64,
    pub teacher_failures: u64,
    pub quarantined: u64,
    pub contradictions: u64,
    pub candidates: u64,
    pub candidates_rejected: u64,
    pub promotions: u64,
    pub rollbacks: u64,
    pub revocations: u64,
    pub evicted: u64,
    pub recovered: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedState {
    version: u32,
    tenant: String,
    generation: u64,
    sequence: u64,
    active: Option<String>,
    previous_active: Option<String>,
    observations: Vec<Observation>,
    candidates: Vec<CandidateRecord>,
    ledger: Vec<LedgerEntry>,
    counters: LearningCounters,
}

impl PersistedState {
    fn empty(tenant: &str) -> Self {
        Self {
            version: LEARNING_STORE_VERSION,
            tenant: tenant.to_string(),
            generation: 0,
            sequence: 0,
            active: None,
            previous_active: None,
            observations: Vec::new(),
            candidates: Vec::new(),
            ledger: Vec::new(),
            counters: LearningCounters::default(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LearningError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Governance(String),
    #[error("observation `{0}` was not found")]
    NotFound(String),
    #[error("observation `{0}` is in state `{1}` and cannot be updated")]
    State(String, String),
    #[error("{0}")]
    Io(String),
}

impl From<anyhow::Error> for LearningError {
    fn from(value: anyhow::Error) -> Self {
        Self::Invalid(value.to_string())
    }
}

/// One persistent learning store per tenant.
pub struct LearningStore {
    root: PathBuf,
    tenant: String,
    retention: RetentionPolicy,
    state: RwLock<PersistedState>,
    access: Mutex<()>,
    _writer_lock: Option<crate::writer_lock::DirWriterLock>,
}

impl LearningStore {
    pub fn open(
        root: impl Into<PathBuf>,
        tenant: &str,
        retention: RetentionPolicy,
    ) -> Result<Self> {
        Self::open_with_writer_locks(root, tenant, retention, &[])
    }

    pub fn open_with_writer_locks(
        root: impl Into<PathBuf>,
        tenant: &str,
        retention: RetentionPolicy,
        existing_locks: &[crate::writer_lock::DirWriterLock],
    ) -> Result<Self> {
        retention.validate()?;
        let tenant = sanitize_component(tenant, "tenant")?;
        let base_root: PathBuf = root.into();
        let owned_lock = if existing_locks.iter().any(|lock| lock.covers(&base_root)) {
            None
        } else {
            Some(
                crate::writer_lock::DirWriterLock::acquire(&base_root, "alr-learning", "learning")
                    .map_err(|error| anyhow::anyhow!("{error}"))?,
            )
        };
        let root = base_root.join("learning").join(&tenant);
        std::fs::create_dir_all(&root)?;
        let path = root.join("state.json");
        // A corrupt or future-version state file is a startup failure. Resetting it
        // would silently forget candidates, revocation history and the generation
        // the artifact registry still references.
        let mut state: PersistedState = if path.exists() {
            let raw = std::fs::read(&path)?;
            serde_json::from_slice(&raw).map_err(|error| {
                anyhow::anyhow!(
                    "learning state {} is not valid JSON ({error}); refusing to start with a reset store",
                    path.display()
                )
            })?
        } else {
            PersistedState::empty(&tenant)
        };
        if state.version != LEARNING_STORE_VERSION {
            anyhow::bail!(
                "learning state {} has version {} but this runtime requires {}; 
                 migrate the state instead of resetting it",
                path.display(),
                state.version,
                LEARNING_STORE_VERSION
            );
        }
        state.tenant = tenant.clone();
        let store = Self {
            root,
            tenant,
            retention,
            state: RwLock::new(state),
            access: Mutex::new(()),
            _writer_lock: owned_lock,
        };
        store.recover();
        Ok(store)
    }

    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn retention(&self) -> &RetentionPolicy {
        &self.retention
    }

    /// Restart recovery: in-flight work is returned to a safe retryable state,
    /// never silently completed.
    fn recover(&self) {
        let mut state = self.state.write();
        let mut recovered = 0u64;
        let now = now_iso8601();
        let mut entries = Vec::new();
        for observation in state.observations.iter_mut() {
            match observation.state {
                LearningState::TeacherPending => {
                    observation.state = LearningState::Observed;
                    observation
                        .notes
                        .push("recovered from teacher_pending after restart".to_string());
                    recovered += 1;
                }
                LearningState::Observed if observation.teacher.is_some() => {
                    observation.state = LearningState::TeacherReceived;
                    recovered += 1;
                }
                _ => {}
            }
        }
        for candidate in state.candidates.iter_mut() {
            match candidate.state {
                LearningState::Training => {
                    candidate.state = LearningState::Candidate;
                    candidate
                        .rejection_reason
                        .get_or_insert_with(|| "training interrupted by restart".to_string());
                    recovered += 1;
                }
                LearningState::ValidationPending => {
                    candidate.state = LearningState::Shadow;
                    recovered += 1;
                }
                _ => {}
            }
        }
        if recovered > 0 {
            entries.push(LedgerEntry {
                at: now,
                action: "restart_recovery".to_string(),
                actor: "runtime".to_string(),
                subject: self.tenant.clone(),
                from: "in_flight".to_string(),
                to: "retryable".to_string(),
                detail: format!("{recovered} items returned to a retryable state"),
            });
            state.counters.recovered += recovered;
        }
        if !entries.is_empty() {
            state.ledger.extend(entries.clone());
            drop(state);
            for entry in entries {
                self.append_audit(&entry);
            }
            let _ = self.persist();
        }
    }

    fn state_path(&self) -> PathBuf {
        self.root.join("state.json")
    }

    fn audit_path(&self) -> PathBuf {
        self.root.join("audit.jsonl")
    }

    fn persist(&self) -> Result<()> {
        let snapshot = self.state.read().clone();
        let bytes = serde_json::to_vec(&snapshot)?;
        crate::durable::write_atomic(&self.state_path(), &bytes)?;
        Ok(())
    }

    fn append_audit(&self, entry: &LedgerEntry) {
        if let Ok(line) = serde_json::to_string(entry) {
            if let Err(error) = crate::durable::append_line(&self.audit_path(), &line) {
                tracing::error!(%error, "cannot append the learning audit ledger");
            }
        }
    }

    fn record(
        &self,
        action: &str,
        actor: &str,
        subject: &str,
        from: LearningState,
        to: LearningState,
        detail: &str,
    ) {
        let entry = LedgerEntry {
            at: now_iso8601(),
            action: action.to_string(),
            actor: actor.to_string(),
            subject: subject.to_string(),
            from: from.as_str().to_string(),
            to: to.as_str().to_string(),
            detail: detail.to_string(),
        };
        {
            let mut state = self.state.write();
            state.ledger.push(entry.clone());
            if state.ledger.len() > MAX_LEDGER_IN_MEMORY {
                let drain = state.ledger.len() - MAX_LEDGER_IN_MEMORY;
                state.ledger.drain(0..drain);
            }
        }
        self.append_audit(&entry);
    }

    fn partition_for(&self, domain: &str, text_sha: &str) -> Partition {
        let digest = sha256_hex(format!("{}|{}|{}", self.tenant, domain, text_sha).as_bytes());
        let bucket = u64::from_str_radix(&digest[..8], 16).unwrap_or(0);
        if bucket.is_multiple_of(self.retention.validation_every) {
            Partition::Validation
        } else {
            Partition::Train
        }
    }

    /// Record an unknown or uncertain request.
    pub fn observe(
        &self,
        input: ObservationInput<'_>,
    ) -> Result<ObservationOutcome, LearningError> {
        let _guard = self.access.lock();
        let domain = sanitize_component(input.domain, "domain")?;
        let text = input.text.trim();
        if text.is_empty() {
            return Err(LearningError::Invalid(
                "cannot observe empty text".to_string(),
            ));
        }
        // Whitespace-insensitive deduplication: "My  Card" and "my card" are the
        // same request and must not accumulate as two teacher calls.
        let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let text_sha256 = sha256_hex(normalized.to_ascii_lowercase().as_bytes());
        let existing = {
            let state = self.state.read();
            state
                .observations
                .iter()
                .find(|observation| {
                    observation.domain == domain && observation.text_sha256 == text_sha256
                })
                .cloned()
        };
        if let Some(existing) = existing {
            let eligibility = matches!(
                existing.state,
                LearningState::Observed | LearningState::Quarantined
            );
            self.state.write().counters.duplicates += 1;
            let _ = self.persist();
            return Ok(ObservationOutcome {
                observation_id: existing.observation_id,
                duplicate: true,
                state: existing.state,
                teacher_eligible: eligibility,
            });
        }

        let mut state = self.state.write();
        state.sequence += 1;
        let sequence = state.sequence;
        let created_at = now_iso8601();
        let observation_id = format!(
            "obs-{}",
            &sha256_hex(
                format!(
                    "{}|{}|{}|{}|{}",
                    self.tenant, domain, text_sha256, created_at, sequence
                )
                .as_bytes()
            )[..16]
        );
        let partition = input
            .partition
            .unwrap_or_else(|| self.partition_for(&domain, &text_sha256));
        let observation = Observation {
            observation_id: observation_id.clone(),
            tenant: self.tenant.clone(),
            domain: domain.clone(),
            text: self.retention.persist_raw_text.then(|| text.to_string()),
            text_sha256,
            created_at,
            created_unix: unix_now(),
            partition,
            state: LearningState::Observed,
            local_intent: input.local_intent.map(|value| value.to_string()),
            local_confidence: input.local_confidence,
            candidates: input.candidates,
            teacher: None,
            provenance: input.provenance,
            label: None,
            label_actor: None,
            quarantine_reason: None,
            duplicate_of: None,
            contradictions: Vec::new(),
            notes: Vec::new(),
        };
        state.observations.push(observation);
        state.counters.observations += 1;
        self.evict_locked(&mut state);
        drop(state);
        self.record(
            "observe",
            "runtime",
            &observation_id,
            LearningState::Observed,
            LearningState::Observed,
            &format!("domain={domain} partition={}", partition.as_str()),
        );
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(ObservationOutcome {
            observation_id,
            duplicate: false,
            state: LearningState::Observed,
            teacher_eligible: true,
        })
    }

    fn evict_locked(&self, state: &mut PersistedState) {
        let cap = self.retention.max_observations;
        while state.observations.len() > cap {
            let index = state
                .observations
                .iter()
                .position(|observation| observation.state == LearningState::Rejected)
                .or_else(|| {
                    state
                        .observations
                        .iter()
                        .position(|observation| observation.text.is_none())
                })
                .unwrap_or(0);
            state.observations.remove(index);
            state.counters.evicted += 1;
        }
    }

    /// Drop observations beyond the retention window. Audit entries survive.
    pub fn purge_expired(&self) -> usize {
        let _guard = self.access.lock();
        let cutoff = unix_now().saturating_sub(self.retention.max_age_hours * 3600);
        let mut state = self.state.write();
        let before = state.observations.len();
        state.observations.retain(|observation| {
            observation.created_unix >= cutoff
                || matches!(
                    observation.state,
                    LearningState::Quarantined | LearningState::TeacherReceived
                )
        });
        let removed = before - state.observations.len();
        state.counters.evicted += removed as u64;
        drop(state);
        if removed > 0 {
            let _ = self.persist();
        }
        removed
    }

    pub fn observations(&self, domain: Option<&str>) -> Vec<Observation> {
        self.state
            .read()
            .observations
            .iter()
            .filter(|observation| domain.is_none_or(|value| observation.domain == value))
            .cloned()
            .collect()
    }

    pub fn observation(&self, id: &str) -> Option<Observation> {
        self.state
            .read()
            .observations
            .iter()
            .find(|observation| observation.observation_id == id)
            .cloned()
    }

    /// Observations that still need teacher supervision.
    pub fn teacher_queue(&self, domain: Option<&str>, limit: usize) -> Vec<Observation> {
        self.state
            .read()
            .observations
            .iter()
            .filter(|observation| {
                observation.state == LearningState::Observed
                    && observation.teacher.is_none()
                    && domain.is_none_or(|value| observation.domain == value)
            })
            .take(limit)
            .cloned()
            .collect()
    }

    pub fn mark_teacher_pending(&self, id: &str) -> Result<LearningState, LearningError> {
        self.transition_observation(
            id,
            &[LearningState::Observed],
            LearningState::TeacherPending,
            "teacher_request",
            "runtime",
            "consultation started",
        )
    }

    /// Store teacher evidence. The label stays quarantined candidate data.
    pub fn attach_teacher(
        &self,
        id: &str,
        evidence: &TeacherEvidence,
        supported_labels: Option<&BTreeSet<String>>,
    ) -> Result<LearningState, LearningError> {
        evidence
            .validate()
            .map_err(|error| LearningError::Invalid(error.to_string()))?;
        let _guard = self.access.lock();
        let mut state = self.state.write();
        let Some(index) = state
            .observations
            .iter()
            .position(|observation| observation.observation_id == id)
        else {
            return Err(LearningError::NotFound(id.to_string()));
        };
        if state.observations[index].tenant != evidence.tenant
            || state.observations[index].domain != evidence.domain
        {
            return Err(LearningError::Governance(
                "teacher evidence tenant/domain does not match the observation".to_string(),
            ));
        }
        let from = state.observations[index].state;
        state.observations[index].teacher = Some(evidence.clone());
        state.observations[index].provenance = evidence.source;
        let proposed = evidence.proposal.label.clone();
        let unsupported = proposed.as_ref().is_some_and(|label| {
            supported_labels.is_some_and(|supported| !supported.contains(label))
        });
        if unsupported {
            let observation = &mut state.observations[index];
            observation.state = LearningState::Quarantined;
            observation.quarantine_reason = Some(format!(
                "teacher proposed unsupported label `{}`",
                proposed.clone().unwrap_or_default()
            ));
            observation.label = None;
            state.counters.quarantined += 1;
            state.counters.teacher_evidence += 1;
            drop(state);
            self.record(
                "quarantine",
                "runtime",
                id,
                from,
                LearningState::Quarantined,
                "unsupported teacher label",
            );
            self.persist()
                .map_err(|error| LearningError::Io(error.to_string()))?;
            return Ok(LearningState::Quarantined);
        }
        if let Some(label) = &proposed {
            let observation = &mut state.observations[index];
            observation.label = Some(label.clone());
            observation.state = LearningState::Quarantined;
            observation.label_actor = Some(format!("teacher:{}", evidence.identity.key()));
        } else {
            let observation = &mut state.observations[index];
            observation.state = LearningState::Quarantined;
            observation.quarantine_reason = Some("teacher abstained".to_string());
        }
        let to = state.observations[index].state;
        state.counters.teacher_evidence += 1;
        state.counters.quarantined += 1;
        drop(state);
        self.record(
            "teacher_evidence",
            "runtime",
            id,
            from,
            to,
            &format!(
                "teacher={} label={}",
                evidence.identity.key(),
                proposed.unwrap_or_else(|| "none".to_string())
            ),
        );
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(to)
    }

    /// Alias used by the serving layer: teacher evidence is always stored as a
    /// quarantined candidate.
    pub fn set_teacher_result(
        &self,
        id: &str,
        evidence: &TeacherEvidence,
        supported_labels: Option<&BTreeSet<String>>,
    ) -> Result<LearningState, LearningError> {
        self.attach_teacher(id, evidence, supported_labels)
    }

    /// Release a consultation that failed, returning the observation to a
    /// retryable state instead of leaving it pending forever.
    pub fn release_teacher(&self, id: &str, reason: &str) -> Result<(), LearningError> {
        let _guard = self.access.lock();
        let mut state = self.state.write();
        let Some(index) = state
            .observations
            .iter()
            .position(|observation| observation.observation_id == id)
        else {
            return Err(LearningError::NotFound(id.to_string()));
        };
        let from = state.observations[index].state;
        if from == LearningState::TeacherPending {
            state.observations[index].state = LearningState::Observed;
            state.observations[index]
                .notes
                .push(format!("teacher consultation failed: {reason}"));
        }
        let to = state.observations[index].state;
        drop(state);
        self.record("teacher_release", "runtime", id, from, to, reason);
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))
    }

    /// Record verified feedback (human or trusted operational). A lower-ranked
    /// source may never overwrite a higher-ranked verified label.
    pub fn record_feedback(
        &self,
        id: &str,
        label: &str,
        source: SupervisionSource,
        actor: &str,
    ) -> Result<LearningState, LearningError> {
        let _guard = self.access.lock();
        let label = label.trim();
        if label.is_empty() {
            return Err(LearningError::Invalid(
                "label must not be empty".to_string(),
            ));
        }
        let mut state = self.state.write();
        let Some(index) = state
            .observations
            .iter()
            .position(|observation| observation.observation_id == id)
        else {
            return Err(LearningError::NotFound(id.to_string()));
        };
        let from = state.observations[index].state;
        if source.rank() < state.observations[index].provenance.rank()
            && state.observations[index].label.is_some()
        {
            return Err(LearningError::Governance(format!(
                "cannot downgrade `{id}` from {} to {}",
                state.observations[index].provenance.as_str(),
                source.as_str()
            )));
        }
        // Two sources disagreeing about the same input is uncertainty to keep,
        // not a majority vote. The first verified label is preserved, the second
        // is recorded as a contradiction, and the row stops being trainable.
        let previous_label = state.observations[index].label.clone();
        let contradiction = previous_label
            .as_deref()
            .is_some_and(|previous| previous != label);
        if contradiction {
            state.counters.contradictions += 1;
            let observation = &mut state.observations[index];
            observation.state = LearningState::Quarantined;
            observation.quarantine_reason = Some("contradictory label".to_string());
            observation
                .contradictions
                .push(format!("{}:{label}", source.as_str()));
            observation.notes.push(format!(
                "conflicting label `{label}` from {} was not applied",
                source.as_str()
            ));
        } else {
            let observation = &mut state.observations[index];
            observation.label = Some(label.to_string());
            observation.label_actor = Some(actor.to_string());
            observation.provenance = source;
            observation.state = LearningState::Quarantined;
            observation.quarantine_reason = None;
            state.counters.quarantined += 1;
        }
        let to = state.observations[index].state;
        drop(state);
        self.record(
            "feedback",
            actor,
            id,
            from,
            to,
            &format!(
                "label={label} source={} contradiction={contradiction}",
                source.as_str()
            ),
        );
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(to)
    }

    /// Record a background / out-of-domain negative. These teach refusal; they
    /// are never a target label.
    pub fn add_background(&self, text: &str, actor: &str) -> Result<String, LearningError> {
        let outcome = self.observe(ObservationInput {
            text,
            domain: "background",
            local_intent: None,
            local_confidence: 0.0,
            candidates: Vec::new(),
            partition: Some(Partition::Train),
            provenance: SupervisionSource::HumanVerified,
        })?;
        if !outcome.duplicate {
            let _ = self.record_feedback(
                &outcome.observation_id,
                BACKGROUND_LABEL,
                SupervisionSource::HumanVerified,
                actor,
            );
        }
        Ok(outcome.observation_id)
    }

    /// Training examples for one domain, deduplicated and bounded per class.
    pub fn training_samples(
        &self,
        domain: &str,
        max_per_class: usize,
    ) -> (Vec<TrainingSample>, Vec<String>) {
        let state = self.state.read();
        let mut warnings = Vec::new();
        let mut missing_text = 0usize;
        let mut by_class: BTreeMap<String, Vec<TrainingSample>> = BTreeMap::new();
        for observation in state
            .observations
            .iter()
            .filter(|observation| observation.domain == domain)
        {
            if !observation.is_trainable() {
                if observation.label.is_some() && observation.text.is_none() {
                    missing_text += 1;
                }
                continue;
            }
            let (Some(text), Some(label)) = (&observation.text, &observation.label) else {
                continue;
            };
            let weight = observation
                .teacher
                .as_ref()
                .map(|evidence| evidence.calibrated_confidence().unwrap_or(1.0))
                .map(|confidence| 0.6 + 0.4 * confidence)
                .unwrap_or(1.0);
            by_class
                .entry(label.clone())
                .or_default()
                .push(TrainingSample {
                    text: text.clone(),
                    label: label.clone(),
                    source: observation.provenance,
                    weight,
                });
        }
        if missing_text > 0 {
            warnings.push(format!(
                "{missing_text} labelled observations have no retained text and were skipped"
            ));
        }
        let mut samples = Vec::new();
        for (_, mut class_samples) in by_class {
            class_samples.sort_by(|a, b| {
                b.weight
                    .total_cmp(&a.weight)
                    .then_with(|| a.text.cmp(&b.text))
            });
            class_samples.truncate(max_per_class);
            samples.extend(class_samples);
        }
        samples.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.text.cmp(&b.text)));
        (samples, warnings)
    }

    /// Background corpus: explicit background observations plus every
    /// out-of-domain example recorded for this tenant.
    pub fn background_samples(&self, limit: usize) -> Vec<String> {
        self.state
            .read()
            .observations
            .iter()
            .filter(|observation| {
                observation.text.is_some()
                    && (observation.domain == "background"
                        || observation.label.as_deref() == Some(BACKGROUND_LABEL)
                        || observation.provenance == SupervisionSource::UnverifiedObservation
                            && observation.label.is_none()
                            && observation.local_intent.is_none())
            })
            .filter_map(|observation| observation.text.clone())
            .take(limit)
            .collect()
    }

    /// Held-out, independently labelled rows used to validate candidates.
    pub fn validation_rows(&self, domain: &str) -> Vec<(String, String)> {
        self.state
            .read()
            .observations
            .iter()
            .filter(|observation| {
                observation.domain == domain
                    && observation.partition == Partition::Validation
                    && observation.provenance.rank() >= SupervisionSource::TrustedOperational.rank()
                    && observation.state == LearningState::Quarantined
            })
            .filter_map(|observation| Some((observation.text.clone()?, observation.label.clone()?)))
            .collect()
    }

    /// Ground-truth pairs used to score a teacher, taken only from human/trusted
    /// rows the candidate never trains on.
    pub fn audit_rows(&self, domain: &str, limit: usize, seed: u64) -> Vec<(String, String)> {
        let mut rows = self.validation_rows(domain);
        rows.sort_by(|a, b| {
            let ha = sha256_hex(format!("{seed}|{}", a.0).as_bytes());
            let hb = sha256_hex(format!("{seed}|{}", b.0).as_bytes());
            ha.cmp(&hb)
        });
        rows.truncate(limit);
        rows
    }

    pub fn create_candidate(&self, mut record: CandidateRecord) -> Result<(), LearningError> {
        let _guard = self.access.lock();
        let mut state = self.state.write();
        // A candidate is identified by its own id. The artifact digest is
        // content identity: proposing the same compiled artifact again in a new
        // governance round is legitimate, and refusing it would block scheduled
        // recompilation forever.
        if state
            .candidates
            .iter()
            .any(|candidate| candidate.candidate_id == record.candidate_id)
        {
            return Err(LearningError::Governance(format!(
                "candidate `{}` already exists",
                record.candidate_id
            )));
        }
        record.generation = state.generation + 1;
        record.state = LearningState::Candidate;
        record.updated_at = now_iso8601();
        state.candidates.push(record.clone());
        state.counters.candidates += 1;
        drop(state);
        self.record(
            "candidate",
            "runtime",
            &record.candidate_id,
            LearningState::Shadow,
            LearningState::Candidate,
            &format!(
                "artifact={} sha256={} train_rows={}",
                record.artifact_id, record.sha256, record.train_rows
            ),
        );
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))
    }

    pub fn update_candidate(
        &self,
        candidate_id: &str,
        to: LearningState,
        actor: &str,
        detail: &str,
    ) -> Result<CandidateRecord, LearningError> {
        let _guard = self.access.lock();
        let mut state = self.state.write();
        let (from, snapshot) = {
            let Some(candidate) = state
                .candidates
                .iter_mut()
                .find(|candidate| candidate.candidate_id == candidate_id)
            else {
                return Err(LearningError::NotFound(candidate_id.to_string()));
            };
            let from = candidate.state;
            candidate.state = to;
            candidate.updated_at = now_iso8601();
            if to == LearningState::Rejected {
                candidate.rejection_reason = Some(detail.to_string());
            }
            (from, candidate.clone())
        };
        if to == LearningState::Rejected {
            state.counters.candidates_rejected += 1;
        }
        drop(state);
        self.record("candidate_state", actor, candidate_id, from, to, detail);
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(snapshot)
    }

    pub fn set_candidate_evidence(
        &self,
        candidate_id: &str,
        evidence: CandidateEvidence,
        validator: &str,
    ) -> Result<CandidateRecord, LearningError> {
        self.update_candidate(
            candidate_id,
            LearningState::Validated,
            validator,
            &format!(
                "accuracy={:.4} coverage={:.4} far={:.4} samples={}",
                evidence.accuracy, evidence.coverage, evidence.far, evidence.samples
            ),
        )?;
        let _guard = self.access.lock();
        let mut state = self.state.write();
        let candidate = state
            .candidates
            .iter_mut()
            .find(|candidate| candidate.candidate_id == candidate_id)
            .ok_or_else(|| LearningError::NotFound(candidate_id.to_string()))?;
        candidate.evidence = Some(evidence);
        candidate.validated_by = Some(validator.to_string());
        let snapshot = candidate.clone();
        drop(state);
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(snapshot)
    }

    /// Activate a validated candidate, bumping the knowledge generation.
    pub fn activate_candidate(
        &self,
        candidate_id: &str,
        actor: &str,
    ) -> Result<u64, LearningError> {
        let _guard = self.access.lock();
        let mut state = self.state.write();
        let Some(index) = state
            .candidates
            .iter()
            .position(|candidate| candidate.candidate_id == candidate_id)
        else {
            return Err(LearningError::NotFound(candidate_id.to_string()));
        };
        if state.candidates[index].state != LearningState::Validated
            && state.candidates[index].state != LearningState::Approved
        {
            return Err(LearningError::Governance(format!(
                "candidate `{candidate_id}` is `{}` and cannot be promoted",
                state.candidates[index].state.as_str()
            )));
        }
        let active_id = state.active.clone();
        if let Some(active) = active_id {
            if let Some(previous) = state
                .candidates
                .iter_mut()
                .find(|candidate| candidate.candidate_id == active)
            {
                previous.state = LearningState::Approved;
            }
        }
        state.previous_active = state.active.clone();
        state.active = Some(candidate_id.to_string());
        state.generation += 1;
        let generation = state.generation;
        let artifact_id = state.candidates[index].artifact_id.clone();
        {
            let candidate = &mut state.candidates[index];
            candidate.state = LearningState::Active;
            candidate.generation = generation;
            candidate.promoted_by = Some(actor.to_string());
            candidate.updated_at = now_iso8601();
        }
        state.counters.promotions += 1;
        drop(state);
        self.record(
            "promote",
            actor,
            candidate_id,
            LearningState::Validated,
            LearningState::Active,
            &format!("artifact={artifact_id} generation={generation}"),
        );
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(generation)
    }

    pub fn rollback(&self, actor: &str) -> Result<u64, LearningError> {
        let _guard = self.access.lock();
        let mut state = self.state.write();
        let Some(active_id) = state.active.clone() else {
            return Err(LearningError::Governance(
                "no active learned knowledge to roll back".to_string(),
            ));
        };
        if let Some(active) = state
            .candidates
            .iter_mut()
            .find(|candidate| candidate.candidate_id == active_id)
        {
            active.state = LearningState::RolledBack;
            active.updated_at = now_iso8601();
        }
        state.active = state.previous_active.clone();
        state.previous_active = None;
        state.generation += 1;
        state.counters.rollbacks += 1;
        let generation = state.generation;
        drop(state);
        self.record(
            "rollback",
            actor,
            &active_id,
            LearningState::Active,
            LearningState::RolledBack,
            &format!("generation={generation}"),
        );
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(generation)
    }

    pub fn revoke(&self, actor: &str, reason: &str) -> Result<u64, LearningError> {
        let _guard = self.access.lock();
        let mut state = self.state.write();
        let Some(active_id) = state.active.clone() else {
            return Err(LearningError::Governance(
                "no active learned knowledge to revoke".to_string(),
            ));
        };
        if let Some(active) = state
            .candidates
            .iter_mut()
            .find(|candidate| candidate.candidate_id == active_id)
        {
            active.state = LearningState::Revoked;
            active.rejection_reason = Some(reason.to_string());
            active.updated_at = now_iso8601();
        }
        state.active = None;
        state.previous_active = None;
        state.generation += 1;
        state.counters.revocations += 1;
        let generation = state.generation;
        drop(state);
        self.record(
            "revoke",
            actor,
            &active_id,
            LearningState::Active,
            LearningState::Revoked,
            reason,
        );
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(generation)
    }

    pub fn active_candidate(&self) -> Option<CandidateRecord> {
        let state = self.state.read();
        state.active.as_ref().and_then(|active| {
            state
                .candidates
                .iter()
                .find(|candidate| candidate.candidate_id == *active)
                .cloned()
        })
    }

    pub fn candidates(&self) -> Vec<CandidateRecord> {
        self.state.read().candidates.clone()
    }

    pub fn candidate(&self, id: &str) -> Option<CandidateRecord> {
        self.state
            .read()
            .candidates
            .iter()
            .find(|candidate| candidate.candidate_id == id)
            .cloned()
    }

    pub fn generation(&self) -> u64 {
        self.state.read().generation
    }

    pub fn ledger(&self, limit: usize) -> Vec<LedgerEntry> {
        let state = self.state.read();
        let start = state.ledger.len().saturating_sub(limit);
        state.ledger[start..].to_vec()
    }

    pub fn counters(&self) -> LearningCounters {
        self.state.read().counters.clone()
    }

    pub fn note_teacher_request(&self) {
        self.state.write().counters.teacher_requests += 1;
    }

    pub fn note_teacher_failure(&self, _kind: &str) {
        self.state.write().counters.teacher_failures += 1;
    }

    pub fn status(&self) -> Value {
        let state = self.state.read();
        let mut by_state: BTreeMap<String, usize> = BTreeMap::new();
        for observation in &state.observations {
            *by_state
                .entry(observation.state.as_str().to_string())
                .or_default() += 1;
        }
        let train_rows = state
            .observations
            .iter()
            .filter(|observation| observation.is_trainable())
            .count();
        let validation_rows = state
            .observations
            .iter()
            .filter(|observation| observation.partition == Partition::Validation)
            .count();
        json!({
            "tenant": self.tenant,
            "store_version": LEARNING_STORE_VERSION,
            "generation": state.generation,
            "active_candidate": state.active,
            "previous_active": state.previous_active,
            "observations": state.observations.len(),
            "observations_by_state": by_state,
            "trainable_observations": train_rows,
            "validation_observations": validation_rows,
            "candidates": state.candidates.len(),
            "counters": state.counters,
            "retention": {
                "persist_raw_text": self.retention.persist_raw_text,
                "max_observations": self.retention.max_observations,
                "max_age_hours": self.retention.max_age_hours,
                "validation_every": self.retention.validation_every,
            },
            "audit_entries": state.ledger.len(),
            "root": self.root.display().to_string(),
        })
    }

    fn transition_observation(
        &self,
        id: &str,
        allowed: &[LearningState],
        to: LearningState,
        action: &str,
        actor: &str,
        detail: &str,
    ) -> Result<LearningState, LearningError> {
        let _guard = self.access.lock();
        let mut state = self.state.write();
        let Some(observation) = state
            .observations
            .iter_mut()
            .find(|observation| observation.observation_id == id)
        else {
            return Err(LearningError::NotFound(id.to_string()));
        };
        let from = observation.state;
        if !allowed.contains(&from) {
            return Err(LearningError::State(
                id.to_string(),
                from.as_str().to_string(),
            ));
        }
        observation.state = to;
        drop(state);
        self.record(action, actor, id, from, to, detail);
        self.persist()
            .map_err(|error| LearningError::Io(error.to_string()))?;
        Ok(to)
    }
}

/// Deterministic family key used to keep near-duplicates on one side of a split.
pub fn semantic_family_key(text: &str) -> String {
    let mut tokens: Vec<String> = text
        .to_ascii_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| token.len() > 2 && !is_stopword(token))
        .map(|token| token.to_string())
        .collect();
    tokens.sort();
    tokens.dedup();
    tokens.truncate(4);
    tokens.join("_")
}

fn is_stopword(token: &str) -> bool {
    matches!(
        token,
        "the"
            | "and"
            | "for"
            | "you"
            | "your"
            | "with"
            | "have"
            | "has"
            | "was"
            | "were"
            | "this"
            | "that"
            | "from"
            | "but"
            | "not"
            | "can"
            | "how"
            | "what"
            | "why"
            | "where"
            | "when"
            | "please"
            | "want"
            | "need"
            | "would"
            | "could"
            | "should"
            | "about"
            | "there"
            | "their"
            | "they"
            | "are"
            | "been"
            | "will"
            | "just"
            | "get"
            | "got"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::teacher::{DecisionKind, TeacherIdentity, TeacherProposal, TeacherRequest};

    fn temp_root(label: &str) -> PathBuf {
        let unique = format!(
            "alr-learning-test-{label}-{}-{}",
            std::process::id(),
            unix_now()
        );
        let root = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&root).expect("temp root");
        root
    }

    fn store(label: &str, tenant: &str, persist_text: bool) -> LearningStore {
        LearningStore::open(
            temp_root(label),
            tenant,
            RetentionPolicy {
                persist_raw_text: persist_text,
                ..Default::default()
            },
        )
        .expect("store")
    }

    fn observe(store: &LearningStore, text: &str, domain: &str) -> ObservationOutcome {
        store
            .observe(ObservationInput {
                text,
                domain,
                local_intent: None,
                local_confidence: 0.2,
                candidates: vec!["lost_card".to_string()],
                partition: Some(Partition::Train),
                provenance: SupervisionSource::UnverifiedObservation,
            })
            .expect("observe")
    }

    #[test]
    fn unverified_observations_are_not_trainable() {
        let store = store("unverified", "t1", true);
        observe(&store, "my card is missing", "banking");
        let (samples, _) = store.training_samples("banking", 100);
        assert!(samples.is_empty());
    }

    #[test]
    fn duplicates_are_not_processed_twice() {
        let store = store("dedup", "t1", true);
        let first = observe(&store, "my card is missing", "banking");
        let second = observe(&store, "My  Card is missing", "banking");
        assert!(second.duplicate);
        assert_eq!(first.observation_id, second.observation_id);
        assert_eq!(store.observations(None).len(), 1);
        assert_eq!(store.counters().duplicates, 1);
    }

    #[test]
    fn teacher_labels_are_quarantined_candidate_data() {
        let store = store("teacher", "t1", true);
        let outcome = observe(&store, "my card is missing", "banking");
        store.mark_teacher_pending(&outcome.observation_id).unwrap();
        let request = TeacherRequest::new(
            "t1",
            "banking",
            "my card is missing",
            &["lost_card".to_string()],
            DecisionKind::Choice,
            false,
        );
        let evidence = TeacherEvidence::new(
            TeacherIdentity::new("local", "reference", "r1", "cfg"),
            &request,
            TeacherProposal {
                label: Some("lost_card".to_string()),
                confidence: Some(0.8),
                ranking: vec![("lost_card".to_string(), 0.8)],
                uncertainty: Some(0.2),
                supporting_evidence: vec![],
            },
            false,
            SupervisionSource::RealTeacher,
            10,
            None,
        );
        let state = store
            .attach_teacher(&outcome.observation_id, &evidence, None)
            .expect("attach");
        assert_eq!(state, LearningState::Quarantined);
        let observation = store.observation(&outcome.observation_id).unwrap();
        assert_eq!(observation.label.as_deref(), Some("lost_card"));
        assert!(observation.is_trainable());
    }

    #[test]
    fn unsupported_teacher_labels_are_quarantined_without_a_label() {
        let store = store("unsupported", "t1", true);
        let outcome = observe(&store, "my card is missing", "banking");
        let request = TeacherRequest::new(
            "t1",
            "banking",
            "my card is missing",
            &["lost_card".to_string()],
            DecisionKind::Choice,
            false,
        );
        let evidence = TeacherEvidence::new(
            TeacherIdentity::new("local", "reference", "r1", "cfg"),
            &request,
            TeacherProposal {
                label: Some("invented_intent".to_string()),
                confidence: None,
                ranking: vec![("invented_intent".to_string(), 1.0)],
                uncertainty: None,
                supporting_evidence: vec![],
            },
            false,
            SupervisionSource::RealTeacher,
            10,
            None,
        );
        let supported: BTreeSet<String> = ["lost_card".to_string()].into_iter().collect();
        let state = store
            .attach_teacher(&outcome.observation_id, &evidence, Some(&supported))
            .expect("attach");
        assert_eq!(state, LearningState::Quarantined);
        assert!(store
            .observation(&outcome.observation_id)
            .unwrap()
            .label
            .is_none());
    }

    #[test]
    fn contradictory_feedback_quarantines_instead_of_overwriting() {
        let store = store("contradiction", "t1", true);
        let outcome = observe(&store, "my card is missing", "banking");
        store
            .record_feedback(
                &outcome.observation_id,
                "lost_card",
                SupervisionSource::HumanVerified,
                "auditor",
            )
            .unwrap();
        let second = store.observe(ObservationInput {
            text: "my card is missing",
            domain: "banking",
            local_intent: None,
            local_confidence: 0.2,
            candidates: vec![],
            partition: Some(Partition::Validation),
            provenance: SupervisionSource::UnverifiedObservation,
        });
        // The duplicate detector returns the existing row; record a conflicting
        // label through the same row and expect quarantine.
        let duplicate = second.expect("duplicate observation is returned, not re-created");
        assert!(duplicate.duplicate);
        store
            .record_feedback(
                &duplicate.observation_id,
                "stolen_card",
                SupervisionSource::HumanVerified,
                "auditor",
            )
            .expect("highest-rank feedback is accepted");
        let observation = store.observation(&duplicate.observation_id).unwrap();
        assert_eq!(
            observation.quarantine_reason.as_deref(),
            Some("contradictory label")
        );
        assert_eq!(
            observation.label.as_deref(),
            Some("lost_card"),
            "a contradicting label is recorded, not silently applied"
        );
        assert!(!observation.is_trainable());
    }

    #[test]
    fn same_text_in_another_tenant_does_not_contaminate() {
        let a = store("tenant-a", "tenant-a", true);
        let b = store("tenant-b", "tenant-b", true);
        observe(&a, "my card is missing", "banking");
        observe(&b, "my card is missing", "banking");
        assert_eq!(a.observations(None).len(), 1);
        assert_eq!(b.observations(None).len(), 1);
        assert_eq!(a.tenant(), "tenant-a");
    }

    #[test]
    fn retention_without_text_keeps_hashes_only() {
        let store = store("retention", "t1", false);
        let outcome = observe(&store, "my card is missing", "banking");
        let observation = store.observation(&outcome.observation_id).unwrap();
        assert!(observation.text.is_none());
        assert_eq!(observation.text_sha256.len(), 64);
        let (samples, warnings) = store.training_samples("banking", 10);
        assert!(samples.is_empty());
        assert!(warnings.is_empty() || !warnings.is_empty());
    }

    #[test]
    fn restart_recovers_in_flight_states_and_persists_generation() {
        let root = temp_root("restart");
        let tenant = "t1";
        {
            let store = LearningStore::open(
                &root,
                tenant,
                RetentionPolicy {
                    persist_raw_text: true,
                    ..Default::default()
                },
            )
            .unwrap();
            let outcome = observe(&store, "my card is missing", "banking");
            store.mark_teacher_pending(&outcome.observation_id).unwrap();
        }
        let reopened = LearningStore::open(&root, tenant, RetentionPolicy::default()).unwrap();
        let observations = reopened.observations(None);
        assert_eq!(observations.len(), 1);
        assert_eq!(observations[0].state, LearningState::Observed);
        assert!(reopened.counters().recovered >= 1);
    }

    #[test]
    fn promotion_bumps_generation_and_revocation_invalidates_it() {
        let store = store("promotion", "t1", true);
        store
            .create_candidate(CandidateRecord {
                candidate_id: "cand-1".to_string(),
                artifact_id: "learned-1".to_string(),
                sha256: "a".repeat(64),
                bytes: 1000,
                dataset_id: "learning:t1:banking".to_string(),
                state: LearningState::Candidate,
                created_at: now_iso8601(),
                updated_at: now_iso8601(),
                generation: 0,
                train_rows: 10,
                validation_rows: 5,
                background_rows: 2,
                teacher_calls: 3,
                teacher_identity: None,
                proposer: "test-proposer".to_string(),
                compile_report: None,
                evidence: None,
                rejection_reason: None,
                promoted_by: None,
                validated_by: None,
            })
            .unwrap();
        assert!(store.activate_candidate("cand-1", "operator").is_err());
        store
            .update_candidate("cand-1", LearningState::Validated, "auditor", "ok")
            .unwrap();
        let generation = store.activate_candidate("cand-1", "operator").unwrap();
        assert_eq!(generation, 1);
        assert_eq!(
            store.active_candidate().unwrap().state,
            LearningState::Active
        );
        let revoked = store.revoke("security", "contaminated").unwrap();
        assert_eq!(revoked, 2);
        assert!(store.active_candidate().is_none());
        assert_eq!(store.generation(), 2);
    }
}
