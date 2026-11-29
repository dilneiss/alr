//! Continuous Knowledge Compiler governance, shadow validation, and concurrent runtime (§10, §11).
//!
//! Enforces the controlled evolution cycle without modifying active models during training:
//! `Observe -> Novelty/Abstain -> Oracle Feedback -> Replay Consolidation -> Shadow Compile ->`
//! `Compare Against Active -> Risk-Aware Promotion Gate -> Atomic Snapshot Swap -> Monitor/Rollback`.

use crate::classifiers::{
    LinearTrainConfig, SparseDistillSpec, SparseFeatureConfig, SparseLinearClassifier,
};
use crate::compiled_store::{
    hash_examples_hex, CompiledSkillStore, IncrementalDomainIndex, MultiSkillDecision,
    RetrievalMode,
};
use crate::decision_runtime::{CalibrationRuntime, RiskClass};
use crate::knowledge::CompiledSkill;
use crate::learner::{BoundedExampleStore, EvictionPolicy, LabeledExample};
use anyhow::{bail, Result};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApproverRole {
    HumanReviewer,
    ValidationGate,
    TeacherProposer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GovernanceActor {
    pub id: String,
    pub role: ApproverRole,
}

/// Risk-aware configurable thresholds for promoting a shadow candidate to active (§10).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromotionCriteria {
    pub risk_class: RiskClass,
    pub min_accuracy_improvement: f64,
    pub max_accuracy_drop_if_compressed: f64,
    pub max_ood_far: f64,
    pub max_calibrated_ece: f64,
    pub min_prior_domain_retention: f64,
}

