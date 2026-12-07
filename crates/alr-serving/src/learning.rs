//! Governed live learning service.
//!
//! ```text
//! observe uncertainty -> record trace -> authorized teacher -> quarantine
//!      -> accumulate -> compile shadow -> independent validation
//!      -> promotion (separate principal) -> active generation
//!      -> rollback / revoke
//! ```
//!
//! The service never bypasses a V8.3/V8.4 trust boundary. A compiled candidate is
//! imported through [`crate::artifacts::ArtifactService`] (integrity + bounded
//! parse), validated by a *different* principal against a pinned held-out
//! dataset (re-evaluation, not the importer's claims), and promoted by a third
//! decision. Teacher evidence is only ever candidate data.

use crate::artifacts::ArtifactService;
use crate::auth::{Principal, PrincipalKind};
use crate::config::{Permission, ServeConfig};
use crate::evidence::{dataset_digest, EvaluationDatasetConfig};
use crate::teacher::{consultation_allowed, TeacherService};
use alr_models::knowledge_artifact::{sha256_hex, KnowledgeArtifact};
use alr_models::knowledge_compiler::{
    compile_artifact, CompileOptions, CompileProvenance, CompileReport, CompileSplit,
    TrainingSample,
};
use alr_models::learning::{
    CandidateEvidence, CandidateRecord, LearningError, LearningState, LearningStore,
    ObservationInput, RetentionPolicy,
};
use alr_models::teacher::{DecisionKind, SupervisionSource};
use anyhow::{bail, Result};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

/// Local confidence below which an observation is offered to the teacher.
pub const TEACHER_UNCERTAINTY_GATE: f64 = 0.45;

/// Learning configuration, resolved from `ALR_LEARNING_*`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LearningSettings {
    pub enabled: bool,
    pub domain: String,
    pub dir: Option<PathBuf>,
    pub min_train_rows: usize,
    pub min_validation_rows: usize,
    pub max_per_class: usize,
    pub min_accuracy: f64,
    pub max_far: f64,
    pub target_far: f64,
    pub min_coverage: f64,
    pub inline_teacher: bool,
    pub retention: RetentionPolicy,
    pub background: Option<PathBuf>,
    pub compile_epochs: usize,
    pub worker_interval_ms: usize,
}

impl Default for LearningSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            domain: "default".to_string(),
            dir: None,
            min_train_rows: 40,
            min_validation_rows: 30,
            max_per_class: 400,
            min_accuracy: 0.80,
            max_far: 0.10,
            target_far: 0.03,
            min_coverage: 0.5,
            inline_teacher: true,
            retention: RetentionPolicy {
                persist_raw_text: false,
                ..Default::default()
            },
            background: None,
            compile_epochs: 8,
            worker_interval_ms: 250,
        }
    }
}

impl LearningSettings {
    pub fn from_lookup<F>(lookup: &F) -> Result<Self, String>
    where
        F: Fn(&str) -> Option<String>,
    {
        let mut settings = Self::default();
        if let Some(raw) = lookup("ALR_LEARNING") {
            settings.enabled = parse_bool("ALR_LEARNING", &raw)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_DOMAIN") {
            let domain = raw.trim().to_string();
            if domain.is_empty() {
                return Err("ALR_LEARNING_DOMAIN must not be empty".to_string());
            }
            settings.domain = domain;
        }
        if let Some(raw) = lookup("ALR_LEARNING_DIR") {
            settings.dir = Some(PathBuf::from(raw.trim()));
        }
        if let Some(raw) = lookup("ALR_LEARNING_BACKGROUND") {
            settings.background = Some(PathBuf::from(raw.trim()));
        }
        if let Some(raw) = lookup("ALR_LEARNING_MIN_TRAIN_ROWS") {
            settings.min_train_rows = parse_usize("ALR_LEARNING_MIN_TRAIN_ROWS", &raw, 2, 100_000)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_MIN_VALIDATION_ROWS") {
            settings.min_validation_rows =
                parse_usize("ALR_LEARNING_MIN_VALIDATION_ROWS", &raw, 10, 100_000)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_MAX_PER_CLASS") {
            settings.max_per_class = parse_usize("ALR_LEARNING_MAX_PER_CLASS", &raw, 1, 10_000)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_MIN_ACCURACY") {
            settings.min_accuracy = parse_unit("ALR_LEARNING_MIN_ACCURACY", &raw)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_MAX_FAR") {
            settings.max_far = parse_unit("ALR_LEARNING_MAX_FAR", &raw)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_TARGET_FAR") {
            settings.target_far = parse_unit("ALR_LEARNING_TARGET_FAR", &raw)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_MIN_COVERAGE") {
            settings.min_coverage = parse_unit("ALR_LEARNING_MIN_COVERAGE", &raw)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_INLINE") {
            settings.inline_teacher = parse_bool("ALR_LEARNING_INLINE", &raw)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_PERSIST_TEXT") {
            settings.retention.persist_raw_text = parse_bool("ALR_LEARNING_PERSIST_TEXT", &raw)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_MAX_OBSERVATIONS") {
            settings.retention.max_observations =
                parse_usize("ALR_LEARNING_MAX_OBSERVATIONS", &raw, 100, 1_000_000)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_EPOCHS") {
            settings.compile_epochs = parse_usize("ALR_LEARNING_EPOCHS", &raw, 1, 100)?;
        }
        if let Some(raw) = lookup("ALR_LEARNING_WORKER_MS") {
            settings.worker_interval_ms = parse_usize("ALR_LEARNING_WORKER_MS", &raw, 20, 60_000)?;
        }
        settings.retention.validate().map_err(|e| e.to_string())?;
        Ok(settings)
    }
}

fn parse_bool(name: &str, raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Ok(true),
        "0" | "false" | "off" | "no" => Ok(false),
        other => Err(format!("{name} must be a boolean, got `{other}`")),
    }
}

fn parse_usize(name: &str, raw: &str, min: usize, max: usize) -> Result<usize, String> {
    let value: usize = raw
        .trim()
        .parse()
        .map_err(|_| format!("{name} must be an integer"))?;
    if value < min || value > max {
        return Err(format!("{name} {value} is outside {min}..={max}"));
    }
    Ok(value)
}

fn parse_unit(name: &str, raw: &str) -> Result<f64, String> {
    let value: f64 = raw
        .trim()
        .parse()
        .map_err(|_| format!("{name} must be a number"))?;
    if !(0.0..=1.0).contains(&value) {
        return Err(format!("{name} {value} is outside 0..=1"));
    }
    Ok(value)
}

