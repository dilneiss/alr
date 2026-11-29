//! Persistent, tenant-isolated Knowledge Compiler store and multi-skill runtime.
//!
//! Integrates compiled skills ([`CompiledSkill`]) with atomic disk persistence,
//! SHA-256 integrity checks, strict lifecycle/version governance, revocation,
//! rollback, audit trail, and competing-boundary multi-skill classification.

use crate::classifiers::{extract_sparse_tokens, SparseFeatureConfig, SparseLinearClassifier};
use crate::decision_runtime::{CalibrationRuntime, DecisionEnvelope, RiskClass};
use crate::knowledge::{
    validate_proposal_security, CompiledSkill, CompiledValidation, KnowledgeCompiler,
    KnowledgeProposal,
};
use crate::learner::{mask_entities, LabeledExample, SkillState};
use anyhow::{bail, Context, Result};
use chrono::Utc;
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditRecord {
    pub timestamp: String,
    pub tenant_id: String,
    pub skill_id: String,
    pub version: u32,
    pub event: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionRecord {
    pub version: u32,
    pub artifact_sha256: String,
    pub state: SkillState,
    pub revoked: bool,
    pub revoked_reason: Option<String>,
    pub validation_accuracy: f32,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillLifecycleIndex {
    pub schema: u32,
    pub tenant_id: String,
    pub skill_id: String,
    pub domain: String,
    pub intent: String,
    pub active_version: Option<u32>,
    pub latest_version: u32,
    pub globally_revoked: bool,
    pub revoked_reason: Option<String>,
    pub versions: Vec<VersionRecord>,
}

/// Multi-skill prediction result enforcing positive/negative evidence separation,
/// margin over competing intents, OOD detection, and risk authorization policy.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiSkillDecision {
    pub matched: bool,
    pub skill_id: Option<String>,
    pub intent: Option<String>,
    pub domain: String,
    pub positive_score: f64,
    pub negative_score: f64,
    pub margin: f64,
    pub novelty: f64,
    pub ood_rejected: bool,
    pub abstained: bool,
    pub reason: String,
    pub competing_scores: BTreeMap<String, f64>,
    pub envelope: Option<DecisionEnvelope>,
}

/// Persistent atomic store for compiled skills with tenant isolation.
#[derive(Debug, Clone)]
pub struct CompiledSkillStore {
    root: PathBuf,
}

impl CompiledSkillStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn tenant_dir(&self, tenant_id: &str) -> Result<PathBuf> {
        validate_safe_id(tenant_id, "tenant_id")?;
        Ok(self.root.join("tenants").join(tenant_id))
    }

    fn skill_dir(&self, tenant_id: &str, skill_id: &str) -> Result<PathBuf> {
        validate_safe_id(skill_id, "skill_id")?;
        Ok(self.tenant_dir(tenant_id)?.join("skills").join(skill_id))
    }

    fn lifecycle_path(&self, tenant_id: &str, skill_id: &str) -> Result<PathBuf> {
        Ok(self.skill_dir(tenant_id, skill_id)?.join("lifecycle.json"))
    }

    fn version_path(&self, tenant_id: &str, skill_id: &str, version: u32) -> Result<PathBuf> {
        Ok(self
            .skill_dir(tenant_id, skill_id)?
            .join(format!("v{version}.json")))
    }

    /// Compile and persist a validated skill in `Validated` state (never `Active`).
    pub fn compile_and_save(
        &self,
        compiler: &KnowledgeCompiler,
        proposal: &KnowledgeProposal,
        allowed_capabilities: &[&str],
    ) -> Result<CompiledSkill> {
        validate_proposal_security(proposal, allowed_capabilities)
            .map_err(|e| anyhow::anyhow!("{e}"))?;

        let mut compiled = compiler
            .compile(proposal)
            .map_err(|e| anyhow::anyhow!("{e}"))?;

        let mut index = self
            .load_lifecycle(&compiled.tenant_id, &compiled.skill_id)
            .ok();
        let next_ver = index.as_ref().map(|i| i.latest_version + 1).unwrap_or(1);
        compiled.version = next_ver;
        compiled.lifecycle_state = "validated".to_string();
        compiled.revoked = false;
        compiled.revocation_state = "none".to_string();
        compiled.artifact_sha256 = compiled.compute_artifact_sha256();

        let dir = self.skill_dir(&compiled.tenant_id, &compiled.skill_id)?;
        std::fs::create_dir_all(&dir)?;

        let vpath = self.version_path(&compiled.tenant_id, &compiled.skill_id, next_ver)?;
        write_json_atomic(&vpath, &compiled)?;

        let now = Utc::now().to_rfc3339();
        let ver_rec = VersionRecord {
            version: next_ver,
            artifact_sha256: compiled.artifact_sha256.clone(),
            state: SkillState::Validated,
            revoked: false,
            revoked_reason: None,
            validation_accuracy: compiled.validation.accuracy,
            created_at: now.clone(),
        };
        let new_index = match index.take() {
            Some(mut idx) => {
                idx.domain = compiled.domain.clone();
                idx.intent = compiled.intent.clone();
                idx.latest_version = next_ver;
                idx.globally_revoked = false;
                idx.revoked_reason = None;
                idx.versions.push(ver_rec);
                idx
            }
            None => SkillLifecycleIndex {
                schema: 1,
                tenant_id: compiled.tenant_id.clone(),
                skill_id: compiled.skill_id.clone(),
                domain: compiled.domain.clone(),
                intent: compiled.intent.clone(),
                active_version: None,
                latest_version: next_ver,
                globally_revoked: false,
                revoked_reason: None,
                versions: vec![ver_rec],
            },
        };
        write_json_atomic(
            &self.lifecycle_path(&compiled.tenant_id, &compiled.skill_id)?,
            &new_index,
        )?;
        self.append_audit(
            &compiled.tenant_id,
            &compiled.skill_id,
            next_ver,
            "compiled_validated",
            format!("accuracy={:.4}", compiled.validation.accuracy),
        )?;
        Ok(compiled)
    }

    /// Compile and persist a distilled sparse linear student classifier as a `CompiledSkill` artifact.
    #[allow(clippy::too_many_arguments)]
    pub fn compile_sparse_student(
        &self,
        tenant_id: &str,
        skill_id: &str,
        domain: &str,
        intent: &str,
        student: SparseLinearClassifier,
        pos_val_texts: &[&str],
        neg_val_texts: &[&str],
        min_accuracy: f32,
        decision_threshold: f32,
        risk_policy: RiskClass,
        training_dataset_hash: &str,
        validation_dataset_hash: &str,
        model_revision: &str,
        allowed_capabilities: &[&str],
        required_capabilities: Vec<String>,
    ) -> Result<CompiledSkill> {
        validate_safe_id(tenant_id, "tenant_id")?;
        validate_safe_id(skill_id, "skill_id")?;
        for cap in &required_capabilities {
            if !allowed_capabilities.contains(&cap.as_str()) {
                bail!("capability `{cap}` is not allowed for this caller");
            }
        }

        let pos_ok = pos_val_texts
            .iter()
            .filter(|t| {
                let p = student.predict_with_threshold(t, decision_threshold as f64);
                !p.abstained && p.label == intent
            })
            .count();
        let neg_ok = neg_val_texts
            .iter()
            .filter(|t| {
                let p = student.predict_with_threshold(t, decision_threshold as f64);
                p.abstained || p.label != intent
            })
            .count();
        let total = pos_val_texts.len() + neg_val_texts.len();
        let pos_rate = if pos_val_texts.is_empty() {
            0.0
        } else {
            pos_ok as f32 / pos_val_texts.len() as f32
        };
        let neg_rate = if neg_val_texts.is_empty() {
            0.0
        } else {
            neg_ok as f32 / neg_val_texts.len() as f32
        };
        let acc = if total == 0 {
            0.0
        } else {
            (pos_ok + neg_ok) as f32 / total as f32
        };
        if pos_val_texts.is_empty()
            || neg_val_texts.is_empty()
            || pos_rate < min_accuracy
            || neg_rate < min_accuracy
        {
            bail!(
                "sparse student validation gate failed for `{skill_id}`: pos {pos_ok}/{} neg {neg_ok}/{} (min {min_accuracy:.2})",
                pos_val_texts.len(),
                neg_val_texts.len()
            );
        }

        let mut index = self.load_lifecycle(tenant_id, skill_id).ok();
        let next_ver = index.as_ref().map(|i| i.latest_version + 1).unwrap_or(1);

        let mut compiled = CompiledSkill {
            schema: crate::knowledge::COMPILED_SCHEMA_V2,
            skill_id: skill_id.to_string(),
            tenant_id: tenant_id.to_string(),
            intent: intent.to_string(),
            domain: domain.to_string(),
            version: next_ver,
            artifact_type: "sparse_linear_student".to_string(),
            feature_schema_version: "sparse-word-char-v1".to_string(),
            model_revision: model_revision.to_string(),
            training_dataset_hash: training_dataset_hash.to_string(),
            validation_dataset_hash: validation_dataset_hash.to_string(),
            calibration_version: None,
            positive_prototype: Vec::new(),
            negative_prototypes: BTreeMap::new(),
            sparse_student: Some(student),
            decision_threshold,
            risk_policy: risk_policy.as_str().to_string(),
            lifecycle_state: "validated".to_string(),
            validation: CompiledValidation {
                min_accuracy,
                accuracy: acc,
                positives_passed: pos_ok,
                positives_total: pos_val_texts.len(),
                negatives_passed: neg_ok,
                negatives_total: neg_val_texts.len(),
            },
            provenance: format!(
                "origin=distilled_student domain={domain} train_hash={training_dataset_hash}"
            ),
            required_capabilities,
            model_dependencies: Vec::new(),
            calibration_artifact: None,
            revoked: false,
            revocation_state: "none".to_string(),
            artifact_sha256: String::new(),
        };
        compiled.artifact_sha256 = compiled.compute_artifact_sha256();

        let dir = self.skill_dir(tenant_id, skill_id)?;
        std::fs::create_dir_all(&dir)?;
        write_json_atomic(
            &self.version_path(tenant_id, skill_id, next_ver)?,
            &compiled,
        )?;

        let ver_rec = VersionRecord {
            version: next_ver,
            artifact_sha256: compiled.artifact_sha256.clone(),
            state: SkillState::Validated,
            revoked: false,
            revoked_reason: None,
            validation_accuracy: acc,
            created_at: Utc::now().to_rfc3339(),
        };
        let new_index = match index.take() {
            Some(mut idx) => {
                idx.latest_version = next_ver;
                idx.globally_revoked = false;
                idx.revoked_reason = None;
                idx.versions.push(ver_rec);
                idx
            }
            None => SkillLifecycleIndex {
                schema: 1,
                tenant_id: tenant_id.to_string(),
                skill_id: skill_id.to_string(),
                domain: domain.to_string(),
                intent: intent.to_string(),
                active_version: None,
                latest_version: next_ver,
                globally_revoked: false,
                revoked_reason: None,
                versions: vec![ver_rec],
            },
        };
        write_json_atomic(&self.lifecycle_path(tenant_id, skill_id)?, &new_index)?;
        self.append_audit(
            tenant_id,
            skill_id,
            next_ver,
            "compiled_sparse_student",
            format!("accuracy={acc:.4}"),
        )?;
        Ok(compiled)
    }

    /// Activate an explicitly validated version (verifying SHA-256 integrity first).
    pub fn activate(&self, tenant_id: &str, skill_id: &str, version: u32) -> Result<()> {
        let mut index = self.load_lifecycle(tenant_id, skill_id)?;
        if index.globally_revoked {
            bail!("skill `{skill_id}` is revoked for tenant `{tenant_id}`");
        }
        let Some(rec) = index.versions.iter_mut().find(|v| v.version == version) else {
            bail!("version {version} of skill `{skill_id}` not found");
        };
        if rec.revoked || rec.state == SkillState::Revoked {
            bail!("version {version} of skill `{skill_id}` is revoked");
        }
        if rec.state != SkillState::Validated && rec.state != SkillState::Active {
            bail!(
                "cannot activate `{skill_id}` v{version}: state {:?} is not Validated",
                rec.state
            );
        }
        // Verify on-disk artifact matches recorded digest before activation.
        let artifact =
            self.load_verified_version(tenant_id, skill_id, version, &rec.artifact_sha256)?;
        if artifact.tenant_id != tenant_id {
            bail!("cross-tenant artifact mismatch");
        }
        for v in &mut index.versions {
            if v.version == version {
                v.state = SkillState::Active;
            } else if v.state == SkillState::Active {
                v.state = SkillState::Validated;
            }
        }
        index.active_version = Some(version);
        write_json_atomic(&self.lifecycle_path(tenant_id, skill_id)?, &index)?;
        self.append_audit(
            tenant_id,
            skill_id,
            version,
            "activated",
            "promoted to active".into(),
        )?;
        Ok(())
    }

    /// Rollback to an earlier validated, non-revoked version.
    pub fn rollback(&self, tenant_id: &str, skill_id: &str, target_version: u32) -> Result<()> {
        let mut index = self.load_lifecycle(tenant_id, skill_id)?;
        let Some(rec) = index.versions.iter().find(|v| v.version == target_version) else {
            bail!("rollback target v{target_version} not found for `{skill_id}`");
        };
        if rec.revoked || rec.state == SkillState::Revoked {
            bail!("cannot rollback to revoked version v{target_version}");
        }
        let expected_sha = rec.artifact_sha256.clone();
        self.load_verified_version(tenant_id, skill_id, target_version, &expected_sha)?;
        index.globally_revoked = false;
        index.revoked_reason = None;
        for v in &mut index.versions {
            if v.version == target_version {
                v.state = SkillState::Active;
            } else if v.state == SkillState::Active {
                v.state = SkillState::Validated;
            }
        }
        index.active_version = Some(target_version);
        write_json_atomic(&self.lifecycle_path(tenant_id, skill_id)?, &index)?;
        self.append_audit(
            tenant_id,
            skill_id,
            target_version,
            "rollback",
            format!("rolled back active version to v{target_version}"),
        )?;
        Ok(())
    }

    /// Revoke a skill (persisted across restarts; blocks all future execution).
    pub fn revoke(&self, tenant_id: &str, skill_id: &str, reason: &str) -> Result<()> {
        let mut index = self.load_lifecycle(tenant_id, skill_id)?;
        index.globally_revoked = true;
        index.revoked_reason = Some(reason.to_string());
        index.active_version = None;
        for v in &mut index.versions {
            v.revoked = true;
            v.revoked_reason = Some(reason.to_string());
            v.state = SkillState::Revoked;
        }
        write_json_atomic(&self.lifecycle_path(tenant_id, skill_id)?, &index)?;
        self.append_audit(
            tenant_id,
            skill_id,
            index.latest_version,
            "revoked",
            reason.to_string(),
        )?;
        Ok(())
    }

    /// Load the currently active, SHA-256 verified artifact for `(tenant_id, skill_id)`.
    /// Returns `Ok(None)` when inactive or revoked, and `Err` on tampering/corruption.
    pub fn load_active(&self, tenant_id: &str, skill_id: &str) -> Result<Option<CompiledSkill>> {
        let index = self.load_lifecycle(tenant_id, skill_id)?;
        if index.globally_revoked {
            return Ok(None);
        }
        let Some(active_ver) = index.active_version else {
            return Ok(None);
        };
        let Some(rec) = index.versions.iter().find(|v| v.version == active_ver) else {
            bail!("active version v{active_ver} missing from lifecycle index");
        };
        if rec.revoked || rec.state != SkillState::Active {
            return Ok(None);
        }
        let mut artifact =
            self.load_verified_version(tenant_id, skill_id, active_ver, &rec.artifact_sha256)?;
        artifact.lifecycle_state = "active".to_string();
        Ok(Some(artifact))
    }

    /// Load a specific SHA-256 verified version of a skill, whatever its lifecycle
    /// state. Used by independent validation before a promotion decision.
    pub fn load_version(
        &self,
        tenant_id: &str,
        skill_id: &str,
        version: u32,
    ) -> Result<CompiledSkill> {
        let index = self.load_lifecycle(tenant_id, skill_id)?;
        let Some(rec) = index.versions.iter().find(|v| v.version == version) else {
            bail!("version {version} of skill `{skill_id}` not found");
        };
        let mut artifact =
            self.load_verified_version(tenant_id, skill_id, version, &rec.artifact_sha256)?;
        artifact.lifecycle_state = rec.state.as_str().to_string();
        Ok(artifact)
    }

    /// List all verified active skills for a tenant (optionally filtered by domain).
    pub fn list_active_skills(
        &self,
        tenant_id: &str,
        domain: Option<&str>,
    ) -> Result<Vec<CompiledSkill>> {
        let skills_root = self.tenant_dir(tenant_id)?.join("skills");
        if !skills_root.is_dir() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&skills_root)? {
            let entry = entry?;
            if !entry.path().is_dir() {
                continue;
            }
            let Some(skill_id) = entry.file_name().to_str().map(String::from) else {
                continue;
            };
            if let Some(skill) = self.load_active(tenant_id, &skill_id)? {
                if domain
                    .map(|d| skill.domain == d || skill.domain == "general")
                    .unwrap_or(true)
                {
                    out.push(skill);
                }
            }
        }
        out.sort_by(|a, b| a.skill_id.cmp(&b.skill_id));
        Ok(out)
    }

    pub fn audit_log(&self, tenant_id: &str) -> Result<Vec<AuditRecord>> {
        let path = self.tenant_dir(tenant_id)?.join("audit.jsonl");
        if !path.is_file() {
            return Ok(Vec::new());
        }
        let raw = std::fs::read_to_string(&path)?;
        let mut out = Vec::new();
        for line in raw.lines() {
            if !line.trim().is_empty() {
                out.push(serde_json::from_str(line)?);
            }
        }
        Ok(out)
    }

    pub fn load_lifecycle(&self, tenant_id: &str, skill_id: &str) -> Result<SkillLifecycleIndex> {
        let path = self.lifecycle_path(tenant_id, skill_id)?;
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("missing skill lifecycle {}", path.display()))?;
        let index: SkillLifecycleIndex = serde_json::from_str(&raw)?;
        if index.tenant_id != tenant_id || index.skill_id != skill_id {
            bail!("lifecycle identity mismatch for `{tenant_id}/{skill_id}`");
        }
        Ok(index)
    }

    fn load_verified_version(
        &self,
        tenant_id: &str,
        skill_id: &str,
        version: u32,
        expected_sha256: &str,
    ) -> Result<CompiledSkill> {
        let path = self.version_path(tenant_id, skill_id, version)?;
        let raw = std::fs::read_to_string(&path)
            .with_context(|| format!("missing compiled artifact {}", path.display()))?;
        let skill: CompiledSkill = serde_json::from_str(&raw)?;
        if skill.tenant_id != tenant_id || skill.skill_id != skill_id || skill.version != version {
            bail!(
                "artifact identity substitution detected in {}",
                path.display()
            );
        }
        let computed = skill.compute_artifact_sha256();
        if computed != expected_sha256
            || (!skill.artifact_sha256.is_empty() && skill.artifact_sha256 != expected_sha256)
        {
            bail!(
                "artifact integrity mismatch for `{skill_id}` v{version}: expected {expected_sha256}, computed {computed}"
            );
        }
        Ok(skill)
    }

    fn append_audit(
        &self,
        tenant_id: &str,
        skill_id: &str,
        version: u32,
        event: &str,
        detail: String,
    ) -> Result<()> {
        let tdir = self.tenant_dir(tenant_id)?;
        std::fs::create_dir_all(&tdir)?;
        let path = tdir.join("audit.jsonl");
        let rec = AuditRecord {
            timestamp: Utc::now().to_rfc3339(),
            tenant_id: tenant_id.to_string(),
            skill_id: skill_id.to_string(),
            version,
            event: event.to_string(),
            detail,
        };
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        writeln!(f, "{}", serde_json::to_string(&rec)?)?;
        Ok(())
    }
}

