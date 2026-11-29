//! Governed knowledge lifecycle for the headless runtime.
//!
//! The lifecycle is the existing one, not a parallel implementation:
//!
//! ```text
//! propose  -> CompiledSkillStore::compile_and_save  (Validated, SHA-256 stamped)
//! validate -> reload the artifact, re-verify SHA-256, re-score held-out checks
//! promote  -> evaluate_shadow_promotion + ConcurrentSkillRegistry::promote_shadow_checked
//! publish  -> incremental index segment (generation++), decision cache epoch bumped
//! rollback -> ConcurrentSkillRegistry::rollback_atomic + cache invalidation
//! revoke   -> ConcurrentSkillRegistry::revoke_atomic + revocation recorded in cache
//! ```
//!
//! Governance invariants enforced here:
//! * a proposal is only ever compiled to `Validated`, never active;
//! * promotion requires a different actor than the proposer (checked by
//!   `evaluate_shadow_promotion`, and again here for a clear error);
//! * promotion requires recorded held-out checks — evidence is measured, never
//!   invented;
//! * the decision cache epoch is bumped on every publication so stale decisions
//!   cannot outlive a revocation.

use crate::config::ServeConfig;
use crate::decision::DecisionRuntime;
use alr_models::compiled_store::{score_compiled_skill, CompiledSkillStore, MultiSkillDecision};
use alr_models::continuous_learning::{
    ApproverRole, ConcurrentSkillRegistry, GovernanceActor, PromotionCriteria, PromotionOutcome,
    ShadowComparisonEvidence,
};
use alr_models::knowledge::{
    validate_proposal_security, KnowledgeCompiler, KnowledgeProposal,
    DEFAULT_ALLOWLISTED_CAPABILITIES,
};
use alr_models::{CompiledSkill, RiskClass};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// Default domain used when a request does not name one.
pub const DEFAULT_DOMAIN: &str = "general";

#[derive(Debug, thiserror::Error)]
pub enum KnowledgeError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("governance violation: {0}")]
    Governance(String),
    #[error("knowledge budget exceeded: {0}")]
    BudgetExceeded(String),
    #[error("runtime is quarantined awaiting restore reconciliation: {0}")]
    Quarantined(String),
    #[error("{0}")]
    Internal(String),
}

impl From<anyhow::Error> for KnowledgeError {
    fn from(value: anyhow::Error) -> Self {
        Self::Internal(value.to_string())
    }
}

impl KnowledgeError {
    pub fn status(&self) -> axum::http::StatusCode {
        use axum::http::StatusCode;
        match self {
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::Invalid(_) => StatusCode::BAD_REQUEST,
            Self::Governance(_) => StatusCode::FORBIDDEN,
            Self::BudgetExceeded(_) => StatusCode::INSUFFICIENT_STORAGE,
            Self::Quarantined(_) => StatusCode::LOCKED,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

/// One persisted proposal record. The held-out checks are stored so that a
/// later, independent validation can re-measure the artifact even after a
/// restart — without them, "validation" would be a no-op.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProposalRecord {
    pub skill_id: String,
    pub version: u32,
    pub domain: String,
    pub intent: String,
    pub proposer: String,
    pub positive_checks: Vec<String>,
    pub negative_checks: Vec<String>,
    pub risk_policy: String,
    pub created_at: String,
}

/// Result of measuring one artifact against one set of held-out checks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckMetrics {
    pub positives_seen: usize,
    pub positives_passed: usize,
    pub negatives_seen: usize,
    pub negatives_passed: usize,
    pub accuracy: f64,
    pub false_accept_rate: f64,
    /// Reliability error of the raw artifact score. Reported for diagnostics; it
    /// is *not* a calibrated probability and is not used as if it were one.
    pub ece_raw_score: f64,
    /// Reliability error after a verified calibration artifact was applied.
    /// `None` when no calibrator is loaded, so the ECE gate is not evaluated on
    /// an invented number.
    pub ece_calibrated: Option<f64>,
    pub p50_us: f64,
    pub bytes: usize,
}

impl CheckMetrics {
    fn empty(bytes: usize) -> Self {
        Self {
            positives_seen: 0,
            positives_passed: 0,
            negatives_seen: 0,
            negatives_passed: 0,
            accuracy: 0.0,
            false_accept_rate: 0.0,
            ece_raw_score: 0.0,
            ece_calibrated: None,
            p50_us: 0.0,
            bytes,
        }
    }
}

pub struct KnowledgeService {
    root: PathBuf,
    tenant: String,
    store: CompiledSkillStore,
    registries: Mutex<HashMap<String, Arc<ConcurrentSkillRegistry>>>,
    records: Mutex<Vec<ProposalRecord>>,
    runtime: Arc<DecisionRuntime>,
    revocation: Mutex<Option<Arc<crate::revocation::RevocationGuard>>>,
    max_bytes: usize,
    min_accuracy: f32,
}

impl KnowledgeService {
    pub fn open(
        config: &ServeConfig,
        runtime: Arc<DecisionRuntime>,
    ) -> Result<Self, KnowledgeError> {
        let root = config.data_dir.clone();
        std::fs::create_dir_all(root.join("tenants").join(&config.tenant))
            .map_err(|e| KnowledgeError::Internal(format!("data dir {}: {e}", root.display())))?;
        let store = CompiledSkillStore::new(root.clone());
        let service = Self {
            records: Mutex::new(Vec::new()),
            root,
            tenant: config.tenant.clone(),
            store,
            registries: Mutex::new(HashMap::new()),
            runtime,
            revocation: Mutex::new(None),
            max_bytes: config.knowledge_max_bytes,
            min_accuracy: config.min_promotion_accuracy,
        };
        *service.records.lock() = service.load_records()?;
        Ok(service)
    }