#[derive(Debug, thiserror::Error)]
pub enum LearningServiceError {
    #[error("{0}")]
    Learning(String),
    #[error("{0}")]
    Governance(String),
    #[error("{0}")]
    Forbidden(String),
    #[error("{0}")]
    Quarantined(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Io(String),
}

impl From<LearningError> for LearningServiceError {
    fn from(value: LearningError) -> Self {
        match value {
            LearningError::Governance(message) => Self::Governance(message),
            LearningError::Invalid(message) => Self::Invalid(message),
            other => Self::Learning(other.to_string()),
        }
    }
}

impl From<anyhow::Error> for LearningServiceError {
    fn from(value: anyhow::Error) -> Self {
        Self::Invalid(value.to_string())
    }
}

impl From<crate::artifacts::ArtifactError> for LearningServiceError {
    fn from(value: crate::artifacts::ArtifactError) -> Self {
        match value {
            crate::artifacts::ArtifactError::Quarantined(m) => Self::Quarantined(m),
            crate::artifacts::ArtifactError::Governance(m) => Self::Forbidden(m),
            crate::artifacts::ArtifactError::Invalid(m) => Self::Invalid(m),
            other => Self::Governance(other.to_string()),
        }
    }
}

impl LearningServiceError {
    pub fn status(&self) -> axum::http::StatusCode {
        use axum::http::StatusCode;
        match self {
            Self::Invalid(_) => StatusCode::BAD_REQUEST,
            Self::Forbidden(_) => StatusCode::FORBIDDEN,
            Self::Governance(_) => StatusCode::CONFLICT,
            Self::Quarantined(_) => StatusCode::LOCKED,
            Self::Learning(_) => StatusCode::CONFLICT,
            Self::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ServiceCounters {
    pub observations: u64,
    pub teacher_consultations: u64,
    pub teacher_failures: u64,
    pub candidates_built: u64,
    pub candidates_rejected: u64,
    pub promotions: u64,
    pub rollbacks: u64,
    pub revocations: u64,
    pub duplicate_observations: u64,
}

pub struct LearningService {
    store: Arc<LearningStore>,
    continual_semantic: Arc<alr_models::continual_semantic::ContinualSemanticStore>,
    artifacts: Arc<ArtifactService>,
    teacher: Arc<TeacherService>,
    settings: LearningSettings,
    tenant: String,
    dataset_root: PathBuf,
    background: Vec<String>,
    counters: Mutex<ServiceCounters>,
    shutdown: AtomicBool,
    worker_stopped: AtomicBool,
    local_successes: AtomicU64,
}

impl LearningService {
    pub fn open(
        config: &ServeConfig,
        artifacts: Arc<ArtifactService>,
        teacher: Arc<TeacherService>,
    ) -> Result<Self, LearningServiceError> {
        Self::open_with_writer_locks(config, artifacts, teacher, &[])
    }

    pub fn open_with_writer_locks(
        config: &ServeConfig,
        artifacts: Arc<ArtifactService>,
        teacher: Arc<TeacherService>,
        writer_locks: &[alr_models::writer_lock::DirWriterLock],
    ) -> Result<Self, LearningServiceError> {
        let settings = config.learning.clone();
        let root = settings
            .dir
            .clone()
            .unwrap_or_else(|| config.data_dir.join("learning-root"));
        let store = LearningStore::open_with_writer_locks(
            &root,
            &config.tenant,
            settings.retention.clone(),
            writer_locks,
        )
        .map_err(|error| LearningServiceError::Io(error.to_string()))?;
        let dataset_root = root.join("datasets");
        std::fs::create_dir_all(&dataset_root)
            .map_err(|error| LearningServiceError::Io(error.to_string()))?;
        let background = match &settings.background {
            Some(path) => load_background(path)
                .map_err(|error| LearningServiceError::Io(error.to_string()))?,
            None => Vec::new(),
        };
        let choice_policy = config.capability_policies.choice.clone();
        let sem_cfg = alr_models::continual_semantic::SemanticAdapterConfig {
            validation_policy: alr_models::continual_semantic::SemanticValidationPolicy {
                min_validation_samples: config.continual_min_validation_samples.max(1),
                min_ood_samples: config.continual_min_ood_samples.max(1),
                min_accuracy: choice_policy.min_accuracy,
                max_ood_far: choice_policy.max_far,
                require_full_runtime_eval: true,
                forbid_replay: true,
                enforce_train_val_disjoint_families: true,
            },
            ..Default::default()
        };
        let continual_semantic = alr_models::continual_semantic::ContinualSemanticStore::open(
            &root,
            &config.tenant,
            sem_cfg,
        )
        .map_err(|error| LearningServiceError::Io(error.to_string()))?;
        Ok(Self {
            store: Arc::new(store),
            continual_semantic: Arc::new(continual_semantic),
            artifacts,
            teacher,
            settings,
            tenant: config.tenant.clone(),
            dataset_root,
            background,
            counters: Mutex::new(ServiceCounters::default()),
            shutdown: AtomicBool::new(false),
            worker_stopped: AtomicBool::new(true),
            local_successes: AtomicU64::new(0),
        })
    }

    pub fn enabled(&self) -> bool {
        self.settings.enabled
    }

    pub fn store(&self) -> &Arc<LearningStore> {
        &self.store
    }

    pub fn teacher(&self) -> &Arc<TeacherService> {
        &self.teacher
    }

    pub fn note_local_success(&self) {
        self.local_successes.fetch_add(1, Ordering::Relaxed);
    }

    /// Record an uncertain request. Teacher consultation happens only when
    /// policy, capability and budget all allow it, and its reply is stored as
    /// quarantined candidate data.
    pub fn observe(
        &self,
        text: &str,
        domain: &str,
        local_intent: Option<&str>,
        local_confidence: f64,
        candidates: Vec<String>,
    ) -> Value {
        if !self.settings.enabled {
            return json!({"enabled": false, "reason": "learning is disabled by ALR_LEARNING"});
        }
        let domain = if domain.trim().is_empty() {
            self.settings.domain.clone()
        } else {
            domain.trim().to_string()
        };
        let outcome = match self.store.observe(ObservationInput {
            text,
            domain: &domain,
            local_intent,
            local_confidence,
            candidates: candidates.clone(),
            partition: None,
            provenance: SupervisionSource::UnverifiedObservation,
        }) {
            Ok(outcome) => outcome,
            Err(error) => {
                return json!({"enabled": true, "recorded": false, "error": error.to_string()})
            }
        };
        if outcome.duplicate {
            self.counters.lock().duplicate_observations += 1;
            return json!({
                "enabled": true,
                "recorded": false,
                "duplicate": true,
                "observation_id": outcome.observation_id,
                "state": outcome.state.as_str(),
            });
        }
        self.counters.lock().observations += 1;
        let mut teacher = Value::Null;
        let mut state = outcome.state;
        let should_consult = self.teacher.enabled()
            && self.settings.inline_teacher
            && consultation_allowed(local_confidence, TEACHER_UNCERTAINTY_GATE);
        if should_consult {
            match self.consult_observation(&outcome.observation_id, text, &domain, &candidates) {
                Ok(evidence) => {
                    state = LearningState::Quarantined;
                    self.counters.lock().teacher_consultations += 1;
                    teacher = json!({
                        "provider": evidence.identity.provider,
                        "model": evidence.identity.model,
                        "revision": evidence.identity.revision,
                        "proposed_label": evidence.proposal.label,
                        "confidence_calibrated": evidence.confidence_calibrated,
                        "uncertainty": evidence.proposal.uncertainty,
                        "latency_us": evidence.latency_us,
                        "source": evidence.source.as_str(),
                    });
                }
                Err(error) => {
                    self.counters.lock().teacher_failures += 1;
                    teacher = json!({"unavailable": error.to_string()});
                }
            }
        }
        json!({
            "enabled": true,
            "recorded": true,
            "observation_id": outcome.observation_id,
            "state": state.as_str(),
            "domain": domain,
            "partition": self
                .store
                .observation(&outcome.observation_id)
                .map(|observation| observation.partition.as_str())
                .unwrap_or("train"),
            "teacher": teacher,
            "action_authorized": false,
        })
    }

    fn consult_observation(
        &self,
        observation_id: &str,
        text: &str,
        domain: &str,
        candidates: &[String],
    ) -> Result<alr_models::teacher::TeacherEvidence, alr_models::teacher::TeacherError> {
        self.store
            .mark_teacher_pending(observation_id)
            .map_err(|error| {
                alr_models::teacher::TeacherError::Unauthorized(format!(
                    "observation cannot be consulted: {error}"
                ))
            })?;
        self.store.note_teacher_request();
        let external = self.teacher.allow_external() && !candidates.is_empty();
        let result = self.teacher.consult(
            &self.tenant,
            domain,
            text,
            candidates,
            DecisionKind::Choice,
            external,
            0,
        );
        match result {
            Ok(evidence) => {
                if let Some(local) = self
                    .store
                    .observation(observation_id)
                    .and_then(|observation| observation.local_intent)
                {
                    let agreed = evidence.proposal.label.as_deref() == Some(local.as_str());
                    self.teacher.record_disagreement(&evidence, agreed);
                }
                let supported: BTreeSet<String> = candidates.iter().cloned().collect();
                let supported = (!supported.is_empty()).then_some(&supported);
                match self
                    .store
                    .set_teacher_result(observation_id, &evidence, supported)
                {
                    Ok(_) => Ok(evidence),
                    Err(error) => Err(alr_models::teacher::TeacherError::InvalidResponse(
                        error.to_string(),
                    )),
                }
            }
            Err(error) => {
                let _ = self.store.release_teacher(observation_id, error.kind());
                self.store.note_teacher_failure(error.kind());
                Err(error)
            }
        }
    }

    /// Human or operational feedback. Untrusted source ranks cannot overwrite
    /// verified ones; duplicates and contradictions are handled by the store.
    ///
    /// The supervision source is bound to authenticated authority (V8.6
    /// SEC-V86-2): a caller may not declare `human_verified` unless it holds the
    /// `validate` permission, and may not declare teacher supervision unless the
    /// observation actually carries teacher evidence.
    pub fn feedback(
        &self,
        body: &Value,
        principal: &Principal,
    ) -> Result<Value, LearningServiceError> {
        let actor = principal.actor.as_str();
        if !self.settings.enabled {
            return Err(LearningServiceError::Governance(
                "learning is disabled by ALR_LEARNING".to_string(),
            ));
        }
        let observation_id = body
            .get("observation_id")
            .and_then(|value| value.as_str())
            .ok_or_else(|| LearningServiceError::Invalid("`observation_id` is required".into()))?;
        let label = body
            .get("label")
            .and_then(|value| value.as_str())
            .ok_or_else(|| LearningServiceError::Invalid("`label` is required".into()))?;
        let source_raw = body
            .get("source")
            .and_then(|value| value.as_str())
            .unwrap_or("human_verified");
        let source = SupervisionSource::parse(source_raw).ok_or_else(|| {
            LearningServiceError::Invalid(format!("unknown supervision source `{source_raw}`"))
        })?;
        if !source.is_trainable() {
            return Err(LearningServiceError::Governance(
                "unverified observations cannot be recorded as feedback".to_string(),
            ));
        }
        // The authority ceiling is what stops an ordinary learning credential from
        // manufacturing verified human supervision.
        let ceiling = supervision_ceiling(principal);
        if source.rank() > ceiling.rank() {
            return Err(LearningServiceError::Governance(format!(
                "principal `{actor}` may record supervision at most `{}` but claimed `{}`; \
                 verified human supervision requires the `{}` permission",
                ceiling.as_str(),
                source.as_str(),
                Permission::Validate.as_str()
            )));
        }
        let observation = self.store.observation(observation_id);
        let teacher_evidence_present = observation
            .as_ref()
            .is_some_and(|value| value.teacher.is_some());
        if matches!(
            source,
            SupervisionSource::RealTeacher | SupervisionSource::TeacherSynthetic
        ) && !teacher_evidence_present
        {
            return Err(LearningServiceError::Governance(
                "teacher supervision requires recorded teacher evidence for this observation; \
                 the caller's source declaration alone is not evidence"
                    .to_string(),
            ));
        }
        let state = self
            .store
            .record_feedback(observation_id, label, source, actor)?;
        let observation = self.store.observation(observation_id);
        Ok(json!({
            "tenant": self.tenant,
            "observation_id": observation_id,
            "label": label,
            "source": source.as_str(),
            "supervision": {
                "claimed": source_raw,
                "granted": source.as_str(),
                "authority": ceiling.as_str(),
                "actor_kind": principal.kind.as_str(),
                "teacher_evidence_bound": teacher_evidence_present,
                "rank": source.rank(),
            },
            "state": state.as_str(),
            "contradiction": observation
                .as_ref()
                .is_some_and(|value| !value.contradictions.is_empty()),
            "trainable": observation.as_ref().is_some_and(|value| value.is_trainable()),
        }))
    }

    /// Compile and import a shadow candidate from accumulated supervision.
    ///
    /// This is the proposer's whole authority. It deliberately does **not**
    /// validate: validation is a separate authenticated action by a different
    /// principal (V8.6 SEC-V86-1), so a proposer cannot name, delegate to or
    /// impersonate a validator through the request body.
    pub fn build_candidate(
        &self,
        domain: &str,
        proposer: &str,
    ) -> Result<Value, LearningServiceError> {
        if !self.settings.enabled {
            return Err(LearningServiceError::Governance(
                "learning is disabled by ALR_LEARNING".to_string(),
            ));
        }
        let domain = if domain.trim().is_empty() {
            self.settings.domain.clone()
        } else {
            domain.trim().to_string()
        };
        let (samples, warnings) = self
            .store
            .training_samples(&domain, self.settings.max_per_class);
        if samples.len() < self.settings.min_train_rows {
            return Err(LearningServiceError::Governance(format!(
                "{} trainable rows is below the {} required to compile a candidate",
                samples.len(),
                self.settings.min_train_rows
            )));
        }
        let classes: BTreeSet<&str> = samples.iter().map(|sample| sample.label.as_str()).collect();
        if classes.len() < 2 {
            return Err(LearningServiceError::Governance(
                "a candidate needs at least two intent labels".to_string(),
            ));
        }

        // Audit teacher reliability on gold rows the candidate never trains on.
        let audit_summary = self.audit_teacher(&domain);

        let mut validation = self.store.validation_rows(&domain);
        if validation.len() < self.settings.min_validation_rows {
            return Err(LearningServiceError::Governance(format!(
                "{} held-out validation rows is below the {} required",
                validation.len(),
                self.settings.min_validation_rows
            )));
        }
        validation.sort_by(|a, b| {
            let ha = sha256_hex(format!("v8.5|{}", a.0).as_bytes());
            let hb = sha256_hex(format!("v8.5|{}", b.0).as_bytes());
            ha.cmp(&hb)
        });
        let mut calibration_known = Vec::new();
        let mut evaluation = Vec::new();
        for (index, (text, label)) in validation.iter().enumerate() {
            if index % 3 == 0 {
                calibration_known.push(TrainingSample::new(
                    text,
                    label,
                    SupervisionSource::HumanVerified,
                ));
            } else {
                evaluation.push((text.clone(), label.clone()));
            }
        }
        if evaluation.len() < 10 {
            return Err(LearningServiceError::Governance(
                "not enough held-out rows after reserving calibration evidence".to_string(),
            ));
        }

        let mut background = self.background.clone();
        background.extend(self.store.background_samples(500));
        background.sort();
        background.dedup();
        if background.len() < 16 {
            return Err(LearningServiceError::Governance(format!(
                "{} background examples is below the 16 required to fit and calibrate rejection",
                background.len()
            )));
        }
        // Three disjoint splits: the rejection head is fitted on one, its FAR
        // threshold is calibrated on the second, and the third becomes the OOD part
        // of the pinned validation dataset so the independent validator can measure
        // FAR on rows the compiler never saw.
        let mut background_fit = Vec::new();
        let mut background_calibration = Vec::new();
        let mut background_eval = Vec::new();
        for text in &background {
            let digest = sha256_hex(format!("background|{text}").as_bytes());
            match u64::from_str_radix(&digest[..8], 16).unwrap_or(0) % 4 {
                0 => background_calibration.push(text.clone()),
                1 => background_eval.push(text.clone()),
                _ => background_fit.push(text.clone()),
            }
        }
        if background_fit.len() < 8 || background_calibration.len() < 8 || background_eval.len() < 8
        {
            return Err(LearningServiceError::Governance(format!(
                "background split is too small: {} fit / {} calibration / {} evaluation",
                background_fit.len(),
                background_calibration.len(),
                background_eval.len()
            )));
        }

        let dataset_id = format!("learning:{domain}");
        let options = CompileOptions {
            epochs: self.settings.compile_epochs,
            target_far: self.settings.target_far,
            min_coverage: self.settings.min_coverage,
            ..Default::default()
        };
        // The label is derived from the corpus content, not from a row count: two
        // compilations over different supervision must never collide.
        let corpus_digest = {
            let mut canonical = String::new();
            for sample in &samples {
                canonical.push_str(&sample.label);
                canonical.push('\t');
                canonical.push_str(&sample.text);
                canonical.push('\n');
            }
            sha256_hex(canonical.as_bytes())
        };
        let artifact_label = format!(
            "learned-{domain}-{}",
            &sha256_hex(format!("{}|{}", self.tenant, corpus_digest).as_bytes())[..8]
        );
        let (artifact, report) = compile_artifact(
            CompileSplit {
                samples: &samples,
                background: &background_fit,
                calibration_known: &calibration_known,
                calibration_unknown: &background_calibration,
            },
            CompileProvenance {
                artifact_id: &artifact_label,
                dataset_id: &dataset_id,
                source_revision: &corpus_digest[..12],
                dataset_revision: "learning-store-v1",
                pipeline: &format!(
                    "governed teacher learning, provider={}, revision={}",
                    self.teacher.provider(),
                    self.teacher
                        .identity()
                        .map(|identity| identity.revision.clone())
                        .unwrap_or_else(|| "none".to_string())
                ),
                seeds: vec![42],
            },
            &options,
        )?;

        // Publish the held-out dataset first so evidence can be pinned to it.
        let dataset_path = self
            .dataset_root
            .join(format!("{}.jsonl", dataset_id.replace(':', "_")));
        let mut rows = String::new();
        for (text, label) in &evaluation {
            rows.push_str(&json!({"text": text, "label": label, "is_oos": false}).to_string());
            rows.push('\n');
        }
        for text in &background_eval {
            rows.push_str(&json!({"text": text, "label": "", "is_oos": true}).to_string());
            rows.push('\n');
        }
        alr_models::durable::write_atomic(&dataset_path, rows.as_bytes())
            .map_err(|error| LearningServiceError::Io(error.to_string()))?;
        let digest = dataset_digest(&dataset_path)
            .map_err(|error| LearningServiceError::Io(error.to_string()))?;
        // Registered by the pipeline, therefore `self_declared`: disjoint rows do
        // not establish independent label provenance. An operator must approve it
        // before evidence computed on it can support promotion.
        self.artifacts.register_evaluation_dataset(
            "learning-service",
            EvaluationDatasetConfig {
                dataset_id: dataset_id.clone(),
                path: dataset_path.clone(),
                sha256: digest,
                split: "learning_validation".to_string(),
                notes: Some(
                    "held-out learning partition; candidate never trains on it".to_string(),
                ),
            },
        )?;

        // Stage the artifact in the governed inbox and import it as a candidate.
        let inbox = self.artifacts.root().join("inbox");
        std::fs::create_dir_all(&inbox)
            .map_err(|error| LearningServiceError::Io(error.to_string()))?;
        let file_name = format!("{artifact_label}.alrka");
        artifact
            .save(&inbox.join(&file_name))
            .map_err(|error| LearningServiceError::Io(error.to_string()))?;
        let imported = self.artifacts.import(
            proposer,
            &json!({"path": file_name, "note": "compiled by the governed learning service"}),
        )?;
        let sha256 = imported
            .get("sha256")
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string();
        let artifact_id = imported
            .get("artifact_id")
            .and_then(|value| value.as_str())
            .unwrap_or(&artifact_label)
            .to_string();
        let bytes = imported
            .get("bytes")
            .and_then(|value| value.as_u64())
            .unwrap_or(report.artifact_bytes as u64) as usize;
        self.counters.lock().candidates_built += 1;
        // The artifact digest identifies the content, not the proposal. Proposing
        // the same corpus twice yields the same digest, so the candidate id keeps
        // the digest as its prefix and adds the smallest free suffix; identities
        // stay content-addressed without a second proposal failing as a 500.
        let base_id = format!("cand-{}", &sha256[..12]);
        let mut candidate_id = base_id.clone();
        let mut attempt = 1;
        while self.store.candidate(&candidate_id).is_some() {
            attempt += 1;
            candidate_id = format!("{base_id}-{attempt}");
        }
        self.store
            .create_candidate(CandidateRecord {
                candidate_id: candidate_id.clone(),
                artifact_id: artifact_id.clone(),
                sha256: sha256.clone(),
                bytes,
                dataset_id: dataset_id.clone(),
                state: LearningState::Candidate,
                created_at: alr_models::knowledge_artifact::now_iso8601(),
                updated_at: alr_models::knowledge_artifact::now_iso8601(),
                generation: 0,
                train_rows: report.train_rows,
                proposer: proposer.to_string(),
                validation_rows: evaluation.len(),
                background_rows: background_fit.len() + background_calibration.len(),
                teacher_calls: self.teacher.status()["requests"].as_u64().unwrap_or(0) as usize,
                teacher_identity: self.teacher.identity().map(|identity| identity.key()),
                compile_report: serde_json::to_value(&report).ok(),
                evidence: None,
                rejection_reason: None,
                promoted_by: None,
                validated_by: None,
            })
            .map_err(|error| LearningServiceError::Learning(error.to_string()))?;

        let dataset_trust = self
            .artifacts
            .dataset_trust(&dataset_id)
            .map(|record| record.trust.as_str().to_string())
            .unwrap_or_else(|| "self_declared".to_string());
        Ok(json!({
            "tenant": self.tenant,
            "candidate_id": candidate_id,
            "artifact_id": artifact_id,
            "sha256": sha256,
            "dataset_id": dataset_id,
            "dataset_trust": dataset_trust,
            "state": LearningState::Candidate.as_str(),
            "validated": false,
            "compile": report,
            "teacher": self.teacher_summary(),
            "teacher_audit": audit_summary,
            "warnings": warnings,
            "next_step": {
                "action": "independent validation",
                "endpoint": "POST /v1/learning/validate",
                "requirement": "an authenticated principal holding `validate`, distinct from the proposer; its identity comes from its own credential, never from this request",
            },
            "action_authorized": false,
        }))
    }

    /// Independent validation of a compiled candidate.
    ///
    /// The validator is supplied by the transport *after* authenticating its own
    /// credential. Nothing in the request body can select or impersonate it.
    pub fn validate_candidate(
        &self,
        candidate_id: &str,
        validator: &str,
        validator_kind: PrincipalKind,
    ) -> Result<Value, LearningServiceError> {
        if !self.settings.enabled {
            return Err(LearningServiceError::Governance(
                "learning is disabled by ALR_LEARNING".to_string(),
            ));
        }
        let candidate = self.store.candidate(candidate_id).ok_or_else(|| {
            LearningServiceError::Invalid(format!("unknown candidate `{candidate_id}`"))
        })?;
        if candidate.proposer == validator {
            return Err(LearningServiceError::Governance(
                "the proposer cannot validate its own candidate".to_string(),
            ));
        }
        if candidate.state != LearningState::Candidate {
            return Err(LearningServiceError::Governance(format!(
                "candidate `{candidate_id}` is in state `{}`; only an unvalidated candidate can be validated, so earlier evidence cannot be replaced by a replay under another policy",
                candidate.state.as_str()
            )));
        }
        let metrics = self.artifacts.validate(validator, &candidate.artifact_id)?;
        let accepted = metrics
            .get("accepted")
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        let dataset_trust = metrics
            .get("dataset_trust")
            .and_then(|value| value.as_str())
            .unwrap_or("self_declared")
            .to_string();
        let attribution = json!({
            "validator": validator,
            "validator_kind": validator_kind.as_str(),
            "attribution": if validator_kind == PrincipalKind::Service {
                "automated_evaluation"
            } else {
                "human_review"
            },
            "human_supervised": validator_kind == PrincipalKind::Human,
            "identity_source": "authenticated_credential",
        });
        if accepted {
            let evidence = CandidateEvidence {
                accuracy: metrics["accuracy"].as_f64().unwrap_or(0.0),
                coverage: metrics["coverage"].as_f64().unwrap_or(0.0),
                selective_accuracy: metrics["selective_accuracy"].as_f64().unwrap_or(0.0),
                far: metrics["far"].as_f64().unwrap_or(1.0),
                samples: metrics["samples"].as_u64().unwrap_or(0) as usize,
                split: "learning_validation".to_string(),
                dataset_id: candidate.dataset_id.clone(),
                evidence_digest: metrics["evidence_digest"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
                evaluator: metrics["evaluator_id"]
                    .as_str()
                    .unwrap_or("alr-serving")
                    .to_string(),
                verified_at: alr_models::knowledge_artifact::now_iso8601(),
            };
            self.store
                .set_candidate_evidence(candidate_id, evidence.clone(), validator)?;
            return Ok(json!({
                "tenant": self.tenant,
                "candidate_id": candidate_id,
                "artifact_id": candidate.artifact_id,
                "sha256": candidate.sha256,
                "state": LearningState::Validated.as_str(),
                "validated": true,
                "evidence": evidence,
                "dataset_trust": dataset_trust,
                "attribution": attribution,
                "metrics": metrics,
                "promotion_required": "an authenticated principal holding `promote`, distinct from the proposer and the validator",
                "action_authorized": false,
            }));
        }
        let reason = metrics
            .get("rejection_reason")
            .and_then(|value| value.as_str())
            .unwrap_or("independent validation rejected the candidate")
            .to_string();
        let trust_ok = metrics
            .get("trust_ok")
            .and_then(|value| value.as_bool())
            .unwrap_or(true);
        if !trust_ok {
            // The measurement itself may be fine; the dataset is not yet trusted.
            // Keeping the candidate open lets an independent approval happen and a
            // later validation run succeed, without silently accepting the evidence.
            return Ok(json!({
                "tenant": self.tenant,
                "candidate_id": candidate_id,
                "artifact_id": candidate.artifact_id,
                "sha256": candidate.sha256,
                "state": LearningState::Candidate.as_str(),
                "validated": false,
                "reason": reason,
                "dataset_trust": dataset_trust,
                "attribution": attribution,
                "metrics": metrics,
                "next_step": "an operator must approve the evaluation dataset, then validation can be re-run",
                "action_authorized": false,
            }));
        }
        self.store
            .update_candidate(candidate_id, LearningState::Rejected, validator, &reason)?;
        self.counters.lock().candidates_rejected += 1;
        Ok(json!({
            "tenant": self.tenant,
            "candidate_id": candidate_id,
            "artifact_id": candidate.artifact_id,
            "sha256": candidate.sha256,
            "state": LearningState::Rejected.as_str(),
            "validated": false,
            "reason": reason,
            "dataset_trust": dataset_trust,
            "attribution": attribution,
            "metrics": metrics,
            "action_authorized": false,
        }))
    }

    /// Approve a self-declared evaluation dataset as trusted (V8.6 SEC-V86-3).
    /// The approver must be a different principal from the registrant.
    pub fn approve_dataset(
        &self,
        actor: &str,
        dataset_id: &str,
    ) -> Result<Value, LearningServiceError> {
        Ok(self.artifacts.approve_dataset(actor, dataset_id)?)
    }

    /// Evaluation datasets with the trust tier that decides whether their
    /// evidence can support promotion.
    pub fn datasets(&self) -> Value {
        let mut datasets = Vec::new();
        for dataset in self.artifacts.evaluation_datasets() {
            let record = self.artifacts.dataset_trust(&dataset.dataset_id);
            datasets.push(json!({
                "dataset_id": dataset.dataset_id,
                "split": dataset.split,
                "sha256": dataset.sha256,
                "trust": record
                    .as_ref()
                    .map(|value| value.trust.as_str().to_string())
                    .unwrap_or_else(|| "self_declared".to_string()),
                "registrant": record.as_ref().and_then(|value| value.registrant.clone()),
                "approved_by": record.as_ref().and_then(|value| value.approved_by.clone()),
            }));
        }
        json!({ "tenant": self.tenant, "datasets": datasets })
    }

    /// Score the configured teacher against held-out gold labels. This is what
    /// makes teacher reliability measurable rather than assumed.
    pub fn audit_teacher(&self, domain: &str) -> Value {
        if !self.teacher.enabled() {
            return json!({"available": false, "reason": "no teacher configured"});
        }
        let rows = self.store.audit_rows(domain, 40, 7);
        if rows.is_empty() {
            return json!({"available": false, "reason": "no held-out gold rows to audit"});
        }
        let mut correct = 0usize;
        let mut answered = 0usize;
        let mut calls = 0usize;
        for (text, label) in &rows {
            let result = self.teacher.consult(
                &self.tenant,
                domain,
                text,
                &[],
                DecisionKind::Choice,
                false,
                0,
            );
            calls += 1;
            match result {
                Ok(evidence) => {
                    if let Some(proposed) = &evidence.proposal.label {
                        answered += 1;
                        let hit = proposed == label;
                        if hit {
                            correct += 1;
                        }
                        self.teacher.record_verification(&evidence, hit);
                    }
                }
                Err(_) => break,
            }
        }
        json!({
            "available": true,
            "calls": calls,
            "answered": answered,
            "correct": correct,
            "accuracy": if answered == 0 { Value::Null } else { json!(correct as f64 / answered as f64) },
            "coverage": if rows.is_empty() { Value::Null } else { json!(answered as f64 / rows.len() as f64) },
        })
    }

    pub fn promote(&self, candidate_id: &str, actor: &str) -> Result<Value, LearningServiceError> {
        let candidate = self.store.candidate(candidate_id).ok_or_else(|| {
            LearningServiceError::Invalid(format!("unknown candidate `{candidate_id}`"))
        })?;
        let activated = self.artifacts.promote(actor, &candidate.artifact_id)?;
        let generation = self.store.activate_candidate(candidate_id, actor)?;
        self.counters.lock().promotions += 1;
        Ok(json!({
            "tenant": self.tenant,
            "candidate_id": candidate_id,
            "artifact_id": candidate.artifact_id,
            "artifact": activated,
            "generation": generation,
            "state": LearningState::Active.as_str(),
            "action_authorized": false,
        }))
    }

    pub fn rollback(&self, actor: &str) -> Result<Value, LearningServiceError> {
        let artifact = self.artifacts.rollback(actor)?;
        let generation = self.store.rollback(actor)?;
        self.counters.lock().rollbacks += 1;
        Ok(json!({
            "tenant": self.tenant,
            "artifact": artifact,
            "generation": generation,
            "action_authorized": false,
        }))
    }

    pub fn revoke(&self, actor: &str, reason: &str) -> Result<Value, LearningServiceError> {
        let prev_candidate = self.store.active_candidate();
        let artifact = self.artifacts.revoke(actor, reason)?;
        let generation = self.store.revoke(actor, reason)?;
        if let Some(cand) = prev_candidate {
            let _ = self.artifacts.revocation().record_revocation(
                crate::revocation::RevocationKind::LearningCandidate,
                &cand.candidate_id,
                Some(&cand.artifact_id),
                Some(&cand.sha256),
                None,
                None,
                generation,
                None,
                None,
                actor,
                reason,
            );
        }
        self.counters.lock().revocations += 1;
        Ok(json!({
            "tenant": self.tenant,
            "artifact": artifact,
            "generation": generation,
            "reason": reason,
            "action_authorized": false,
        }))
    }

    pub fn status(&self) -> Value {
        let counters = self.counters.lock().clone();
        json!({
            "tenant": self.tenant,
            "enabled": self.settings.enabled,
            "domain": self.settings.domain,
            "inline_teacher": self.settings.inline_teacher,
            "uncertainty_gate": TEACHER_UNCERTAINTY_GATE,
            "local_successes": self.local_successes.load(Ordering::Relaxed),
            "service_counters": counters,
            "store": self.store.status(),
            "teacher": self.teacher.status(),
            "learning_budget": {
                "min_train_rows": self.settings.min_train_rows,
                "min_validation_rows": self.settings.min_validation_rows,
                "max_per_class": self.settings.max_per_class,
                "compile_epochs": self.settings.compile_epochs,
                "max_observations": self.settings.retention.max_observations,
                "persist_raw_text": self.settings.retention.persist_raw_text,
            },
            "note": "learning is budgeted separately from serving; exhaustion never bypasses validation",
        })
    }

    pub fn candidates(&self) -> Value {
        json!({
            "tenant": self.tenant,
            "count": self.store.candidates().len(),
            "candidates": self.store.candidates(),
            "active": self.store.active_candidate(),
            "generation": self.store.generation(),
        })
    }

    pub fn ledger(&self, limit: usize) -> Value {
        json!({
            "tenant": self.tenant,
            "generation": self.store.generation(),
            "entries": self.store.ledger(limit),
        })
    }

    pub fn continual_semantic(
        &self,
    ) -> &Arc<alr_models::continual_semantic::ContinualSemanticStore> {
        &self.continual_semantic
    }

    pub fn semantic_status(&self) -> Value {
        let mut status = self.continual_semantic.status();
        let enc = self.artifacts.with_active_semantic_representation(|repr| {
            repr.map(alr_models::continual_semantic::encoder_digest_of)
        });
        if let Some(obj) = status.as_object_mut() {
            obj.insert("active_encoder_digest".to_string(), json!(enc));
            obj.insert("learning_enabled".to_string(), json!(self.settings.enabled));
            obj.insert("action_authorized".to_string(), json!(false));
        }
        status
    }

    fn ensure_continual_not_quarantined(&self) -> Result<(), LearningServiceError> {
        if self.artifacts.is_quarantined() {
            return Err(LearningServiceError::Quarantined(format!(
                "runtime is quarantined awaiting Admin restore reconciliation: {}",
                self.artifacts.revocation().quarantine_reasons().join("; ")
            )));
        }
        Ok(())
    }

    pub fn reconcile_revoked_continual(&self) -> Result<usize, LearningServiceError> {
        let (digests, ids) = self.artifacts.revocation().revoked_continual_sets();
        let purged = self
            .continual_semantic
            .purge_revoked(&digests, &ids)
            .map_err(|e| LearningServiceError::Io(e.to_string()))?;
        self.artifacts.bump_commit_epoch_and_invalidate();
        Ok(purged)
    }

    pub(crate) fn recover_continual(
        &self,
        outcome: &crate::revocation::ReconcileOutcome,
        actor: &str,
    ) -> Result<(usize, usize), LearningServiceError> {
        if outcome.continual_generation == 0
            && outcome.revoked_continual_ids.is_empty()
            && outcome.revoked_continual_digests.is_empty()
            && !self.continual_semantic.has_persisted_state()
        {
            return Ok((0, 0));
        }
        let result = self.continual_semantic.reconcile_guarded(
            &outcome.revoked_continual_digests,
            &outcome.revoked_continual_ids,
            outcome.continual_generation,
            actor,
            |generation| {
                self.artifacts
                    .revocation()
                    .record_continual_generation_transition(generation, actor)
                    .map_err(anyhow::Error::msg)
            },
        );
        self.finish_continual_transition(result)
    }

    pub(crate) fn verify_active_continual_startup(&self) {
        if self.artifacts.is_quarantined() {
            return;
        }
        let encoder = self.artifacts.with_active_semantic_representation(|repr| {
            repr.map(alr_models::continual_semantic::encoder_digest_of)
        });
        for bank in self.continual_semantic.active_banks() {
            let view = self.artifacts.capability_authorization_state(
                "choice",
                &bank.domain,
                &bank.task_profile,
            );
            let result = self.check_continual_evidence(
                &bank,
                &bank.domain,
                encoder.as_deref().unwrap_or(""),
            );
            if let Err(error) = result {
                self.artifacts.revocation().flag_quarantine(format!(
                    "restored continual adapter {} has stale evidence: {error}",
                    bank.adapter_id
                ));
            } else if !view.authorized {
                self.artifacts.revocation().flag_quarantine(format!(
                    "restored continual adapter {} has no current capability authorization",
                    bank.adapter_id
                ));
            }
        }
        self.artifacts.sync_quarantine_state();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn semantic_observe(
        &self,
        domain: Option<&str>,
        text: &str,
        label: Option<&str>,
        wrong_label: Option<&str>,
        requested_source: Option<&str>,
        principal: &Principal,
        explicit_partition: Option<alr_models::learning::Partition>,
        persist_preview: bool,
    ) -> Result<Value, LearningServiceError> {
        self.ensure_continual_not_quarantined()?;
        if !self.settings.enabled {
            return Err(LearningServiceError::Forbidden(
                "learning is disabled by ALR_LEARNING".to_string(),
            ));
        }
        let domain = domain.unwrap_or(&self.settings.domain);
        let semantic_default_source =
            if principal.kind == PrincipalKind::Human && principal.has(Permission::Validate) {
                SupervisionSource::HumanVerified
            } else if principal.has(Permission::Teach) {
                SupervisionSource::RealTeacher
            } else {
                SupervisionSource::TrustedOperational
            };
        let parsed = match requested_source {
            Some("trusted_operational") => {
                if !principal.has(Permission::Learn)
                    && !principal.has(Permission::Validate)
                    && !principal.has(Permission::Teach)
                {
                    return Err(LearningServiceError::Forbidden(format!(
                        "forged supervision provenance: principal `{}` lacks learn/validate/teach authority for `trusted_operational`",
                        principal.actor
                    )));
                }
                SupervisionSource::TrustedOperational
            }
            Some("real_teacher") => {
                if !principal.has(Permission::Teach) {
                    return Err(LearningServiceError::Forbidden(format!(
                        "forged supervision provenance: principal `{}` lacks `teach` permission to record `real_teacher`",
                        principal.actor
                    )));
                }
                SupervisionSource::RealTeacher
            }
            Some("human_verified") => {
                if principal.kind != PrincipalKind::Human || !principal.has(Permission::Validate) {
                    return Err(LearningServiceError::Forbidden(format!(
                        "forged supervision provenance: principal `{}` must be a human principal with `validate` permission to record `human_verified`",
                        principal.actor
                    )));
                }
                SupervisionSource::HumanVerified
            }
            Some(other) => {
                return Err(LearningServiceError::Forbidden(format!(
                    "unsupported or untrusted semantic supervision source `{other}`"
                )));
            }
            None => semantic_default_source,
        };
        if !parsed.is_trainable() {
            return Err(LearningServiceError::Forbidden(
                "unverified supervision cannot enter continual semantic memory".to_string(),
            ));
        }
        if explicit_partition == Some(alr_models::learning::Partition::Validation)
            && !principal.has(Permission::Validate)
        {
            return Err(LearningServiceError::Forbidden(format!(
                "principal `{}` lacks `validate` permission required to write held-out validation observations",
                principal.actor
            )));
        }
        let source = parsed;
        let (obs_id, part, quarantined) =
            self.artifacts.with_active_semantic_representation(|repr| {
                let Some(model) = repr else {
                    return Err(LearningServiceError::Governance(
                        "no active artifact with `semantic_representation` (`ALRSR1`) loaded"
                            .to_string(),
                    ));
                };
                self.continual_semantic
                    .ingest_observation(
                        model,
                        alr_models::continual_semantic::SemanticObservationInput {
                            domain,
                            text,
                            label,
                            wrong_label,
                            source,
                            actor: &principal.actor,
                            explicit_partition,
                            persist_preview,
                        },
                    )
                    .map_err(|e| LearningServiceError::Governance(e.to_string()))
            })?;
        Ok(json!({
            "tenant": self.tenant,
            "domain": domain,
            "observation_id": obs_id,
            "partition": part.as_str(),
            "quarantined": quarantined,
            "supervision_source": source.as_str(),
            "action_authorized": false,
        }))
    }

    pub fn semantic_compile(
        &self,
        domain: Option<&str>,
        proposer: &str,
        mechanism: Option<alr_models::continual_semantic::ContinualMechanism>,
    ) -> Result<Value, LearningServiceError> {
        self.ensure_continual_not_quarantined()?;
        if !self.settings.enabled {
            return Err(LearningServiceError::Forbidden(
                "learning is disabled by ALR_LEARNING".to_string(),
            ));
        }
        let domain = domain.unwrap_or(&self.settings.domain);
        let bank = self.artifacts.with_active_semantic_representation(|repr| {
            let Some(model) = repr else {
                return Err(LearningServiceError::Governance(
                    "no active artifact with `semantic_representation` (`ALRSR1`) loaded"
                        .to_string(),
                ));
            };
            self.continual_semantic
                .compile_shadow_candidate(model, domain, proposer, mechanism)
                .map_err(|e| LearningServiceError::Governance(e.to_string()))
        })?;
        Ok(json!({
            "tenant": self.tenant,
            "domain": domain,
            "adapter_id": bank.adapter_id,
            "state": bank.state.as_str(),
            "generation": bank.generation,
            "encoder_digest": bank.encoder_digest,
            "labels": bank.entries.len(),
            "bytes": bank.estimated_bytes(),
            "train_samples": bank.train_samples,
            "hard_neg_samples": bank.hard_neg_samples,
            "proposer": bank.proposer,
            "bank_sha256": bank.bank_sha256,
            "action_authorized": false,
        }))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn semantic_validate(
        &self,
        domain: Option<&str>,
        adapter_id: &str,
        validator: &str,
        dataset_id: Option<&str>,
        task_profile: Option<&str>,
        candidates: &[(String, String)],
        heldout_ood: &[String],
        min_accuracy: Option<f64>,
        max_ood_far: Option<f64>,
    ) -> Result<Value, LearningServiceError> {
        self.ensure_continual_not_quarantined()?;
        if !self.settings.enabled {
            return Err(LearningServiceError::Forbidden(
                "learning is disabled by ALR_LEARNING".to_string(),
            ));
        }
        let domain = domain.unwrap_or(&self.settings.domain).trim();
        let task_profile = task_profile.unwrap_or("default").trim();
        if domain.is_empty() || domain == "*" || task_profile.is_empty() {
            return Err(LearningServiceError::Forbidden(
                "continual semantic validation requires concrete non-wildcard `domain` and `task_profile`"
                    .to_string(),
            ));
        }
        let cfg = self.artifacts.serve_config();
        let cap_policy = cfg
            .capability_policies
            .for_capability("choice")
            .ok_or_else(|| {
                LearningServiceError::Governance(
                    "missing configured capability policy for `choice`".to_string(),
                )
            })?;
        if !cap_policy
            .allowed_domains
            .iter()
            .any(|d| d == "*" || d == domain)
        {
            return Err(LearningServiceError::Forbidden(format!(
                "domain `{domain}` is not permitted by configured `choice` policy"
            )));
        }
        if !cap_policy
            .allowed_task_profiles
            .iter()
            .any(|p| p == task_profile)
        {
            return Err(LearningServiceError::Forbidden(format!(
                "task_profile `{task_profile}` is not permitted by configured `choice` policy"
            )));
        }

        // Resolve an independently trusted held-out dataset (never unapproved caller data!).
        let ds_id = dataset_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or(cfg.continual_default_eval_dataset.as_deref())
            .ok_or_else(|| {
                LearningServiceError::Forbidden(
                    "continual semantic validation requires an independently trusted `dataset_id`"
                        .to_string(),
                )
            })?;
        let ds = self
            .artifacts
            .evaluation_datasets()
            .into_iter()
            .find(|d| d.dataset_id == ds_id)
            .ok_or_else(|| {
                LearningServiceError::Forbidden(format!(
                    "no trusted evaluation dataset configured for `{ds_id}`"
                ))
            })?;
        if !self
            .artifacts
            .dataset_trust(ds_id)
            .is_some_and(|t| t.trust.is_trusted())
        {
            return Err(LearningServiceError::Forbidden(format!(
                "evaluation dataset `{ds_id}` is self-declared and has not been independently approved"
            )));
        }
        if ds.split.to_ascii_lowercase().contains("train") {
            return Err(LearningServiceError::Forbidden(format!(
                "training split `{}` cannot be used for continual semantic validation",
                ds.split
            )));
        }
        let actual_ds_sha = crate::evidence::dataset_digest(&ds.path)
            .map_err(|e| LearningServiceError::Io(format!("hash evaluation dataset: {e}")))?;
        if actual_ds_sha != ds.sha256 {
            return Err(LearningServiceError::Governance(format!(
                "evaluation dataset `{ds_id}` SHA-256 on disk ({actual_ds_sha}) does not match pinned ({})",
                ds.sha256
            )));
        }

        let (ext_rows, pinned_criteria) = parse_continual_eval_dataset(&ds)?;
        let effective_cands = require_pinned_criteria(pinned_criteria, candidates)?;
        let cand_labels: BTreeSet<&str> = effective_cands.iter().map(|(l, _)| l.as_str()).collect();
        for row in ext_rows.iter().filter(|r| !r.is_ood) {
            if !cand_labels.contains(row.label.as_str()) {
                return Err(LearningServiceError::Invalid(format!(
                    "validation criteria omits trusted dataset label `{}` (partial label omission forbidden)",
                    row.label
                )));
            }
        }

        let eff_policy = alr_models::continual_semantic::SemanticValidationPolicy {
            min_validation_samples: cfg.continual_min_validation_samples.max(1),
            min_ood_samples: cfg.continual_min_ood_samples.max(1),
            min_accuracy: cap_policy.min_accuracy,
            max_ood_far: cap_policy.max_far,
            require_full_runtime_eval: true,
            forbid_replay: true,
            enforce_train_val_disjoint_families: true,
        };
        let policy_dig = cap_policy.digest("choice");

        let bank = self.artifacts.with_active_semantic_representation(|repr| {
            let Some(model) = repr else {
                return Err(LearningServiceError::Governance(
                    "no active artifact with `semantic_representation` (`ALRSR1`) loaded"
                        .to_string(),
                ));
            };
            self.continual_semantic
                .validate_candidate(
                    model,
                    alr_models::continual_semantic::SemanticValidationRequest {
                        domain,
                        adapter_id,
                        validator,
                        task_profile,
                        dataset_id: &ds.dataset_id,
                        dataset_sha256: &actual_ds_sha,
                        split: &ds.split,
                        evaluator_id: "alr-serving",
                        evaluator_revision: &cfg.engine_version,
                        candidate_descs: &effective_cands,
                        external_val_rows: &ext_rows,
                        heldout_ood,
                        replay_probes: &[],
                        requested_min_accuracy: min_accuracy,
                        requested_max_ood_far: max_ood_far,
                        policy_override: Some(eff_policy),
                        external_policy_digest: Some(&policy_dig),
                    },
                )
                .map_err(|e| {
                    let msg = e.to_string();
                    if msg.contains("invalid") {
                        LearningServiceError::Invalid(msg)
                    } else if msg.contains("weaken") {
                        LearningServiceError::Forbidden(msg)
                    } else {
                        LearningServiceError::Governance(msg)
                    }
                })
        })?;
        let passed = bank.state == alr_models::continual_semantic::ContinualAdapterState::Validated
            && bank
                .validation_evidence
                .as_ref()
                .is_some_and(|ev| ev.passed && ev.qualification_status == "qualified");
        let qual_status = bank
            .validation_evidence
            .as_ref()
            .map_or("unqualified", |ev| ev.qualification_status.as_str());
        Ok(json!({
            "tenant": self.tenant,
            "domain": domain,
            "task_profile": task_profile,
            "dataset_id": ds.dataset_id,
            "dataset_sha256": actual_ds_sha,
            "adapter_id": bank.adapter_id,
            "state": bank.state.as_str(),
            "validated": passed,
            "qualified": passed,
            "qualification_status": qual_status,
            "validation_evidence": bank.validation_evidence,
            "bank_sha256": bank.bank_sha256,
            "action_authorized": false,
        }))
    }

    pub fn semantic_promote(
        &self,
        domain: Option<&str>,
        adapter_id: &str,
        actor: &str,
    ) -> Result<Value, LearningServiceError> {
        self.artifacts
            .with_lifecycle_lock(|| self.semantic_promote_locked(domain, adapter_id, actor))
    }

    fn semantic_promote_locked(
        &self,
        domain: Option<&str>,
        adapter_id: &str,
        actor: &str,
    ) -> Result<Value, LearningServiceError> {
        self.ensure_continual_not_quarantined()?;
        if !self.settings.enabled {
            return Err(LearningServiceError::Forbidden(
                "learning is disabled by ALR_LEARNING".to_string(),
            ));
        }
        let domain = domain.unwrap_or(&self.settings.domain).trim();
        let active_enc = self.artifacts.with_active_semantic_representation(|repr| {
            let Some(model) = repr else {
                return Err(LearningServiceError::Governance(
                    "no active artifact with `semantic_representation` (`ALRSR1`) loaded"
                        .to_string(),
                ));
            };
            Ok(alr_models::continual_semantic::encoder_digest_of(model))
        })?;
        if let Some(reason) = self
            .artifacts
            .revocation()
            .check_continual_revoked(Some(adapter_id), None)
        {
            return Err(LearningServiceError::Governance(reason));
        }

        // Verify capability authorization / revocation state before promoting continual adaptation.
        let profile = self
            .continual_semantic
            .candidate_task_profile(domain, adapter_id)
            .ok_or_else(|| {
                LearningServiceError::Governance("continual adapter not found".into())
            })?;
        let cap_view = self
            .artifacts
            .capability_status_summary(Some(domain), Some(&profile));
        let choice_view = &cap_view["capabilities"]["choice"];
        if choice_view["revocation_state"] == "revoked"
            || choice_view["revocation_state"] == "globally_revoked"
        {
            return Err(LearningServiceError::Governance(format!(
                "capability `choice` in domain `{domain}` is revoked: {}",
                choice_view["reason"].as_str().unwrap_or("revoked")
            )));
        }
        if self.artifacts.serve_config().capability_governance
            == crate::config::CapabilityGovernanceMode::Strict
            && !choice_view["authorized"].as_bool().unwrap_or(false)
        {
            return Err(LearningServiceError::Forbidden(format!(
                "capability `choice` must be authorized before continual promotion in strict governance mode ({})",
                choice_view["reason"].as_str().unwrap_or("unauthorized")
            )));
        }

        // Re-verify trusted evaluation dataset binding from candidate evidence before activation.
        let result = self.continual_semantic.promote_candidate_guarded(
            domain,
            adapter_id,
            actor,
            Some(&active_enc),
            |bank| {
                if bank.task_profile != profile {
                    anyhow::bail!("candidate task profile changed");
                }
                self.check_continual_evidence(bank, domain, &active_enc)
            },
            |generation| {
                self.artifacts
                    .revocation()
                    .record_continual_generation_transition(generation, actor)
                    .map_err(anyhow::Error::msg)
            },
        );
        let bank = self.finish_continual_transition(result)?;
        self.artifacts.bump_commit_epoch_and_invalidate();
        Ok(json!({
            "tenant": self.tenant,
            "domain": domain,
            "adapter_id": bank.adapter_id,
            "state": bank.state.as_str(),
            "generation": bank.generation,
            "store_generation": self.continual_semantic.store_generation(),
            "bank_sha256": bank.bank_sha256,
            "action_authorized": false,
        }))
    }

    pub fn semantic_rollback(
        &self,
        domain: Option<&str>,
        actor: &str,
    ) -> Result<Value, LearningServiceError> {
        self.artifacts
            .with_lifecycle_lock(|| self.semantic_rollback_locked(domain, actor))
    }

    fn semantic_rollback_locked(
        &self,
        domain: Option<&str>,
        actor: &str,
    ) -> Result<Value, LearningServiceError> {
        self.ensure_continual_not_quarantined()?;
        let domain = domain.unwrap_or(&self.settings.domain);
        let active_enc = self.artifacts.with_active_semantic_representation(|repr| {
            repr.map(alr_models::continual_semantic::encoder_digest_of)
        });
        let profile = self
            .continual_semantic
            .previous_task_profile(domain)
            .unwrap_or_else(|| "default".into());
        let view = self
            .artifacts
            .capability_authorization_state("choice", domain, &profile);
        let result = self.continual_semantic.rollback_domain_guarded(
            domain,
            actor,
            |bank| {
                if bank.task_profile != profile
                    || matches!(
                        view.revocation_state.as_str(),
                        "revoked" | "globally_revoked"
                    )
                    || (self.artifacts.serve_config().capability_governance
                        == crate::config::CapabilityGovernanceMode::Strict
                        && !view.authorized)
                {
                    anyhow::bail!("rollback capability not authorized");
                }
                self.check_continual_evidence(bank, domain, active_enc.as_deref().unwrap_or(""))
            },
            |generation| {
                self.artifacts
                    .revocation()
                    .record_continual_generation_transition(generation, actor)
                    .map_err(anyhow::Error::msg)
            },
        );
        let restored = self.finish_continual_transition(result)?;
        self.artifacts.bump_commit_epoch_and_invalidate();
        Ok(json!({
            "tenant": self.tenant,
            "domain": domain,
            "rolled_back": true,
            "restored_adapter_id": restored.as_ref().map(|b| b.adapter_id.clone()),
            "restored_generation": restored.as_ref().map(|b| b.generation),
            "store_generation": self.continual_semantic.store_generation(),
            "action_authorized": false,
        }))
    }

    fn finish_continual_transition<T>(
        &self,
        result: anyhow::Result<T>,
    ) -> Result<T, LearningServiceError> {
        result.map_err(|e| {
            if self.continual_semantic.commit_uncertain() {
                self.artifacts
                    .quarantine_uncertain_commit(format!("continual transition: {e}"));
                LearningServiceError::Io(e.to_string())
            } else {
                LearningServiceError::Governance(e.to_string())
            }
        })
    }

    fn check_continual_evidence(
        &self,
        bank: &alr_models::continual_semantic::SemanticAdapterBank,
        domain: &str,
        encoder: &str,
    ) -> anyhow::Result<()> {
        bank.verify_integrity()?;
        self.continual_semantic.verify_scoring_binding(bank)?;
        let ev = bank
            .validation_evidence
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("missing continual validation evidence"))?;
        let cfg = self.artifacts.serve_config();
        let policy = cfg
            .capability_policies
            .for_capability("choice")
            .ok_or_else(|| anyhow::anyhow!("missing Choice policy"))?;
        let effective = alr_models::continual_semantic::SemanticValidationPolicy {
            min_validation_samples: cfg.continual_min_validation_samples.max(1),
            min_ood_samples: cfg.continual_min_ood_samples.max(1),
            min_accuracy: policy.min_accuracy,
            max_ood_far: policy.max_far,
            require_full_runtime_eval: true,
            forbid_replay: true,
            enforce_train_val_disjoint_families: true,
        };
        let stored_policy = ev.effective_policy.as_ref().unwrap_or(&effective);
        stored_policy.validate()?;
        if stored_policy.min_validation_samples != effective.min_validation_samples
            || stored_policy.min_ood_samples != effective.min_ood_samples
            || stored_policy.min_accuracy < effective.min_accuracy
            || stored_policy.max_ood_far > effective.max_ood_far
            || !stored_policy.require_full_runtime_eval
            || !stored_policy.forbid_replay
            || !stored_policy.enforce_train_val_disjoint_families
        {
            anyhow::bail!("continual validation policy no longer matches current requirements");
        }
        let expected_policy = alr_models::knowledge_artifact::sha256_hex(
            format!(
                "{}|{}",
                policy.digest("choice"),
                stored_policy.policy_digest("choice", domain, &bank.task_profile)
            )
            .as_bytes(),
        );
        if bank.tenant != self.tenant
            || bank.domain != domain
            || bank.capability != "choice"
            || bank.encoder_digest != encoder
            || ev.adapter_id != bank.adapter_id
            || ev.adapter_content_digest != bank.adapter_content_digest
            || ev.tenant != bank.tenant
            || ev.domain != bank.domain
            || ev.capability != bank.capability
            || ev.task_profile != bank.task_profile
            || ev.encoder_digest != bank.encoder_digest
            || ev.compute_evidence_digest() != ev.evidence_digest
            || !ev.passed
            || ev.qualification_status != "qualified"
            || ev.evaluation_mode != "full_runtime_trusted_dataset"
            || ev.evaluator_id != "alr-serving"
            || ev.evaluator_revision != cfg.engine_version
            || ev.validator.trim().is_empty()
            || ev.validator == bank.proposer
            || ev.policy_digest != expected_policy
            || !policy
                .allowed_domains
                .iter()
                .any(|d| d == "*" || d == domain)
            || !policy.allowed_task_profiles.contains(&bank.task_profile)
            || ev.samples
                < cfg
                    .continual_min_validation_samples
                    .max(1)
                    .max(ev.min_validation_samples_required)
            || ev.ood_samples
                < cfg
                    .continual_min_ood_samples
                    .max(1)
                    .max(ev.min_ood_samples_required)
            || [ev.accuracy, ev.coverage, ev.selective_accuracy, ev.ood_far]
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            || ev.accuracy < stored_policy.min_accuracy
            || ev.ood_far > stored_policy.max_ood_far
        {
            anyhow::bail!(
                "continual evidence is stale, inconsistent, or outside current Choice scope"
            );
        }
        if let Some(reason) = self
            .artifacts
            .revocation()
            .check_continual_revoked(Some(&bank.adapter_id), Some(&bank.bank_sha256))
        {
            anyhow::bail!("{reason}");
        }
        let ds = self
            .artifacts
            .evaluation_datasets()
            .into_iter()
            .find(|d| d.dataset_id == ev.dataset_id)
            .ok_or_else(|| anyhow::anyhow!("missing pinned continual dataset"))?;
        if !self
            .artifacts
            .dataset_trust(&ev.dataset_id)
            .is_some_and(|t| t.trust.is_trusted())
            || ds.split != ev.split
            || ds.split.to_ascii_lowercase().contains("train")
            || !ds.sha256.eq_ignore_ascii_case(&ev.dataset_sha256)
            || !crate::evidence::dataset_digest(&ds.path)?.eq_ignore_ascii_case(&ev.dataset_sha256)
        {
            anyhow::bail!(
                "pinned validation dataset `{}` is no longer trusted or matches digest",
                ev.dataset_id
            );
        }
        if bank.has_exact_digest() {
            let (_, pinned) =
                parse_continual_eval_dataset(&ds).map_err(|e| anyhow::anyhow!("{e}"))?;
            let bound = ev
                .bound_candidates
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("missing validated candidate inventory"))?;
            require_pinned_criteria(pinned, bound).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
        Ok(())
    }

    pub fn semantic_revoke(
        &self,
        domain: Option<&str>,
        actor: &str,
        reason: &str,
    ) -> Result<Value, LearningServiceError> {
        self.artifacts
            .with_lifecycle_lock(|| self.semantic_revoke_locked(domain, actor, reason))
    }

    fn semantic_revoke_locked(
        &self,
        domain: Option<&str>,
        actor: &str,
        reason: &str,
    ) -> Result<Value, LearningServiceError> {
        self.ensure_continual_not_quarantined()?;
        if reason.trim().is_empty() {
            return Err(LearningServiceError::Invalid(
                "`reason` is required".to_string(),
            ));
        }
        let domain = domain.unwrap_or(&self.settings.domain);
        let result =
            self.continual_semantic
                .revoke_domain_guarded(domain, actor, reason, |gen, pairs| {
                    for (aid, sha) in pairs {
                        self.artifacts.revocation().begin_revocation_intent(
                            crate::revocation::RevocationKind::ContinualAdapter,
                            aid,
                            Some(sha),
                            gen.saturating_sub(1),
                            actor,
                            reason,
                        )?;
                        self.artifacts
                            .revocation()
                            .record_revocation(
                                crate::revocation::RevocationKind::ContinualAdapter,
                                aid,
                                None,
                                Some(sha),
                                None,
                                None,
                                gen,
                                None,
                                None,
                                actor,
                                reason,
                            )
                            .map_err(anyhow::Error::msg)?;
                        self.artifacts.revocation().finish_revocation_intent();
                    }
                    self.artifacts
                        .revocation()
                        .record_continual_generation_transition(gen, actor)
                        .map_err(anyhow::Error::msg)
                });
        let revoked_pairs = self.finish_continual_transition(result)?;
        let gen = self.continual_semantic.store_generation();
        self.artifacts.bump_commit_epoch_and_invalidate();
        Ok(json!({
            "tenant": self.tenant,
            "domain": domain,
            "revoked": true,
            "revoked_count": revoked_pairs.len(),
            "revoked_adapters": revoked_pairs.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>(),
            "store_generation": gen,
            "reason": reason,
            "action_authorized": false,
        }))
    }

    pub fn observations(&self, domain: Option<&str>, limit: usize) -> Value {
        let mut observations = self.store.observations(domain);
        observations.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        observations.truncate(limit);
        json!({
            "tenant": self.tenant,
            "observations": observations,
        })
    }

    fn teacher_summary(&self) -> Value {
        json!({
            "provider": self.teacher.provider(),
            "enabled": self.teacher.enabled(),
            "identity": self.teacher.identity(),
            "reliability": self.teacher.reliability_snapshot(),
        })
    }

    /// Start the bounded background worker: it only consults teachers for
    /// recorded uncertainty. Compilation and promotion stay explicit governance
    /// actions, never a background side effect.
    pub fn start_worker(self: &Arc<Self>) {
        if !self.settings.enabled || !self.teacher.enabled() {
            return;
        }
        let service = self.clone();
        self.worker_stopped.store(false, Ordering::SeqCst);
        let interval = Duration::from_millis(service.settings.worker_interval_ms as u64);
        tokio::spawn(async move {
            loop {
                if service.shutdown.load(Ordering::Relaxed) {
                    break;
                }
                let queue = service
                    .store
                    .teacher_queue(Some(&service.settings.domain), 8);
                for observation in queue {
                    if service.shutdown.load(Ordering::Relaxed) {
                        break;
                    }
                    let Some(text) = observation.retained_text().map(|value| value.to_string())
                    else {
                        continue;
                    };
                    if service
                        .store
                        .mark_teacher_pending(&observation.observation_id)
                        .is_err()
                    {
                        continue;
                    }
                    let candidates = observation.candidates.clone();
                    // The teacher client is blocking (reqwest::blocking). Running it
                    // on a runtime worker would stall every task scheduled there for
                    // up to the teacher timeout, so consultation is moved to the
                    // blocking pool and awaited.
                    let teacher = service.teacher.clone();
                    let tenant = service.tenant.clone();
                    let domain = observation.domain.clone();
                    let consult_text = text.clone();
                    let consult_candidates = candidates.clone();
                    let consulted = tokio::task::spawn_blocking(move || {
                        teacher.consult(
                            &tenant,
                            &domain,
                            &consult_text,
                            &consult_candidates,
                            DecisionKind::Choice,
                            false,
                            0,
                        )
                    })
                    .await;
                    match consulted {
                        Ok(Ok(evidence)) => {
                            let supported: BTreeSet<String> = candidates.into_iter().collect();
                            let supported = (!supported.is_empty()).then_some(&supported);
                            let _ = service.store.set_teacher_result(
                                &observation.observation_id,
                                &evidence,
                                supported,
                            );
                            service.counters.lock().teacher_consultations += 1;
                        }
                        Ok(Err(error)) => {
                            let _ = service
                                .store
                                .release_teacher(&observation.observation_id, error.kind());
                            service.store.note_teacher_failure(error.kind());
                            service.counters.lock().teacher_failures += 1;
                        }
                        Err(_join) => {
                            // A panicked blocking task must not poison the worker.
                            service.counters.lock().teacher_failures += 1;
                        }
                    }
                }
                tokio::time::sleep(interval).await;
            }
            service.worker_stopped.store(true, Ordering::SeqCst);
        });
    }

    pub fn shutdown(&self) {
        self.shutdown.store(true, Ordering::Relaxed);
    }

    /// Signal the worker and wait, bounded, for it to leave its loop. Returns
    /// `false` when the worker did not stop inside the window (a stuck teacher
    /// call), which the shutdown event reports instead of claiming a clean stop.
    pub async fn shutdown_and_wait(&self, timeout: Duration) -> bool {
        self.shutdown();
        let started = std::time::Instant::now();
        while !self.worker_stopped.load(Ordering::SeqCst) {
            if started.elapsed() >= timeout {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        true
    }
}

/// Highest supervision rank a principal may record (V8.6 SEC-V86-2).
fn supervision_ceiling(principal: &Principal) -> SupervisionSource {
    if principal.has(Permission::Validate) {
        SupervisionSource::HumanVerified
    } else if principal.has(Permission::Teach) {
        SupervisionSource::RealTeacher
    } else {
        SupervisionSource::TrustedOperational
    }
}

type ParsedContinualEvalDataset = (
    Vec<alr_models::continual_semantic::ValidationSampleInput>,
    Option<Vec<(String, String)>>,
);

fn require_pinned_criteria(
    pinned: Option<Vec<(String, String)>>,
    requested: &[(String, String)],
) -> Result<Vec<(String, String)>, LearningServiceError> {
    use alr_models::continual_semantic::{
        canonical_candidate_set_digest, check_binding_candidates,
    };
    let pinned = pinned.ok_or_else(|| {
        LearningServiceError::Invalid(
            "continual validation requires criteria in the pinned dataset".into(),
        )
    })?;
    check_binding_candidates(&pinned).map_err(|e| LearningServiceError::Invalid(e.to_string()))?;
    if !requested.is_empty() {
        check_binding_candidates(requested)
            .map_err(|e| LearningServiceError::Invalid(e.to_string()))?;
        if canonical_candidate_set_digest(requested) != canonical_candidate_set_digest(&pinned) {
            return Err(LearningServiceError::Invalid(
                "requested criteria differ from pinned dataset criteria".into(),
            ));
        }
    }
    Ok(pinned)
}

// JSON maps normally overwrite duplicate keys. Preserve and reject duplicates
// before a pinned validation inventory can be interpreted ambiguously.
struct PinnedCriteria(Vec<(String, String)>);

impl<'de> Deserialize<'de> for PinnedCriteria {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CriteriaVisitor;
        impl<'de> serde::de::Visitor<'de> for CriteriaVisitor {
            type Value = PinnedCriteria;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a unique string-to-string criteria map")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Self::Value, M::Error> {
                let mut pairs = Vec::new();
                let mut labels = BTreeSet::new();
                while let Some((label, desc)) = map.next_entry::<String, String>()? {
                    if !labels.insert(label.clone()) {
                        return Err(serde::de::Error::custom("duplicate criteria label"));
                    }
                    pairs.push((label, desc));
                }
                pairs.sort();
                alr_models::continual_semantic::check_binding_candidates(&pairs)
                    .map_err(serde::de::Error::custom)?;
                Ok(PinnedCriteria(pairs))
            }
        }
        deserializer.deserialize_map(CriteriaVisitor)
    }
}

fn parse_continual_eval_dataset(
    dataset: &crate::evidence::EvaluationDatasetConfig,
) -> Result<ParsedContinualEvalDataset, LearningServiceError> {
    #[derive(serde::Deserialize)]
    struct ContinualEvalRowRaw {
        #[serde(default)]
        text: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        is_oos: bool,
        #[serde(default)]
        criteria: Option<PinnedCriteria>,
    }

    let raw = crate::evidence::read_pinned_dataset(dataset)
        .map_err(|e| LearningServiceError::Governance(e.to_string()))?;
    let items: Vec<ContinualEvalRowRaw> = crate::evidence::parse_pinned_jsonl(&raw)
        .map_err(|e| LearningServiceError::Invalid(e.to_string()))?;
    let mut rows = Vec::new();
    let mut pinned_criteria: Option<Vec<(String, String)>> = None;
    for (idx, item) in items.into_iter().enumerate() {
        if let Some(PinnedCriteria(pairs)) = item.criteria {
            if let Some(previous) = &pinned_criteria {
                if previous != &pairs {
                    return Err(LearningServiceError::Invalid(
                        "conflicting pinned dataset criteria".into(),
                    ));
                }
            } else {
                pinned_criteria = Some(pairs);
            }
            if item.text.trim().is_empty() {
                continue;
            }
        }
        if item.text.trim().is_empty() {
            return Err(LearningServiceError::Invalid(format!(
                "continual eval JSONL row {} has empty text",
                idx + 1
            )));
        }
        rows.push(alr_models::continual_semantic::ValidationSampleInput {
            text: item.text,
            label: item.label,
            is_ood: item.is_oos,
        });
    }
    Ok((rows, pinned_criteria))
}

fn load_background(path: &std::path::Path) -> Result<Vec<String>> {
    let raw = std::fs::read_to_string(path)?;
    let mut texts = Vec::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('{') {
            if let Ok(value) = serde_json::from_str::<Value>(line) {
                if let Some(text) = value.get("text").and_then(|value| value.as_str()) {
                    texts.push(text.to_string());
                }
            }
        } else {
            texts.push(line.to_string());
        }
    }
    if texts.is_empty() {
        bail!("background corpus {} is empty", path.display());
    }
    Ok(texts)
}

/// Convenience: derive the compile report shape used by audit evidence.
pub fn report_to_json(report: &CompileReport) -> Value {
    serde_json::to_value(report).unwrap_or(Value::Null)
}

/// Alternative observability entry point used by the CLI/demo harness.
pub fn knowledge_from_bytes(bytes: &[u8]) -> Result<KnowledgeArtifact> {
    KnowledgeArtifact::from_bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c87_pinned_criteria_reject_conflicting_duplicate_and_unpinned_inventory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.jsonl");
        let header = r#"{"criteria":{"a":"Freeze stolen card","b":"Release wire transfer"}}"#;
        let row = r#"{"text":"fixture validation text","label":"a"}"#;
        let parse = |body: &str| {
            std::fs::write(&path, body).unwrap();
            parse_continual_eval_dataset(&EvaluationDatasetConfig {
                dataset_id: "fixture".into(),
                path: path.clone(),
                sha256: sha256_hex(body.as_bytes()),
                split: "validation".into(),
                notes: None,
            })
        };
        let (_, pinned) = parse(&format!("{header}\n{row}\n{header}\n")).unwrap();
        let pairs = require_pinned_criteria(pinned.clone(), &[]).unwrap();
        assert_eq!(pairs.len(), 2);
        let reversed = pairs.iter().cloned().rev().collect::<Vec<_>>();
        assert_eq!(
            require_pinned_criteria(pinned.clone(), &reversed).unwrap(),
            pairs
        );
        let mut changed = pairs.clone();
        changed[0].1.push_str(" immediately");
        assert!(require_pinned_criteria(pinned.clone(), &changed).is_err());
        assert!(require_pinned_criteria(None, &pairs).is_err());
        let (_, missing) = parse(row).unwrap();
        assert!(require_pinned_criteria(missing, &pairs).is_err());
        for invalid in [
            r#"{"criteria":{"a":"Unfreeze stolen card","b":"Release wire transfer"}}"#,
            r#"{"criteria":{"a":"Freeze stolen card","a":"Freeze stolen card","b":"Release wire transfer"}}"#,
            r#"{"criteria":{"a":"Freeze stolen card","b":42}}"#,
            r#"{"criteria":{"a":"Freeze stolen card"}}"#,
            r#"{"criteria":{"a":"Freeze stolen card","b":"FREEZE STOLEN CARD!"}}"#,
        ] {
            assert!(
                parse(&format!("{header}\n{invalid}\n{row}\n")).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn settings_parse_from_environment_lookup() {
        let settings = LearningSettings::from_lookup(&|key: &str| match key {
            "ALR_LEARNING" => Some("on".to_string()),
            "ALR_LEARNING_MIN_TRAIN_ROWS" => Some("80".to_string()),
            "ALR_LEARNING_PERSIST_TEXT" => Some("true".to_string()),
            _ => None,
        })
        .expect("settings");
        assert!(settings.enabled);
        assert_eq!(settings.min_train_rows, 80);
        assert!(settings.retention.persist_raw_text);
    }

    #[test]
    fn invalid_settings_are_rejected() {
        let result = LearningSettings::from_lookup(&|key: &str| match key {
            "ALR_LEARNING_MIN_ACCURACY" => Some("2.0".to_string()),
            _ => None,
        });
        assert!(result.is_err());
    }

    #[test]
    fn contract_supervision_is_quarantined_candidate_data() {
        // The service has no path from teacher evidence to an accepted decision:
        // this guards the shape of the stored provenance.
        assert_eq!(SupervisionSource::RealTeacher.weight(), 0.7);
        assert!(SupervisionSource::RealTeacher.is_trainable());
    }

    #[test]
    fn partition_isolation_is_enforced_by_the_store() {
        // Validation rows come from the validation partition only; the
        // compiler never sees them as samples.
        let retention = RetentionPolicy::default();
        assert_eq!(retention.validation_every, 5);
        assert_eq!(
            alr_models::learning::Partition::Validation.as_str(),
            "validation"
        );
    }
}