/// Safe multi-skill evaluation engine (§12).
///
/// Separates positive evidence, negative boundary evidence, margin over
/// competing intents, OOD rejection, domain applicability, and calibration.
pub struct MultiSkillExecutor;

impl MultiSkillExecutor {
    pub fn evaluate(
        store: &CompiledSkillStore,
        tenant_id: &str,
        domain: &str,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> Result<MultiSkillDecision> {
        let skills = store.list_active_skills(tenant_id, Some(domain))?;
        Ok(Self::evaluate_loaded(
            &skills,
            domain,
            text,
            min_margin,
            calibration,
            risk,
        ))
    }

    /// Evaluate pre-loaded verified active skills in memory without repeated disk reads.
    ///
    /// Callers must obtain `skills` from [`CompiledSkillStore::list_active_skills`] and reload
    /// after lifecycle changes (`activate`, `rollback`, `revoke`). For sustained high-throughput
    /// workloads across many queries or skills, prefer [`CompiledDomainIndex`] /
    /// [`crate::continuous_learning::ConcurrentSkillRegistry`].
    pub fn evaluate_loaded(
        skills: &[CompiledSkill],
        domain: &str,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> MultiSkillDecision {
        if skills.is_empty() {
            return MultiSkillDecision {
                matched: false,
                skill_id: None,
                intent: None,
                domain: domain.to_string(),
                positive_score: 0.0,
                negative_score: 0.0,
                margin: 0.0,
                novelty: 1.0,
                ood_rejected: true,
                abstained: true,
                reason: "no active compiled skills for tenant/domain".to_string(),
                competing_scores: BTreeMap::new(),
                envelope: None,
            };
        }

        let mut competing: BTreeMap<String, f64> = BTreeMap::new();
        let mut skill_details: Vec<(String, String, f64, f64, f64, f32)> =
            Vec::with_capacity(skills.len().min(64));
        let mut shared_q_vec: Option<BTreeMap<String, f32>> = None;
        let mut student_cache: Vec<(&SparseLinearClassifier, BTreeMap<String, f64>)> = Vec::new();

        for skill in skills {
            if skill.revoked || skill.lifecycle_state != "active" {
                continue;
            }
            let (pos, neg, conf) = if let Some(student) = &skill.sparse_student {
                let probs = if let Some((_, cached)) = student_cache.iter().find(|(s, _)| {
                    std::ptr::eq(*s, student)
                        || (s.classes == student.classes
                            && s.weights.len() == student.weights.len()
                            && s.bias == student.bias
                            && s.weights == student.weights)
                }) {
                    cached
                } else {
                    let pred = student.predict(text);
                    student_cache.push((student, pred.probabilities));
                    &student_cache.last().expect("just pushed").1
                };
                let pos = probs.get(&skill.intent).copied().unwrap_or(0.0);
                let neg = probs
                    .iter()
                    .filter(|(k, _)| k.as_str() != skill.intent)
                    .map(|(_, &v)| v)
                    .fold(0.0f64, f64::max);
                (pos, neg, pos)
            } else {
                let q_vec = shared_q_vec.get_or_insert_with(|| sparse_text_feature_map(text));
                score_prototype_skill_with_query(skill, q_vec)
            };
            competing.insert(skill.intent.clone(), conf);
            skill_details.push((
                skill.skill_id.clone(),
                skill.intent.clone(),
                pos,
                neg,
                conf,
                skill.decision_threshold,
            ));
        }

        finalize_multiskill_decision(
            domain,
            min_margin,
            calibration,
            risk,
            skill_details,
            competing,
        )
    }

    /// Unindexed V6 linear-scan reference evaluator (re-tokenizes per skill), retained for
    /// A/B performance regressions and exact mathematical verification tests.
    pub fn evaluate_loaded_baseline(
        skills: &[CompiledSkill],
        domain: &str,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> MultiSkillDecision {
        if skills.is_empty() {
            return MultiSkillDecision {
                matched: false,
                skill_id: None,
                intent: None,
                domain: domain.to_string(),
                positive_score: 0.0,
                negative_score: 0.0,
                margin: 0.0,
                novelty: 1.0,
                ood_rejected: true,
                abstained: true,
                reason: "no active compiled skills for tenant/domain".to_string(),
                competing_scores: BTreeMap::new(),
                envelope: None,
            };
        }

        let mut competing: BTreeMap<String, f64> = BTreeMap::new();
        let mut skill_details: Vec<(String, String, f64, f64, f64, f32)> = Vec::new();

        for skill in skills {
            if skill.revoked || skill.lifecycle_state != "active" {
                continue;
            }
            let (pos, neg, conf) = score_compiled_skill(skill, text);
            competing.insert(skill.intent.clone(), conf);
            skill_details.push((
                skill.skill_id.clone(),
                skill.intent.clone(),
                pos,
                neg,
                conf,
                skill.decision_threshold,
            ));
        }

        finalize_multiskill_decision(
            domain,
            min_margin,
            calibration,
            risk,
            skill_details,
            competing,
        )
    }
}

fn finalize_multiskill_decision(
    domain: &str,
    min_margin: f64,
    calibration: Option<&CalibrationRuntime>,
    risk: RiskClass,
    mut skill_details: Vec<(String, String, f64, f64, f64, f32)>,
    competing: BTreeMap<String, f64>,
) -> MultiSkillDecision {
    if skill_details.is_empty() {
        return MultiSkillDecision {
            matched: false,
            skill_id: None,
            intent: None,
            domain: domain.to_string(),
            positive_score: 0.0,
            negative_score: 0.0,
            margin: 0.0,
            novelty: 1.0,
            ood_rejected: true,
            abstained: true,
            reason: "no active non-revoked skills".to_string(),
            competing_scores: BTreeMap::new(),
            envelope: None,
        };
    }

    skill_details.sort_by(|a, b| {
        b.4.partial_cmp(&a.4)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.1.cmp(&b.1))
    });

    let (best_sid, best_intent, best_pos, best_neg, best_conf, best_thresh) =
        skill_details[0].clone();
    let second_conf = skill_details.get(1).map(|x| x.4).unwrap_or(0.0);
    build_multiskill_outcome(
        domain,
        min_margin,
        calibration,
        risk,
        best_sid,
        best_intent,
        best_pos,
        best_neg,
        best_conf,
        best_thresh,
        second_conf,
        skill_details.len() > 1,
        competing,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_multiskill_outcome(
    domain: &str,
    min_margin: f64,
    calibration: Option<&CalibrationRuntime>,
    risk: RiskClass,
    best_sid: String,
    best_intent: String,
    best_pos: f64,
    best_neg: f64,
    best_conf: f64,
    best_thresh: f32,
    second_conf: f64,
    has_multiple: bool,
    competing: BTreeMap<String, f64>,
) -> MultiSkillDecision {
    let margin = (best_conf - second_conf).max(0.0);
    let novelty = (1.0 - best_pos).clamp(0.0, 1.0);
    let ood_rejected = best_pos < best_thresh as f64;
    let boundary_failed = best_neg >= best_pos;
    let margin_failed = has_multiple && margin < min_margin;
    let abstained = ood_rejected || boundary_failed || margin_failed;

    let reason = if ood_rejected {
        format!("OOD/low similarity ({best_pos:.3} < threshold {best_thresh:.3})")
    } else if boundary_failed {
        format!("negative boundary ({best_neg:.3}) matched or exceeded positive ({best_pos:.3})")
    } else if margin_failed {
        format!("ambiguous margin ({margin:.3} < min_margin {min_margin:.3})")
    } else {
        format!("matched active skill `{best_sid}` for intent `{best_intent}`")
    };

    let envelope = calibration.map(|cal| {
        let sum: f64 = competing.values().sum::<f64>().max(1e-9);
        let probs_for_env: BTreeMap<String, f64> = competing
            .iter()
            .map(|(k, v)| (k.clone(), v / sum))
            .collect();
        cal.envelope(
            "choice",
            best_conf,
            &probs_for_env,
            &best_intent,
            "compiled_skill",
            risk,
            serde_json::json!({
                "intent": best_intent,
                "skill_id": best_sid,
                "abstained": abstained,
                "positive_score": best_pos,
                "negative_score": best_neg,
                "margin": margin,
            }),
        )
    });

    MultiSkillDecision {
        matched: !abstained,
        skill_id: if abstained { None } else { Some(best_sid) },
        intent: if abstained { None } else { Some(best_intent) },
        domain: domain.to_string(),
        positive_score: best_pos,
        negative_score: best_neg,
        margin,
        novelty,
        ood_rejected,
        abstained,
        reason,
        competing_scores: competing,
        envelope,
    }
}

#[inline]
fn fnv1a_32_bytes(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

#[inline]
fn fnv1a_64_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Contiguous byte-packed vocabulary with 32-bit FNV-1a open-address lookup (zero query allocs).
#[derive(Debug, Clone)]
struct DomainVocabIndex {
    vocab_blob: Vec<u8>,
    vocab_offsets: Vec<u32>,
    slots: Vec<u32>,
    mask: u32,
}

impl DomainVocabIndex {
    fn from_sorted_tokens<'a, I>(tokens: I, count_hint: usize) -> Self
    where
        I: IntoIterator<Item = &'a str>,
    {
        let mut vocab_blob = Vec::with_capacity(count_hint * 10);
        let mut vocab_offsets = Vec::with_capacity(count_hint + 1);
        vocab_offsets.push(0u32);
        let mut num_tokens = 0usize;
        for tok in tokens {
            vocab_blob.extend_from_slice(tok.as_bytes());
            vocab_offsets.push(vocab_blob.len() as u32);
            num_tokens += 1;
        }
        let cap = (num_tokens * 2).max(16).next_power_of_two();
        let mask = (cap - 1) as u32;
        let mut slots = vec![u32::MAX; cap];
        for tid in 0..num_tokens {
            let s = vocab_offsets[tid] as usize;
            let e = vocab_offsets[tid + 1] as usize;
            let mut idx = (fnv1a_32_bytes(&vocab_blob[s..e]) & mask) as usize;
            while slots[idx] != u32::MAX {
                idx = (idx + 1) & (mask as usize);
            }
            slots[idx] = tid as u32;
        }
        Self {
            vocab_blob,
            vocab_offsets,
            slots,
            mask,
        }
    }

    #[inline]
    fn lookup(&self, token: &[u8]) -> Option<u32> {
        if self.vocab_offsets.len() <= 1 || self.slots.is_empty() {
            return None;
        }
        let mut idx = (fnv1a_32_bytes(token) & self.mask) as usize;
        loop {
            let tid = self.slots[idx];
            if tid == u32::MAX {
                return None;
            }
            let s = self.vocab_offsets[tid as usize] as usize;
            let e = self.vocab_offsets[tid as usize + 1] as usize;
            if &self.vocab_blob[s..e] == token {
                return Some(tid);
            }
            idx = (idx + 1) & (self.mask as usize);
        }
    }

    fn ram_bytes(&self) -> usize {
        self.vocab_blob.len()
            + self.vocab_offsets.len() * std::mem::size_of::<u32>()
            + self.slots.len() * std::mem::size_of::<u32>()
    }
}

#[derive(Debug, Clone)]
struct ProtoSkillIndex {
    vocab: DomainVocabIndex,
    skill_ids: Vec<String>,
    intents: Vec<String>,
    thresholds: Vec<f32>,
    sorted_skill_order: Vec<u32>,
    pos_head: Vec<u32>,
    pos_skill: Vec<u32>,
    pos_weight: Vec<f32>,
    neg_head: Vec<u32>,
    neg_proto: Vec<u32>,
    neg_weight: Vec<f32>,
    neg_owner_skill: Vec<u32>,
}

impl ProtoSkillIndex {
    fn build(skills: &[&CompiledSkill]) -> Self {
        let n = skills.len();
        let mut skill_ids = Vec::with_capacity(n);
        let mut intents = Vec::with_capacity(n);
        let mut thresholds = Vec::with_capacity(n);

        let mut per_skill_pos: Vec<Vec<(String, f32)>> = Vec::with_capacity(n);
        let mut neg_owners: Vec<u32> = Vec::new();
        let mut per_neg: Vec<Vec<(String, f32)>> = Vec::new();
        let mut vocab_map: BTreeMap<String, u32> = BTreeMap::new();

        for (s_idx, sk) in skills.iter().enumerate() {
            skill_ids.push(sk.skill_id.clone());
            intents.push(sk.intent.clone());
            thresholds.push(sk.decision_threshold);

            let mut pmap: BTreeMap<&str, f32> = BTreeMap::new();
            for (tok, w) in &sk.positive_prototype {
                pmap.insert(tok.as_str(), *w);
            }
            let mut pvec = Vec::with_capacity(pmap.len());
            for (tok, w) in pmap {
                vocab_map.entry(tok.to_string()).or_insert(0);
                pvec.push((tok.to_string(), w));
            }
            per_skill_pos.push(pvec);

            for proto in sk.negative_prototypes.values() {
                let mut nmap: BTreeMap<&str, f32> = BTreeMap::new();
                for (tok, w) in proto {
                    nmap.insert(tok.as_str(), *w);
                }
                let mut nvec = Vec::with_capacity(nmap.len());
                for (tok, w) in nmap {
                    vocab_map.entry(tok.to_string()).or_insert(0);
                    nvec.push((tok.to_string(), w));
                }
                neg_owners.push(s_idx as u32);
                per_neg.push(nvec);
            }
        }

        let num_vocab = vocab_map.len();
        for (id, slot) in vocab_map.values_mut().enumerate() {
            *slot = id as u32;
        }
        let vocab =
            DomainVocabIndex::from_sorted_tokens(vocab_map.keys().map(String::as_str), num_vocab);

        let mut pos_counts = vec![0u32; num_vocab];
        for pv in &per_skill_pos {
            for (tok, _) in pv {
                let tid = vocab_map[tok] as usize;
                pos_counts[tid] += 1;
            }
        }
        let mut pos_head = Vec::with_capacity(num_vocab + 1);
        let mut p_acc = 0u32;
        for &c in &pos_counts {
            pos_head.push(p_acc);
            p_acc += c;
        }
        pos_head.push(p_acc);

        let mut pos_skill = vec![0u32; p_acc as usize];
        let mut pos_weight = vec![0.0f32; p_acc as usize];
        let mut pos_cur = pos_head[..num_vocab].to_vec();
        for (s_idx, pv) in per_skill_pos.iter().enumerate() {
            for (tok, w) in pv {
                let tid = vocab_map[tok] as usize;
                let dst = pos_cur[tid] as usize;
                pos_cur[tid] += 1;
                pos_skill[dst] = s_idx as u32;
                pos_weight[dst] = *w;
            }
        }

        let mut neg_counts = vec![0u32; num_vocab];
        for nv in &per_neg {
            for (tok, _) in nv {
                let tid = vocab_map[tok] as usize;
                neg_counts[tid] += 1;
            }
        }
        let mut neg_head = Vec::with_capacity(num_vocab + 1);
        let mut n_acc = 0u32;
        for &c in &neg_counts {
            neg_head.push(n_acc);
            n_acc += c;
        }
        neg_head.push(n_acc);

        let mut neg_proto = vec![0u32; n_acc as usize];
        let mut neg_weight = vec![0.0f32; n_acc as usize];
        let mut neg_cur = neg_head[..num_vocab].to_vec();
        for (neg_id, nv) in per_neg.iter().enumerate() {
            for (tok, w) in nv {
                let tid = vocab_map[tok] as usize;
                let dst = neg_cur[tid] as usize;
                neg_cur[tid] += 1;
                neg_proto[dst] = neg_id as u32;
                neg_weight[dst] = *w;
            }
        }

        let mut sorted_skill_order: Vec<u32> = (0..n as u32).collect();
        sorted_skill_order.sort_by(|&a, &b| intents[a as usize].cmp(&intents[b as usize]));

        Self {
            vocab,
            skill_ids,
            intents,
            thresholds,
            sorted_skill_order,
            pos_head,
            pos_skill,
            pos_weight,
            neg_head,
            neg_proto,
            neg_weight,
            neg_owner_skill: neg_owners,
        }
    }

    fn ram_bytes(&self) -> usize {
        self.vocab.ram_bytes()
            + self.skill_ids.iter().map(|s| s.capacity()).sum::<usize>()
            + self.intents.iter().map(|s| s.capacity()).sum::<usize>()
            + self.thresholds.len() * std::mem::size_of::<f32>()
            + self.sorted_skill_order.len() * std::mem::size_of::<u32>()
            + (self.pos_head.len()
                + self.pos_skill.len()
                + self.neg_head.len()
                + self.neg_proto.len()
                + self.neg_owner_skill.len())
                * std::mem::size_of::<u32>()
            + (self.pos_weight.len() + self.neg_weight.len()) * std::mem::size_of::<f32>()
    }
}

#[derive(Debug, Clone)]
struct IndexedSparseStudent {
    config: SparseFeatureConfig,
    vocab: DomainVocabIndex,
    idf: Vec<f32>,
    classes: Vec<String>,
    class_to_idx: HashMap<String, usize>,
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl IndexedSparseStudent {
    fn from_classifier(clf: &SparseLinearClassifier) -> Self {
        let mut pairs: Vec<(&str, usize)> = clf
            .vectorizer
            .vocab
            .iter()
            .map(|(k, &v)| (k.as_str(), v))
            .collect();
        pairs.sort_by_key(|a| a.1);
        let num_feat = pairs.len();
        let mut idf = Vec::with_capacity(num_feat);
        for &(_, orig_idx) in &pairs {
            idf.push(clf.vectorizer.idf.get(orig_idx).copied().unwrap_or(1.0));
        }
        let vocab = DomainVocabIndex::from_sorted_tokens(pairs.iter().map(|(k, _)| *k), num_feat);
        let class_to_idx: HashMap<String, usize> = clf
            .classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.clone(), i))
            .collect();
        Self {
            config: clf.vectorizer.config.clone(),
            vocab,
            idf,
            classes: clf.classes.clone(),
            class_to_idx,
            weights: clf.weights.clone(),
            bias: clf.bias.clone(),
        }
    }

    fn matches_classifier(&self, clf: &SparseLinearClassifier) -> bool {
        self.classes == clf.classes
            && self.weights.len() == clf.weights.len()
            && self.bias == clf.bias
            && self.config.mode == clf.vectorizer.config.mode
            && self.config.sublinear_tf == clf.vectorizer.config.sublinear_tf
            && self.weights == clf.weights
    }

    fn predict_probs_into(
        &self,
        text: &str,
        probs_out: &mut Vec<f64>,
        idx_scratch: &mut Vec<usize>,
    ) {
        let k = self.classes.len();
        probs_out.clear();
        if k == 0 {
            return;
        }
        let tokens = extract_sparse_tokens(text, &self.config);
        idx_scratch.clear();
        for tok in tokens {
            if let Some(tid) = self.vocab.lookup(tok.as_bytes()) {
                idx_scratch.push(tid as usize);
            }
        }
        idx_scratch.sort_unstable();

        probs_out.reserve(k);
        for &b in &self.bias {
            probs_out.push(b as f64);
        }

        // Accumulate L2-normalized TF-IDF into logits without HashMap allocation.
        let mut active: Vec<(usize, f32)> = Vec::with_capacity(idx_scratch.len());
        let mut norm_sq = 0.0f32;
        let mut i = 0usize;
        while i < idx_scratch.len() {
            let tid = idx_scratch[i];
            let mut count = 1usize;
            while i + count < idx_scratch.len() && idx_scratch[i + count] == tid {
                count += 1;
            }
            let tf = count as f32;
            let tf_w = if self.config.sublinear_tf {
                1.0 + tf.ln()
            } else {
                tf
            };
            let w = tf_w * self.idf[tid];
            norm_sq += w * w;
            active.push((tid, w));
            i += count;
        }
        let norm = norm_sq.sqrt();
        if norm > 1e-12 {
            let inv_norm = 1.0f64 / norm as f64;
            for &(col, val) in &active {
                let offset = col * k;
                let vf = val as f64 * inv_norm;
                for (slot, &w) in probs_out.iter_mut().zip(&self.weights[offset..offset + k]) {
                    *slot += (w as f64) * vf;
                }
            }
        }

        let max_l = probs_out.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut sum = 0.0f64;
        for z in probs_out.iter_mut() {
            let e = (*z - max_l).exp();
            *z = e;
            sum += e;
        }
        let denom = sum.max(1e-15);
        for z in probs_out.iter_mut() {
            *z /= denom;
        }
    }

    fn ram_bytes(&self) -> usize {
        self.vocab.ram_bytes()
            + self.idf.len() * std::mem::size_of::<f32>()
            + self.classes.iter().map(|s| s.capacity()).sum::<usize>()
            + self.weights.len() * std::mem::size_of::<f32>()
            + self.bias.len() * std::mem::size_of::<f32>()
    }
}

#[derive(Debug, Clone)]
struct StudentSkillRef {
    group_idx: usize,
    class_idx: Option<usize>,
    skill_id: String,
    intent: String,
    threshold: f32,
}

#[derive(Default)]
struct DomainEvalScratch {
    q_blob: Vec<u8>,
    q_terms: Vec<(u64, u32, u16, f32)>,
    q_resolved: Vec<(u32, f32)>,
    pos_cos: Vec<f32>,
    pos_shared: Vec<f32>,
    pos_seen: Vec<u32>,
    touched_pos: Vec<u32>,
    neg_cos: Vec<f32>,
    neg_shared: Vec<f32>,
    neg_seen: Vec<u32>,
    touched_neg: Vec<u32>,
    neg_max: Vec<f32>,
    neg_max_seen: Vec<u32>,
    touched_neg_skills: Vec<u32>,
    stamp: u32,
    student_probs: Vec<f64>,
    student_tids: Vec<usize>,
}

impl DomainEvalScratch {
    fn prepare(&mut self, num_skills: usize, num_negs: usize) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.pos_seen.fill(0);
            self.neg_seen.fill(0);
            self.neg_max_seen.fill(0);
            self.stamp = 1;
        }
        if self.pos_seen.len() < num_skills {
            self.pos_cos.resize(num_skills, 0.0);
            self.pos_shared.resize(num_skills, 0.0);
            self.pos_seen.resize(num_skills, 0);
            self.neg_max.resize(num_skills, 0.0);
            self.neg_max_seen.resize(num_skills, 0);
        }
        if self.neg_seen.len() < num_negs {
            self.neg_cos.resize(num_negs, 0.0);
            self.neg_shared.resize(num_negs, 0.0);
            self.neg_seen.resize(num_negs, 0);
        }
        self.touched_pos.clear();
        self.touched_neg.clear();
        self.touched_neg_skills.clear();
    }

    #[inline]
    fn push_raw_feature(&mut self, prefix: &[u8], token: &[u8], weight: f32) {
        let start = self.q_blob.len() as u32;
        if !prefix.is_empty() {
            self.q_blob.extend_from_slice(prefix);
        }
        self.q_blob.extend_from_slice(token);
        let len = (self.q_blob.len() - start as usize) as u16;
        let h = fnv1a_64_bytes(&self.q_blob[start as usize..start as usize + len as usize]);
        self.q_terms.push((h, start, len, weight));
    }
}

thread_local! {
    static DOMAIN_EVAL_SCRATCH: RefCell<DomainEvalScratch> = RefCell::new(DomainEvalScratch::default());
}

/// Pre-indexed column-major CSR domain skill evaluator eliminating per-query
/// `BTreeMap` allocations and redundant tokenization across `1..1,000+` compiled skills (V7 P3).
#[derive(Debug, Clone)]
pub struct CompiledDomainIndex {
    domain: String,
    total_active: usize,
    proto: Option<ProtoSkillIndex>,
    student_groups: Vec<IndexedSparseStudent>,
    student_skills: Vec<StudentSkillRef>,
    /// V8 massive index: adaptive retrieval for large prototype banks.
    massive: Option<Arc<DomainIndexSet>>,
    retrieval_mode: RetrievalMode,
}

impl CompiledDomainIndex {
    /// Build with the default adaptive retrieval policy ([`RetrievalMode::Auto`]).
    pub fn build(domain: impl Into<String>, skills: &[CompiledSkill]) -> Self {
        Self::build_with_retrieval(domain, skills, RetrievalMode::Auto)
    }

    /// Build with an explicit retrieval policy. `ExactScan` reproduces the
    /// V7 exhaustive evaluation; `MassiveApproximate` forces the V8 two-stage
    /// path even for small banks (used for differential testing).
    pub fn build_with_retrieval(
        domain: impl Into<String>,
        skills: &[CompiledSkill],
        mode: RetrievalMode,
    ) -> Self {
        let domain = domain.into();
        let mut active_proto: Vec<&CompiledSkill> = Vec::new();
        let mut student_groups: Vec<IndexedSparseStudent> = Vec::new();
        let mut student_skills: Vec<StudentSkillRef> = Vec::new();

        for sk in skills {
            if sk.revoked || sk.lifecycle_state != "active" {
                continue;
            }
            if let Some(student) = &sk.sparse_student {
                let g_idx = if let Some(existing) = student_groups
                    .iter()
                    .position(|g| g.matches_classifier(student))
                {
                    existing
                } else {
                    student_groups.push(IndexedSparseStudent::from_classifier(student));
                    student_groups.len() - 1
                };
                let c_idx = student_groups[g_idx].class_to_idx.get(&sk.intent).copied();
                student_skills.push(StudentSkillRef {
                    group_idx: g_idx,
                    class_idx: c_idx,
                    skill_id: sk.skill_id.clone(),
                    intent: sk.intent.clone(),
                    threshold: sk.decision_threshold,
                });
            } else {
                active_proto.push(sk);
            }
        }

        let total_active = active_proto.len() + student_skills.len();
        let proto = if active_proto.is_empty() {
            None
        } else {
            Some(ProtoSkillIndex::build(&active_proto))
        };

        let massive = if active_proto.is_empty() || !student_skills.is_empty() {
            None
        } else {
            let engage = match mode {
                RetrievalMode::ExactScan => false,
                RetrievalMode::Auto => total_active >= MASSIVE_INDEX_MIN_SKILLS,
                RetrievalMode::Approximate => true,
            };
            if engage {
                DomainIndexSet::build(&domain, Arc::new(skills.to_vec()), mode).map(Arc::new)
            } else {
                None
            }
        };

        Self {
            domain,
            total_active,
            proto,
            student_groups,
            student_skills,
            massive,
            retrieval_mode: mode,
        }
    }

    pub fn active_len(&self) -> usize {
        self.total_active
    }

    /// Retrieval policy actually in force for this index.
    pub fn retrieval_mode(&self) -> &'static str {
        if self.massive.is_some() {
            self.retrieval_mode.as_str()
        } else {
            "exhaustive"
        }
    }

    /// `true` when this index answers queries through the two-stage V8 path.
    pub fn massive_index_active(&self) -> bool {
        self.massive.is_some()
    }

    /// Inspect the candidate shortlist produced for `text` by stage 1 of the
    /// massive index (diagnostics and differential evaluation only).
    pub fn probe_retrieval(&self, text: &str) -> Option<RetrievalProbe> {
        self.massive.as_ref().map(|m| m.probe(text))
    }

    /// Index position of an active skill id (`None` for unknown/revoked ids).
    pub fn skill_index_of(&self, skill_id: &str) -> Option<u32> {
        self.massive.as_ref()?.skill_index_of(skill_id)
    }

    pub fn total_ram_bytes(&self) -> usize {
        self.domain.capacity()
            + self.proto.as_ref().map(|p| p.ram_bytes()).unwrap_or(0)
            + self
                .student_groups
                .iter()
                .map(|g| g.ram_bytes())
                .sum::<usize>()
            + self.student_skills.len() * std::mem::size_of::<StudentSkillRef>()
            + self.massive.as_ref().map(|m| m.ram_bytes()).unwrap_or(0)
    }

    /// High-throughput zero-allocation query evaluation across all active indexed skills.
    pub fn evaluate(
        &self,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> MultiSkillDecision {
        if self.total_active == 0 {
            return MultiSkillDecision {
                matched: false,
                skill_id: None,
                intent: None,
                domain: self.domain.clone(),
                positive_score: 0.0,
                negative_score: 0.0,
                margin: 0.0,
                novelty: 1.0,
                ood_rejected: true,
                abstained: true,
                reason: "no active non-revoked skills".to_string(),
                competing_scores: BTreeMap::new(),
                envelope: None,
            };
        }

        if let Some(massive) = &self.massive {
            return massive.evaluate(text, min_margin, calibration, risk);
        }

        DOMAIN_EVAL_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let scratch = &mut *scratch;
            let include_all_competing = self.total_active <= 32;
            let mut competing: BTreeMap<String, f64> = BTreeMap::new();

            let mut best_sid = String::new();
            let mut best_intent = String::new();
            let mut best_pos = 0.0f64;
            let mut best_neg = 0.0f64;
            let mut best_conf = -1.0f64;
            let mut best_thresh = 0.0f32;
            let mut second_conf = -1.0f64;

            let update_top2 = |sid: &str,
                               intent: &str,
                               pos: f64,
                               neg: f64,
                               conf: f64,
                               thresh: f32,
                               best_sid: &mut String,
                               best_intent: &mut String,
                               best_pos: &mut f64,
                               best_neg: &mut f64,
                               best_conf: &mut f64,
                               best_thresh: &mut f32,
                               second_conf: &mut f64| {
                let beats_best = conf > *best_conf
                    || ((conf - *best_conf).abs() == 0.0
                        && (*best_conf < 0.0 || intent < best_intent.as_str()));
                if beats_best {
                    if *best_conf >= 0.0 {
                        *second_conf = *best_conf;
                    }
                    *best_sid = sid.to_string();
                    *best_intent = intent.to_string();
                    *best_pos = pos;
                    *best_neg = neg;
                    *best_conf = conf;
                    *best_thresh = thresh;
                } else if conf > *second_conf {
                    *second_conf = conf;
                }
            };

            if let Some(proto) = &self.proto {
                let num_skills = proto.skill_ids.len();
                let num_negs = proto.neg_owner_skill.len();
                scratch.prepare(num_skills, num_negs);
                scratch.q_blob.clear();
                scratch.q_terms.clear();
                scratch.q_resolved.clear();

                let masked = mask_entities(text);
                for token in crate::learner::tokenize(&masked) {
                    if token.chars().count() >= 6 {
                        let end_byte = token
                            .char_indices()
                            .nth(5)
                            .map(|(i, _)| i)
                            .unwrap_or(token.len());
                        scratch.push_raw_feature(b"#", &token.as_bytes()[..end_byte], 0.6);
                    }
                    scratch.push_raw_feature(b"", token.as_bytes(), 1.0);
                }

                let mut total_q = 0.0f32;
                if !scratch.q_terms.is_empty() {
                    let blob = &scratch.q_blob;
                    scratch.q_terms.sort_unstable_by(|a, b| {
                        a.0.cmp(&b.0).then_with(|| {
                            let sa = &blob[a.1 as usize..a.1 as usize + a.2 as usize];
                            let sb = &blob[b.1 as usize..b.1 as usize + b.2 as usize];
                            sa.cmp(sb)
                        })
                    });

                    // Collapse identical features in-place and compute L2 norm.
                    let mut write_idx = 0usize;
                    let mut norm_sq = 0.0f32;
                    let mut read_idx = 0usize;
                    while read_idx < scratch.q_terms.len() {
                        let base = scratch.q_terms[read_idx];
                        let mut sum_w = base.3;
                        let base_slice =
                            &scratch.q_blob[base.1 as usize..base.1 as usize + base.2 as usize];
                        let mut next = read_idx + 1;
                        while next < scratch.q_terms.len() && scratch.q_terms[next].0 == base.0 {
                            let cand = scratch.q_terms[next];
                            let cand_slice =
                                &scratch.q_blob[cand.1 as usize..cand.1 as usize + cand.2 as usize];
                            if cand_slice == base_slice {
                                sum_w += cand.3;
                                next += 1;
                            } else {
                                break;
                            }
                        }
                        norm_sq += sum_w * sum_w;
                        scratch.q_terms[write_idx] = (base.0, base.1, base.2, sum_w);
                        write_idx += 1;
                        read_idx = next;
                    }
                    scratch.q_terms.truncate(write_idx);

                    let norm = norm_sq.sqrt();
                    let inv_norm = if norm > 1e-12 { 1.0 / norm } else { 1.0 };
                    for &(_h, start, len, raw_w) in &scratch.q_terms {
                        let qw = raw_w * inv_norm;
                        total_q += qw;
                        if let Some(tid) = proto
                            .vocab
                            .lookup(&scratch.q_blob[start as usize..start as usize + len as usize])
                        {
                            scratch.q_resolved.push((tid, qw));
                        }
                    }
                }

                let stamp = scratch.stamp;
                if total_q > 1e-12 {
                    for &(tid, qw) in &scratch.q_resolved {
                        let t_idx = tid as usize;
                        let p_start = proto.pos_head[t_idx] as usize;
                        let p_end = proto.pos_head[t_idx + 1] as usize;
                        for idx in p_start..p_end {
                            let s_idx = proto.pos_skill[idx] as usize;
                            if scratch.pos_seen[s_idx] != stamp {
                                scratch.pos_seen[s_idx] = stamp;
                                scratch.pos_cos[s_idx] = 0.0;
                                scratch.pos_shared[s_idx] = 0.0;
                                scratch.touched_pos.push(s_idx as u32);
                            }
                            scratch.pos_cos[s_idx] += qw * proto.pos_weight[idx];
                            scratch.pos_shared[s_idx] += qw;
                        }

                        let n_start = proto.neg_head[t_idx] as usize;
                        let n_end = proto.neg_head[t_idx + 1] as usize;
                        for idx in n_start..n_end {
                            let n_id = proto.neg_proto[idx] as usize;
                            if scratch.neg_seen[n_id] != stamp {
                                scratch.neg_seen[n_id] = stamp;
                                scratch.neg_cos[n_id] = 0.0;
                                scratch.neg_shared[n_id] = 0.0;
                                scratch.touched_neg.push(n_id as u32);
                            }
                            scratch.neg_cos[n_id] += qw * proto.neg_weight[idx];
                            scratch.neg_shared[n_id] += qw;
                        }
                    }

                    for &n_id_u32 in &scratch.touched_neg {
                        let n_id = n_id_u32 as usize;
                        let cos = scratch.neg_cos[n_id].clamp(0.0, 1.0);
                        let cov = (scratch.neg_shared[n_id] / total_q).clamp(0.0, 1.0);
                        let sim = (0.55 * cos + 0.45 * cov).clamp(0.0, 1.0);
                        let owner = proto.neg_owner_skill[n_id] as usize;
                        if scratch.neg_max_seen[owner] != stamp {
                            scratch.neg_max_seen[owner] = stamp;
                            scratch.neg_max[owner] = sim;
                            scratch.touched_neg_skills.push(owner as u32);
                        } else if sim > scratch.neg_max[owner] {
                            scratch.neg_max[owner] = sim;
                        }
                    }
                }

                for &s_idx_u32 in &scratch.touched_pos {
                    let s_idx = s_idx_u32 as usize;
                    let cos = scratch.pos_cos[s_idx].clamp(0.0, 1.0);
                    let cov = if total_q <= 1e-12 {
                        0.0
                    } else {
                        (scratch.pos_shared[s_idx] / total_q).clamp(0.0, 1.0)
                    };
                    let pos = (0.55 * cos + 0.45 * cov).clamp(0.0, 1.0) as f64;
                    let neg = if scratch.neg_max_seen[s_idx] == stamp {
                        scratch.neg_max[s_idx] as f64
                    } else {
                        0.0
                    };
                    let conf = (pos - 0.5 * neg).clamp(0.0, 1.0);
                    let intent = &proto.intents[s_idx];
                    competing.insert(intent.clone(), conf);
                    update_top2(
                        &proto.skill_ids[s_idx],
                        intent,
                        pos,
                        neg,
                        conf,
                        proto.thresholds[s_idx],
                        &mut best_sid,
                        &mut best_intent,
                        &mut best_pos,
                        &mut best_neg,
                        &mut best_conf,
                        &mut best_thresh,
                        &mut second_conf,
                    );
                }

                // Untouched prototype skills have `pos = 0.0`, hence `conf = 0.0`.
                // Preserve exact tie-breaking order and `competing_scores` parity for small banks.
                if include_all_competing {
                    for s_idx in 0..num_skills {
                        if scratch.pos_seen[s_idx] != stamp {
                            let intent = &proto.intents[s_idx];
                            competing.entry(intent.clone()).or_insert(0.0);
                            update_top2(
                                &proto.skill_ids[s_idx],
                                intent,
                                0.0,
                                0.0,
                                0.0,
                                proto.thresholds[s_idx],
                                &mut best_sid,
                                &mut best_intent,
                                &mut best_pos,
                                &mut best_neg,
                                &mut best_conf,
                                &mut best_thresh,
                                &mut second_conf,
                            );
                        }
                    }
                } else {
                    for &ord_idx_u32 in proto.sorted_skill_order.iter().take(2) {
                        let s_idx = ord_idx_u32 as usize;
                        if scratch.pos_seen[s_idx] != stamp {
                            let intent = &proto.intents[s_idx];
                            update_top2(
                                &proto.skill_ids[s_idx],
                                intent,
                                0.0,
                                0.0,
                                0.0,
                                proto.thresholds[s_idx],
                                &mut best_sid,
                                &mut best_intent,
                                &mut best_pos,
                                &mut best_neg,
                                &mut best_conf,
                                &mut best_thresh,
                                &mut second_conf,
                            );
                        }
                    }
                }
            }

            if !self.student_skills.is_empty() {
                let mut group_probs: Vec<(Vec<f64>, f64, usize, f64)> =
                    Vec::with_capacity(self.student_groups.len());
                for grp in &self.student_groups {
                    let mut tids = std::mem::take(&mut scratch.student_tids);
                    let mut probs = std::mem::take(&mut scratch.student_probs);
                    grp.predict_probs_into(text, &mut probs, &mut tids);
                    scratch.student_tids = tids;
                    let mut max1 = 0.0f64;
                    let mut max1_idx = 0usize;
                    let mut max2 = 0.0f64;
                    for (ci, &p) in probs.iter().enumerate() {
                        if p > max1 {
                            max2 = max1;
                            max1 = p;
                            max1_idx = ci;
                        } else if p > max2 {
                            max2 = p;
                        }
                    }
                    group_probs.push((probs, max1, max1_idx, max2));
                }

                for sk in &self.student_skills {
                    let (probs, max1, max1_idx, max2) = &group_probs[sk.group_idx];
                    let (pos, neg) = match sk.class_idx {
                        Some(ci) => {
                            let p = probs[ci];
                            let n = if ci == *max1_idx { *max2 } else { *max1 };
                            (p, n)
                        }
                        None => (0.0, *max1),
                    };
                    if include_all_competing || pos > 1e-4 {
                        competing.insert(sk.intent.clone(), pos);
                    }
                    update_top2(
                        &sk.skill_id,
                        &sk.intent,
                        pos,
                        neg,
                        pos,
                        sk.threshold,
                        &mut best_sid,
                        &mut best_intent,
                        &mut best_pos,
                        &mut best_neg,
                        &mut best_conf,
                        &mut best_thresh,
                        &mut second_conf,
                    );
                }
            }

            let second_val = if second_conf < 0.0 { 0.0 } else { second_conf };
            build_multiskill_outcome(
                &self.domain,
                min_margin,
                calibration,
                risk,
                best_sid,
                best_intent,
                best_pos,
                best_neg,
                best_conf.max(0.0),
                best_thresh,
                second_val,
                self.total_active > 1,
                competing,
            )
        })
    }
}