    /// Attach the shared revocation authority guard and verify no restored active
    /// skill was previously revoked.
    pub fn attach_revocation(&self, rev: Arc<crate::revocation::RevocationGuard>) {
        let domains = self.known_domains();
        for domain in domains {
            if let Ok(active_skills) = self.store.list_active_skills(&self.tenant, Some(&domain)) {
                for skill in active_skills {
                    if rev.check_skill_revoked(&skill.skill_id) {
                        rev.flag_quarantine(format!(
                            "restored active skill `{}` in domain `{domain}` was previously revoked",
                            skill.skill_id
                        ));
                    }
                }
            }
        }
        *self.revocation.lock() = Some(rev);
    }

    pub fn reconcile_revoked_skills(&self) -> Result<usize, KnowledgeError> {
        let Some(rev) = self.revocation.lock().clone() else {
            return Ok(0);
        };
        let mut purged = 0usize;
        for domain in self.known_domains() {
            if let Ok(active_skills) = self.store.list_active_skills(&self.tenant, Some(&domain)) {
                for skill in active_skills {
                    if rev.check_skill_revoked(&skill.skill_id) {
                        let registry = self.registry(&domain)?;
                        let _ = registry
                            .revoke_atomic(&skill.skill_id, "reconciled restored skill revocation");
                        self.runtime.record_revocation(&skill.skill_id);
                        purged += 1;
                    }
                }
            }
        }
        Ok(purged)
    }

