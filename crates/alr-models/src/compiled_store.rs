//! Persistent, tenant-isolated Knowledge Compiler store and multi-skill runtime.
//!
//! Integrates compiled skills ([`CompiledSkill`]) with atomic disk persistence,
//! SHA-256 integrity checks, strict lifecycle/version governance, revocation,
//! rollback, audit trail, and competing-boundary multi-skill classification.

use crate::classifiers::SparseLinearClassifier;
use crate::decision_runtime::{CalibrationRuntime, DecisionEnvelope, RiskClass};
use crate::knowledge::{
    validate_proposal_security, CompiledSkill, CompiledValidation, KnowledgeCompiler,
    KnowledgeProposal,
};
use crate::learner::{mask_entities, LabeledExample, SkillState};
use anyhow::{bail, Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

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
    /// after lifecycle changes (`activate`, `rollback`, `revoke`).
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
        let margin = (best_conf - second_conf).max(0.0);
        let novelty = (1.0 - best_pos).clamp(0.0, 1.0);
        let ood_rejected = best_pos < best_thresh as f64;
        let boundary_failed = best_neg >= best_pos;
        let margin_failed = skill_details.len() > 1 && margin < min_margin;
        let abstained = ood_rejected || boundary_failed || margin_failed;

        let reason = if ood_rejected {
            format!("OOD/low similarity ({best_pos:.3} < threshold {best_thresh:.3})")
        } else if boundary_failed {
            format!(
                "negative boundary ({best_neg:.3}) matched or exceeded positive ({best_pos:.3})"
            )
        } else if margin_failed {
            format!("ambiguous margin ({margin:.3} < min_margin {min_margin:.3})")
        } else {
            format!("matched active skill `{best_sid}` for intent `{best_intent}`")
        };

        let probs_for_env: BTreeMap<String, f64> = {
            let sum: f64 = competing.values().sum::<f64>().max(1e-9);
            competing
                .iter()
                .map(|(k, v)| (k.clone(), v / sum))
                .collect()
        };
        let envelope = calibration.map(|cal| {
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
}