// ============================================================================
// V8 / V8.1 — Massive Skill Index
//
// Two-stage evaluation for large prototype banks:
//   1. candidate generation over impact-ordered, term-major postings, visiting
//      the most selective query terms first under a bounded posting budget;
//   2. exact reranking of every candidate through a skill-major merge join,
//      including all negative prototypes of those candidates.
//
// Stage 1 is approximate by construction: it may leave skills unvisited, so
// V8.1 separates three policies that V8.0 conflated:
//
//   ExactPreserving (Auto)  expand the shortlist until the decision is
//                           *provably* identical to exhaustive evaluation;
//   Approximate             never expand; treat the unseen-candidate bound as
//                           the runner-up (measurable coverage loss, opt-in);
//   Full / ExactScan        evaluate every active skill (reference semantics).
//
// The bound that makes ExactPreserving sound: a skill absent from every
// considered posting list contributes nothing from the considered terms, so
// only the skipped terms can lift it.
// ============================================================================

/// Active prototype-skill count above which adaptive retrieval engages.
pub const MASSIVE_INDEX_MIN_SKILLS: usize = 64;

/// Segment count above which an incremental update also compacts the index.
pub const AUTO_COMPACT_SEGMENTS: usize = 64;

/// Bounded number of competing skills retained as decision evidence.
pub const COMPETING_EVIDENCE_LIMIT: usize = 8;