    fn known_domains(&self) -> Vec<String> {
        let mut domains: Vec<String> = self
            .records
            .lock()
            .iter()
            .map(|r| r.domain.clone())
            .collect();
        domains.push(DEFAULT_DOMAIN.to_string());
        let domain_dir = self.root.join("tenants").join(&self.tenant).join("domains");
        if let Ok(entries) = std::fs::read_dir(&domain_dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    if let Some(name) = entry.file_name().to_str() {
                        domains.push(name.to_string());
                    }
                }
            }
        }
        domains.sort();
        domains.dedup();
        domains
    }

    fn ensure_not_quarantined(&self) -> Result<(), KnowledgeError> {
        if let Some(rev) = self.revocation.lock().clone() {
            if rev.is_quarantined() {
                return Err(KnowledgeError::Quarantined(
                    rev.quarantine_reasons().join("; "),
                ));
            }
        }
        Ok(())
    }

    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    pub fn data_dir(&self) -> &Path {
        &self.root
    }

    /// Registry for one domain, opened lazily from the persisted artifacts.
    fn registry(&self, domain: &str) -> Result<Arc<ConcurrentSkillRegistry>, KnowledgeError> {
        let domain = normalise_domain(domain)?;
        if let Some(existing) = self.registries.lock().get(&domain).cloned() {
            return Ok(existing);
        }
        let registry = Arc::new(
            ConcurrentSkillRegistry::open(self.store.clone(), self.tenant.clone(), domain.clone())
                .map_err(|e| KnowledgeError::Internal(format!("open domain `{domain}`: {e}")))?,
        );
        self.registries.lock().insert(domain, registry.clone());
        Ok(registry)
    }

    /// Advisory decision over the learned skill bank of one domain.
    pub fn decide(
        &self,
        text: &str,
        domain: Option<&str>,
        min_margin: f64,
        risk: RiskClass,
    ) -> Result<Value, KnowledgeError> {
        self.ensure_not_quarantined()?;
        if text.trim().is_empty() {
            return Err(KnowledgeError::Invalid(
                "`text` must not be empty".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&min_margin) {
            return Err(KnowledgeError::Invalid(
                "`min_margin` must be within 0..=1".to_string(),
            ));
        }
        let domain = domain.unwrap_or(DEFAULT_DOMAIN);
        let registry = self.registry(domain)?;
        let calibration = self.runtime.calibration();
        let decision: MultiSkillDecision =
            registry.evaluate(text, min_margin, calibration.as_ref(), risk);
        let generation = registry.index_generation();
        // A probabilistic decision never authorizes an external action on its own.
        let action_authorized = decision
            .envelope
            .as_ref()
            .map(|e| e.action_authorized)
            .unwrap_or(false)
            && risk.allows_probabilistic_action();
        Ok(json!({
            "tenant": self.tenant,
            "domain": normalise_domain(domain)?,
            "generation": generation,
            "index_segmented": registry.index_segmented(),
            "index_segment_count": registry.index_segment_count(),
            "active_skills": registry.active_count(),
            "decision": decision,
            "risk_class": risk.as_str(),
            "action_authorized": action_authorized,
            "calibration_status": self.runtime.calibration_status().as_str(),
        }))
    }

    /// Compile an authorized feedback proposal into a `Validated` artifact.
    pub fn propose(&self, proposer: &str, body: &Value) -> Result<Value, KnowledgeError> {
        let proposal_value = body
            .get("proposal")
            .cloned()
            .unwrap_or_else(|| body.clone());
        let mut proposal = KnowledgeProposal::from_teacher_json(&proposal_value)
            .map_err(|e| KnowledgeError::Invalid(e.to_string()))?;

        if let Some(requested) = proposal_value.get("tenant_id").and_then(|v| v.as_str()) {
            if requested != self.tenant {
                return Err(KnowledgeError::Governance(format!(
                    "proposal tenant `{requested}` differs from the served tenant `{}`",
                    self.tenant
                )));
            }
        }
        proposal.tenant_id = self.tenant.clone();

        let encoded = serde_json::to_vec(&proposal_value)
            .map_err(|e| KnowledgeError::Invalid(format!("unserializable proposal: {e}")))?;
        let used = self.used_bytes();
        if used + encoded.len() as u64 > self.max_bytes as u64 {
            return Err(KnowledgeError::BudgetExceeded(format!(
                "{} bytes used + {} bytes proposal exceeds ALR_KNOWLEDGE_MAX_BYTES {}",
                used,
                encoded.len(),
                self.max_bytes
            )));
        }

        validate_proposal_security(&proposal, DEFAULT_ALLOWLISTED_CAPABILITIES)
            .map_err(|e| KnowledgeError::Invalid(e.to_string()))?;

        let compiler = KnowledgeCompiler::new(self.min_accuracy);
        let compiled = self
            .store
            .compile_and_save(&compiler, &proposal, DEFAULT_ALLOWLISTED_CAPABILITIES)
            .map_err(|e| KnowledgeError::Invalid(e.to_string()))?;

        let record = ProposalRecord {
            skill_id: compiled.skill_id.clone(),
            version: compiled.version,
            domain: compiled.domain.clone(),
            intent: compiled.intent.clone(),
            proposer: proposer.to_string(),
            positive_checks: proposal.positive_checks.clone(),
            negative_checks: proposal.negative_checks.clone(),
            risk_policy: compiled.risk_policy.clone(),
            created_at: chrono_now(),
        };
        self.records.lock().push(record.clone());
        self.persist_records();

        Ok(json!({
            "tenant": self.tenant,
            "skill_id": compiled.skill_id,
            "version": compiled.version,
            "domain": compiled.domain,
            "intent": compiled.intent,
            "state": "validated",
            "artifact_sha256": compiled.artifact_sha256,
            "validation": compiled.validation,
            "proposer": record.proposer,
            "action_authorized": false,
        }))
    }

    /// Independent validation of one artifact version.
    pub fn validate(
        &self,
        skill_id: &str,
        version: u32,
        actor: &str,
    ) -> Result<Value, KnowledgeError> {
        let artifact = self
            .store
            .load_version(&self.tenant, skill_id, version)
            .map_err(|e| KnowledgeError::NotFound(format!("skill `{skill_id}` v{version}: {e}")))?;
        let recomputed = artifact.compute_artifact_sha256();
        let integrity_ok = recomputed == artifact.artifact_sha256;

        let record = self.record(skill_id, version).ok_or_else(|| {
            KnowledgeError::Invalid(format!(
                "no held-out checks were recorded for `{skill_id}` v{version}; \
                     a promotion without measured evidence is not accepted"
            ))
        })?;
        let checks = Checks::from_record(&record);
        let calibration = self.runtime.calibration();
        let calibrator = calibration.as_ref().and_then(|c| c.calibrator("choice"));
        let metrics = measure(&artifact, &checks, calibrator);
        let accepted = integrity_ok
            && metrics.positives_seen > 0
            && metrics.negatives_seen > 0
            && metrics.accuracy >= self.min_accuracy as f64;

        Ok(json!({
            "tenant": self.tenant,
            "skill_id": skill_id,
            "version": version,
            "state": artifact.lifecycle_state,
            "artifact_sha256": artifact.artifact_sha256,
            "recomputed_sha256": recomputed,
            "integrity_ok": integrity_ok,
            "checks_source": "recorded_at_proposal",
            "metrics": metrics,
            "min_accuracy": self.min_accuracy,
            "accepted": accepted,
            "validator": actor,
            "proposer": record.proposer,
            "independent_validator": record.proposer != actor,
        }))
    }

    /// Promote a validated version through the governance gate.
    pub fn promote(
        &self,
        approver: &str,
        skill_id: &str,
        version: u32,
    ) -> Result<Value, KnowledgeError> {
        self.ensure_not_quarantined()?;
        if let Some(rev) = self.revocation.lock().clone() {
            if rev.check_skill_revoked(skill_id) {
                return Err(KnowledgeError::Governance(format!(
                    "skill `{skill_id}` was previously revoked and cannot be promoted"
                )));
            }
        }
        let record = self.record(skill_id, version).ok_or_else(|| {
            KnowledgeError::Invalid(format!(
                "no proposal record for `{skill_id}` v{version}; \
                 promotion requires the checks that produced the artifact"
            ))
        })?;
        if record.proposer == approver {
            return Err(KnowledgeError::Governance(format!(
                "actor `{approver}` proposed `{skill_id}` v{version} and cannot approve it"
            )));
        }

        let candidate = self
            .store
            .load_version(&self.tenant, skill_id, version)
            .map_err(|e| KnowledgeError::NotFound(format!("skill `{skill_id}` v{version}: {e}")))?;
        let active = self
            .store
            .load_active(&self.tenant, skill_id)
            .ok()
            .flatten();

        let checks = Checks::from_record(&record);
        let calibration = self.runtime.calibration();
        let calibrator = calibration.as_ref().and_then(|c| c.calibrator("choice"));
        let candidate_metrics = measure(&candidate, &checks, calibrator);
        let active_metrics = match &active {
            Some(skill) => measure(skill, &checks, calibrator),
            None => CheckMetrics::empty(0),
        };
        // When no verified calibration artifact is loaded there is no calibrated
        // probability to measure, and the ECE gate is not evaluated on an
        // invented number (NaN compares false against the threshold). Accuracy,
        // false-accept and retention gates still apply.
        let calibrated_ece_status = if candidate_metrics.ece_calibrated.is_some() {
            "measured"
        } else {
            "unavailable_no_calibration_artifact"
        };
        let retention = self.prior_domain_retention(&record, &candidate);

        let evidence = ShadowComparisonEvidence {
            candidate_version: version,
            active_version: active.as_ref().map(|s| s.version),
            candidate_accuracy: candidate_metrics.accuracy,
            active_accuracy: active_metrics.accuracy,
            candidate_ood_far: candidate_metrics.false_accept_rate,
            active_ood_far: active_metrics.false_accept_rate,
            candidate_ece: candidate_metrics.ece_calibrated.unwrap_or(f64::NAN),
            prior_domain_retention: retention,
            candidate_bytes: candidate_metrics.bytes,
            active_bytes: active_metrics.bytes,
            candidate_p50_us: candidate_metrics.p50_us.round() as u128,
            active_p50_us: active_metrics.p50_us.round() as u128,
            validation_dataset_hash: checks.hash(),
            safety_regression: candidate_metrics.accuracy < f64::from(self.min_accuracy),
        };
        let criteria = PromotionCriteria::for_risk(self.risk_of(&record));
        let proposer_actor = GovernanceActor {
            id: record.proposer.clone(),
            role: ApproverRole::HumanReviewer,
        };
        let approver_actor = GovernanceActor {
            id: approver.to_string(),
            role: ApproverRole::HumanReviewer,
        };

        let registry = self.registry(&record.domain)?;
        let outcome: PromotionOutcome = registry
            .promote_shadow_checked(
                skill_id,
                &proposer_actor,
                &approver_actor,
                &evidence,
                &criteria,
            )
            .map_err(|e| KnowledgeError::Governance(e.to_string()))?;

        if outcome.approved {
            self.runtime.bump_skill_bank();
            // The registry that served this domain now has a new generation.
            self.registries
                .lock()
                .insert(normalise_domain(&record.domain)?, registry.clone());
        }

        Ok(json!({
            "tenant": self.tenant,
            "skill_id": skill_id,
            "version": version,
            "domain": record.domain,
            "approved": outcome.approved,
            "reason": outcome.reason,
            "delta_accuracy": outcome.delta_accuracy,
            "delta_ood_far": outcome.delta_ood_far,
            "evidence": evidence,
            "criteria": criteria,
            "candidate_metrics": candidate_metrics,
            "calibrated_ece_status": calibrated_ece_status,
            "proposer": record.proposer,
            "approver": approver,
            "generation": registry.index_generation(),
            "index_segmented": registry.index_segmented(),
            "action_authorized": false,
        }))
    }

    pub fn rollback(
        &self,
        actor: &str,
        skill_id: &str,
        target_version: u32,
    ) -> Result<Value, KnowledgeError> {
        self.ensure_not_quarantined()?;
        if let Some(rev) = self.revocation.lock().clone() {
            if rev.check_skill_revoked(skill_id) {
                return Err(KnowledgeError::Governance(format!(
                    "skill `{skill_id}` was previously revoked and cannot be rolled back to active"
                )));
            }
        }
        let record = self
            .record_for_skill(skill_id)
            .ok_or_else(|| KnowledgeError::NotFound(format!("skill `{skill_id}` is unknown")))?;
        let registry = self.registry(&record.domain)?;
        registry
            .rollback_atomic(skill_id, target_version)
            .map_err(|e| KnowledgeError::Internal(e.to_string()))?;
        self.runtime.bump_skill_bank();
        Ok(json!({
            "tenant": self.tenant,
            "skill_id": skill_id,
            "active_version": target_version,
            "actor": actor,
            "generation": registry.index_generation(),
            "action_authorized": false,
        }))
    }

    pub fn revoke(
        &self,
        actor: &str,
        skill_id: &str,
        reason: &str,
    ) -> Result<Value, KnowledgeError> {
        self.ensure_not_quarantined()?;
        if reason.trim().is_empty() {
            return Err(KnowledgeError::Invalid(
                "`reason` must not be empty for a revocation".to_string(),
            ));
        }
        let record = self
            .record_for_skill(skill_id)
            .ok_or_else(|| KnowledgeError::NotFound(format!("skill `{skill_id}` is unknown")))?;
        let registry = self.registry(&record.domain)?;
        registry
            .revoke_atomic(skill_id, reason)
            .map_err(|e| KnowledgeError::Internal(e.to_string()))?;
        self.runtime.record_revocation(skill_id);
        let generation = registry.index_generation();
        let mut revocation_seq = None;
        if let Some(rev) = self.revocation.lock().clone() {
            let entry = rev
                .record_revocation(
                    crate::revocation::RevocationKind::Skill,
                    skill_id,
                    None,
                    None,
                    Some(skill_id),
                    Some(record.version),
                    generation,
                    None,
                    None,
                    actor,
                    reason,
                )
                .map_err(KnowledgeError::Internal)?;
            revocation_seq = Some(entry.seq);
        }
        Ok(json!({
            "tenant": self.tenant,
            "skill_id": skill_id,
            "revoked": true,
            "reason": reason,
            "actor": actor,
            "generation": generation,
            "revocation_seq": revocation_seq,
            "active_skills": registry.active_count(),
            "cache_invalidated": true,
            "action_authorized": false,
        }))
    }

    /// Operator-facing view of the governed knowledge state.
    pub fn status(&self, domain: Option<&str>) -> Result<Value, KnowledgeError> {
        let records = self.records.lock().clone();
        let mut domains: Vec<String> = records.iter().map(|r| r.domain.clone()).collect();
        domains.push(DEFAULT_DOMAIN.to_string());
        domains.sort();
        domains.dedup();

        let mut per_domain = Vec::new();
        for name in &domains {
            if let Some(requested) = domain {
                if normalise_domain(requested)? != *name {
                    continue;
                }
            }
            let registry = self.registry(name)?;
            let skills = self
                .store
                .list_active_skills(&self.tenant, Some(name))
                .unwrap_or_default()
                .into_iter()
                .map(|s| {
                    json!({
                        "skill_id": s.skill_id,
                        "version": s.version,
                        "intent": s.intent,
                        "domain": s.domain,
                        "accuracy": s.validation.accuracy,
                        "artifact_sha256": s.artifact_sha256,
                    })
                })
                .collect::<Vec<_>>();
            per_domain.push(json!({
                "domain": name,
                "active_skills": registry.active_count(),
                "generation": registry.index_generation(),
                "index_segmented": registry.index_segmented(),
                "index_segment_count": registry.index_segment_count(),
                "index_ram_bytes": registry.index_ram_bytes(),
                "skills": skills,
            }));
        }

        Ok(json!({
            "tenant": self.tenant,
            "data_dir": self.root.display().to_string(),
            "knowledge_bytes": self.used_bytes(),
            "knowledge_max_bytes": self.max_bytes,
            "calibration_status": self.runtime.calibration_status().as_str(),
            "cache": self.runtime.cache_stats(),
            "proposals": records.len(),
            "domains": per_domain,
            "action_authorized": false,
        }))
    }

    fn record(&self, skill_id: &str, version: u32) -> Option<ProposalRecord> {
        self.records
            .lock()
            .iter()
            .find(|r| r.skill_id == skill_id && r.version == version)
            .cloned()
    }

    fn record_for_skill(&self, skill_id: &str) -> Option<ProposalRecord> {
        self.records
            .lock()
            .iter()
            .rev()
            .find(|r| r.skill_id == skill_id)
            .cloned()
    }

    fn risk_of(&self, record: &ProposalRecord) -> RiskClass {
        crate::auth::parse_risk(&record.risk_policy).unwrap_or(RiskClass::Informational)
    }

    /// Fraction of the previously active version's positive checks that the
    /// candidate still accepts. `1.0` when there is nothing to retain.
    fn prior_domain_retention(&self, record: &ProposalRecord, candidate: &CompiledSkill) -> f64 {
        let previous = self
            .records
            .lock()
            .iter()
            .filter(|r| r.skill_id == record.skill_id && r.version < record.version)
            .max_by_key(|r| r.version)
            .cloned();
        let Some(previous) = previous else {
            return 1.0;
        };
        if previous.positive_checks.is_empty() {
            return 1.0;
        }
        let checks = Checks {
            positives: previous.positive_checks.clone(),
            negatives: Vec::new(),
        };
        let metrics = measure(candidate, &checks, None);
        metrics.positives_passed as f64 / metrics.positives_seen.max(1) as f64
    }

    fn used_bytes(&self) -> u64 {
        dir_size(&self.root.join("tenants").join(&self.tenant))
    }

    fn records_path(&self) -> PathBuf {
        self.root
            .join("tenants")
            .join(&self.tenant)
            .join("serving_proposals.json")
    }

    fn load_records(&self) -> Result<Vec<ProposalRecord>, KnowledgeError> {
        let path = self.records_path();
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = std::fs::read_to_string(&path).map_err(|error| {
            KnowledgeError::Internal(format!("cannot read {}: {error}", path.display()))
        })?;
        serde_json::from_str::<Vec<ProposalRecord>>(&raw).map_err(|error| {
            KnowledgeError::Internal(format!(
                "{} is corrupt ({error}); refusing to start with an empty proposal registry",
                path.display()
            ))
        })
    }

    fn persist_records(&self) {
        let records = self.records.lock().clone();
        if let Ok(raw) = serde_json::to_string_pretty(&records) {
            let path = self.records_path();
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(error) = alr_models::durable::write_atomic(&path, raw.as_bytes()) {
                tracing::error!(path = %path.display(), %error, "cannot persist serving proposals");
            }
        }
    }
}

struct Checks {
    positives: Vec<String>,
    negatives: Vec<String>,
}

impl Checks {
    fn from_record(record: &ProposalRecord) -> Self {
        Self {
            positives: record.positive_checks.clone(),
            negatives: record.negative_checks.clone(),
        }
    }

    fn hash(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        for text in self.positives.iter().chain(self.negatives.iter()) {
            hasher.update(text.as_bytes());
            hasher.update([0u8]);
        }
        let digest = hasher.finalize();
        digest.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// Measure an artifact against held-out checks: acceptance, false accepts,
/// calibration error and scoring latency. Nothing here is estimated.
fn measure(
    skill: &CompiledSkill,
    checks: &Checks,
    calibrator: Option<&alr_models::calibration::Calibrator>,
) -> CheckMetrics {
    let bytes = serde_json::to_vec(skill).map(|v| v.len()).unwrap_or(0);
    let threshold = f64::from(skill.decision_threshold).clamp(0.05, 0.95);
    if checks.positives.is_empty() && checks.negatives.is_empty() {
        return CheckMetrics::empty(bytes);
    }

    let mut observations = Vec::with_capacity(checks.positives.len() + checks.negatives.len());
    let mut calibrated = Vec::with_capacity(observations.capacity());
    let mut pos_passed = 0usize;
    let mut neg_passed = 0usize;
    for text in &checks.positives {
        let (_, _, net) = score_compiled_skill(skill, text);
        let accepted = net >= threshold;
        if accepted {
            pos_passed += 1;
        }
        observations.push(alr_models::ConfidenceObservation::new(net, accepted));
        if let Some(cal) = calibrator {
            calibrated.push(alr_models::ConfidenceObservation::new(
                cal.apply(net),
                accepted,
            ));
        }
    }
    for text in &checks.negatives {
        let (_, _, net) = score_compiled_skill(skill, text);
        let accepted = net >= threshold;
        if !accepted {
            neg_passed += 1;
        }
        observations.push(alr_models::ConfidenceObservation::new(net, !accepted));
        if let Some(cal) = calibrator {
            calibrated.push(alr_models::ConfidenceObservation::new(
                cal.apply(net),
                !accepted,
            ));
        }
    }

    let total = checks.positives.len() + checks.negatives.len();
    let accuracy = (pos_passed + neg_passed) as f64 / total as f64;
    let false_accept_rate = if checks.negatives.is_empty() {
        0.0
    } else {
        (checks.negatives.len() - neg_passed) as f64 / checks.negatives.len() as f64
    };
    let (ece_raw_score, _bins) = alr_models::expected_calibration_error(&observations, 10);
    let ece_calibrated = if calibrated.is_empty() {
        None
    } else {
        Some(alr_models::expected_calibration_error(&calibrated, 10).0)
    };

    // Median scoring latency over 100 passes, reported in microseconds.
    let mut samples = Vec::with_capacity(100);
    for _ in 0..100 {
        let t0 = Instant::now();
        for text in checks.positives.iter().chain(checks.negatives.iter()) {
            let _ = score_compiled_skill(skill, text);
        }
        samples.push(t0.elapsed().as_secs_f64() * 1e6 / total as f64);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let p50_us = samples[samples.len() / 2];

    CheckMetrics {
        positives_seen: checks.positives.len(),
        positives_passed: pos_passed,
        negatives_seen: checks.negatives.len(),
        negatives_passed: neg_passed,
        accuracy,
        false_accept_rate,
        ece_raw_score,
        ece_calibrated,
        p50_us,
        bytes,
    }
}

fn normalise_domain(domain: &str) -> Result<String, KnowledgeError> {
    let trimmed = domain.trim();
    if trimmed.is_empty() {
        return Ok(DEFAULT_DOMAIN.to_string());
    }
    if trimmed.len() > 96
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(KnowledgeError::Invalid(format!(
            "domain `{trimmed}` must be [A-Za-z0-9_-] and at most 96 characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn dir_size(root: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += dir_size(&path);
        } else if let Ok(meta) = entry.metadata() {
            total += meta.len();
        }
    }
    total
}

fn chrono_now() -> String {
    // Avoid a chrono dependency in the serving layer: the artifact store already
    // stamps its own timestamps; this is only the serving-side record.
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix:{secs}")
}
