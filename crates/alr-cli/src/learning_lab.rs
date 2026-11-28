//! ALR Learning Lab V2 Backend (§23).
//!
//! Provides an isolated, persistent learning playground under a dedicated demo
//! namespace (`<data_dir>/learning_lab_demo`), separated from production tenants
//! and sealed final evaluations. Supports the complete continuous learning workflow:
//! `baseline -> add-example -> train -> compress preview -> compile -> activate -> evaluate -> inspect -> reload -> reset`.

use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compiled_store::{hash_examples_hex, CompiledSkillStore, MultiSkillExecutor};
use alr_models::compression::{CompressedSparseClassifier, CompressionPrecision, CompressionSpec};
use alr_models::decision_runtime::{DecisionBudgetProfile, RiskClass, UnifiedDecisionService};
use alr_models::external_datasets::IntentExample;
use alr_models::knowledge::CompiledSkill;
use alr_models::learner::{LabeledExample, PrototypeLearner};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const DEMO_TENANT: &str = "learning-lab-demo";
const DEMO_DOMAIN: &str = "support";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LabTimelineEvent {
    timestamp: String,
    step: String,
    detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedLabData {
    train: Vec<IntentExample>,
    calibration: Vec<IntentExample>,
    validation: Vec<IntentExample>,
    oos_probes: Vec<IntentExample>,
    last_baseline_acc: Option<f64>,
    last_trained_acc: Option<f64>,
    last_oos_far: Option<f64>,
    last_train_ms: Option<f64>,
    compiled_count: usize,
    active_count: usize,
    #[serde(default)]
    last_p50_us: Option<u128>,
    #[serde(default)]
    last_weight_bytes: Option<usize>,
    #[serde(default)]
    last_compressed_bytes: Option<usize>,
    #[serde(default)]
    timeline: Vec<LabTimelineEvent>,
}

fn push_event(data: &mut PersistedLabData, step: &str, detail: String) {
    data.timeline.push(LabTimelineEvent {
        timestamp: chrono::Utc::now().to_rfc3339(),
        step: step.to_string(),
        detail,
    });
    if data.timeline.len() > 64 {
        let excess = data.timeline.len() - 64;
        data.timeline.drain(0..excess);
    }
}

fn seed_demo_corpus() -> PersistedLabData {
    let mk = |prefix: &str, pairs: &[(&str, &str)]| -> Vec<IntentExample> {
        pairs
            .iter()
            .enumerate()
            .map(|(i, (t, l))| IntentExample {
                id: format!("{prefix}_{i}"),
                text: (*t).to_string(),
                label: (*l).to_string(),
                domain: Some(DEMO_DOMAIN.to_string()),
                is_oos: *l == "__background__",
            })
            .collect()
    };

    let train = mk(
        "ll_tr",
        &[
            (
                "Where is my refund that has not shown up yet",
                "Refund_not_showing_up",
            ),
            (
                "Refund processed five days ago still missing from balance",
                "Refund_not_showing_up",
            ),
            (
                "Why is my returned purchase refund not visible on card",
                "Refund_not_showing_up",
            ),
            (
                "Please cancel the bank transfer I just initiated",
                "cancel_transfer",
            ),
            (
                "How do I stop a scheduled outgoing transfer right now",
                "cancel_transfer",
            ),
            (
                "Cancel my pending wire transfer before it settles",
                "cancel_transfer",
            ),
            (
                "I do not recognise this debit card charge on my statement",
                "card_payment_not_recognised",
            ),
            (
                "Unknown merchant charge appeared on my card transactions",
                "card_payment_not_recognised",
            ),
            (
                "Suspicious card payment listed yesterday that I did not make",
                "card_payment_not_recognised",
            ),
            (
                "My card payment was declined even though I have balance",
                "declined_card_payment",
            ),
            (
                "Terminal rejected my debit card payment twice today",
                "declined_card_payment",
            ),
            (
                "Why does my card keep getting declined at checkout",
                "declined_card_payment",
            ),
            (
                "The merchant charged my card twice for the exact same order",
                "transaction_charged_twice",
            ),
            (
                "Duplicate charge appeared twice on my checking account",
                "transaction_charged_twice",
            ),
            (
                "I paid once at the restaurant but was billed twice",
                "transaction_charged_twice",
            ),
            (
                "What is the weather forecast in Paris tomorrow morning",
                "__background__",
            ),
            (
                "How many cups of flour do I need for pizza dough",
                "__background__",
            ),
            (
                "Recommend a good documentary film to watch this weekend",
                "__background__",
            ),
        ],
    );

    let calibration = mk(
        "ll_cal",
        &[
            (
                "Still waiting on my missing refund to show up",
                "Refund_not_showing_up",
            ),
            (
                "Refund not credited back after merchant confirmation",
                "Refund_not_showing_up",
            ),
            (
                "Please abort and cancel my outgoing wire transfer",
                "cancel_transfer",
            ),
            (
                "Need to cancel bank transfer sent ten minutes ago",
                "cancel_transfer",
            ),
            (
                "Who is this unknown store charging my card payment",
                "card_payment_not_recognised",
            ),
            (
                "Unrecognised payment showing in my card history",
                "card_payment_not_recognised",
            ),
            (
                "Card declined at grocery store checkout counter",
                "declined_card_payment",
            ),
            (
                "Payment refused at POS terminal despite funds available",
                "declined_card_payment",
            ),
            (
                "Charged two times for a single coffee purchase",
                "transaction_charged_twice",
            ),
            (
                "Double billing detected on my card statement",
                "transaction_charged_twice",
            ),
            (
                "Tell me the distance between Earth and Mars",
                "__background__",
            ),
            ("How do I tune an acoustic guitar at home", "__background__"),
        ],
    );

    let validation = mk(
        "ll_val",
        &[
            (
                "Reimbursement still absent from ledger after goods shipped back",
                "Refund_not_showing_up",
            ),
            (
                "Credit back from merchant never posted onto account summary",
                "Refund_not_showing_up",
            ),
            (
                "Please halt pending wire before clearing house settles it",
                "cancel_transfer",
            ),
            (
                "Abort outgoing SEPA transfer dispatched with wrong recipient",
                "cancel_transfer",
            ),
            (
                "Unfamiliar point-of-sale charge appeared without owner consent",
                "card_payment_not_recognised",
            ),
            (
                "Stranger merchant billed debit facility never visited by holder",
                "card_payment_not_recognised",
            ),
            (
                "Contactless tap failed authorization despite ample funds",
                "declined_card_payment",
            ),
            (
                "Checkout terminal refused plastic card purchase earlier",
                "declined_card_payment",
            ),
            (
                "Same restaurant ticket debited two identical amounts",
                "transaction_charged_twice",
            ),
            (
                "Duplicate twin billing recorded on same invoice number",
                "transaction_charged_twice",
            ),
        ],
    );

    let oos_probes = mk(
        "ll_oos",
        &[
            (
                "Translate hello world into Japanese hiragana",
                "__background__",
            ),
            (
                "Who won the NBA finals championship in 1998",
                "__background__",
            ),
            (
                "Write a poem about autumn leaves in Vermont",
                "__background__",
            ),
        ],
    );

    PersistedLabData {
        train,
        calibration,
        validation,
        oos_probes,
        last_baseline_acc: None,
        last_trained_acc: None,
        last_oos_far: None,
        last_train_ms: None,
        compiled_count: 0,
        active_count: 0,
        last_p50_us: None,
        last_weight_bytes: None,
        last_compressed_bytes: None,
        timeline: vec![LabTimelineEvent {
            timestamp: chrono::Utc::now().to_rfc3339(),
            step: "seeded".to_string(),
            detail: "Initialized isolated learning-lab-demo namespace".to_string(),
        }],
    }
}

pub struct LearningLabEngine {
    root: PathBuf,
    inner: RwLock<LabInner>,
}

struct LabInner {
    data: PersistedLabData,
    student: Option<SparseLinearClassifier>,
    active_skills: Vec<CompiledSkill>,
}

impl LearningLabEngine {
    pub fn open(base_data_dir: &Path) -> Arc<Self> {
        let root = base_data_dir.join("learning_lab_demo");
        let inner = Self::load_from_disk(&root);
        Arc::new(Self {
            root,
            inner: RwLock::new(inner),
        })
    }

    fn state_path(root: &Path) -> PathBuf {
        root.join("state.json")
    }

    fn skills_dir(root: &Path) -> PathBuf {
        root.join("skills")
    }

    fn student_path(root: &Path) -> PathBuf {
        root.join("student.json")
    }

    fn load_from_disk(root: &Path) -> LabInner {
        let _ = std::fs::create_dir_all(root);
        let data: PersistedLabData = std::fs::read_to_string(Self::state_path(root))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| {
                let seeded = seed_demo_corpus();
                let _ = std::fs::write(
                    Self::state_path(root),
                    serde_json::to_string_pretty(&seeded).unwrap_or_default(),
                );
                seeded
            });
        let student: Option<SparseLinearClassifier> =
            std::fs::read_to_string(Self::student_path(root))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok());
        let skill_store = CompiledSkillStore::new(Self::skills_dir(root));
        let active_skills = skill_store
            .list_active_skills(DEMO_TENANT, Some(DEMO_DOMAIN))
            .unwrap_or_default();
        LabInner {
            data,
            student,
            active_skills,
        }
    }

    fn persist_data(root: &Path, data: &PersistedLabData) -> anyhow::Result<()> {
        std::fs::create_dir_all(root)?;
        std::fs::write(Self::state_path(root), serde_json::to_string_pretty(data)?)?;
        Ok(())
    }

    pub fn status(&self) -> Value {
        let guard = self.inner.read();
        let classes: BTreeSet<&str> = guard
            .data
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "__background__")
            .map(|e| e.label.as_str())
            .collect();
        let skill_summaries: Vec<Value> = guard
            .active_skills
            .iter()
            .map(|s| {
                json!({
                    "skill_id": s.skill_id,
                    "intent": s.intent,
                    "version": s.version,
                    "state": s.lifecycle_state,
                    "validation_accuracy": s.validation.accuracy,
                    "sha256_prefix": &s.artifact_sha256[..s.artifact_sha256.len().min(12)],
                })
            })
            .collect();
        json!({
            "lab_version": "v2",
            "namespace": DEMO_TENANT,
            "domain": DEMO_DOMAIN,
            "isolation": "isolated_demo_namespace_no_sealed_final",
            "train_examples": guard.data.train.len(),
            "calibration_examples": guard.data.calibration.len(),
            "validation_examples": guard.data.validation.len(),
            "oos_probes": guard.data.oos_probes.len(),
            "classes": classes.into_iter().collect::<Vec<_>>(),
            "student_trained": guard.student.is_some(),
            "compiled_count": guard.data.compiled_count,
            "active_skills_count": guard.active_skills.len(),
            "active_skills": skill_summaries,
            "metrics": {
                "baseline_val_acc": guard.data.last_baseline_acc,
                "trained_val_acc": guard.data.last_trained_acc,
                "oos_false_accept_rate": guard.data.last_oos_far,
                "last_train_ms": guard.data.last_train_ms,
                "last_p50_us": guard.data.last_p50_us,
                "weight_bytes": guard.data.last_weight_bytes,
                "compressed_int8_bytes": guard.data.last_compressed_bytes,
                "onnx_calls": 0,
            },
            "timeline": guard.data.timeline,
        })
    }

    pub fn inspect(&self) -> Value {
        let guard = self.inner.read();
        let disk_student_bytes = std::fs::metadata(Self::student_path(&self.root))
            .map(|m| m.len())
            .unwrap_or(0);
        let skills_meta: Vec<Value> = guard
            .active_skills
            .iter()
            .map(|s| {
                json!({
                    "skill_id": s.skill_id,
                    "intent": s.intent,
                    "version": s.version,
                    "lifecycle": s.lifecycle_state,
                    "domain": s.domain,
                    "val_accuracy": s.validation.accuracy,
                    "sha256": s.artifact_sha256,
                })
            })
            .collect();
        json!({
            "lab_version": "v2",
            "namespace": DEMO_TENANT,
            "before_after": {
                "cold_baseline_acc": guard.data.last_baseline_acc,
                "trained_val_acc": guard.data.last_trained_acc,
                "oos_false_accept_rate": guard.data.last_oos_far,
                "accuracy_gain": match (guard.data.last_baseline_acc, guard.data.last_trained_acc) {
                    (Some(b), Some(t)) => Some(t - b),
                    _ => None,
                },
            },
            "resources": {
                "disk_student_json_bytes": disk_student_bytes,
                "student_weight_bytes": guard.data.last_weight_bytes,
                "compressed_int8_binary_bytes": guard.data.last_compressed_bytes,
                "last_p50_us": guard.data.last_p50_us,
                "onnx_calls": 0,
                "action_authorized": false,
            },
            "knowledge_inspector": skills_meta,
            "timeline": guard.data.timeline,
        })
    }

    pub fn run_baseline(&self) -> Value {
        let mut guard = self.inner.write();
        let in_scope: Vec<LabeledExample> = guard
            .data
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "__background__")
            .map(|e| LabeledExample::new(&e.text, &e.label))
            .collect();
        // Deliberately cold-start sparse prototype learner (high min_similarity gate captures realistic abstentions).
        let mut proto = PrototypeLearner::new().with_min_similarity(0.30);
        proto.fit_fresh(&in_scope);

        let mut hits = 0usize;
        let mut abstains = 0usize;
        for ex in &guard.data.validation {
            let p = proto.predict(&ex.text);
            if p.abstained {
                abstains += 1;
            } else if p.label == ex.label {
                hits += 1;
            }
        }
        let acc = hits as f64 / guard.data.validation.len().max(1) as f64;
        guard.data.last_baseline_acc = Some(acc);
        push_event(
            &mut guard.data,
            "baseline",
            format!("Cold prototype baseline accuracy {:.1}%", acc * 100.0),
        );
        let _ = Self::persist_data(&self.root, &guard.data);
        json!({
            "baseline_model": "PrototypeLearner(min_similarity=0.30)",
            "validation_total": guard.data.validation.len(),
            "correct": hits,
            "abstained": abstains,
            "validation_accuracy": acc,
        })
    }

    pub fn add_example(&self, text: &str, label: &str) -> anyhow::Result<Value> {
        let clean_text = text.trim();
        let clean_label = label.trim();
        if clean_text.is_empty() || clean_label.is_empty() {
            anyhow::bail!("text and label must be non-empty");
        }
        if clean_text.len() > 2048 || clean_label.len() > 96 {
            anyhow::bail!("example exceeds bounded field size");
        }
        let mut guard = self.inner.write();
        let id = format!("ll_user_{}", guard.data.train.len());
        guard.data.train.push(IntentExample {
            id: id.clone(),
            text: clean_text.to_string(),
            label: clean_label.to_string(),
            domain: Some(DEMO_DOMAIN.to_string()),
            is_oos: clean_label == "__background__",
        });
        push_event(
            &mut guard.data,
            "add_example",
            format!("Added example {id} for `{clean_label}`"),
        );
        Self::persist_data(&self.root, &guard.data)?;
        Ok(json!({
            "added_id": id,
            "train_examples": guard.data.train.len(),
        }))
    }

    pub fn train_student(&self) -> anyhow::Result<Value> {
        let mut guard = self.inner.write();
        let tr_texts: Vec<&str> = guard.data.train.iter().map(|e| e.text.as_str()).collect();
        let tr_labels: Vec<&str> = guard.data.train.iter().map(|e| e.label.as_str()).collect();
        let t0 = Instant::now();
        let student = SparseLinearClassifier::fit(
            &tr_texts,
            &tr_labels,
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 8.0,
                epochs: 75,
                learning_rate: 0.12,
                batch_size: 8,
                seed: 11,
            },
        );
        let train_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let bytes = student.weight_bytes();
        let comp_bytes = CompressedSparseClassifier::from_sparse_linear(
            &student,
            &CompressionSpec {
                vocab_keep_fraction: 0.75,
                weight_rel_prune: 0.02,
                weight_abs_prune: 1e-4,
                precision: CompressionPrecision::SparseInt8,
            },
        )
        .to_binary_bytes()
        .map(|b| b.len())
        .unwrap_or(bytes);
        std::fs::write(
            Self::student_path(&self.root),
            serde_json::to_string_pretty(&student)?,
        )?;
        guard.data.last_train_ms = Some(train_ms);
        guard.data.last_weight_bytes = Some(bytes);
        guard.data.last_compressed_bytes = Some(comp_bytes);
        push_event(
            &mut guard.data,
            "train_student",
            format!("Trained sparse student in {train_ms:.1}ms ({bytes}B RAM -> {comp_bytes}B SparseInt8 binary, 0 ONNX)"),
        );
        guard.student = Some(student);
        Self::persist_data(&self.root, &guard.data)?;
        Ok(json!({
            "model": "SparseLinearClassifier(word+char+masked+numeric)",
            "train_examples": guard.data.train.len(),
            "train_ms": train_ms,
            "weight_bytes": bytes,
            "compressed_int8_bytes": comp_bytes,
            "onnx_calls": 0,
        }))
    }

    pub fn compile_and_validate(&self) -> anyhow::Result<Value> {
        let mut guard = self.inner.write();
        let Some(student) = guard.student.clone() else {
            anyhow::bail!("train student before compiling skills");
        };
        let store = CompiledSkillStore::new(Self::skills_dir(&self.root));
        let targets: BTreeSet<String> = guard
            .data
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "__background__")
            .map(|e| e.label.clone())
            .collect();

        let tr_ex: Vec<LabeledExample> = guard
            .data
            .train
            .iter()
            .map(|e| LabeledExample::new(&e.text, &e.label))
            .collect();
        let train_hash = hash_examples_hex(&tr_ex);
        let mut compiled = Vec::new();
        for intent in targets {
            let pos_cal: Vec<&str> = guard
                .data
                .calibration
                .iter()
                .filter(|e| e.label == intent)
                .map(|e| e.text.as_str())
                .collect();
            let neg_cal: Vec<&str> = guard
                .data
                .calibration
                .iter()
                .filter(|e| e.label != intent)
                .map(|e| e.text.as_str())
                .collect();
            if pos_cal.is_empty() || neg_cal.is_empty() {
                continue;
            }
            if let Ok(skill) = store.compile_sparse_student(
                DEMO_TENANT,
                &format!("lab-{intent}"),
                DEMO_DOMAIN,
                &intent,
                student.clone(),
                &pos_cal,
                &neg_cal,
                0.50,
                0.20,
                RiskClass::Financial,
                &train_hash,
                "learning-lab-demo-cal-v1",
                "sparse-word-char-v1",
                &["classify_intent"],
                vec!["classify_intent".into()],
            ) {
                compiled.push(json!({
                    "skill_id": skill.skill_id,
                    "intent": skill.intent,
                    "version": skill.version,
                    "state": skill.lifecycle_state,
                    "validation_accuracy": skill.validation.accuracy,
                }));
            }
        }
        guard.data.compiled_count = compiled.len();
        push_event(
            &mut guard.data,
            "compile",
            format!("Compiled & validated {} SHA-256 skills", compiled.len()),
        );
        Self::persist_data(&self.root, &guard.data)?;
        Ok(json!({
            "compiled_skills": compiled.len(),
            "skills": compiled,
        }))
    }

    pub fn activate_latest(&self) -> anyhow::Result<Value> {
        let mut guard = self.inner.write();
        let store = CompiledSkillStore::new(Self::skills_dir(&self.root));
        let skills_root = self
            .root
            .join("skills")
            .join("tenants")
            .join(DEMO_TENANT)
            .join("skills");
        let mut activated = 0usize;
        if skills_root.is_dir() {
            for entry in std::fs::read_dir(&skills_root)? {
                let entry = entry?;
                if !entry.path().is_dir() {
                    continue;
                }
                if let Some(skill_id) = entry.file_name().to_str() {
                    let idx = store.load_lifecycle(DEMO_TENANT, skill_id)?;
                    if !idx.globally_revoked {
                        store.activate(DEMO_TENANT, skill_id, idx.latest_version)?;
                        activated += 1;
                    }
                }
            }
        }
        let active = store.list_active_skills(DEMO_TENANT, Some(DEMO_DOMAIN))?;
        let active_count = active.len();
        guard.active_skills = active;
        guard.data.active_count = active_count;
        push_event(
            &mut guard.data,
            "activate",
            format!("Activated {active_count} compiled skills"),
        );
        Self::persist_data(&self.root, &guard.data)?;
        Ok(json!({
            "activated": activated,
            "active_skills_count": guard.active_skills.len(),
        }))
    }

    pub fn evaluate(&self, custom_text: Option<&str>) -> Value {
        let mut guard = self.inner.write();
        let svc = UnifiedDecisionService::from_env("alr-semantic-v4")
            .with_profile(DecisionBudgetProfile::Balanced);

        if let Some(query) = custom_text.map(str::trim).filter(|s| !s.is_empty()) {
            let dec = MultiSkillExecutor::evaluate_loaded(
                &guard.active_skills,
                DEMO_DOMAIN,
                query,
                0.05,
                svc.calibration.as_ref(),
                RiskClass::Financial,
            );
            let mut probs = std::collections::BTreeMap::new();
            for (k, v) in &dec.competing_scores {
                probs.insert(k.clone(), *v);
            }
            let env = svc.envelope(
                "choice",
                dec.positive_score,
                &probs,
                dec.intent.as_deref().unwrap_or("abstain"),
                "compiled_skill",
                RiskClass::Financial,
                json!({"query": query, "abstained": dec.abstained}),
            );
            return json!({
                "mode": "single_query",
                "query": query,
                "matched": dec.matched,
                "intent": dec.intent,
                "abstained": dec.abstained,
                "reason": dec.reason,
                "positive_score": dec.positive_score,
                "margin": dec.margin,
                "envelope": env,
            });
        }

        let mut val_hits = 0usize;
        let mut val_abstains = 0usize;
        let mut val_lats = Vec::with_capacity(guard.data.validation.len());
        for ex in &guard.data.validation {
            let t_ev = Instant::now();
            let dec = MultiSkillExecutor::evaluate_loaded(
                &guard.active_skills,
                DEMO_DOMAIN,
                &ex.text,
                0.05,
                svc.calibration.as_ref(),
                RiskClass::Financial,
            );
            val_lats.push(t_ev.elapsed().as_micros());
            if dec.abstained {
                val_abstains += 1;
            } else if dec.intent.as_deref() == Some(ex.label.as_str()) {
                val_hits += 1;
            }
        }
        val_lats.sort_unstable();
        let p50_us = val_lats.get(val_lats.len() / 2).copied().unwrap_or(0);
        let mut oos_fa = 0usize;
        for ex in &guard.data.oos_probes {
            let dec = MultiSkillExecutor::evaluate_loaded(
                &guard.active_skills,
                DEMO_DOMAIN,
                &ex.text,
                0.05,
                svc.calibration.as_ref(),
                RiskClass::Financial,
            );
            if dec.matched {
                oos_fa += 1;
            }
        }

        let val_total = guard.data.validation.len();
        let acc = val_hits as f64 / val_total.max(1) as f64;
        let far = oos_fa as f64 / guard.data.oos_probes.len().max(1) as f64;
        guard.data.last_trained_acc = Some(acc);
        guard.data.last_oos_far = Some(far);
        guard.data.last_p50_us = Some(p50_us);
        push_event(
            &mut guard.data,
            "evaluate",
            format!(
                "Held-out Val={:.1}% ({val_hits}/{val_total}), OOS FAR={:.1}%, p50={p50_us}µs",
                acc * 100.0,
                far * 100.0
            ),
        );
        let _ = Self::persist_data(&self.root, &guard.data);

        json!({
            "mode": "heldout_validation",
            "active_skills_count": guard.active_skills.len(),
            "validation_total": guard.data.validation.len(),
            "validation_correct": val_hits,
            "validation_abstained": val_abstains,
            "validation_accuracy": acc,
            "oos_total": guard.data.oos_probes.len(),
            "oos_false_accepts": oos_fa,
            "oos_false_accept_rate": far,
            "baseline_accuracy": guard.data.last_baseline_acc,
            "p50_us": p50_us,
            "onnx_calls": 0,
            "action_authorized": false,
        })
    }

    pub fn reload_from_disk(&self) -> Value {
        let fresh = Self::load_from_disk(&self.root);
        let count = fresh.active_skills.len();
        let mut guard = self.inner.write();
        *guard = fresh;
        drop(guard);
        json!({
            "reloaded": true,
            "active_skills_count": count,
            "status": self.status(),
        })
    }

    pub fn reset(&self) -> anyhow::Result<Value> {
        let _ = std::fs::remove_dir_all(&self.root);
        let fresh = Self::load_from_disk(&self.root);
        let mut guard = self.inner.write();
        *guard = fresh;
        drop(guard);
        Ok(json!({
            "reset": true,
            "status": self.status(),
        }))
    }
}