/// Retrieval policy for [`CompiledDomainIndex`] / [`IncrementalDomainIndex`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetrievalMode {
    /// Exact-preserving: selective retrieval that expands until the decision is
    /// provably identical to an exhaustive scan. Default.
    Auto,
    /// Always evaluate every active skill (V7 behaviour, exhaustive reference).
    ExactScan,
    /// Bounded shortlist, no expansion. Faster, but may abstain on inputs where
    /// exhaustive evaluation would decide. Must be selected explicitly.
    Approximate,
}

impl RetrievalMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            RetrievalMode::Auto => "auto",
            RetrievalMode::ExactScan => "exact_scan",
            RetrievalMode::Approximate => "approximate",
        }
    }

    /// Whether the mode must reproduce exhaustive decision semantics.
    pub fn preserves_exactness(self) -> bool {
        !matches!(self, RetrievalMode::Approximate)
    }

    fn segment_policy(self) -> SegmentPolicy {
        match self {
            RetrievalMode::Auto => SegmentPolicy::ExactPreserving,
            RetrievalMode::ExactScan => SegmentPolicy::Full,
            RetrievalMode::Approximate => SegmentPolicy::Approximate,
        }
    }
}

/// Per-query diagnostics for the retrieval stage.
#[derive(Debug, Clone, Copy, Default)]
pub struct RetrievalStats {
    pub skill_count: u32,
    pub posting_budget: u32,
    pub terms_available: u32,
    pub terms_used: u32,
    pub terms_skipped: u32,
    pub postings_traversed: u32,
    pub candidates: u32,
    /// `true` when every active skill was evaluated (no shortlist pruning).
    pub fully_evaluated: bool,
    /// `true` when the shortlist had to be expanded beyond the posting budget.
    pub expanded: bool,
}

impl RetrievalStats {
    fn merge_into(&mut self, other: &RetrievalStats) {
        self.skill_count += other.skill_count;
        self.posting_budget = self.posting_budget.max(other.posting_budget);
        self.terms_available = self.terms_available.max(other.terms_available);
        self.terms_used += other.terms_used;
        self.terms_skipped += other.terms_skipped;
        self.postings_traversed += other.postings_traversed;
        self.candidates += other.candidates;
        self.fully_evaluated &= other.fully_evaluated;
        self.expanded |= other.expanded;
    }
}

/// Result of inspecting the stage-1 candidate shortlist for one query.
#[derive(Debug, Clone, Default)]
pub struct RetrievalProbe {
    pub stats: RetrievalStats,
    pub candidates: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SegmentPolicy {
    ExactPreserving,
    Approximate,
    Full,
}

impl SegmentPolicy {
    fn allows_expansion(self) -> bool {
        matches!(self, SegmentPolicy::ExactPreserving)
    }
}

/// Raw (pre-decision) evaluation of one segment. Kept separate from
/// [`MultiSkillDecision`] so segments can be merged without losing the scores
/// that drive the margin test.
#[derive(Debug, Clone)]
pub(crate) struct MassiveOutcome {
    pub skill_id: String,
    pub intent: String,
    pub pos: f64,
    pub neg: f64,
    pub conf: f64,
    pub threshold: f32,
    /// Runner-up confidence: exact when `second_exact`, otherwise a sound upper
    /// bound over every skill this segment did not evaluate.
    pub second: f64,
    pub second_exact: bool,
    pub competing: Vec<(String, f64)>,
    pub stats: RetrievalStats,
}

impl MassiveOutcome {
    fn beats(&self, other: &MassiveOutcome) -> bool {
        if self.conf > other.conf {
            return true;
        }
        if (self.conf - other.conf).abs() != 0.0 {
            return false;
        }
        if self.intent != other.intent {
            return self.intent < other.intent;
        }
        self.skill_id < other.skill_id
    }

    /// Merge two segment outcomes. The loser's winner becomes a runner-up.
    fn merge(self, other: MassiveOutcome) -> MassiveOutcome {
        let (winner, loser) = if other.beats(&self) {
            (other, self)
        } else {
            (self, other)
        };
        let mut merged = winner;
        merged.second = merged.second.max(loser.conf).max(loser.second);
        merged.second_exact = merged.second_exact && loser.second_exact;
        merged.stats.merge_into(&loser.stats);
        let mut competing = merged.competing;
        competing.extend(loser.competing);
        competing.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        competing.dedup_by(|a, b| a.0 == b.0);
        competing.truncate(COMPETING_EVIDENCE_LIMIT);
        merged.competing = competing;
        merged
    }
}

/// Accumulated scoring state for one segment evaluation.
struct ScoreState {
    skill_id: String,
    intent: String,
    pos: f64,
    neg: f64,
    conf: f64,
    threshold: f32,
    second: f64,
    evidence: Vec<(u32, f64)>,
}

impl ScoreState {
    fn new() -> Self {
        Self {
            skill_id: String::new(),
            intent: String::new(),
            pos: 0.0,
            neg: 0.0,
            conf: -1.0,
            threshold: 0.0,
            second: -1.0,
            evidence: Vec::new(),
        }
    }

    /// Record one scored skill. Skill metadata (id, intent, threshold) is read
    /// from the index so the signature stays small.
    fn push(&mut self, index: &MassiveProtoIndex, s: usize, pos: f64, neg: f64, conf: f64) {
        let skill_id = index.skill_ids[s].as_str();
        let intent = index.intents[s].as_str();
        let threshold = index.thresholds[s];
        if conf > 0.0 {
            self.evidence.push((s as u32, conf));
            if self.evidence.len() >= 2 * COMPETING_EVIDENCE_LIMIT {
                self.evidence.sort_by(|a, b| {
                    b.1.partial_cmp(&a.1)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.0.cmp(&b.0))
                });
                self.evidence.truncate(COMPETING_EVIDENCE_LIMIT);
            }
        }

        let beats_best = conf > self.conf
            || ((conf - self.conf).abs() == 0.0
                && (self.conf < 0.0 || intent < self.intent.as_str()));
        if beats_best {
            if self.conf >= 0.0 {
                self.second = self.conf;
            }
            self.skill_id = skill_id.to_string();
            self.intent = intent.to_string();
            self.pos = pos;
            self.neg = neg;
            self.conf = conf;
            self.threshold = threshold;
        } else if conf > self.second {
            self.second = conf;
        }
    }

    /// Skills that scored nothing still resolve deterministically: the
    /// alphabetical head seeds the top-2 exactly as the exhaustive path does.
    fn seed_zero_order(&mut self, index: &MassiveProtoIndex) {
        for &ord in index.sorted_skill_order.iter().take(2) {
            let s = ord as usize;
            if self.conf >= 0.0 && self.second >= 0.0 {
                break;
            }
            self.push(index, s, 0.0, 0.0, 0.0);
        }
    }
}

#[derive(Default)]
struct MassiveScratch {
    q_blob: Vec<u8>,
    q_terms: Vec<(u64, u32, u16, f32)>,
    q_resolved: Vec<(u32, f32)>,
    order: Vec<(u32, u32, f32)>,
    cand_stamp: Vec<u32>,
    candidates: Vec<u32>,
    stamp: u32,
}

thread_local! {
    static MASSIVE_EVAL_SCRATCH: RefCell<MassiveScratch> = RefCell::new(MassiveScratch::default());
}

#[inline]
fn push_query_feature(
    blob: &mut Vec<u8>,
    terms: &mut Vec<(u64, u32, u16, f32)>,
    prefix: &[u8],
    token: &[u8],
    weight: f32,
) {
    let start = blob.len() as u32;
    if !prefix.is_empty() {
        blob.extend_from_slice(prefix);
    }
    blob.extend_from_slice(token);
    let len = (blob.len() - start as usize) as u16;
    let h = fnv1a_64_bytes(&blob[start as usize..start as usize + len as usize]);
    terms.push((h, start, len, weight));
}

#[inline]
fn is_shadowed(shadow: Option<&[u32]>, skill: u32) -> bool {
    match shadow {
        Some(sh) => !sh.is_empty() && sh.binary_search(&skill).is_ok(),
        None => false,
    }
}

/// Impact-ordered term-major postings + skill-major postings for exact reranking.
#[derive(Debug, Clone)]
struct MassiveProtoIndex {
    vocab: DomainVocabIndex,
    skill_ids: Vec<String>,
    intents: Vec<String>,
    thresholds: Vec<f32>,
    sorted_skill_order: Vec<u32>,
    id_order: Vec<u32>,
    term_fanout: Vec<u32>,
    term_max_weight: Vec<f32>,
    term_head: Vec<u32>,
    term_skill: Vec<u32>,
    term_weight: Vec<f32>,
    skill_head: Vec<u32>,
    skill_term: Vec<u32>,
    skill_weight: Vec<f32>,
    skill_neg_head: Vec<u32>,
    neg_proto_head: Vec<u32>,
    neg_term: Vec<u32>,
    neg_weight: Vec<f32>,
    posting_budget: usize,
}