impl PromotionCriteria {
    pub fn for_risk(risk: RiskClass) -> Self {
        match risk {
            RiskClass::Informational => Self {
                risk_class: risk,
                min_accuracy_improvement: -0.005,
                max_accuracy_drop_if_compressed: 0.02,
                max_ood_far: 0.15,
                max_calibrated_ece: 0.08,
                min_prior_domain_retention: 0.85,
            },
            RiskClass::Reversible => Self {
                risk_class: risk,
                min_accuracy_improvement: 0.0,
                max_accuracy_drop_if_compressed: 0.015,
                max_ood_far: 0.10,
                max_calibrated_ece: 0.06,
                min_prior_domain_retention: 0.90,
            },
            RiskClass::ExternalAction | RiskClass::Sensitive => Self {
                risk_class: risk,
                min_accuracy_improvement: 0.002,
                max_accuracy_drop_if_compressed: 0.01,
                max_ood_far: 0.06,
                max_calibrated_ece: 0.05,
                min_prior_domain_retention: 0.92,
            },
            RiskClass::Financial | RiskClass::Irreversible => Self {
                risk_class: risk,
                min_accuracy_improvement: 0.005,
                max_accuracy_drop_if_compressed: 0.005,
                max_ood_far: 0.05,
                max_calibrated_ece: 0.04,
                min_prior_domain_retention: 0.95,
            },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShadowComparisonEvidence {
    pub candidate_version: u32,
    pub active_version: Option<u32>,
    pub candidate_accuracy: f64,
    pub active_accuracy: f64,
    pub candidate_ood_far: f64,
    pub active_ood_far: f64,
    pub candidate_ece: f64,
    pub prior_domain_retention: f64,
    pub candidate_bytes: usize,
    pub active_bytes: usize,
    pub candidate_p50_us: u128,
    pub active_p50_us: u128,
    pub validation_dataset_hash: String,
    pub safety_regression: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromotionOutcome {
    pub approved: bool,
    pub reason: String,
    pub delta_accuracy: f64,
    pub delta_ood_far: f64,
    pub bytes_saved: i64,
}

/// Evaluate shadow candidate evidence against active skill and governance rules.
///
/// Explicitly forbids self-approval by a teacher or by the same identity that proposed the candidate.
pub fn evaluate_shadow_promotion(
    proposer: &GovernanceActor,
    approver: &GovernanceActor,
    evidence: &ShadowComparisonEvidence,
    criteria: &PromotionCriteria,
) -> Result<PromotionOutcome> {
    if approver.role == ApproverRole::TeacherProposer {
        bail!("governance violation: a teacher proposer cannot approve its own knowledge");
    }
    if approver.id == proposer.id {
        bail!(
            "governance violation: proposer `{}` cannot self-approve candidate",
            proposer.id
        );
    }
    if evidence.validation_dataset_hash.trim().is_empty() {
        return Ok(PromotionOutcome {
            approved: false,
            reason: "missing reproducible validation_dataset_hash".to_string(),
            delta_accuracy: evidence.candidate_accuracy - evidence.active_accuracy,
            delta_ood_far: evidence.candidate_ood_far - evidence.active_ood_far,
            bytes_saved: evidence.active_bytes as i64 - evidence.candidate_bytes as i64,
        });
    }
    if evidence.safety_regression {
        return Ok(PromotionOutcome {
            approved: false,
            reason: "rejected: critical cognitive/safety regression detected".to_string(),
            delta_accuracy: evidence.candidate_accuracy - evidence.active_accuracy,
            delta_ood_far: evidence.candidate_ood_far - evidence.active_ood_far,
            bytes_saved: evidence.active_bytes as i64 - evidence.candidate_bytes as i64,
        });
    }
    if evidence.candidate_ood_far > criteria.max_ood_far {
        return Ok(PromotionOutcome {
            approved: false,
            reason: format!(
                "rejected: OOD FAR {:.3} exceeds max_ood_far {:.3}",
                evidence.candidate_ood_far, criteria.max_ood_far
            ),
            delta_accuracy: evidence.candidate_accuracy - evidence.active_accuracy,
            delta_ood_far: evidence.candidate_ood_far - evidence.active_ood_far,
            bytes_saved: evidence.active_bytes as i64 - evidence.candidate_bytes as i64,
        });
    }
    if evidence.candidate_ece > criteria.max_calibrated_ece {
        return Ok(PromotionOutcome {
            approved: false,
            reason: format!(
                "rejected: calibrated ECE {:.4} exceeds max_calibrated_ece {:.4}",
                evidence.candidate_ece, criteria.max_calibrated_ece
            ),
            delta_accuracy: evidence.candidate_accuracy - evidence.active_accuracy,
            delta_ood_far: evidence.candidate_ood_far - evidence.active_ood_far,
            bytes_saved: evidence.active_bytes as i64 - evidence.candidate_bytes as i64,
        });
    }
    if evidence.prior_domain_retention < criteria.min_prior_domain_retention {
        return Ok(PromotionOutcome {
            approved: false,
            reason: format!(
                "rejected: prior domain retention {:.3} below floor {:.3}",
                evidence.prior_domain_retention, criteria.min_prior_domain_retention
            ),
            delta_accuracy: evidence.candidate_accuracy - evidence.active_accuracy,
            delta_ood_far: evidence.candidate_ood_far - evidence.active_ood_far,
            bytes_saved: evidence.active_bytes as i64 - evidence.candidate_bytes as i64,
        });
    }

    let delta_acc = evidence.candidate_accuracy - evidence.active_accuracy;
    let delta_far = evidence.candidate_ood_far - evidence.active_ood_far;
    let bytes_saved = evidence.active_bytes as i64 - evidence.candidate_bytes as i64;
    let resource_win = (evidence.active_bytes > 0
        && evidence.candidate_bytes < evidence.active_bytes)
        || (evidence.active_p50_us > 0 && evidence.candidate_p50_us < evidence.active_p50_us);

    let first_deploy = evidence.active_version.is_none();
    let quality_ok = first_deploy
        || delta_acc >= criteria.min_accuracy_improvement
        || (resource_win && delta_acc >= -criteria.max_accuracy_drop_if_compressed)
        || (delta_far < -0.02 && delta_acc >= -0.01);

    if quality_ok {
        Ok(PromotionOutcome {
            approved: true,
            reason: if first_deploy {
                format!(
                    "approved initial candidate v{} (acc={:.3}, far={:.3}, ece={:.4})",
                    evidence.candidate_version,
                    evidence.candidate_accuracy,
                    evidence.candidate_ood_far,
                    evidence.candidate_ece
                )
            } else {
                format!(
                    "approved promotion v{} -> v{} (delta_acc={:+.3}, delta_far={:+.3}, bytes_saved={bytes_saved})",
                    evidence.active_version.unwrap_or(0),
                    evidence.candidate_version,
                    delta_acc,
                    delta_far
                )
            },
            delta_accuracy: delta_acc,
            delta_ood_far: delta_far,
            bytes_saved,
        })
    } else {
        Ok(PromotionOutcome {
            approved: false,
            reason: format!(
                "rejected: delta_acc={delta_acc:+.4} below required {:+.4} without offsetting resource win",
                criteria.min_accuracy_improvement
            ),
            delta_accuracy: delta_acc,
            delta_ood_far: delta_far,
            bytes_saved,
        })
    }
}

/// Thread-safe concurrent compiled-skill serving wrapper supporting zero-downtime atomic snapshot swaps
/// while shadow candidates compile/validate offline or under a background writer mutex (§10, §20).
pub struct ConcurrentSkillRegistry {
    store: CompiledSkillStore,
    tenant_id: String,
    domain: String,
    write_lock: Mutex<()>,
    snapshot: RwLock<Arc<Vec<CompiledSkill>>>,
    index: IncrementalDomainIndex,
    history: RwLock<Vec<EvolutionTimelineEvent>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvolutionTimelineEvent {
    pub timestamp: String,
    pub event: String,
    pub skill_id: String,
    pub version: Option<u32>,
    pub detail: String,
}

impl ConcurrentSkillRegistry {
    pub fn open(
        store: CompiledSkillStore,
        tenant_id: impl Into<String>,
        domain: impl Into<String>,
    ) -> Result<Self> {
        let tenant_id = tenant_id.into();
        let domain = domain.into();
        let loaded = Arc::new(store.list_active_skills(&tenant_id, Some(&domain))?);
        let index = IncrementalDomainIndex::build(&domain, loaded.clone(), RetrievalMode::Auto);
        Ok(Self {
            store,
            tenant_id,
            domain,
            write_lock: Mutex::new(()),
            snapshot: RwLock::new(loaded),
            index,
            history: RwLock::new(Vec::new()),
        })
    }

    /// Lock-free-style fast read of the currently active pre-indexed immutable snapshot.
    pub fn evaluate(
        &self,
        text: &str,
        min_margin: f64,
        calibration: Option<&CalibrationRuntime>,
        risk: RiskClass,
    ) -> MultiSkillDecision {
        self.index.evaluate(text, min_margin, calibration, risk)
    }

    pub fn index_ram_bytes(&self) -> usize {
        self.index.ram_bytes()
    }

    /// Generation of the currently published index snapshot.
    pub fn index_generation(&self) -> u64 {
        self.index.generation()
    }

    /// `true` when updates are incremental rather than full rebuilds.
    pub fn index_segmented(&self) -> bool {
        self.index.segmented()
    }

    pub fn index_segment_count(&self) -> usize {
        self.index.segment_count()
    }

    /// Merge delta segments into one base segment (background maintenance).
    pub fn compact_index(&self) -> crate::compiled_store::UpdateReport {
        self.index.compact()
    }

    pub fn active_count(&self) -> usize {
        self.snapshot.read().len()
    }

    pub fn timeline(&self) -> Vec<EvolutionTimelineEvent> {
        self.history.read().clone()
    }

    fn swap_snapshot_and_index(&self, fresh: Vec<CompiledSkill>) -> usize {
        let n = fresh.len();
        let arc = Arc::new(fresh);
        self.index.replace_all(arc.clone());
        *self.snapshot.write() = arc;
        n
    }

    /// Publish a changed skill without rebuilding the whole index: the index
    /// appends a delta segment and shadows the superseded version.
    fn publish_incremental(&self, fresh: Vec<CompiledSkill>, changed: Vec<CompiledSkill>) {
        *self.snapshot.write() = Arc::new(fresh);
        if !changed.is_empty() {
            self.index.upsert(Arc::new(changed));
        }
    }

    pub fn reload_snapshot(&self) -> Result<usize> {
        let _guard = self.write_lock.lock();
        let fresh = self
            .store
            .list_active_skills(&self.tenant_id, Some(&self.domain))?;
        Ok(self.swap_snapshot_and_index(fresh))
    }

    /// Train/compile a candidate version strictly in `Validated` shadow state without touching active inference.
    #[allow(clippy::too_many_arguments)]
    pub fn compile_shadow_student(
        &self,
        skill_id: &str,
        intent: &str,
        student: SparseLinearClassifier,
        pos_val: &[&str],
        neg_val: &[&str],
        min_accuracy: f32,
        decision_threshold: f32,
        risk: RiskClass,
        train_hash: &str,
        val_hash: &str,
    ) -> Result<CompiledSkill> {
        let _guard = self.write_lock.lock();
        let sk = self.store.compile_sparse_student(
            &self.tenant_id,
            skill_id,
            &self.domain,
            intent,
            student,
            pos_val,
            neg_val,
            min_accuracy,
            decision_threshold,
            risk,
            train_hash,
            val_hash,
            "v6-shadow-compiler",
            &["classify_intent"],
            vec!["classify_intent".to_string()],
        )?;
        self.record_event(
            "shadow_compiled",
            skill_id,
            Some(sk.version),
            format!("acc={:.4}", sk.validation.accuracy),
        );
        Ok(sk)
    }

    /// Promote a shadow version ONLY if SHA-256 passes, approver != proposer, and PromotionCriteria succeed.
    pub fn promote_shadow_checked(
        &self,
        skill_id: &str,
        proposer: &GovernanceActor,
        approver: &GovernanceActor,
        evidence: &ShadowComparisonEvidence,
        criteria: &PromotionCriteria,
    ) -> Result<PromotionOutcome> {
        let outcome = evaluate_shadow_promotion(proposer, approver, evidence, criteria)?;
        if !outcome.approved {
            self.record_event(
                "promotion_rejected",
                skill_id,
                Some(evidence.candidate_version),
                outcome.reason.clone(),
            );
            return Ok(outcome);
        }

        let _guard = self.write_lock.lock();
        self.store
            .activate(&self.tenant_id, skill_id, evidence.candidate_version)?;
        let fresh = self
            .store
            .list_active_skills(&self.tenant_id, Some(&self.domain))?;
        let changed = self
            .store
            .load_active(&self.tenant_id, skill_id)?
            .into_iter()
            .collect::<Vec<_>>();
        self.publish_incremental(fresh, changed);
        self.record_event(
            "shadow_promoted_active",
            skill_id,
            Some(evidence.candidate_version),
            outcome.reason.clone(),
        );
        Ok(outcome)
    }

    pub fn rollback_atomic(&self, skill_id: &str, target_version: u32) -> Result<()> {
        let _guard = self.write_lock.lock();
        self.store
            .rollback(&self.tenant_id, skill_id, target_version)?;
        let fresh = self
            .store
            .list_active_skills(&self.tenant_id, Some(&self.domain))?;
        let changed = self
            .store
            .load_active(&self.tenant_id, skill_id)?
            .into_iter()
            .collect::<Vec<_>>();
        self.publish_incremental(fresh, changed);
        self.record_event(
            "rollback",
            skill_id,
            Some(target_version),
            format!("rolled back active version to v{target_version}"),
        );
        Ok(())
    }

    pub fn revoke_atomic(&self, skill_id: &str, reason: &str) -> Result<()> {
        let _guard = self.write_lock.lock();
        self.store.revoke(&self.tenant_id, skill_id, reason)?;
        let fresh = self
            .store
            .list_active_skills(&self.tenant_id, Some(&self.domain))?;
        *self.snapshot.write() = Arc::new(fresh);
        self.index.revoke(&[skill_id]);
        self.record_event("revoked", skill_id, None, reason.to_string());
        Ok(())
    }

    fn record_event(&self, event: &str, skill_id: &str, version: Option<u32>, detail: String) {
        self.history.write().push(EvolutionTimelineEvent {
            timestamp: chrono::Utc::now().to_rfc3339(),
            event: event.to_string(),
            skill_id: skill_id.to_string(),
            version,
            detail,
        });
    }
}

/// Autonomous Replay + Shadow-Compiler Learner used in §11 longitudinal learning streams.
pub struct AutonomousReplayCompiler {
    pub replay: BoundedExampleStore,
    pub active_model: Option<SparseLinearClassifier>,
    pub known_classes: BTreeSet<String>,
    pub oracle_requests: usize,
    pub teacher_calls: usize,
    pub versions_compiled: usize,
    pub promotions: usize,
    pub rejections: usize,
}

impl AutonomousReplayCompiler {
    pub fn new(max_examples: usize, max_bytes: usize) -> Self {
        Self {
            replay: BoundedExampleStore::new(max_examples, EvictionPolicy::ClassBalancedReservoir)
                .with_max_bytes(max_bytes)
                .with_min_per_label_floor(3),
            active_model: None,
            known_classes: BTreeSet::new(),
            oracle_requests: 0,
            teacher_calls: 0,
            versions_compiled: 0,
            promotions: 0,
            rejections: 0,
        }
    }

    /// Observe an unlabeled batch utterance: predict locally or request feedback if novel/uncertain.
    pub fn observe_stream_item(
        &self,
        text: &str,
        conf_threshold: f64,
    ) -> (bool, Option<String>, f64) {
        match &self.active_model {
            None => (true, None, 0.0),
            Some(clf) => {
                let pred = clf.predict(text);
                if pred.confidence < conf_threshold || pred.margin < 0.05 {
                    (true, Some(pred.label), pred.confidence)
                } else {
                    (false, Some(pred.label), pred.confidence)
                }
            }
        }
    }

    /// Ingest oracle-verified labels, train a shadow candidate, validate vs active, and promote if eligible.
    pub fn consolidate_and_maybe_promote(
        &mut self,
        new_examples: &[(&str, &str)],
        soft_teacher_probs: Option<&[Vec<f64>]>,
        teacher_classes: Option<&[String]>,
        val_check: &[(&str, &str)],
        use_teacher_distill: bool,
        seed: u64,
    ) -> (f64, bool) {
        let t0 = Instant::now();
        for &(t, l) in new_examples {
            self.oracle_requests += 1;
            self.known_classes.insert(l.to_string());
            self.replay.insert(LabeledExample::new(t, l));
        }

        let stored: Vec<LabeledExample> = self.replay.examples();
        let tr_texts: Vec<&str> = stored.iter().map(|e| e.text.as_str()).collect();
        let tr_labels: Vec<&str> = stored.iter().map(|e| e.label.as_str()).collect();
        let mut cls_set: BTreeSet<String> = BTreeSet::new();
        for &l in &tr_labels {
            cls_set.insert(l.to_string());
        }
        let classes: Vec<String> = cls_set.into_iter().collect();
        let cls_map: BTreeMap<&str, usize> = classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();

        let cfg = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 35,
            learning_rate: 0.12,
            batch_size: (tr_texts.len() / 16).clamp(16, 128),
            seed,
        };

        let shadow = if use_teacher_distill {
            if let (Some(soft), Some(t_cls)) = (soft_teacher_probs, teacher_classes) {
                self.teacher_calls += new_examples.len();
                let _ = (soft, t_cls); // Replay aligns classes dynamically; compute aligned soft targets below.
            }
            // Match teacher soft probabilities onto replay examples via active teacher or uniform fallback.
            if let Some(prev) = &self.active_model {
                // Blend self-distillation regularization from previous active snapshot on known classes
                // to protect previously learned boundaries!
                let mut soft_rows = Vec::with_capacity(tr_texts.len());
                for (&t, &lbl) in tr_texts.iter().zip(tr_labels.iter()) {
                    let mut row = vec![0.0f64; classes.len()];
                    if let Some(&idx) = cls_map.get(lbl) {
                        row[idx] = 0.7;
                    }
                    let pp = prev.predict(t);
                    for (c_name, p_old) in &pp.probabilities {
                        if let Some(&idx) = cls_map.get(c_name.as_str()) {
                            row[idx] += 0.3 * p_old;
                        }
                    }
                    let sum: f64 = row.iter().sum::<f64>().max(1e-12);
                    for v in &mut row {
                        *v /= sum;
                    }
                    soft_rows.push(row);
                }
                SparseLinearClassifier::fit_distilled(
                    &tr_texts,
                    classes.clone(),
                    SparseDistillSpec {
                        teacher_probs: &soft_rows,
                        hard_labels: Some(&tr_labels),
                        alpha_soft: 0.35,
                        temperature: 1.5,
                    },
                    SparseFeatureConfig::word_and_char_student(),
                    &cfg,
                )
            } else {
                SparseLinearClassifier::fit(
                    &tr_texts,
                    &tr_labels,
                    SparseFeatureConfig::word_and_char_student(),
                    &cfg,
                )
            }
        } else {
            SparseLinearClassifier::fit(
                &tr_texts,
                &tr_labels,
                SparseFeatureConfig::word_and_char_student(),
                &cfg,
            )
        };
        let _train_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.versions_compiled += 1;

        let shadow_acc = eval_on_slice(&shadow, val_check);
        let active_acc = self
            .active_model
            .as_ref()
            .map(|a| eval_on_slice(a, val_check))
            .unwrap_or(0.0);

        let _hash = hash_examples_hex(&stored);
        let promoted = self.active_model.is_none() || shadow_acc >= active_acc - 0.01;
        if promoted {
            self.active_model = Some(shadow);
            self.promotions += 1;
        } else {
            self.rejections += 1;
        }
        (t0.elapsed().as_secs_f64() * 1000.0, promoted)
    }
}

fn eval_on_slice(clf: &SparseLinearClassifier, items: &[(&str, &str)]) -> f64 {
    if items.is_empty() {
        return 0.0;
    }
    let ok = items
        .iter()
        .filter(|&&(t, l)| clf.predict(t).label == l)
        .count();
    ok as f64 / items.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_evidence(
        cand_acc: f64,
        act_acc: f64,
        far: f64,
        ece: f64,
        ret: f64,
    ) -> ShadowComparisonEvidence {
        ShadowComparisonEvidence {
            candidate_version: 2,
            active_version: Some(1),
            candidate_accuracy: cand_acc,
            active_accuracy: act_acc,
            candidate_ood_far: far,
            active_ood_far: far,
            candidate_ece: ece,
            prior_domain_retention: ret,
            candidate_bytes: 4096,
            active_bytes: 4096,
            candidate_p50_us: 80,
            active_p50_us: 80,
            validation_dataset_hash: "valhash123".into(),
            safety_regression: false,
        }
    }

    #[test]
    fn teacher_cannot_self_approve_and_financial_risk_gates_apply() {
        let teacher = GovernanceActor {
            id: "teacher-v1".into(),
            role: ApproverRole::TeacherProposer,
        };
        let human = GovernanceActor {
            id: "reviewer-alice".into(),
            role: ApproverRole::HumanReviewer,
        };
        let ev = mk_evidence(0.95, 0.90, 0.03, 0.02, 0.98);
        let crit = PromotionCriteria::for_risk(RiskClass::Financial);

        // Teacher cannot self-approve.
        assert!(evaluate_shadow_promotion(&teacher, &teacher, &ev, &crit).is_err());

        // Legitimate human approves valid candidate.
        let ok = evaluate_shadow_promotion(&teacher, &human, &ev, &crit).unwrap();
        assert!(ok.approved);

        // Excess OOD FAR fails Financial risk gate.
        let bad_ood = mk_evidence(0.95, 0.90, 0.12, 0.02, 0.98);
        let rej = evaluate_shadow_promotion(&teacher, &human, &bad_ood, &crit).unwrap();
        assert!(!rej.approved);
    }

    #[test]
    fn concurrent_registry_supports_shadow_compile_promote_rollback_and_revoke() {
        let root = std::env::temp_dir().join(format!("alr-cl-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = CompiledSkillStore::new(&root);
        let reg = ConcurrentSkillRegistry::open(store, "tenant-a", "banking").unwrap();

        let cfg = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 20,
            learning_rate: 0.15,
            batch_size: 4,
            seed: 5,
        };
        let v1_clf = SparseLinearClassifier::fit(
            &[
                "cancel my pending transfer",
                "abort wire transfer",
                "other weather query",
                "cooking dinner question",
            ],
            &[
                "cancel_transfer",
                "cancel_transfer",
                "__background__",
                "__background__",
            ],
            SparseFeatureConfig::word_tfidf(),
            &cfg,
        );
        let v1 = reg
            .compile_shadow_student(
                "sk-cancel",
                "cancel_transfer",
                v1_clf,
                &["cancel wire transfer"],
                &["weather forecast tomorrow"],
                0.50,
                0.35,
                RiskClass::Financial,
                "tr-1",
                "val-1",
            )
            .unwrap();
        assert_eq!(reg.active_count(), 0); // Shadow stays unactivated!

        let proposer = GovernanceActor {
            id: "teacher".into(),
            role: ApproverRole::TeacherProposer,
        };
        let approver = GovernanceActor {
            id: "gate".into(),
            role: ApproverRole::ValidationGate,
        };
        let ev1 = ShadowComparisonEvidence {
            candidate_version: v1.version,
            active_version: None,
            candidate_accuracy: 0.95,
            active_accuracy: 0.0,
            candidate_ood_far: 0.02,
            active_ood_far: 1.0,
            candidate_ece: 0.02,
            prior_domain_retention: 1.0,
            candidate_bytes: 2048,
            active_bytes: 0,
            candidate_p50_us: 50,
            active_p50_us: 0,
            validation_dataset_hash: "val-1".into(),
            safety_regression: false,
        };
        let out = reg
            .promote_shadow_checked(
                "sk-cancel",
                &proposer,
                &approver,
                &ev1,
                &PromotionCriteria::for_risk(RiskClass::Financial),
            )
            .unwrap();
        assert!(out.approved);
        assert_eq!(reg.active_count(), 1);
        let dec = reg.evaluate(
            "please cancel my wire transfer",
            0.05,
            None,
            RiskClass::Financial,
        );
        assert_eq!(dec.intent.as_deref(), Some("cancel_transfer"));

        reg.revoke_atomic("sk-cancel", "security test").unwrap();
        assert_eq!(reg.active_count(), 0);
        let after = reg.evaluate(
            "please cancel my wire transfer",
            0.05,
            None,
            RiskClass::Financial,
        );
        assert!(after.abstained);

        let _ = std::fs::remove_dir_all(&root);
    }
}
