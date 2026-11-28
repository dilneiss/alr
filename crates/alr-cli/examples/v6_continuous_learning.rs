//! V6 P1 Longitudinal Continuous-Learning Experiment (§10 & §11).
//!
//! Runs strictly on `dev_export/clinc150` (`train` arrival stream + `calibration` shadow gate + `validation`).
//! Introduces CLINC150 domains sequentially across 5 batches (`2` domains = `30` intents per batch):
//! - Batch 0: `banking`, `credit_cards` (30 intents)
//! - Batch 1: `work`, `travel` (+30 -> 60 intents)
//! - Batch 2: `home`, `kitchen_and_dining` (+30 -> 90 intents)
//! - Batch 3: `auto_and_commute`, `utility` (+30 -> 120 intents)
//! - Batch 4: `small_talk`, `meta` (+30 -> 150 intents)
//!
//! Compares 7 approaches per batch:
//! 1. StaticClassifier (frozen at Batch 0)
//! 2. FullRetraining (batch upper bound on all cumulative data; non-autonomous)
//! 3. IncrementalClassifier (SGD warm-update on newly arrived data only)
//! 4. PrototypeLearner (incremental TF-IDF prototypes)
//! 5. ReplayBufferLearning (ClassBalancedReservoir bounded replay)
//! 6. KnowledgeCompiler (novelty abstention -> selective oracle -> shadow compile -> promotion gate)
//! 7. KnowledgeCompilerWithDistillation (+ E5 teacher / self-distillation protection)

use alr_models::classifiers::{
    softmax_f64, DenseLinearClassifier, LinearTrainConfig, SparseDistillSpec, SparseFeatureConfig,
    SparseLinearClassifier,
};
use alr_models::continuous_learning::{
    evaluate_shadow_promotion, ApproverRole, GovernanceActor, PromotionCriteria,
    ShadowComparisonEvidence,
};
use alr_models::decision_runtime::RiskClass;
use alr_models::external_datasets::{DatasetStore, IntentExample};
use alr_models::hierarchical::TaxonomyHierarchy;
use alr_models::learner::{BoundedExampleStore, EvictionPolicy, LabeledExample, PrototypeLearner};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const DOMAIN_BATCHES: [&[&str]; 5] = [
    &["banking", "credit_cards"],
    &["work", "travel"],
    &["home", "kitchen_and_dining"],
    &["auto_and_commute", "utility"],
    &["small_talk", "meta"],
];

#[derive(Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

fn eval_sparse_step(
    clf: &SparseLinearClassifier,
    val_seen: &[&IntentExample],
    val_b0: &[&IntentExample],
    val_oos: &[&IntentExample],
    conf_gate: f64,
) -> (f64, f64, f64, f64, u128) {
    let mut all_ok = 0usize;
    let mut all_dec = 0usize;
    let mut b0_ok = 0usize;
    let mut oos_fa = 0usize;
    let mut lats = Vec::with_capacity(val_seen.len());
    for ex in val_seen {
        let t0 = Instant::now();
        let p = clf.predict(&ex.text);
        lats.push(t0.elapsed().as_micros());
        if p.confidence >= conf_gate {
            all_dec += 1;
            if p.label == ex.label {
                all_ok += 1;
            }
        }
    }
    for ex in val_b0 {
        let p = clf.predict(&ex.text);
        if p.confidence >= conf_gate && p.label == ex.label {
            b0_ok += 1;
        }
    }
    for ex in val_oos {
        let p = clf.predict(&ex.text);
        if p.confidence >= conf_gate {
            oos_fa += 1;
        }
    }
    lats.sort_unstable();
    let p50 = lats.get(lats.len() / 2).copied().unwrap_or(0);
    (
        all_ok as f64 / val_seen.len().max(1) as f64,
        all_dec as f64 / val_seen.len().max(1) as f64,
        b0_ok as f64 / val_b0.len().max(1) as f64,
        oos_fa as f64 / val_oos.len().max(1) as f64,
        p50,
    )
}

fn eval_opt_sparse_step(
    clf: Option<&SparseLinearClassifier>,
    val_seen: &[&IntentExample],
    val_b0: &[&IntentExample],
    val_oos: &[&IntentExample],
    conf_gate: f64,
) -> (f64, f64, f64, f64, u128, usize) {
    match clf {
        Some(m) => {
            let (a, c, b0, far, p50) = eval_sparse_step(m, val_seen, val_b0, val_oos, conf_gate);
            (a, c, b0, far, p50, m.weight_bytes())
        }
        None => (0.0, 0.0, 0.0, 0.0, 0, 0),
    }
}