impl MassiveProtoIndex {
    fn build(skills: &[&CompiledSkill]) -> Self {
        let n = skills.len();
        let mut vocab_map: BTreeMap<String, u32> = BTreeMap::new();
        let mut skill_ids = Vec::with_capacity(n);
        let mut intents = Vec::with_capacity(n);
        let mut thresholds = Vec::with_capacity(n);
        let mut pos_tokens: Vec<Vec<(String, f32)>> = Vec::with_capacity(n);
        let mut neg_protos: Vec<Vec<(String, f32)>> = Vec::new();
        let mut skill_neg_head: Vec<u32> = Vec::with_capacity(n + 1);
        skill_neg_head.push(0);

        for sk in skills {
            skill_ids.push(sk.skill_id.clone());
            intents.push(sk.intent.clone());
            thresholds.push(sk.decision_threshold);

            let mut pmap: BTreeMap<&str, f32> = BTreeMap::new();
            for (tok, w) in &sk.positive_prototype {
                pmap.insert(tok.as_str(), *w);
            }
            let mut pv: Vec<(String, f32)> = Vec::with_capacity(pmap.len());
            for (tok, w) in pmap {
                vocab_map.entry(tok.to_string()).or_insert(0);
                pv.push((tok.to_string(), w));
            }
            pos_tokens.push(pv);

            for proto in sk.negative_prototypes.values() {
                let mut nmap: BTreeMap<&str, f32> = BTreeMap::new();
                for (tok, w) in proto {
                    nmap.insert(tok.as_str(), *w);
                }
                let mut nv: Vec<(String, f32)> = Vec::with_capacity(nmap.len());
                for (tok, w) in nmap {
                    vocab_map.entry(tok.to_string()).or_insert(0);
                    nv.push((tok.to_string(), w));
                }
                neg_protos.push(nv);
            }
            skill_neg_head.push(neg_protos.len() as u32);
        }

        let num_vocab = vocab_map.len();
        for (id, slot) in vocab_map.values_mut().enumerate() {
            *slot = id as u32;
        }
        let vocab =
            DomainVocabIndex::from_sorted_tokens(vocab_map.keys().map(String::as_str), num_vocab);

        // Term-major positive postings (impact-ordered within each term).
        let mut term_fanout = vec![0u32; num_vocab];
        for pv in &pos_tokens {
            for (tok, _) in pv {
                term_fanout[vocab_map[tok] as usize] += 1;
            }
        }
        let mut term_head = Vec::with_capacity(num_vocab + 1);
        let mut acc = 0u32;
        for &c in &term_fanout {
            term_head.push(acc);
            acc += c;
        }
        term_head.push(acc);

        let mut term_skill = vec![0u32; acc as usize];
        let mut term_weight = vec![0.0f32; acc as usize];
        let mut cur = term_head[..num_vocab].to_vec();
        for (s_idx, pv) in pos_tokens.iter().enumerate() {
            for (tok, w) in pv {
                let tid = vocab_map[tok] as usize;
                let dst = cur[tid] as usize;
                cur[tid] += 1;
                term_skill[dst] = s_idx as u32;
                term_weight[dst] = *w;
            }
        }

        // Impact order: keep the strongest lexical evidence when a posting
        // budget truncates the traversal.
        let mut pair_buf: Vec<(f32, u32)> = Vec::new();
        for tid in 0..num_vocab {
            let s = term_head[tid] as usize;
            let e = term_head[tid + 1] as usize;
            if e - s <= 1 {
                continue;
            }
            pair_buf.clear();
            pair_buf.extend((s..e).map(|i| (term_weight[i], term_skill[i])));
            pair_buf.sort_by(|a, b| {
                b.0.partial_cmp(&a.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.cmp(&b.1))
            });
            for (offset, &(w, sk)) in pair_buf.iter().enumerate() {
                term_weight[s + offset] = w;
                term_skill[s + offset] = sk;
            }
        }

        // Per-term maximum prototype weight: the sound upper bound for skills
        // that stage 1 never visits.
        let mut term_max_weight = vec![0.0f32; num_vocab];
        for (tid, slot) in term_max_weight.iter_mut().enumerate() {
            let s = term_head[tid] as usize;
            let e = term_head[tid + 1] as usize;
            *slot = term_weight[s..e].iter().copied().fold(0.0f32, f32::max);
        }

        // Skill-major postings for exact reranking (term ids ascending).
        let mut skill_head = Vec::with_capacity(n + 1);
        let mut s_acc = 0u32;
        for pv in &pos_tokens {
            skill_head.push(s_acc);
            s_acc += pv.len() as u32;
        }
        skill_head.push(s_acc);

        let mut skill_term = vec![0u32; s_acc as usize];
        let mut skill_weight = vec![0.0f32; s_acc as usize];
        for (s_idx, pv) in pos_tokens.iter().enumerate() {
            let mut entries: Vec<(u32, f32)> =
                pv.iter().map(|(tok, w)| (vocab_map[tok], *w)).collect();
            entries.sort_unstable_by_key(|e| e.0);
            let dst = skill_head[s_idx] as usize;
            for (offset, &(tid, w)) in entries.iter().enumerate() {
                skill_term[dst + offset] = tid;
                skill_weight[dst + offset] = w;
            }
        }

        // Negative prototypes, flattened and term-sorted per prototype.
        let mut neg_proto_head = Vec::with_capacity(neg_protos.len() + 1);
        let mut n_acc = 0u32;
        for nv in &neg_protos {
            neg_proto_head.push(n_acc);
            n_acc += nv.len() as u32;
        }
        neg_proto_head.push(n_acc);

        let mut neg_term = vec![0u32; n_acc as usize];
        let mut neg_weight = vec![0.0f32; n_acc as usize];
        for (p_idx, nv) in neg_protos.iter().enumerate() {
            let mut entries: Vec<(u32, f32)> =
                nv.iter().map(|(tok, w)| (vocab_map[tok], *w)).collect();
            entries.sort_unstable_by_key(|e| e.0);
            let dst = neg_proto_head[p_idx] as usize;
            for (offset, &(tid, w)) in entries.iter().enumerate() {
                neg_term[dst + offset] = tid;
                neg_weight[dst + offset] = w;
            }
        }

        let mut sorted_skill_order: Vec<u32> = (0..n as u32).collect();
        sorted_skill_order.sort_by(|&a, &b| intents[a as usize].cmp(&intents[b as usize]));

        let mut id_order: Vec<u32> = (0..n as u32).collect();
        id_order.sort_by(|&a, &b| skill_ids[a as usize].cmp(&skill_ids[b as usize]));

        let posting_budget = (96 + n / 16).clamp(128, 8192);

        Self {
            vocab,
            skill_ids,
            intents,
            thresholds,
            sorted_skill_order,
            id_order,
            term_fanout,
            term_max_weight,
            term_head,
            term_skill,
            term_weight,
            skill_head,
            skill_term,
            skill_weight,
            skill_neg_head,
            neg_proto_head,
            neg_term,
            neg_weight,
            posting_budget,
        }
    }

    fn ram_bytes(&self) -> usize {
        self.vocab.ram_bytes()
            + self.skill_ids.iter().map(|s| s.capacity()).sum::<usize>()
            + self.intents.iter().map(|s| s.capacity()).sum::<usize>()
            + (self.thresholds.len() + self.term_fanout.len() + self.term_max_weight.len())
                * std::mem::size_of::<f32>()
            + (self.sorted_skill_order.len()
                + self.id_order.len()
                + self.term_head.len()
                + self.term_skill.len()
                + self.skill_head.len()
                + self.skill_term.len()
                + self.skill_neg_head.len()
                + self.neg_proto_head.len()
                + self.neg_term.len())
                * std::mem::size_of::<u32>()
            + (self.term_weight.len() + self.skill_weight.len() + self.neg_weight.len())
                * std::mem::size_of::<f32>()
    }

    fn skill_index(&self, skill_id: &str) -> Option<u32> {
        let mut lo = 0usize;
        let mut hi = self.id_order.len();
        while lo < hi {
            let mid = (lo + hi) / 2;
            let idx = self.id_order[mid] as usize;
            match self.skill_ids[idx].as_str().cmp(skill_id) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(idx as u32),
            }
        }
        None
    }

    #[inline]
    fn collect_term(
        &self,
        tid: u32,
        stamp: u32,
        cand: &mut Vec<u32>,
        cand_stamp: &mut [u32],
        shadow: Option<&[u32]>,
    ) -> usize {
        let start = self.term_head[tid as usize] as usize;
        let end = self.term_head[tid as usize + 1] as usize;
        for &raw_s in &self.term_skill[start..end] {
            let s = raw_s as usize;
            if is_shadowed(shadow, s as u32) {
                continue;
            }
            if cand_stamp[s] != stamp {
                cand_stamp[s] = stamp;
                cand.push(s as u32);
            }
        }
        end - start
    }

    fn unseen_bound(&self, remaining: &[(u32, u32, f32)], total_q: f32) -> (f64, u32) {
        if remaining.is_empty() || total_q <= 1e-12 {
            return (0.0, 0);
        }
        let mut skipped_qw = 0.0f32;
        let mut cos_bound = 0.0f32;
        for &(_f, tid, qw) in remaining {
            skipped_qw += qw;
            cos_bound += qw * self.term_max_weight[tid as usize];
        }
        let ub_cov = (skipped_qw / total_q).clamp(0.0, 1.0);
        let ub_cos = cos_bound.clamp(0.0, 1.0);
        (
            (0.55 * ub_cos + 0.45 * ub_cov).clamp(0.0, 1.0) as f64,
            remaining.len() as u32,
        )
    }

    fn score_candidates(
        &self,
        cands: &[u32],
        q_terms: &[(u32, f32)],
        total_q: f32,
        state: &mut ScoreState,
    ) {
        for &s_u32 in cands {
            let s = s_u32 as usize;
            let (cos, shared) = merge_join_dot(
                &self.skill_term[self.skill_head[s] as usize..self.skill_head[s + 1] as usize],
                &self.skill_weight[self.skill_head[s] as usize..self.skill_head[s + 1] as usize],
                q_terms,
            );
            let cos = cos.clamp(0.0, 1.0);
            let cov = if total_q <= 1e-12 {
                0.0
            } else {
                (shared / total_q).clamp(0.0, 1.0)
            };
            let pos = (0.55 * cos + 0.45 * cov).clamp(0.0, 1.0) as f64;

            // Every negative prototype of a candidate is evaluated: the
            // boundary check must never be skipped for retrieval reasons.
            let mut neg = 0.0f64;
            let np_start = self.skill_neg_head[s] as usize;
            let np_end = self.skill_neg_head[s + 1] as usize;
            for p in np_start..np_end {
                let (ncos, nshared) = merge_join_dot(
                    &self.neg_term
                        [self.neg_proto_head[p] as usize..self.neg_proto_head[p + 1] as usize],
                    &self.neg_weight
                        [self.neg_proto_head[p] as usize..self.neg_proto_head[p + 1] as usize],
                    q_terms,
                );
                let ncos = ncos.clamp(0.0, 1.0);
                let ncov = if total_q <= 1e-12 {
                    0.0
                } else {
                    (nshared / total_q).clamp(0.0, 1.0)
                };
                let sim = (0.55 * ncos + 0.45 * ncov).clamp(0.0, 1.0) as f64;
                if sim > neg {
                    neg = sim;
                }
            }

            let conf = (pos - 0.5 * neg).clamp(0.0, 1.0);
            state.push(self, s, pos, neg, conf);
        }
    }

    fn evaluate_segment(
        &self,
        text: &str,
        policy: SegmentPolicy,
        shadow: Option<&[u32]>,
        min_margin: f64,
        probe_out: Option<&mut Vec<u32>>,
    ) -> MassiveOutcome {
        MASSIVE_EVAL_SCRATCH.with(|cell| {
            let mut scratch_ref = cell.borrow_mut();
            let scratch = &mut *scratch_ref;
            let num_skills = self.skill_ids.len();
            let mut stats = RetrievalStats {
                skill_count: num_skills as u32,
                posting_budget: self.posting_budget as u32,
                ..Default::default()
            };

            scratch.stamp = scratch.stamp.wrapping_add(1);
            if scratch.stamp == 0 {
                scratch.cand_stamp.fill(0);
                scratch.stamp = 1;
            }
            if scratch.cand_stamp.len() < num_skills {
                scratch.cand_stamp.resize(num_skills, 0);
            }

            scratch.q_blob.clear();
            scratch.q_terms.clear();
            scratch.q_resolved.clear();
            scratch.order.clear();
            scratch.candidates.clear();

            // --- Stage 0: shared feature extraction (identical to the V7 scan).
            let masked = mask_entities(text);
            for token in crate::learner::tokenize(&masked) {
                if token.chars().count() >= 6 {
                    let end_byte = token
                        .char_indices()
                        .nth(5)
                        .map(|(i, _)| i)
                        .unwrap_or(token.len());
                    push_query_feature(
                        &mut scratch.q_blob,
                        &mut scratch.q_terms,
                        b"#",
                        &token.as_bytes()[..end_byte],
                        0.6,
                    );
                }
                push_query_feature(
                    &mut scratch.q_blob,
                    &mut scratch.q_terms,
                    b"",
                    token.as_bytes(),
                    1.0,
                );
            }

            let mut total_q = 0.0f32;
            if !scratch.q_terms.is_empty() {
                let blob = &scratch.q_blob;
                scratch.q_terms.sort_unstable_by(|a, b| {
                    a.0.cmp(&b.0).then_with(|| {
                        let sa = &blob[a.1 as usize..a.1 as usize + a.2 as usize];
                        let sb = &blob[b.1 as usize..b.1 as usize + b.2 as usize];
                        sa.cmp(sb)
                    })
                });

                let mut write_idx = 0usize;
                let mut norm_sq = 0.0f32;
                let mut read_idx = 0usize;
                while read_idx < scratch.q_terms.len() {
                    let base = scratch.q_terms[read_idx];
                    let mut sum_w = base.3;
                    let base_slice =
                        &scratch.q_blob[base.1 as usize..base.1 as usize + base.2 as usize];
                    let mut next = read_idx + 1;
                    while next < scratch.q_terms.len() && scratch.q_terms[next].0 == base.0 {
                        let cand = scratch.q_terms[next];
                        let cand_slice =
                            &scratch.q_blob[cand.1 as usize..cand.1 as usize + cand.2 as usize];
                        if cand_slice == base_slice {
                            sum_w += cand.3;
                            next += 1;
                        } else {
                            break;
                        }
                    }
                    norm_sq += sum_w * sum_w;
                    scratch.q_terms[write_idx] = (base.0, base.1, base.2, sum_w);
                    write_idx += 1;
                    read_idx = next;
                }
                scratch.q_terms.truncate(write_idx);

                let norm = norm_sq.sqrt();
                let inv_norm = if norm > 1e-12 { 1.0 / norm } else { 1.0 };
                for &(_h, start, len, raw_w) in &scratch.q_terms {
                    let qw = raw_w * inv_norm;
                    total_q += qw;
                    if let Some(tid) = self
                        .vocab
                        .lookup(&scratch.q_blob[start as usize..start as usize + len as usize])
                    {
                        scratch.q_resolved.push((tid, qw));
                    }
                }
                scratch.q_resolved.sort_unstable_by_key(|e| e.0);
            }

            stats.terms_available = scratch.q_resolved.len() as u32;
            scratch.order.extend(
                scratch
                    .q_resolved
                    .iter()
                    .map(|&(tid, qw)| (self.term_fanout[tid as usize], tid, qw)),
            );
            scratch.order.sort_unstable_by_key(|e| (e.0, e.1));

            // --- Stage 1: bounded candidate generation, most selective first.
            let evaluate_all = policy == SegmentPolicy::Full;
            let mut cursor = 0usize;
            let mut used = 0usize;
            while cursor < scratch.order.len() {
                let (fanout, tid, _qw) = scratch.order[cursor];
                if !evaluate_all && used > 0 && used + fanout as usize > self.posting_budget {
                    break;
                }
                used += self.collect_term(
                    tid,
                    scratch.stamp,
                    &mut scratch.candidates,
                    &mut scratch.cand_stamp,
                    shadow,
                );
                cursor += 1;
            }
            let mut fully_evaluated = cursor == scratch.order.len();

            // An empty shortlist cannot decide anything: fall back to the
            // exhaustive evaluation rather than a silent retrieval abstention.
            if scratch.candidates.is_empty() && total_q > 1e-12 {
                for s in 0..num_skills as u32 {
                    if !is_shadowed(shadow, s) {
                        scratch.candidates.push(s);
                    }
                }
                used = self.term_skill.len();
                cursor = scratch.order.len();
                fully_evaluated = true;
            }

            let mut state = ScoreState::new();
            let q_terms = std::mem::take(&mut scratch.q_resolved);
            self.score_candidates(&scratch.candidates, &q_terms, total_q, &mut state);
            state.seed_zero_order(self);

            // --- Exact-preserving expansion: only when the shortlist cannot
            // prove the decision. Expansion is exhaustive, so one round is enough.
            if !fully_evaluated && policy.allows_expansion() {
                let (bound, _) = self.unseen_bound(&scratch.order[cursor..], total_q);
                let second_bound = state.second.max(0.0).max(bound);
                let margin_lb = state.conf - second_bound;
                let provable = state.conf > second_bound && margin_lb >= min_margin;
                if !provable {
                    let already = scratch.candidates.len();
                    while cursor < scratch.order.len() {
                        let (_f, tid, _qw) = scratch.order[cursor];
                        used += self.collect_term(
                            tid,
                            scratch.stamp,
                            &mut scratch.candidates,
                            &mut scratch.cand_stamp,
                            shadow,
                        );
                        cursor += 1;
                    }
                    self.score_candidates(
                        &scratch.candidates[already..],
                        &q_terms,
                        total_q,
                        &mut state,
                    );
                    fully_evaluated = true;
                    stats.expanded = true;
                }
            }

            stats.terms_used = cursor as u32;
            stats.postings_traversed = used as u32;
            stats.candidates = scratch.candidates.len() as u32;
            stats.fully_evaluated = fully_evaluated;
            if !fully_evaluated {
                let (_, skipped) = self.unseen_bound(&scratch.order[cursor..], total_q);
                stats.terms_skipped = skipped;
            }

            if let Some(sink) = probe_out {
                sink.clear();
                sink.extend_from_slice(&scratch.candidates);
            }
            scratch.q_resolved = q_terms;

            let second_exact = fully_evaluated;
            let second = if fully_evaluated {
                state.second.max(0.0)
            } else {
                let (bound, _) = self.unseen_bound(&scratch.order[cursor..], total_q);
                state.second.max(0.0).max(bound)
            };

            let mut competing: Vec<(String, f64)> = state
                .evidence
                .iter()
                .map(|&(s, c)| (self.intents[s as usize].clone(), c))
                .collect();
            competing.sort_by(|a, b| {
                b.1.partial_cmp(&a.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.0.cmp(&b.0))
            });
            competing.truncate(COMPETING_EVIDENCE_LIMIT);

            MassiveOutcome {
                skill_id: state.skill_id,
                intent: state.intent,
                pos: state.pos,
                neg: state.neg,
                conf: state.conf.max(0.0),
                threshold: state.threshold,
                second,
                second_exact,
                competing,
                stats,
            }
        })
    }
}

/// Exact sparse dot product + shared-mass accumulation between a term-sorted
/// posting list and a term-sorted query, in one merge pass.
#[inline]
fn merge_join_dot(terms: &[u32], weights: &[f32], q: &[(u32, f32)]) -> (f32, f32) {
    let mut cos = 0.0f32;
    let mut shared = 0.0f32;
    let mut i = 0usize;
    let mut j = 0usize;
    while i < terms.len() && j < q.len() {
        match terms[i].cmp(&q[j].0) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                cos += q[j].1 * weights[i];
                shared += q[j].1;
                i += 1;
                j += 1;
            }
        }
    }
    (cos, shared)
}

// ============================================================================
// V8.1 — Immutable segments, incremental updates, generation-aware readers
// ============================================================================

/// One immutable index segment plus the knowledge that produced it.
#[derive(Debug, Clone)]
struct Segment {
    index: Arc<MassiveProtoIndex>,
    skills: Arc<Vec<CompiledSkill>>,
    /// Local skill indices superseded or revoked by a later segment.
    shadow: Vec<u32>,
}

/// Report returned by an incremental update.
#[derive(Debug, Clone, Default)]
pub struct UpdateReport {
    pub generation: u64,
    pub added: usize,
    pub replaced: usize,
    pub revoked: usize,
    pub segments: usize,
    pub incremental: bool,
    /// `true` when the update also merged every segment into one base segment.
    pub compacted: bool,
    pub elapsed_us: u64,
}

impl UpdateReport {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "generation": self.generation,
            "added": self.added,
            "replaced": self.replaced,
            "revoked": self.revoked,
            "segments": self.segments,
            "incremental": self.incremental,
            "compacted": self.compacted,
            "elapsed_us": self.elapsed_us,
        })
    }
}

/// Immutable, generation-stamped set of segments that together answer queries.
#[derive(Debug, Clone)]
pub(crate) struct DomainIndexSet {
    domain: String,
    mode: RetrievalMode,
    segments: Vec<Arc<Segment>>,
    generation: u64,
    active: usize,
}

fn prototype_skills(skills: &[CompiledSkill]) -> Vec<&CompiledSkill> {
    let mut out: Vec<&CompiledSkill> = Vec::new();
    for sk in skills {
        if sk.revoked || sk.lifecycle_state != "active" {
            continue;
        }
        if sk.sparse_student.is_some() {
            // Student banks are served by the V7 group-scan path.
            return Vec::new();
        }
        out.push(sk);
    }
    out
}

impl DomainIndexSet {
    pub(crate) fn build(
        domain: &str,
        skills: Arc<Vec<CompiledSkill>>,
        mode: RetrievalMode,
    ) -> Option<Self> {
        let proto = prototype_skills(&skills);
        if proto.is_empty() {
            return None;
        }
        let index = MassiveProtoIndex::build(&proto);
        let active = proto.len();
        Some(Self {
            domain: domain.to_string(),
            mode,
            segments: vec![Arc::new(Segment {
                index: Arc::new(index),
                skills,
                shadow: Vec::new(),
            })],
            generation: 1,
            active,
        })
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn active_len(&self) -> usize {
        self.active
    }

    pub(crate) fn segment_count(&self) -> usize {
        self.segments.len()
    }

    pub(crate) fn ram_bytes(&self) -> usize {
        let skill_bytes: usize = self
            .segments
            .iter()
            .map(|s| s.skills.iter().map(compiled_skill_bytes).sum::<usize>())
            .sum();
        self.domain.capacity()
            + self
                .segments
                .iter()
                .map(|s| s.index.ram_bytes() + s.shadow.len() * std::mem::size_of::<u32>())
                .sum::<usize>()
            + skill_bytes
    }

    pub(crate) fn skill_index_of(&self, skill_id: &str) -> Option<u32> {
        for seg in &self.segments {
            if let Some(idx) = seg.index.skill_index(skill_id) {
                if !is_shadowed(Some(&seg.shadow), idx) {
                    return Some(idx);
                }
            }
        }
        None
    }

    fn locate(&self, skill_id: &str) -> Option<(usize, u32)> {
        for (seg_idx, seg) in self.segments.iter().enumerate() {
            if let Some(idx) = seg.index.skill_index(skill_id) {
                if !is_shadowed(Some(&seg.shadow), idx) {
                    return Some((seg_idx, idx));
                }
            }
        }
        None
    }

    fn probe(&self, text: &str) -> RetrievalProbe {
        let policy = self.mode.segment_policy();
        // `fully_evaluated` is an AND over segments, so it starts true.
        let mut stats = RetrievalStats {
            fully_evaluated: true,
            ..Default::default()
        };
        let mut candidates = Vec::new();
        for seg in &self.segments {
            let shadow = if seg.shadow.is_empty() {
                None
            } else {
                Some(seg.shadow.as_slice())
            };
            let mut local = Vec::new();
            let out = seg
                .index
                .evaluate_segment(text, policy, shadow, 0.05, Some(&mut local));
            stats.merge_into(&out.stats);
            candidates.extend(local);
        }
        RetrievalProbe { stats, candidates }
    }

    pub(crate) fn evaluate(
        &self,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> MultiSkillDecision {
        self.evaluate_with_stats(text, min_margin, calibration, risk)
            .0
    }

    fn evaluate_segments(
        &self,
        text: &str,
        policy: SegmentPolicy,
        min_margin: f64,
    ) -> MassiveOutcome {
        let mut merged: Option<MassiveOutcome> = None;
        for seg in &self.segments {
            let shadow = if seg.shadow.is_empty() {
                None
            } else {
                Some(seg.shadow.as_slice())
            };
            let out = seg
                .index
                .evaluate_segment(text, policy, shadow, min_margin, None);
            merged = Some(match merged {
                Some(acc) => acc.merge(out),
                None => out,
            });
        }
        merged.unwrap_or_else(|| MassiveOutcome {
            skill_id: String::new(),
            intent: String::new(),
            pos: 0.0,
            neg: 0.0,
            conf: 0.0,
            threshold: 0.0,
            second: 0.0,
            second_exact: true,
            competing: Vec::new(),
            stats: RetrievalStats::default(),
        })
    }

    pub(crate) fn evaluate_with_stats(
        &self,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> (MultiSkillDecision, RetrievalStats) {
        let policy = self.mode.segment_policy();
        let mut outcome = self.evaluate_segments(text, policy, min_margin);

        // Cross-segment provability: the merged runner-up is a lower bound on
        // the margin, so a failure only means "cannot prove yet". One
        // exhaustive pass settles it with reference semantics.
        if self.mode.preserves_exactness() && !outcome.second_exact {
            let margin_lb = outcome.conf - outcome.second;
            if !(outcome.conf > outcome.second && margin_lb >= min_margin) {
                outcome = self.evaluate_segments(text, SegmentPolicy::Full, min_margin);
            }
        }

        let competing: BTreeMap<String, f64> = outcome.competing.iter().cloned().collect();
        let decision = build_multiskill_outcome(
            &self.domain,
            min_margin,
            calibration,
            risk,
            outcome.skill_id.clone(),
            outcome.intent.clone(),
            outcome.pos,
            outcome.neg,
            outcome.conf,
            outcome.threshold,
            outcome.second,
            self.active > 1,
            competing,
        );
        (decision, outcome.stats)
    }

    /// Append a delta segment holding `skills`, shadowing earlier versions.
    pub(crate) fn upsert(&mut self, skills: Arc<Vec<CompiledSkill>>) -> UpdateReport {
        let start = std::time::Instant::now();
        let proto = prototype_skills(&skills);
        if proto.is_empty() {
            return UpdateReport {
                generation: self.generation,
                segments: self.segments.len(),
                elapsed_us: start.elapsed().as_micros() as u64,
                ..Default::default()
            };
        }

        let mut replaced = 0usize;
        let mut added = 0usize;
        let mut shadow_additions: Vec<(usize, u32)> = Vec::new();
        for sk in &proto {
            match self.locate(&sk.skill_id) {
                Some((seg_idx, idx)) => {
                    shadow_additions.push((seg_idx, idx));
                    replaced += 1;
                }
                None => added += 1,
            }
        }

        let index = MassiveProtoIndex::build(&proto);
        self.segments.push(Arc::new(Segment {
            index: Arc::new(index),
            skills,
            shadow: Vec::new(),
        }));
        for (seg_idx, idx) in shadow_additions {
            let seg = Arc::make_mut(&mut self.segments[seg_idx]);
            seg.shadow.push(idx);
            seg.shadow.sort_unstable();
            seg.shadow.dedup();
        }
        self.active = self
            .segments
            .iter()
            .map(|s| s.index.skill_ids.len() - s.shadow.len())
            .sum();
        self.generation += 1;
        UpdateReport {
            generation: self.generation,
            added,
            replaced,
            revoked: 0,
            segments: self.segments.len(),
            incremental: true,
            compacted: false,
            elapsed_us: start.elapsed().as_micros() as u64,
        }
    }

    /// Revoke skills by id. The revocation boundary is the moment the new
    /// generation is published: readers holding an older snapshot will not see
    /// the revocation until they take a fresh snapshot.
    pub(crate) fn revoke(&mut self, skill_ids: &[&str]) -> UpdateReport {
        let start = std::time::Instant::now();
        let mut revoked = 0usize;
        for id in skill_ids {
            if let Some((seg_idx, idx)) = self.locate(id) {
                let seg = Arc::make_mut(&mut self.segments[seg_idx]);
                seg.shadow.push(idx);
                seg.shadow.sort_unstable();
                seg.shadow.dedup();
                revoked += 1;
            }
        }
        if revoked > 0 {
            self.active = self
                .segments
                .iter()
                .map(|s| s.index.skill_ids.len() - s.shadow.len())
                .sum();
            self.generation += 1;
        }
        UpdateReport {
            generation: self.generation,
            revoked,
            segments: self.segments.len(),
            incremental: revoked > 0,
            elapsed_us: start.elapsed().as_micros() as u64,
            ..Default::default()
        }
    }

    /// Merge every live version into a single base segment.
    pub(crate) fn compact(&mut self) -> UpdateReport {
        let start = std::time::Instant::now();
        let mut merged: BTreeMap<String, CompiledSkill> = BTreeMap::new();
        for seg in &self.segments {
            for (idx, sk) in seg.skills.iter().enumerate() {
                if is_shadowed(Some(&seg.shadow), idx as u32) {
                    continue;
                }
                if sk.revoked || sk.lifecycle_state != "active" {
                    continue;
                }
                merged.insert(sk.skill_id.clone(), sk.clone());
            }
        }
        let merged_skills: Vec<CompiledSkill> = merged.into_values().collect();
        let proto: Vec<&CompiledSkill> = merged_skills.iter().collect();
        if proto.is_empty() {
            self.segments.clear();
            self.active = 0;
            self.generation += 1;
            return UpdateReport {
                generation: self.generation,
                segments: 0,
                incremental: false,
                elapsed_us: start.elapsed().as_micros() as u64,
                ..Default::default()
            };
        }
        let index = MassiveProtoIndex::build(&proto);
        self.active = proto.len();
        self.segments = vec![Arc::new(Segment {
            index: Arc::new(index),
            skills: Arc::new(merged_skills),
            shadow: Vec::new(),
        })];
        self.generation += 1;
        UpdateReport {
            generation: self.generation,
            added: self.active,
            segments: self.segments.len(),
            incremental: false,
            elapsed_us: start.elapsed().as_micros() as u64,
            ..Default::default()
        }
    }
}

fn compiled_skill_bytes(sk: &CompiledSkill) -> usize {
    std::mem::size_of::<CompiledSkill>()
        + sk.skill_id.capacity()
        + sk.intent.capacity()
        + sk.domain.capacity()
        + sk.positive_prototype
            .iter()
            .map(|(t, _)| t.capacity() + std::mem::size_of::<f32>())
            .sum::<usize>()
        + sk.negative_prototypes
            .values()
            .flat_map(|v| v.iter())
            .map(|(t, _)| t.capacity() + std::mem::size_of::<f32>())
            .sum::<usize>()
}

/// Incremental domain index with generation-aware readers.
///
/// Updates append an immutable delta segment and shadow the superseded skills;
/// readers take an `Arc` snapshot under a short read lock and evaluate without
/// holding any lock. Prototype banks update incrementally; banks that contain
/// distilled student classifiers fall back to a full rebuild, because the
/// student group-scan path is not segmented yet.
pub struct IncrementalDomainIndex {
    domain: String,
    mode: RetrievalMode,
    state: RwLock<IncrementalState>,
}

#[derive(Clone)]
enum IncrementalState {
    Segmented(Arc<DomainIndexSet>),
    /// Non-segmentable bank (distilled students, or no active skills). The
    /// active set is kept alongside the index so updates can rebuild from the
    /// union instead of publishing only the delta.
    Legacy {
        index: Arc<CompiledDomainIndex>,
        skills: Arc<Vec<CompiledSkill>>,
        generation: u64,
    },
}

impl IncrementalState {
    fn evaluate(
        &self,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> MultiSkillDecision {
        match self {
            IncrementalState::Segmented(set) => set.evaluate(text, min_margin, calibration, risk),
            IncrementalState::Legacy { index, .. } => {
                index.evaluate(text, min_margin, calibration, risk)
            }
        }
    }

    fn ram_bytes(&self) -> usize {
        match self {
            IncrementalState::Segmented(set) => set.ram_bytes(),
            IncrementalState::Legacy { index, .. } => index.total_ram_bytes(),
        }
    }

    fn generation(&self) -> u64 {
        match self {
            IncrementalState::Segmented(set) => set.generation(),
            IncrementalState::Legacy { generation, .. } => *generation,
        }
    }

    fn active_len(&self) -> usize {
        match self {
            IncrementalState::Segmented(set) => set.active_len(),
            IncrementalState::Legacy { index, .. } => index.active_len(),
        }
    }

    fn segmented(&self) -> bool {
        matches!(self, IncrementalState::Segmented(_))
    }
}

/// Build the best available state for an active set, stamped with `generation`.
fn state_from_skills(
    domain: &str,
    skills: Arc<Vec<CompiledSkill>>,
    mode: RetrievalMode,
    generation: u64,
) -> IncrementalState {
    match DomainIndexSet::build(domain, skills.clone(), mode) {
        Some(mut set) => {
            set.generation = generation;
            IncrementalState::Segmented(Arc::new(set))
        }
        None => IncrementalState::Legacy {
            index: Arc::new(CompiledDomainIndex::build_with_retrieval(
                domain,
                skills.as_slice(),
                mode,
            )),
            skills,
            generation,
        },
    }
}

impl IncrementalDomainIndex {
    pub fn build(
        domain: impl Into<String>,
        skills: Arc<Vec<CompiledSkill>>,
        mode: RetrievalMode,
    ) -> Self {
        let domain = domain.into();
        let state = state_from_skills(&domain, skills, mode, 1);
        Self {
            domain,
            mode,
            state: RwLock::new(state),
        }
    }

    /// Rebuild from an authoritative active set (used on reload from disk).
    /// Generations stay monotonic across a full rebuild, so a reader can always
    /// tell a newer snapshot from an older one.
    pub fn replace_all(&self, skills: Arc<Vec<CompiledSkill>>) {
        let mut guard = self.state.write();
        let prev = guard.generation();
        *guard = state_from_skills(&self.domain, skills, self.mode, prev + 1);
    }

    /// Publish an incremental delta. Concurrent readers keep the generation
    /// they already hold; new readers see the new one.
    pub fn upsert(&self, skills: Arc<Vec<CompiledSkill>>) -> UpdateReport {
        let mut guard = self.state.write();
        match &*guard {
            IncrementalState::Segmented(set) => {
                let mut next = (**set).clone();
                let mut report = next.upsert(skills);
                // Readers evaluate every segment, so the delta chain is bounded:
                // once the segment count crosses the threshold the update merges
                // them (one `O(bank)` pass) instead of accumulating read cost.
                if next.segments.len() > AUTO_COMPACT_SEGMENTS {
                    let compacted = next.compact();
                    report.segments = compacted.segments;
                    report.generation = compacted.generation;
                    report.elapsed_us += compacted.elapsed_us;
                    report.compacted = true;
                }
                *guard = IncrementalState::Segmented(Arc::new(next));
                report
            }
            IncrementalState::Legacy {
                skills: current,
                generation,
                ..
            } => {
                // A non-segmentable bank can only be rebuilt, but the rebuild
                // uses the union with the published set, never the delta alone.
                let mut merged: Vec<CompiledSkill> = current.as_ref().clone();
                let mut added = 0usize;
                let mut replaced = 0usize;
                for sk in skills.iter() {
                    match merged.iter_mut().find(|s| s.skill_id == sk.skill_id) {
                        Some(slot) => {
                            *slot = sk.clone();
                            replaced += 1;
                        }
                        None => {
                            merged.push(sk.clone());
                            added += 1;
                        }
                    }
                }
                let generation = generation + 1;
                *guard = state_from_skills(&self.domain, Arc::new(merged), self.mode, generation);
                UpdateReport {
                    generation,
                    added,
                    replaced,
                    revoked: 0,
                    segments: 1,
                    incremental: false,
                    compacted: false,
                    elapsed_us: 0,
                }
            }
        }
    }

    pub fn revoke(&self, skill_ids: &[&str]) -> UpdateReport {
        let mut guard = self.state.write();
        match &*guard {
            IncrementalState::Segmented(set) => {
                let mut next = (**set).clone();
                let report = next.revoke(skill_ids);
                if next.active == 0 {
                    // No active knowledge left: publish the empty-bank state so
                    // the decision shape matches a fresh empty index.
                    *guard = state_from_skills(
                        &self.domain,
                        Arc::new(Vec::new()),
                        self.mode,
                        report.generation,
                    );
                } else {
                    *guard = IncrementalState::Segmented(Arc::new(next));
                }
                report
            }
            IncrementalState::Legacy {
                skills, generation, ..
            } => {
                let before = skills.len();
                let kept: Vec<CompiledSkill> = skills
                    .iter()
                    .filter(|s| !skill_ids.contains(&s.skill_id.as_str()))
                    .cloned()
                    .collect();
                let revoked = before - kept.len();
                let generation = generation + 1;
                *guard = state_from_skills(&self.domain, Arc::new(kept), self.mode, generation);
                UpdateReport {
                    generation,
                    added: 0,
                    replaced: 0,
                    revoked,
                    segments: 1,
                    incremental: false,
                    compacted: false,
                    elapsed_us: 0,
                }
            }
        }
    }

    /// Merge segments into one base. Requires exclusive access only for the
    /// publish step; readers continue on the previous snapshot meanwhile.
    pub fn compact(&self) -> UpdateReport {
        // Build the compacted index outside the write lock up to 2 attempts; if concurrent
        // writes advance the generation during both builds, finish atomically under write lock.
        for _ in 0..2 {
            let snap = match &*self.state.read() {
                IncrementalState::Segmented(set) => Arc::clone(set),
                IncrementalState::Legacy { generation, .. } => {
                    return UpdateReport {
                        generation: *generation,
                        segments: 1,
                        ..Default::default()
                    };
                }
            };
            let snap_gen = snap.generation();
            let mut next = (*snap).clone();
            let report = next.compact();
            let mut guard = self.state.write();
            if let IncrementalState::Segmented(current) = &*guard {
                if current.generation() == snap_gen {
                    *guard = IncrementalState::Segmented(Arc::new(next));
                    return report;
                }
            } else {
                return UpdateReport {
                    generation: guard.generation(),
                    segments: 1,
                    ..Default::default()
                };
            }
        }
        let mut guard = self.state.write();
        match &*guard {
            IncrementalState::Segmented(set) => {
                let mut next = (**set).clone();
                let report = next.compact();
                *guard = IncrementalState::Segmented(Arc::new(next));
                report
            }
            IncrementalState::Legacy { generation, .. } => UpdateReport {
                generation: *generation,
                segments: 1,
                ..Default::default()
            },
        }
    }

    pub fn evaluate(
        &self,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> MultiSkillDecision {
        let snapshot = self.state.read().clone();
        snapshot.evaluate(text, min_margin, calibration, risk)
    }

    pub fn generation(&self) -> u64 {
        self.state.read().generation()
    }

    pub fn active_len(&self) -> usize {
        self.state.read().active_len()
    }

    pub fn ram_bytes(&self) -> usize {
        self.state.read().ram_bytes()
    }

    /// `true` when this index answers through immutable prototype segments
    /// (therefore updates are incremental rather than full rebuilds).
    pub fn segmented(&self) -> bool {
        self.state.read().segmented()
    }

    pub fn segment_count(&self) -> usize {
        match &*self.state.read() {
            IncrementalState::Segmented(set) => set.segment_count(),
            IncrementalState::Legacy { .. } => 1,
        }
    }

    pub fn probe_retrieval(&self, text: &str) -> Option<RetrievalProbe> {
        match &*self.state.read() {
            IncrementalState::Segmented(set) => Some(set.probe(text)),
            IncrementalState::Legacy { .. } => None,
        }
    }
}

fn score_prototype_skill_with_query(
    skill: &CompiledSkill,
    q_vec: &BTreeMap<String, f32>,
) -> (f64, f64, f64) {
    let pos_map: BTreeMap<String, f32> = skill.positive_prototype.iter().cloned().collect();
    let pos = proto_sim(q_vec, &pos_map) as f64;
    let mut neg = 0.0f64;
    for proto in skill.negative_prototypes.values() {
        let nmap: BTreeMap<String, f32> = proto.iter().cloned().collect();
        let s = proto_sim(q_vec, &nmap) as f64;
        if s > neg {
            neg = s;
        }
    }
    let net = (pos - 0.5 * neg).clamp(0.0, 1.0);
    (pos, neg, net)
}

/// Score a single compiled skill (supporting both prototype artifacts and distilled sparse students).
/// Returns `(positive_score, negative_score, net_confidence)`.
pub fn score_compiled_skill(skill: &CompiledSkill, text: &str) -> (f64, f64, f64) {
    if let Some(student) = &skill.sparse_student {
        let pred = student.predict(text);
        let pos = pred
            .probabilities
            .get(&skill.intent)
            .copied()
            .unwrap_or(0.0);
        let neg = pred
            .probabilities
            .iter()
            .filter(|(k, _)| k.as_str() != skill.intent)
            .map(|(_, &v)| v)
            .fold(0.0f64, f64::max);
        return (pos, neg, pos);
    }

    let q_vec = sparse_text_feature_map(text);
    let pos_map: BTreeMap<String, f32> = skill.positive_prototype.iter().cloned().collect();
    let pos = proto_sim(&q_vec, &pos_map) as f64;
    let mut neg = 0.0f64;
    for proto in skill.negative_prototypes.values() {
        let nmap: BTreeMap<String, f32> = proto.iter().cloned().collect();
        let s = proto_sim(&q_vec, &nmap) as f64;
        if s > neg {
            neg = s;
        }
    }
    let net = (pos - 0.5 * neg).clamp(0.0, 1.0);
    (pos, neg, net)
}

fn sparse_text_feature_map(text: &str) -> BTreeMap<String, f32> {
    let mut vec = BTreeMap::new();
    for token in crate::learner::tokenize(&mask_entities(text)) {
        if token.chars().count() >= 6 {
            let prefix: String = token.chars().take(5).collect();
            *vec.entry(format!("#{prefix}")).or_default() += 0.6;
        }
        *vec.entry(token).or_default() += 1.0;
    }
    let norm: f32 = vec.values().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 1e-12 {
        for v in vec.values_mut() {
            *v /= norm;
        }
    }
    vec
}

fn proto_sim(query: &BTreeMap<String, f32>, centroid: &BTreeMap<String, f32>) -> f32 {
    let cos: f32 = query
        .iter()
        .map(|(k, v)| v * centroid.get(k).copied().unwrap_or(0.0))
        .sum::<f32>()
        .clamp(0.0, 1.0);
    let total: f32 = query.values().sum();
    let shared: f32 = query
        .iter()
        .filter(|(k, _)| centroid.contains_key(*k))
        .map(|(_, v)| v)
        .sum();
    let cov = if total <= 1e-12 {
        0.0
    } else {
        (shared / total).clamp(0.0, 1.0)
    };
    (0.55 * cos + 0.45 * cov).clamp(0.0, 1.0)
}

pub fn validate_safe_id(id: &str, field: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 96
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        bail!("invalid {field} `{id}`: only [a-zA-Z0-9_-] allowed (1..=96 chars)");
    }
    Ok(())
}

static ATOMIC_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn write_json_atomic<T: Serialize>(path: &Path, val: &T) -> Result<()> {
    let seq = ATOMIC_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("json.part.{}.{}", std::process::id(), seq));
    let write_res: Result<()> = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        serde_json::to_writer_pretty(&mut f, val)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

pub fn hash_examples_hex(examples: &[LabeledExample]) -> String {
    let mut hasher = Sha256::new();
    for ex in examples {
        hasher.update(ex.label.as_bytes());
        hasher.update(b"\0");
        hasher.update(ex.text.as_bytes());
        hasher.update(b"\n");
    }
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::knowledge::DEFAULT_ALLOWLISTED_CAPABILITIES;

    fn temp_store(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("alr-cstore-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn mandatory_e2e_compile_validate_activate_restart_reproduce_and_revoke() {
        let root = temp_store("e2e");
        let store = CompiledSkillStore::new(&root);
        let compiler = KnowledgeCompiler::default();

        // 1. Start with empty knowledge store.
        assert!(store
            .list_active_skills("tenant-alpha", None)
            .unwrap()
            .is_empty());

        // 2. Learn a new intent from labeled examples + held-out validation checks.
        let mut proposal = KnowledgeProposal::from_examples(
            "skill-cancel-invoice",
            "cancel_invoice",
            "billing",
            vec![
                LabeledExample::new("cancel the invoice for Alice", "cancel_invoice"),
                LabeledExample::new("please cancel invoice ORD-2222", "cancel_invoice"),
                LabeledExample::new("void and cancel invoice 9981", "cancel_invoice"),
                LabeledExample::new("send the invoice to Bob", "send_invoice"),
                LabeledExample::new("email the invoice to the client", "send_invoice"),
            ],
        );
        proposal.tenant_id = "tenant-alpha".into();
        proposal.positive_checks = vec!["cancel invoice 4411".into()];
        proposal.negative_checks = vec!["send the invoice to Carol".into()];
        proposal.required_capabilities = vec!["classify_intent".into()];

        // 3 & 4. Produce compiled artifact and validate on independent examples.
        let compiled = store
            .compile_and_save(&compiler, &proposal, DEFAULT_ALLOWLISTED_CAPABILITIES)
            .unwrap();
        assert_eq!(compiled.lifecycle_state, "validated");
        // Inactive before explicit activation.
        assert!(store
            .load_active("tenant-alpha", "skill-cancel-invoice")
            .unwrap()
            .is_none());

        // 5. Activate the skill through the authorized lifecycle.
        store
            .activate("tenant-alpha", "skill-cancel-invoice", compiled.version)
            .unwrap();

        // 6. Execute predictions.
        let before_restart = MultiSkillExecutor::evaluate(
            &store,
            "tenant-alpha",
            "billing",
            "cancel the invoice ORD-5555",
            0.05,
            None,
            RiskClass::Informational,
        )
        .unwrap();
        assert!(before_restart.matched);
        assert_eq!(before_restart.intent.as_deref(), Some("cancel_invoice"));

        // 7 & 8. Restart runtime (fresh store handle) and load artifact.
        let restarted_store = CompiledSkillStore::new(&root);
        let reloaded = restarted_store
            .load_active("tenant-alpha", "skill-cancel-invoice")
            .unwrap()
            .expect("active skill must persist across restarts");
        assert_eq!(reloaded.artifact_sha256, compiled.artifact_sha256);

        // 9. Reproduce identical predictions.
        let after_restart = MultiSkillExecutor::evaluate(
            &restarted_store,
            "tenant-alpha",
            "billing",
            "cancel the invoice ORD-5555",
            0.05,
            None,
            RiskClass::Informational,
        )
        .unwrap();
        assert_eq!(after_restart.intent, before_restart.intent);
        assert!((after_restart.positive_score - before_restart.positive_score).abs() < 1e-6);

        // Tenant isolation: tenant-beta cannot see tenant-alpha's skill.
        let beta = MultiSkillExecutor::evaluate(
            &restarted_store,
            "tenant-beta",
            "billing",
            "cancel the invoice ORD-5555",
            0.05,
            None,
            RiskClass::Informational,
        )
        .unwrap();
        assert!(!beta.matched);

        // 10 & 11. Revoke the skill and verify it can no longer influence decisions.
        restarted_store
            .revoke("tenant-alpha", "skill-cancel-invoice", "operator revoke")
            .unwrap();
        let after_revoke = restarted_store
            .load_active("tenant-alpha", "skill-cancel-invoice")
            .unwrap();
        assert!(after_revoke.is_none());
        let blocked = MultiSkillExecutor::evaluate(
            &restarted_store,
            "tenant-alpha",
            "billing",
            "cancel the invoice ORD-5555",
            0.05,
            None,
            RiskClass::Informational,
        )
        .unwrap();
        assert!(!blocked.matched);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tampered_artifact_on_disk_is_detected_and_refused() {
        let root = temp_store("tamper");
        let store = CompiledSkillStore::new(&root);
        let compiler = KnowledgeCompiler::default();
        let mut proposal = KnowledgeProposal::from_examples(
            "skill-a",
            "cancel_invoice",
            "billing",
            vec![
                LabeledExample::new("cancel invoice 100", "cancel_invoice"),
                LabeledExample::new("send invoice 200", "send_invoice"),
            ],
        );
        proposal.tenant_id = "t1".into();
        proposal.positive_checks = vec!["cancel invoice 300".into()];
        proposal.negative_checks = vec!["send invoice 400".into()];
        let compiled = store
            .compile_and_save(&compiler, &proposal, DEFAULT_ALLOWLISTED_CAPABILITIES)
            .unwrap();
        store.activate("t1", "skill-a", compiled.version).unwrap();

        // Corrupt artifact file directly on disk (substitution attack).
        let vpath = root
            .join("tenants")
            .join("t1")
            .join("skills")
            .join("skill-a")
            .join("v1.json");
        let mut altered = compiled.clone();
        altered.decision_threshold = 0.0;
        std::fs::write(&vpath, serde_json::to_vec_pretty(&altered).unwrap()).unwrap();

        assert!(store.load_active("t1", "skill-a").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn compiled_domain_index_matches_baseline_across_prototype_and_student_skills() {
        let root = temp_store("domain-index-parity");
        let store = CompiledSkillStore::new(&root);
        let compiler = KnowledgeCompiler::default();

        let examples = [
            ("cancel invoice 1001", "cancel_invoice"),
            ("cancel billing invoice now", "cancel_invoice"),
            ("refund double charge 2200", "refund_charge"),
            ("refund duplicate payment order", "refund_charge"),
            ("update shipping address tomorrow", "update_address"),
            ("change delivery street address", "update_address"),
        ];

        for (sid, intent, pos_chk, neg_chk) in [
            (
                "sk-cancel",
                "cancel_invoice",
                "cancel invoice 99",
                "refund double charge",
            ),
            (
                "sk-refund",
                "refund_charge",
                "refund duplicate charge",
                "update delivery address",
            ),
            (
                "sk-addr",
                "update_address",
                "update shipping address",
                "cancel invoice 99",
            ),
        ] {
            let mut prop = KnowledgeProposal::from_examples(
                sid,
                intent,
                "billing",
                examples
                    .iter()
                    .map(|(t, l)| LabeledExample::new(*t, *l))
                    .collect(),
            );
            prop.tenant_id = "t1".into();
            prop.positive_checks = vec![pos_chk.into()];
            prop.negative_checks = vec![neg_chk.into()];
            let c = store
                .compile_and_save(&compiler, &prop, DEFAULT_ALLOWLISTED_CAPABILITIES)
                .unwrap();
            store.activate("t1", sid, c.version).unwrap();
        }

        // Also compile a shared SparseLinearClassifier student skill in the same domain.
        let tr_x: Vec<&str> = examples.iter().map(|(t, _)| *t).collect();
        let tr_y: Vec<&str> = examples.iter().map(|(_, l)| *l).collect();
        let student = SparseLinearClassifier::fit(
            &tr_x,
            &tr_y,
            SparseFeatureConfig::word_and_char_student(),
            &crate::classifiers::LinearTrainConfig::default(),
        );
        let s_cancel = store
            .compile_sparse_student(
                "t1",
                "sk-student-refund",
                "billing",
                "refund_charge",
                student,
                &["refund duplicate payment order"],
                &["update shipping address tomorrow"],
                0.5,
                0.2,
                RiskClass::Informational,
                "h1",
                "h2",
                "test",
                &["classify_intent"],
                vec!["classify_intent".into()],
            )
            .unwrap();
        store
            .activate("t1", "sk-student-refund", s_cancel.version)
            .unwrap();

        let active = store.list_active_skills("t1", Some("billing")).unwrap();
        let index = CompiledDomainIndex::build("billing", &active);
        assert_eq!(index.active_len(), 4);

        for query in [
            "please cancel invoice ORD-7781",
            "I need refund for duplicate charge",
            "update shipping address to 5th street",
            "totally unrelated quantum astrophysics banana",
            "",
        ] {
            let base = MultiSkillExecutor::evaluate_loaded_baseline(
                &active,
                "billing",
                query,
                0.05,
                None,
                RiskClass::Informational,
            );
            let fast = index.evaluate(query, 0.05, None, RiskClass::Informational);
            assert_eq!(fast.matched, base.matched, "query={query}");
            assert_eq!(fast.intent, base.intent, "query={query}");
            assert_eq!(fast.skill_id, base.skill_id, "query={query}");
            assert_eq!(fast.ood_rejected, base.ood_rejected, "query={query}");
            assert_eq!(fast.abstained, base.abstained, "query={query}");
            assert!(
                (fast.positive_score - base.positive_score).abs() < 1e-5,
                "query={query} pos {} vs {}",
                fast.positive_score,
                base.positive_score
            );
            assert!(
                (fast.negative_score - base.negative_score).abs() < 1e-5,
                "query={query} neg {} vs {}",
                fast.negative_score,
                base.negative_score
            );
            assert!(
                (fast.margin - base.margin).abs() < 1e-5,
                "query={query} margin {} vs {}",
                fast.margin,
                base.margin
            );
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod v8_retrieval_tests {
    use super::*;
    use serde_json::json;

    fn synth_skill(
        skill_id: &str,
        intent: &str,
        tokens: &[(String, f32)],
        revoked: bool,
        threshold: f32,
    ) -> CompiledSkill {
        let pos: Vec<(String, f32)> = tokens.to_vec();
        serde_json::from_value(json!({
            "schema": 1,
            "skill_id": skill_id,
            "tenant_id": "v8-tests",
            "intent": intent,
            "domain": "v8-tests",
            "version": 1,
            "artifact_type": "compiled_skill",
            "positive_prototype": pos,
            "negative_prototypes": {},
            "decision_threshold": threshold,
            "risk_policy": "advisory",
            "lifecycle_state": "active",
            "validation": {
                "min_accuracy": 0.0,
                "accuracy": 1.0,
                "positives_passed": 1,
                "positives_total": 1,
                "negatives_passed": 1,
                "negatives_total": 1
            },
            "provenance": "v8-retrieval-tests",
            "required_capabilities": [],
            "model_dependencies": [],
            "calibration_artifact": null,
            "revoked": revoked,
            "revocation_state": if revoked { "revoked" } else { "none" }
        }))
        .expect("synthetic skill")
    }

    /// Alphabetic-only code: identifiers containing digits are masked to `ent`
    /// by the production feature pipeline, so a synthetic discriminant must be
    /// a word.
    fn alpha_code(i: usize) -> String {
        let mut n = i;
        let mut s = String::from("zq");
        for _ in 0..4 {
            s.push((b'a' + (n % 26) as u8) as char);
            n /= 26;
        }
        s
    }

    fn proto_tokens(text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let masked = crate::learner::mask_entities(text);
        for tok in crate::learner::tokenize(&masked) {
            if tok.chars().count() >= 6 {
                let end = tok
                    .char_indices()
                    .nth(5)
                    .map(|(i, _)| i)
                    .unwrap_or(tok.len());
                let prefixed = format!("#{}", &tok[..end]);
                if !out.contains(&prefixed) {
                    out.push(prefixed);
                }
            }
            if !out.contains(&tok) {
                out.push(tok);
            }
        }
        out
    }

    fn weighted(tokens: &[String], weight: f32) -> Vec<(String, f32)> {
        tokens.iter().map(|t| (t.clone(), weight)).collect()
    }

    fn unique_bank(n: usize) -> Vec<CompiledSkill> {
        (0..n)
            .map(|i| {
                let text = format!(
                    "please reconcile the ledger ticket {} immediately",
                    alpha_code(i)
                );
                synth_skill(
                    &format!("sk-{i:04}"),
                    &format!("intent_{i:04}"),
                    &weighted(&proto_tokens(&text), 1.0),
                    false,
                    0.08,
                )
            })
            .collect()
    }

    /// Bank shaped like the real-data regression: prototypes hold raw tokens
    /// only, while queries also carry truncated-token prefix features, so scores
    /// never reach 1.0 and margins are thin. That is exactly where a loose
    /// unseen-candidate bound used to turn "decide" into "abstain".
    fn thin_margin_bank(n: usize) -> Vec<CompiledSkill> {
        let shared = ["reconcile", "ledger", "ticket", "account"];
        (0..n)
            .map(|i| {
                let mut toks: Vec<String> = Vec::new();
                toks.push(alpha_code(i));
                toks.push(alpha_code(i + 50_000));
                for s in shared {
                    toks.push(s.to_string());
                }
                synth_skill(
                    &format!("sk-t-{i:04}"),
                    &format!("intent_t_{i:04}"),
                    &weighted(&toks, 1.0),
                    false,
                    0.05,
                )
            })
            .collect()
    }

    /// Bank that exposes a loose unseen-candidate bound: nine query terms are
    /// held at weight 0.1 by every decoy and at weight 1.0 by the winner, so a
    /// bound built from per-term max weight believes a hidden skill could score
    /// ~0.96 even though the true runner-up reaches 0.56. That is the real-data
    /// failure mode behind the 53.2% -> 39.6% coverage drop.
    const BOUND_COMMON: [&str; 9] = [
        "vault", "prism", "cobra", "dingo", "ember", "flint", "glyph", "hoist", "index",
    ];

    fn unseen_bound_bank() -> Vec<CompiledSkill> {
        let mut v: Vec<CompiledSkill> = (0..400)
            .map(|i| {
                let mut toks: Vec<(String, f32)> = BOUND_COMMON
                    .iter()
                    .map(|t| (t.to_string(), 0.1f32))
                    .collect();
                toks.push((alpha_code(i), 1.0));
                synth_skill(
                    &format!("sk-d-{i:03}"),
                    &format!("decoy_{i:03}"),
                    &toks,
                    false,
                    0.05,
                )
            })
            .collect();
        let mut target: Vec<(String, f32)> = vec![("zebra".to_string(), 1.0f32)];
        for t in BOUND_COMMON {
            target.push((t.to_string(), 1.0));
        }
        v.push(synth_skill(
            "sk-target",
            "intent_target",
            &target,
            false,
            0.05,
        ));
        v
    }

    fn unseen_bound_query() -> String {
        let mut q = String::from("zebra");
        for t in BOUND_COMMON {
            q.push(' ');
            q.push_str(t);
        }
        q
    }

    fn thin_margin_query(i: usize) -> String {
        format!(
            "reconcile ledger ticket account {} {}",
            alpha_code(i),
            alpha_code(i + 50_000)
        )
    }

    fn assert_same_decision(a: &MultiSkillDecision, b: &MultiSkillDecision, ctx: &str) {
        assert_eq!(a.matched, b.matched, "matched differs for {ctx}");
        assert_eq!(a.intent, b.intent, "intent differs for {ctx}");
        assert_eq!(a.skill_id, b.skill_id, "skill_id differs for {ctx}");
    }

    fn incremental(skills: Vec<CompiledSkill>) -> IncrementalDomainIndex {
        IncrementalDomainIndex::build("ops", std::sync::Arc::new(skills), RetrievalMode::Auto)
    }

    fn rebuilt(skills: &[CompiledSkill]) -> CompiledDomainIndex {
        CompiledDomainIndex::build_with_retrieval("ops", skills, RetrievalMode::ExactScan)
    }

    #[test]
    fn massive_retrieval_agrees_with_exhaustive_scan() {
        let skills = unique_bank(120);
        let exact =
            CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::ExactScan);
        let auto = CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::Auto);
        assert!(!exact.massive_index_active());
        assert!(auto.massive_index_active());

        for i in 0..120 {
            let q = format!(
                "please reconcile the ledger ticket {} immediately",
                alpha_code(i)
            );
            let a = exact.evaluate(&q, 0.05, None, RiskClass::Informational);
            let b = auto.evaluate(&q, 0.05, None, RiskClass::Informational);
            assert_same_decision(&a, &b, &q);
            assert_eq!(a.intent.as_deref(), Some(format!("intent_{i:04}").as_str()));
        }

        let oos = "my quantum astrophysics banana is orbiting jupiter";
        let a = exact.evaluate(oos, 0.05, None, RiskClass::Informational);
        let b = auto.evaluate(oos, 0.05, None, RiskClass::Informational);
        assert_same_decision(&a, &b, "unrelated input");
        assert!(!b.matched, "unrelated input must abstain");
    }

    /// The V8.0 coverage regression: exact-preserving mode must reproduce
    /// exhaustive decisions when margins are thin, while the opt-in approximate
    /// mode may differ (and any difference must be *more* abstention, never a
    /// different label).
    #[test]
    fn exact_preserving_mode_recovers_unseen_bound_coverage() {
        let skills = unseen_bound_bank();
        let exact =
            CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::ExactScan);
        let auto = CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::Auto);
        let approx =
            CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::Approximate);
        let q = unseen_bound_query();

        let e = exact.evaluate(&q, 0.05, None, RiskClass::Informational);
        let a = auto.evaluate(&q, 0.05, None, RiskClass::Informational);
        let p = approx.evaluate(&q, 0.05, None, RiskClass::Informational);

        assert!(e.matched, "exhaustive engine must decide this query");
        assert_eq!(e.intent.as_deref(), Some("intent_target"));
        assert_same_decision(&e, &a, &q);
        assert!(
            !p.matched,
            "the bounded mode abstains here because its unseen bound over-estimates              the runner-up; this is the regression V8.1 removes"
        );

        let probe = auto.probe_retrieval(&q).expect("massive index active");
        assert!(probe.stats.expanded, "the bound must force full expansion");
        assert!(probe.stats.fully_evaluated);
        assert_eq!(probe.candidates.len(), skills.len());
        assert_eq!(probe.stats.skill_count as usize, skills.len());
    }

    #[test]
    fn high_fanout_bank_falls_back_to_exhaustive_evaluation() {
        let shared = proto_tokens("shared template phrase for every single skill in this bank");
        let skills: Vec<CompiledSkill> = (0..96)
            .map(|i| {
                synth_skill(
                    &format!("sk-h-{i:03}"),
                    &format!("shared_{i:03}"),
                    &weighted(&shared, 1.0),
                    false,
                    0.08,
                )
            })
            .collect();
        let exact =
            CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::ExactScan);
        let auto = CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::Auto);

        let probe = auto.probe_retrieval(&shared.join(" ")).unwrap();
        assert_eq!(
            probe.candidates.len(),
            skills.len(),
            "no selective term: stage 1 must keep every skill"
        );

        let a = exact.evaluate(&shared.join(" "), 0.05, None, RiskClass::Informational);
        let b = auto.evaluate(&shared.join(" "), 0.05, None, RiskClass::Informational);
        assert_same_decision(&a, &b, "all-shared input");
    }

    #[test]
    fn revoked_skill_is_never_returned_by_retrieval() {
        let mut skills = unique_bank(80);
        skills[7].revoked = true;
        skills[7].lifecycle_state = "revoked".to_string();
        let auto = CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::Auto);
        assert_eq!(auto.active_len(), 79);

        let d = auto.evaluate(
            &format!(
                "please reconcile the ledger ticket {} immediately",
                alpha_code(7)
            ),
            0.05,
            None,
            RiskClass::Informational,
        );
        assert_ne!(d.skill_id.as_deref(), Some("sk-0007"));
        assert_ne!(d.intent.as_deref(), Some("intent_0007"));
    }

    #[test]
    fn small_banks_keep_the_exhaustive_path() {
        let skills = unique_bank(7);
        let auto = CompiledDomainIndex::build("ops", &skills);
        assert!(!auto.massive_index_active());
        let forced =
            CompiledDomainIndex::build_with_retrieval("ops", &skills, RetrievalMode::Approximate);
        assert!(forced.massive_index_active());
        for i in 0..7 {
            let q = format!(
                "please reconcile the ledger ticket {} immediately",
                alpha_code(i)
            );
            let a = auto.evaluate(&q, 0.05, None, RiskClass::Informational);
            let b = forced.evaluate(&q, 0.05, None, RiskClass::Informational);
            assert_eq!(a.intent, b.intent, "query={q}");
        }
    }

    #[test]
    fn incremental_upsert_matches_a_full_rebuild() {
        let base = thin_margin_bank(80);
        let index = incremental(base.clone());
        assert!(index.segmented());
        assert_eq!(index.generation(), 1);

        let extra_text = format!(
            "ledger ticket account {} {}",
            alpha_code(900),
            alpha_code(901)
        );
        let extra = synth_skill(
            "sk-new-01",
            "intent_new_01",
            &weighted(&proto_tokens(&extra_text), 1.0),
            false,
            0.05,
        );
        let report = index.upsert(std::sync::Arc::new(vec![extra.clone()]));
        assert!(report.incremental);
        assert_eq!(report.added, 1);
        assert_eq!(index.generation(), 2);
        assert_eq!(index.active_len(), 81);

        let mut union = base.clone();
        union.push(extra);
        let reference = rebuilt(&union);

        for i in 0..80 {
            let q = thin_margin_query(i);
            let a = index.evaluate(&q, 0.05, None, RiskClass::Informational);
            let b = reference.evaluate(&q, 0.05, None, RiskClass::Informational);
            assert_same_decision(&a, &b, &q);
        }
        let q = format!(
            "reconcile ledger account {} {}",
            alpha_code(900),
            alpha_code(901)
        );
        assert_same_decision(
            &index.evaluate(&q, 0.05, None, RiskClass::Informational),
            &reference.evaluate(&q, 0.05, None, RiskClass::Informational),
            "delta skill query",
        );
    }

    #[test]
    fn replacement_shadows_the_previous_version() {
        let base = unique_bank(70);
        let index = incremental(base);

        let replacement = synth_skill(
            "sk-0003",
            "intent_0003",
            &weighted(&proto_tokens("quarterly payroll remittance schedule"), 1.0),
            false,
            0.08,
        );
        let report = index.upsert(std::sync::Arc::new(vec![replacement]));
        assert_eq!(report.replaced, 1);
        assert_eq!(report.added, 0);

        let old_query = format!(
            "please reconcile the ledger ticket {} immediately",
            alpha_code(3)
        );
        let d = index.evaluate(&old_query, 0.05, None, RiskClass::Informational);
        assert_ne!(
            d.intent.as_deref(),
            Some("intent_0003"),
            "the replaced version must not answer for the old prototype"
        );

        let d = index.evaluate(
            "quarterly payroll remittance schedule",
            0.05,
            None,
            RiskClass::Informational,
        );
        assert_eq!(d.intent.as_deref(), Some("intent_0003"));
    }

    #[test]
    fn revocation_and_compaction_preserve_decisions() {
        let base = thin_margin_bank(70);
        let index = incremental(base.clone());
        let before: Vec<MultiSkillDecision> = (0..70)
            .map(|i| index.evaluate(&thin_margin_query(i), 0.05, None, RiskClass::Informational))
            .collect();

        let report = index.revoke(&["sk-t-0004"]);
        assert_eq!(report.revoked, 1);
        assert_eq!(index.active_len(), 69);
        let d = index.evaluate(&thin_margin_query(4), 0.05, None, RiskClass::Informational);
        assert_ne!(d.intent.as_deref(), Some("intent_t_0004"));

        let compact = index.compact();
        assert_eq!(compact.segments, 1);
        assert_eq!(index.segment_count(), 1);
        assert_eq!(index.active_len(), 69);

        for i in [0usize, 1, 2, 5, 40, 69] {
            let a = &before[i];
            let b = index.evaluate(&thin_margin_query(i), 0.05, None, RiskClass::Informational);
            assert_eq!(a.matched, b.matched, "compaction changed coverage at {i}");
            assert_eq!(a.intent, b.intent, "compaction changed intent at {i}");
        }

        let reference: Vec<CompiledSkill> = base
            .into_iter()
            .filter(|s| s.skill_id != "sk-t-0004")
            .collect();
        let reference = rebuilt(&reference);
        for i in 0..70 {
            if i == 4 {
                continue;
            }
            let q = thin_margin_query(i);
            assert_same_decision(
                &index.evaluate(&q, 0.05, None, RiskClass::Informational),
                &reference.evaluate(&q, 0.05, None, RiskClass::Informational),
                &q,
            );
        }
    }

    #[test]
    fn concurrent_readers_see_a_consistent_generation() {
        let index = incremental(thin_margin_bank(70));
        let queries: Vec<String> = (0..70).map(thin_margin_query).collect();
        let stop = std::sync::atomic::AtomicBool::new(false);

        std::thread::scope(|scope| {
            for _ in 0..4 {
                let index = &index;
                let queries = &queries;
                let stop = &stop;
                scope.spawn(move || {
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        for q in queries {
                            let d = index.evaluate(q, 0.05, None, RiskClass::Informational);
                            if let Some(intent) = d.intent {
                                assert!(intent.starts_with("intent_t_"), "unexpected {intent}");
                            }
                        }
                    }
                });
            }

            for k in 0..20 {
                let mut batch = Vec::new();
                for j in 0..3 {
                    let code = alpha_code(20_000 + k * 3 + j);
                    batch.push(synth_skill(
                        &format!("sk-c-{k}-{j}"),
                        &format!("intent_c_{k}_{j}"),
                        &weighted(
                            &proto_tokens(&format!("reconcile ledger {code} account")),
                            1.0,
                        ),
                        false,
                        0.05,
                    ));
                }
                index.upsert(std::sync::Arc::new(batch));
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        });

        assert_eq!(index.generation(), 21);
        assert_eq!(index.active_len(), 130);
    }

    /// Production path: the registry the runtime uses must publish index
    /// updates through the lifecycle and keep decisions consistent.
    #[test]
    fn registry_publishes_generations_incrementally() {
        use crate::knowledge::DEFAULT_ALLOWLISTED_CAPABILITIES;

        let dir = std::env::temp_dir().join(format!(
            "alr-v8-incr-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = CompiledSkillStore::new(&dir);
        let compiler = KnowledgeCompiler::default();

        for i in 0..3 {
            let intent = format!("reg_intent_{i}");
            let mut proposal = KnowledgeProposal::from_examples(
                format!("reg-skill-{i}"),
                &intent,
                "ops",
                vec![
                    LabeledExample::new(format!("reconcile ledger {intent} alpha"), intent.clone()),
                    LabeledExample::new(format!("reconcile ledger {intent} beta"), intent.clone()),
                    LabeledExample::new("send the invoice to the client", "other".to_string()),
                ],
            );
            proposal.positive_checks = vec![format!("reconcile ledger {intent} alpha")];
            proposal.negative_checks = vec!["send the invoice to the client".to_string()];
            proposal.required_capabilities = vec!["classify_intent".into()];
            let compiled = store
                .compile_and_save(&compiler, &proposal, DEFAULT_ALLOWLISTED_CAPABILITIES)
                .unwrap();
            store
                .activate("default", &format!("reg-skill-{i}"), compiled.version)
                .unwrap();
        }

        let registry = crate::continuous_learning::ConcurrentSkillRegistry::open(
            store.clone(),
            "default",
            "ops",
        )
        .unwrap();
        assert_eq!(registry.active_count(), 3);
        assert!(registry.index_segmented());
        let gen_before = registry.index_generation();

        let mut proposal = KnowledgeProposal::from_examples(
            "reg-skill-0",
            "reg_intent_0",
            "ops",
            vec![
                LabeledExample::new("quarterly payroll remittance schedule", "reg_intent_0"),
                LabeledExample::new("quarterly payroll remittance file", "reg_intent_0"),
                LabeledExample::new("send the invoice to the client", "other".to_string()),
            ],
        );
        proposal.positive_checks = vec!["quarterly payroll remittance schedule".to_string()];
        proposal.negative_checks = vec!["send the invoice to the client".to_string()];
        proposal.required_capabilities = vec!["classify_intent".into()];
        let v2 = store
            .compile_and_save(&compiler, &proposal, DEFAULT_ALLOWLISTED_CAPABILITIES)
            .unwrap();
        store
            .activate("default", "reg-skill-0", v2.version)
            .unwrap();
        registry.reload_snapshot().unwrap();
        assert!(
            registry.index_generation() > gen_before,
            "reload must publish a generation"
        );

        let decision = registry.evaluate(
            "quarterly payroll remittance schedule",
            0.02,
            None,
            RiskClass::Informational,
        );
        assert_eq!(
            decision.intent.as_deref(),
            Some("reg_intent_0"),
            "promoted version must answer through the registry"
        );

        // Rollback publishes the previous version as a new delta segment that
        // shadows the version it replaces.
        registry.rollback_atomic("reg-skill-0", 1).unwrap();
        let rolled = registry.evaluate(
            "quarterly payroll remittance schedule",
            0.02,
            None,
            RiskClass::Informational,
        );
        assert_ne!(
            rolled.intent.as_deref(),
            Some("reg_intent_0"),
            "rollback must re-publish the previous prototype"
        );
        // Index-vs-store parity after rollback: the published state must answer
        // exactly like an exhaustive index over the store's active skills.
        let active = store.list_active_skills("default", Some("ops")).unwrap();
        let reference =
            CompiledDomainIndex::build_with_retrieval("ops", &active, RetrievalMode::ExactScan);
        for q in [
            "reconcile ledger reg_intent_0 alpha",
            "quarterly payroll remittance schedule",
            "send the invoice to the client",
        ] {
            assert_same_decision(
                &registry.evaluate(q, 0.02, None, RiskClass::Informational),
                &reference.evaluate(q, 0.02, None, RiskClass::Informational),
                q,
            );
        }

        // Concurrent inference while the registry reloads its snapshot.
        let queries = [
            "reconcile ledger reg_intent_0 alpha",
            "reconcile ledger reg_intent_1 alpha",
            "quarterly payroll remittance schedule",
        ];
        let stop = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..3 {
                let registry = &registry;
                let stop = &stop;
                scope.spawn(move || {
                    let mut i = 0usize;
                    while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                        let d = registry.evaluate(
                            queries[i % queries.len()],
                            0.02,
                            None,
                            RiskClass::Informational,
                        );
                        if let Some(intent) = d.intent {
                            assert!(
                                intent.starts_with("reg_intent_") || intent.starts_with("other"),
                                "unexpected intent {intent}"
                            );
                        }
                        i += 1;
                    }
                });
            }
            for _ in 0..8 {
                registry.reload_snapshot().unwrap();
            }
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        });

        registry
            .revoke_atomic("reg-skill-2", "test revocation")
            .unwrap();
        assert_eq!(registry.active_count(), 2);
        let rev = registry.evaluate(
            "reconcile ledger reg_intent_2 alpha",
            0.02,
            None,
            RiskClass::Informational,
        );
        assert_ne!(rev.intent.as_deref(), Some("reg_intent_2"));

        let compact = registry.compact_index();
        assert_eq!(compact.segments, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