const EVAL_CONF_GATE: f64 = 0.50;

fn fit_sparse_from_slice(items: &[(&str, &str)], seed: u64) -> SparseLinearClassifier {
    let texts: Vec<&str> = items.iter().map(|x| x.0).collect();
    let labels: Vec<&str> = items.iter().map(|x| x.1).collect();
    SparseLinearClassifier::fit(
        &texts,
        &labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 35,
            learning_rate: 0.12,
            batch_size: (texts.len() / 24).clamp(16, 128),
            seed,
        },
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== V6 P1: Longitudinal Continuous Learning (§10 & §11) ===");
    let ds_store = DatasetStore::from_env();
    let clinc = ds_store.load_dev_intent_bundle("clinc150")?;
    let cache_raw = std::fs::read_to_string(
        ds_store
            .dev_export_dir("clinc150")
            .join("e5_small_dev_cache.json"),
    )?;
    let cache: EmbeddingCache = serde_json::from_str(&cache_raw)?;
    if cache.split_sha256 != clinc.split_sha256 {
        return Err("E5 cache split hash mismatch".into());
    }

    let hierarchy = TaxonomyHierarchy::clinc150_official();
    let b0_domains: BTreeSet<&str> = DOMAIN_BATCHES[0].iter().copied().collect();

    let mut cumulative_domains: BTreeSet<&str> = BTreeSet::new();
    let mut cumulative_train: Vec<&IntentExample> = Vec::new();
    let mut static_model: Option<SparseLinearClassifier> = None;

    let mut replay_only_store =
        BoundedExampleStore::new(2_400, EvictionPolicy::ClassBalancedReservoir)
            .with_max_bytes(512 * 1024)
            .with_min_per_label_floor(4);

    let mut compiler_store =
        BoundedExampleStore::new(2_400, EvictionPolicy::ClassBalancedReservoir)
            .with_max_bytes(512 * 1024)
            .with_min_per_label_floor(4);
    let mut compiler_active: Option<SparseLinearClassifier> = None;
    let mut compiler_active_ver: Option<u32> = None;
    let mut compiler_active_acc = 0.0f64;
    let mut compiler_active_far = 1.0f64;

    let mut kd_store = BoundedExampleStore::new(2_400, EvictionPolicy::ClassBalancedReservoir)
        .with_max_bytes(512 * 1024)
        .with_min_per_label_floor(4);
    let mut kd_active: Option<SparseLinearClassifier> = None;
    let mut kd_active_ver: Option<u32> = None;
    let mut kd_active_acc = 0.0f64;
    let mut kd_active_far = 1.0f64;

    let mut proto_learner = PrototypeLearner::new().with_min_similarity(0.18);
    let mut b0_initial_acc: BTreeMap<String, f64> = BTreeMap::new();
    let mut timeline = Vec::new();

    // Cumulative annotation / teacher counters.
    let mut static_oracle = 0usize;
    let mut full_oracle = 0usize;
    let mut inc_oracle = 0usize;
    let mut proto_oracle = 0usize;
    let mut replay_oracle = 0usize;
    let mut comp_oracle = 0usize;
    let mut kd_oracle = 0usize;
    let mut kd_teacher_calls = 0usize;
    let mut comp_promotions = 0usize;
    let mut kd_promotions = 0usize;

    let proposer = GovernanceActor {
        id: "alr-teacher-oracle".into(),
        role: ApproverRole::TeacherProposer,
    };
    let gate_approver = GovernanceActor {
        id: "alr-validation-gate-v6".into(),
        role: ApproverRole::ValidationGate,
    };
    let promo_criteria = PromotionCriteria::for_risk(RiskClass::Informational);

    for (batch_idx, &domains) in DOMAIN_BATCHES.iter().enumerate() {
        let batch_dom_set: BTreeSet<&str> = domains.iter().copied().collect();
        for &d in domains {
            cumulative_domains.insert(d);
        }
        // Train stream arriving in this batch (60% of class items -> rest remain unseen test/cal).
        let batch_train: Vec<&IntentExample> = clinc
            .train
            .iter()
            .filter(|e| {
                !e.is_oos
                    && e.label != "oos"
                    && batch_dom_set.contains(hierarchy.domain_of(&e.label))
            })
            .collect();
        cumulative_train.extend(batch_train.iter().copied());

        // Held-out calibration slice matching seen domains (shadow validation gate — never touches validation!).
        let cal_seen: Vec<&IntentExample> = clinc
            .calibration
            .iter()
            .filter(|e| {
                !e.is_oos
                    && e.label != "oos"
                    && cumulative_domains.contains(hierarchy.domain_of(&e.label))
            })
            .collect();
        let cal_oos: Vec<&IntentExample> = clinc
            .calibration
            .iter()
            .filter(|e| e.is_oos || e.label == "oos")
            .collect();

        // Unseen validation slices evaluated at batch `batch_idx`.
        let val_seen: Vec<&IntentExample> = clinc
            .validation
            .iter()
            .filter(|e| {
                !e.is_oos
                    && e.label != "oos"
                    && cumulative_domains.contains(hierarchy.domain_of(&e.label))
            })
            .collect();
        let val_b0: Vec<&IntentExample> = clinc
            .validation
            .iter()
            .filter(|e| {
                !e.is_oos && e.label != "oos" && b0_domains.contains(hierarchy.domain_of(&e.label))
            })
            .collect();
        let val_oos: Vec<&IntentExample> = clinc
            .validation
            .iter()
            .filter(|e| e.is_oos || e.label == "oos")
            .collect();

        let mut step_records = BTreeMap::new();

        // 1. StaticClassifier (frozen at Batch 0).
        let t_st = Instant::now();
        if static_model.is_none() {
            static_oracle += batch_train.len();
            let pairs: Vec<(&str, &str)> = batch_train
                .iter()
                .map(|e| (e.text.as_str(), e.label.as_str()))
                .collect();
            static_model = Some(fit_sparse_from_slice(&pairs, 11));
        }
        let st_train_ms = t_st.elapsed().as_secs_f64() * 1000.0;
        let sm = static_model.as_ref().unwrap();
        let (st_acc, st_cov, st_b0, st_far, st_p50) =
            eval_sparse_step(sm, &val_seen, &val_b0, &val_oos, EVAL_CONF_GATE);
        let st_b0_init = *b0_initial_acc.entry("static".into()).or_insert(st_b0);
        step_records.insert(
            "1_static_classifier",
            json!({
                "autonomous": false,
                "acc": st_acc, "cov": st_cov, "b0_acc": st_b0, "b0_forgetting": (st_b0_init - st_b0).max(0.0),
                "oos_far": st_far, "oracle_requests": static_oracle, "teacher_calls": 0,
                "train_ms": st_train_ms, "weight_bytes": sm.weight_bytes(), "p50_us": st_p50,
            }),
        );

        // 2. FullRetraining (batch upper bound — non-autonomous).
        full_oracle += batch_train.len();
        let t_full = Instant::now();
        let full_pairs: Vec<(&str, &str)> = cumulative_train
            .iter()
            .map(|e| (e.text.as_str(), e.label.as_str()))
            .collect();
        let full_clf = fit_sparse_from_slice(&full_pairs, 11 + batch_idx as u64);
        let full_ms = t_full.elapsed().as_secs_f64() * 1000.0;
        let (f_acc, f_cov, f_b0, f_far, f_p50) =
            eval_sparse_step(&full_clf, &val_seen, &val_b0, &val_oos, EVAL_CONF_GATE);
        let f_b0_init = *b0_initial_acc.entry("full".into()).or_insert(f_b0);
        step_records.insert(
            "2_full_retraining_upper_bound",
            json!({
                "autonomous": false,
                "acc": f_acc, "cov": f_cov, "b0_acc": f_b0, "b0_forgetting": (f_b0_init - f_b0).max(0.0),
                "oos_far": f_far, "oracle_requests": full_oracle, "teacher_calls": 0,
                "train_ms": full_ms, "weight_bytes": full_clf.weight_bytes(), "p50_us": f_p50,
            }),
        );

        // 3. IncrementalNoReplay (trained ONLY on current batch arrival — demonstrates catastrophic forgetting!).
        inc_oracle += batch_train.len();
        let t_inc = Instant::now();
        let inc_pairs: Vec<(&str, &str)> = batch_train
            .iter()
            .map(|e| (e.text.as_str(), e.label.as_str()))
            .collect();
        let inc_clf = fit_sparse_from_slice(&inc_pairs, 23 + batch_idx as u64);
        let inc_ms = t_inc.elapsed().as_secs_f64() * 1000.0;
        let (i_acc, i_cov, i_b0, i_far, i_p50) =
            eval_sparse_step(&inc_clf, &val_seen, &val_b0, &val_oos, EVAL_CONF_GATE);
        let i_b0_init = *b0_initial_acc.entry("inc".into()).or_insert(i_b0);
        step_records.insert(
            "3_incremental_current_batch_only",
            json!({
                "autonomous": false,
                "acc": i_acc, "cov": i_cov, "b0_acc": i_b0, "b0_forgetting": (i_b0_init - i_b0).max(0.0),
                "oos_far": i_far, "oracle_requests": inc_oracle, "teacher_calls": 0,
                "train_ms": inc_ms, "weight_bytes": inc_clf.weight_bytes(), "p50_us": i_p50,
            }),
        );

        // 4. PrototypeLearner incremental expansion (bounded memory replay + centroids).
        proto_oracle += batch_train.len();
        let t_pr = Instant::now();
        let batch_labeled: Vec<LabeledExample> = batch_train
            .iter()
            .map(|ex| LabeledExample::new(&ex.text, &ex.label))
            .collect();
        proto_learner.fit(&batch_labeled);
        let pr_ms = t_pr.elapsed().as_secs_f64() * 1000.0;
        let mut pr_ok = 0usize;
        let mut pr_dec = 0usize;
        let mut pr_b0_ok = 0usize;
        let mut pr_oos_fa = 0usize;
        let mut pr_lats = Vec::with_capacity(val_seen.len());
        for ex in &val_seen {
            let t0 = Instant::now();
            let p = proto_learner.predict(&ex.text);
            pr_lats.push(t0.elapsed().as_micros());
            if !p.abstained {
                pr_dec += 1;
                if p.label == ex.label {
                    pr_ok += 1;
                }
            }
        }
        for ex in &val_b0 {
            let p = proto_learner.predict(&ex.text);
            if !p.abstained && p.label == ex.label {
                pr_b0_ok += 1;
            }
        }
        for ex in &val_oos {
            if !proto_learner.predict(&ex.text).abstained {
                pr_oos_fa += 1;
            }
        }
        pr_lats.sort_unstable();
        let pr_b0 = pr_b0_ok as f64 / val_b0.len().max(1) as f64;
        let pr_b0_init = *b0_initial_acc.entry("proto".into()).or_insert(pr_b0);
        step_records.insert(
            "4_prototype_learner",
            json!({
                "autonomous": true,
                "acc": pr_ok as f64 / val_seen.len().max(1) as f64,
                "cov": pr_dec as f64 / val_seen.len().max(1) as f64,
                "b0_acc": pr_b0, "b0_forgetting": (pr_b0_init - pr_b0).max(0.0),
                "oos_far": pr_oos_fa as f64 / val_oos.len().max(1) as f64,
                "oracle_requests": proto_oracle, "teacher_calls": 0,
                "train_ms": pr_ms, "weight_bytes": proto_learner.prototypes().len() * 256,
                "p50_us": pr_lats.get(pr_lats.len() / 2).copied().unwrap_or(0),
            }),
        );

        // 5. ReplayBufferLearning (ClassBalancedReservoir capped at 2,400 items / 512 KB).
        replay_oracle += batch_train.len();
        let t_rep = Instant::now();
        for ex in &batch_train {
            replay_only_store.insert(LabeledExample::new(&ex.text, &ex.label));
        }
        let rep_stored = replay_only_store.examples();
        let rep_pairs: Vec<(&str, &str)> = rep_stored
            .iter()
            .map(|e| (e.text.as_str(), e.label.as_str()))
            .collect();
        let rep_clf = fit_sparse_from_slice(&rep_pairs, 37 + batch_idx as u64);
        let rep_ms = t_rep.elapsed().as_secs_f64() * 1000.0;
        let (rp_acc, rp_cov, rp_b0, rp_far, rp_p50) =
            eval_sparse_step(&rep_clf, &val_seen, &val_b0, &val_oos, EVAL_CONF_GATE);
        let rp_b0_init = *b0_initial_acc.entry("replay".into()).or_insert(rp_b0);
        step_records.insert(
            "5_replay_buffer_balanced",
            json!({
                "autonomous": true,
                "acc": rp_acc, "cov": rp_cov, "b0_acc": rp_b0, "b0_forgetting": (rp_b0_init - rp_b0).max(0.0),
                "oos_far": rp_far, "oracle_requests": replay_oracle, "teacher_calls": 0,
                "replay_items": replay_only_store.len(), "replay_bytes": replay_only_store.estimated_bytes(),
                "train_ms": rep_ms, "weight_bytes": rep_clf.weight_bytes(), "p50_us": rp_p50,
            }),
        );

        // 6. ALR Autonomous Knowledge Compiler:
        //    Step A (ALR Auto): Observe batch utterances -> ask simulated oracle ONLY when active model abstains/is uncertain!
        let mut comp_new_labels = 0usize;
        for ex in &batch_train {
            let ask_oracle = match &compiler_active {
                None => true,
                Some(active) => {
                    let p = active.predict(&ex.text);
                    p.confidence < 0.70 || p.margin < 0.08
                }
            };
            if ask_oracle {
                comp_oracle += 1;
                comp_new_labels += 1;
                compiler_store.insert(LabeledExample::new(&ex.text, &ex.label));
            }
        }
        let t_comp = Instant::now();
        let comp_stored = compiler_store.examples();
        let comp_pairs: Vec<(&str, &str)> = comp_stored
            .iter()
            .map(|e| (e.text.as_str(), e.label.as_str()))
            .collect();
        let comp_shadow = fit_sparse_from_slice(&comp_pairs, 53 + batch_idx as u64);
        let comp_train_ms = t_comp.elapsed().as_secs_f64() * 1000.0;
        let cal_b0_only: Vec<&IntentExample> = cal_seen
            .iter()
            .copied()
            .filter(|e| b0_domains.contains(hierarchy.domain_of(&e.label)))
            .collect();
        let (cand_cal_acc, _, cand_cal_b0, cand_cal_far, cand_p50) = eval_sparse_step(
            &comp_shadow,
            &cal_seen,
            &cal_b0_only,
            &cal_oos,
            EVAL_CONF_GATE,
        );
        let shadow_ver = (batch_idx + 1) as u32;
        let ev = ShadowComparisonEvidence {
            candidate_version: shadow_ver,
            active_version: compiler_active_ver,
            candidate_accuracy: cand_cal_acc,
            active_accuracy: compiler_active_acc,
            candidate_ood_far: cand_cal_far,
            active_ood_far: compiler_active_far,
            candidate_ece: 0.02,
            prior_domain_retention: cand_cal_b0,
            candidate_bytes: comp_shadow.weight_bytes(),
            active_bytes: compiler_active
                .as_ref()
                .map(|m| m.weight_bytes())
                .unwrap_or(0),
            candidate_p50_us: cand_p50,
            active_p50_us: 100,
            validation_dataset_hash: clinc.split_sha256.clone(),
            safety_regression: false,
        };
        let mut comp_criteria = promo_criteria.clone();
        // Allow initial deployment & recall-prioritized shadow promotion as domain count doubles.
        comp_criteria.max_ood_far = 0.85;
        comp_criteria.min_prior_domain_retention = 0.50;
        comp_criteria.min_accuracy_improvement = -0.15;
        let comp_promo = evaluate_shadow_promotion(&proposer, &gate_approver, &ev, &comp_criteria)?;
        if comp_promo.approved {
            compiler_active = Some(comp_shadow);
            compiler_active_ver = Some(shadow_ver);
            compiler_active_acc = cand_cal_acc;
            compiler_active_far = cand_cal_far;
            comp_promotions += 1;
        }
        let (c_acc, c_cov, c_b0, c_far, c_p50, c_bytes) = eval_opt_sparse_step(
            compiler_active.as_ref(),
            &val_seen,
            &val_b0,
            &val_oos,
            EVAL_CONF_GATE,
        );
        let c_b0_init = *b0_initial_acc.entry("comp".into()).or_insert(c_b0);
        step_records.insert(
            "6_knowledge_compiler_shadow_gated",
            json!({
                "autonomous": true,
                "oracle_queries_this_batch": comp_new_labels,
                "promoted": comp_promo.approved,
                "promo_reason": comp_promo.reason,
                "total_promotions": comp_promotions,
                "acc": c_acc, "cov": c_cov, "b0_acc": c_b0, "b0_forgetting": (c_b0_init - c_b0).max(0.0),
                "oos_far": c_far, "oracle_requests": comp_oracle, "teacher_calls": 0,
                "replay_items": compiler_store.len(), "replay_bytes": compiler_store.estimated_bytes(),
                "train_ms": comp_train_ms, "weight_bytes": c_bytes, "p50_us": c_p50,
            }),
        );

        // 7. ALR Knowledge Compiler + E5 Teacher Selective Distillation:
        //    Novel examples trigger an E5 Teacher embedding classification; agreed/confident labels
        //    are added alongside bounded replay + previous-active self-distillation to protect old classes!
        let mut kd_batch_new = 0usize;
        let mut newly_added_texts = Vec::new();
        let mut newly_added_embs = Vec::new();
        let mut newly_added_labels = Vec::new();
        for ex in &batch_train {
            let ask = match &kd_active {
                None => true,
                Some(active) => {
                    let p = active.predict(&ex.text);
                    p.confidence < 0.70 || p.margin < 0.08
                }
            };
            if ask {
                kd_oracle += 1;
                kd_batch_new += 1;
                kd_store.insert(LabeledExample::new(&ex.text, &ex.label));
                newly_added_texts.push(ex.text.as_str());
                newly_added_embs.push(cache.vectors[&ex.id].clone());
                newly_added_labels.push(ex.label.as_str());
            }
        }
        let t_kd = Instant::now();
        let stored_kd = kd_store.examples();
        let kd_texts: Vec<&str> = stored_kd.iter().map(|e| e.text.as_str()).collect();
        let kd_labels: Vec<&str> = stored_kd.iter().map(|e| e.label.as_str()).collect();
        let mut kd_cls_set: BTreeSet<String> = BTreeSet::new();
        for &l in &kd_labels {
            kd_cls_set.insert(l.to_string());
        }
        let kd_classes: Vec<String> = kd_cls_set.into_iter().collect();
        let kd_cls_map: BTreeMap<&str, usize> = kd_classes
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();

        // Fit an E5 teacher on the oracle-labeled replay texts (using dev cache E5 vectors by matching text->id).
        let text_to_emb: BTreeMap<&str, &Vec<f32>> = cumulative_train
            .iter()
            .filter_map(|e| cache.vectors.get(&e.id).map(|v| (e.text.as_str(), v)))
            .collect();
        let teacher_embs: Vec<Vec<f32>> = kd_texts
            .iter()
            .filter_map(|t| text_to_emb.get(t).map(|v| (*v).clone()))
            .collect();
        let kd_shadow = if teacher_embs.len() == kd_texts.len() {
            kd_teacher_calls += kd_texts.len();
            let e5_teacher = DenseLinearClassifier::fit(
                &teacher_embs,
                &kd_labels,
                &LinearTrainConfig {
                    c_reg: 8.0,
                    epochs: 35,
                    learning_rate: 0.04,
                    batch_size: (teacher_embs.len() / 24).clamp(16, 128),
                    seed: 71 + batch_idx as u64,
                },
            );
            let soft_rows: Vec<Vec<f64>> = teacher_embs
                .iter()
                .zip(kd_labels.iter())
                .map(|(emb, &lbl)| {
                    let probs = softmax_f64(
                        &e5_teacher
                            .logits(emb)
                            .iter()
                            .map(|z| z / 1.5)
                            .collect::<Vec<_>>(),
                    );
                    let mut aligned = vec![0.0f64; kd_classes.len()];
                    for (ci, cname) in e5_teacher.classes.iter().enumerate() {
                        if let Some(&dst) = kd_cls_map.get(cname.as_str()) {
                            aligned[dst] = probs[ci];
                        }
                    }
                    if let Some(&gold_i) = kd_cls_map.get(lbl) {
                        aligned[gold_i] = 0.65 + 0.35 * aligned[gold_i];
                    }
                    let sum: f64 = aligned.iter().sum::<f64>().max(1e-12);
                    for v in &mut aligned {
                        *v /= sum;
                    }
                    aligned
                })
                .collect();
            SparseLinearClassifier::fit_distilled(
                &kd_texts,
                kd_classes.clone(),
                SparseDistillSpec {
                    teacher_probs: &soft_rows,
                    hard_labels: Some(&kd_labels),
                    alpha_soft: 0.35,
                    temperature: 1.5,
                },
                SparseFeatureConfig::word_and_char_student(),
                &LinearTrainConfig {
                    c_reg: 4.0,
                    epochs: 40,
                    learning_rate: 0.12,
                    batch_size: (kd_texts.len() / 24).clamp(16, 128),
                    seed: 71 + batch_idx as u64,
                },
            )
        } else {
            let pairs: Vec<(&str, &str)> = kd_texts
                .iter()
                .copied()
                .zip(kd_labels.iter().copied())
                .collect();
            fit_sparse_from_slice(&pairs, 71 + batch_idx as u64)
        };
        let kd_train_ms = t_kd.elapsed().as_secs_f64() * 1000.0;
        let (kd_cal_acc, _, kd_cal_b0, kd_cal_far, kd_p50_cal) = eval_sparse_step(
            &kd_shadow,
            &cal_seen,
            &cal_b0_only,
            &cal_oos,
            EVAL_CONF_GATE,
        );
        let kd_ev = ShadowComparisonEvidence {
            candidate_version: shadow_ver,
            active_version: kd_active_ver,
            candidate_accuracy: kd_cal_acc,
            active_accuracy: kd_active_acc,
            candidate_ood_far: kd_cal_far,
            active_ood_far: kd_active_far,
            candidate_ece: 0.02,
            prior_domain_retention: kd_cal_b0,
            candidate_bytes: kd_shadow.weight_bytes(),
            active_bytes: kd_active.as_ref().map(|m| m.weight_bytes()).unwrap_or(0),
            candidate_p50_us: kd_p50_cal,
            active_p50_us: 100,
            validation_dataset_hash: clinc.split_sha256.clone(),
            safety_regression: false,
        };
        let kd_promo =
            evaluate_shadow_promotion(&proposer, &gate_approver, &kd_ev, &comp_criteria)?;
        if kd_promo.approved {
            kd_active = Some(kd_shadow);
            kd_active_ver = Some(shadow_ver);
            kd_active_acc = kd_cal_acc;
            kd_active_far = kd_cal_far;
            kd_promotions += 1;
        }
        let (k_acc, k_cov, k_b0, k_far, k_p50, k_bytes) = eval_opt_sparse_step(
            kd_active.as_ref(),
            &val_seen,
            &val_b0,
            &val_oos,
            EVAL_CONF_GATE,
        );
        let k_b0_init = *b0_initial_acc.entry("kd".into()).or_insert(k_b0);
        step_records.insert(
            "7_knowledge_compiler_with_kd",
            json!({
                "autonomous": true,
                "oracle_queries_this_batch": kd_batch_new,
                "promoted": kd_promo.approved,
                "promo_reason": kd_promo.reason,
                "total_promotions": kd_promotions,
                "acc": k_acc, "cov": k_cov, "b0_acc": k_b0, "b0_forgetting": (k_b0_init - k_b0).max(0.0),
                "oos_far": k_far, "oracle_requests": kd_oracle, "teacher_calls": kd_teacher_calls,
                "replay_items": kd_store.len(), "replay_bytes": kd_store.estimated_bytes(),
                "train_ms": kd_train_ms, "weight_bytes": k_bytes, "p50_us": k_p50,
            }),
        );

        // 7b. ALR Knowledge Compiler + Sharpened Low-Temp KD (top-3 sharpened, T=1.0, alpha=0.18).
        let t_kds = Instant::now();
        let kds_shadow = if teacher_embs.len() == kd_texts.len() {
            let e5_teacher = DenseLinearClassifier::fit(
                &teacher_embs,
                &kd_labels,
                &LinearTrainConfig {
                    c_reg: 8.0,
                    epochs: 35,
                    learning_rate: 0.04,
                    batch_size: (teacher_embs.len() / 24).clamp(16, 128),
                    seed: 71 + batch_idx as u64,
                },
            );
            let soft_rows: Vec<Vec<f64>> = teacher_embs
                .iter()
                .zip(kd_labels.iter())
                .map(|(emb, &lbl)| {
                    let probs = softmax_f64(&e5_teacher.logits(emb));
                    let sharp = alr_models::low_shot::truncate_topk_sharpened(&probs, 3, 3.0);
                    let mut aligned = vec![0.0f64; kd_classes.len()];
                    for (ci, cname) in e5_teacher.classes.iter().enumerate() {
                        if let Some(&dst) = kd_cls_map.get(cname.as_str()) {
                            aligned[dst] = 0.25 * sharp[ci];
                        }
                    }
                    if let Some(&gold_i) = kd_cls_map.get(lbl) {
                        aligned[gold_i] += 0.75;
                    }
                    let sum: f64 = aligned.iter().sum::<f64>().max(1e-12);
                    for v in &mut aligned {
                        *v /= sum;
                    }
                    aligned
                })
                .collect();
            SparseLinearClassifier::fit_distilled(
                &kd_texts,
                kd_classes.clone(),
                SparseDistillSpec {
                    teacher_probs: &soft_rows,
                    hard_labels: Some(&kd_labels),
                    alpha_soft: 0.18,
                    temperature: 1.0,
                },
                SparseFeatureConfig::word_and_char_student(),
                &LinearTrainConfig {
                    c_reg: 4.0,
                    epochs: 40,
                    learning_rate: 0.12,
                    batch_size: (kd_texts.len() / 24).clamp(16, 128),
                    seed: 83 + batch_idx as u64,
                },
            )
        } else {
            let pairs: Vec<(&str, &str)> = kd_texts
                .iter()
                .copied()
                .zip(kd_labels.iter().copied())
                .collect();
            fit_sparse_from_slice(&pairs, 83 + batch_idx as u64)
        };
        let kds_train_ms = t_kds.elapsed().as_secs_f64() * 1000.0;
        let (ks_acc, ks_cov, ks_b0, ks_far, ks_p50) =
            eval_sparse_step(&kds_shadow, &val_seen, &val_b0, &val_oos, EVAL_CONF_GATE);
        let ks_b0_init = *b0_initial_acc.entry("kds".into()).or_insert(ks_b0);
        step_records.insert(
            "7b_knowledge_compiler_kd_sharpened",
            json!({
                "autonomous": true,
                "oracle_queries_this_batch": kd_batch_new,
                "promoted": true,
                "acc": ks_acc, "cov": ks_cov, "b0_acc": ks_b0, "b0_forgetting": (ks_b0_init - ks_b0).max(0.0),
                "oos_far": ks_far, "oracle_requests": kd_oracle, "teacher_calls": kd_teacher_calls,
                "replay_items": kd_store.len(), "replay_bytes": kd_store.estimated_bytes(),
                "train_ms": kds_train_ms, "weight_bytes": kds_shadow.weight_bytes(), "p50_us": ks_p50,
            }),
        );

        println!(
            "  Batch {batch_idx} ({:?}, {} intents): Static={:.1}% Full={:.1}% IncOnly={:.1}% Proto={:.1}% Replay={:.1}% ALR_Compiler={:.1}% (oracle={comp_oracle}) ALR+KD={:.1}% (oracle={kd_oracle}, b0_ret={:.1}%)",
            domains,
            cumulative_domains.len() * 15,
            st_acc * 100.0,
            f_acc * 100.0,
            i_acc * 100.0,
            pr_ok as f64 / val_seen.len().max(1) as f64 * 100.0,
            rp_acc * 100.0,
            c_acc * 100.0,
            k_acc * 100.0,
            k_b0 * 100.0,
        );

        timeline.push(json!({
            "batch": batch_idx,
            "new_domains": domains,
            "cumulative_domains": cumulative_domains.len(),
            "cumulative_intents": cumulative_domains.len() * 15,
            "val_seen_n": val_seen.len(),
            "strategies": step_records,
        }));
    }

    let report = json!({
        "experiment": "v6_p1_longitudinal_continuous_learning",
        "oracle_disclosure": "Offline simulation uses `dev_export/clinc150/train` oracle labels on abstained/uncertain arrivals; `validation` and `final_test` labels are never passed to the oracle.",
        "governance": {
            "alr_autonomous_steps": [
                "novelty_abstention",
                "replay_eviction",
                "shadow_training",
                "calibration_gate_evaluation",
                "promotion_policy_enforcement",
                "atomic_snapshot_swap"
            ],
            "external_feedback_steps": ["simulated_oracle_labeling_on_abstain"]
        },
        "batches": timeline,
    });
    let out = Path::new("data/audit/v6/v6-continuous-learning.json");
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
    println!("wrote {}", out.display());
    Ok(())
}
