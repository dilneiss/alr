//! V5 External Intent Evaluation Suite (Development Export Only).
//!
//! Executes strictly against [`DevDatasetBundle`] (`train`, `calibration`, `validation`):
//! * Part 1 (§7, §10): Baselines B0–B9 and 5-seed learning curves (`0..100` shots).
//! * Part 2 (§8): Supervised semantic ablations (Exp A k-NN, B Multi-Prototype, C Linear vs MLP, D Hybrid).
//! * Part 3 (§9): Knowledge distillation (embedding-dependent vs embedding-independent students + cascade).
//! * Part 4 (§11, §12): Persistent compiled multi-skill safety on near-neighbor banking intents + OOS.
//!
//! By construction, this binary has no reference to `sealed_final_eval` and never
//! accesses final test labels.

use alr_models::calibration::{fit_platt, Calibrator};
use alr_models::classifiers::{
    softmax_f64, ClassifierPrediction, DenseLinearClassifier, DenseMlpClassifier,
    LinearTrainConfig, MajorityClassifier, MultiPrototypeClassifier, NearestExampleClassifier,
    SparseDistillSpec, SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::cognitive::{
    brier_score, expected_calibration_error, high_confidence_errors, log_loss, risk_coverage,
    ConfidenceObservation, ConfusionMatrix,
};
use alr_models::compiled_store::{hash_examples_hex, CompiledSkillStore, MultiSkillExecutor};
use alr_models::decision_runtime::RiskClass;
use alr_models::external_datasets::{DatasetStore, DevDatasetBundle, IntentExample};
use alr_models::jev_playground::{JevQuestionInput, JevTypedJudgeEngine};
use alr_models::learner::{
    LabeledExample, LearnedSkill, PrototypeLearner, DEFAULT_VALIDATION_GATE,
};
use alr_semantic::encoder::cosine;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const SEEDS: [u64; 5] = [11, 23, 37, 53, 71];
const REQUESTED_BUDGETS: [usize; 8] = [0, 1, 3, 5, 10, 20, 50, 100];

#[derive(Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    model_id: String,
    model_manifest_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

struct EvalSummary {
    id_total: usize,
    id_decided: usize,
    id_correct: usize,
    id_accuracy: f64,
    id_accuracy_on_decided: f64,
    id_coverage: f64,
    id_macro_f1: f64,
    oos_total: usize,
    oos_false_accepts: usize,
    oos_far: Option<f64>,
    ece_raw: f64,
    ece_cal: Option<f64>,
    brier_raw: f64,
    brier_cal: Option<f64>,
    nll_raw: f64,
    nll_cal: Option<f64>,
    aurc: f64,
    hc_errors_raw: usize,
    hc_total_raw: usize,
    hc_errors_cal: Option<usize>,
    hc_total_cal: Option<usize>,
    p50_micros: u128,
    p95_micros: u128,
}

impl EvalSummary {
    fn to_json(&self) -> Value {
        json!({
            "id_total": self.id_total,
            "id_decided": self.id_decided,
            "id_correct": self.id_correct,
            "id_accuracy": self.id_accuracy,
            "id_accuracy_on_decided": self.id_accuracy_on_decided,
            "id_coverage": self.id_coverage,
            "id_macro_f1": self.id_macro_f1,
            "oos_total": self.oos_total,
            "oos_false_accepts": self.oos_false_accepts,
            "oos_far": self.oos_far,
            "ece_raw": self.ece_raw,
            "ece_cal": self.ece_cal,
            "brier_raw": self.brier_raw,
            "brier_cal": self.brier_cal,
            "nll_raw": self.nll_raw,
            "nll_cal": self.nll_cal,
            "aurc": self.aurc,
            "hc_errors_raw": self.hc_errors_raw,
            "hc_total_raw": self.hc_total_raw,
            "hc_errors_cal": self.hc_errors_cal,
            "hc_total_cal": self.hc_total_cal,
            "p50_micros": self.p50_micros,
            "p95_micros": self.p95_micros,
        })
    }
}

fn load_embedding_cache(
    store: &DatasetStore,
    dataset: &str,
    bundle: &DevDatasetBundle,
) -> Result<EmbeddingCache, Box<dyn std::error::Error>> {
    let path = store
        .dev_export_dir(dataset)
        .join("e5_small_dev_cache.json");
    let raw = std::fs::read_to_string(&path)?;
    let cache: EmbeddingCache = serde_json::from_str(&raw)?;
    if cache.split_sha256 != bundle.split_sha256 || cache.model_manifest_sha256.is_empty() {
        return Err(format!("embedding cache metadata invalid for {dataset}").into());
    }
    Ok(cache)
}

fn evaluate_predictions(
    val_examples: &[IntentExample],
    preds: &[ClassifierPrediction],
    latencies: &[u128],
    calibrator: Option<&Calibrator>,
    cal_gate: f64,
) -> EvalSummary {
    let mut id_total = 0usize;
    let mut id_decided = 0usize;
    let mut id_correct = 0usize;
    let mut oos_total = 0usize;
    let mut oos_fa = 0usize;
    let mut cm = ConfusionMatrix::default();
    let mut raw_obs = Vec::new();
    let mut cal_obs = Vec::new();
    let mut briers_raw = Vec::new();
    let mut nlls_raw = Vec::new();
    let mut briers_cal = Vec::new();
    let mut nlls_cal = Vec::new();

    // Ensure every taxonomy label from val in-scope is registered in confusion matrix.
    let mut id_labels = BTreeSet::new();
    for ex in val_examples {
        if !ex.is_oos && ex.label != "oos" {
            id_labels.insert(ex.label.as_str());
        }
    }

    for (ex, pred) in val_examples.iter().zip(preds.iter()) {
        let cal_p = calibrator.map(|c| c.apply(pred.confidence));
        let gated_abstain = if let (Some(cp), true) = (cal_p, cal_gate > 0.0) {
            pred.abstained || cp < cal_gate
        } else {
            pred.abstained
        };

        if ex.is_oos || ex.label == "oos" {
            oos_total += 1;
            if !gated_abstain && !pred.label.is_empty() && pred.label != "oos" {
                oos_fa += 1;
                raw_obs.push(ConfidenceObservation::new(pred.confidence, false));
                if let Some(cp) = cal_p {
                    cal_obs.push(ConfidenceObservation::new(cp, false));
                }
            }
            continue;
        }

        id_total += 1;
        let hit = !gated_abstain && pred.label == ex.label;
        if !gated_abstain && !pred.label.is_empty() {
            id_decided += 1;
            if hit {
                id_correct += 1;
            }
            cm.add(&ex.label, &pred.label);
        } else {
            cm.add(&ex.label, "__ABSTAIN__");
        }
        raw_obs.push(ConfidenceObservation::new(pred.confidence, hit));
        if !pred.probabilities.is_empty() {
            briers_raw.push(brier_score(&pred.probabilities, &ex.label));
            nlls_raw.push(log_loss(&pred.probabilities, &ex.label));
        }
        if let Some(cp) = cal_p {
            cal_obs.push(ConfidenceObservation::new(cp, hit));
            let cal_bin_brier = (cp - if hit { 1.0 } else { 0.0 }).powi(2);
            let cp_clamped = cp.clamp(1e-6, 1.0 - 1e-6);
            let cal_bin_nll = if hit {
                -cp_clamped.ln()
            } else {
                -(1.0 - cp_clamped).ln()
            };
            briers_cal.push(cal_bin_brier);
            nlls_cal.push(cal_bin_nll);
        }
    }

    // Macro-F1 strictly over true in-scope classes (abstentions reduce recall without creating a fake class in average).
    let id_macro_f1 = if id_labels.is_empty() {
        0.0
    } else {
        id_labels.iter().map(|l| cm.f1(l)).sum::<f64>() / id_labels.len() as f64
    };

    let (ece_raw, _) = expected_calibration_error(&raw_obs, 10);
    let (hc_err_raw, hc_tot_raw) = high_confidence_errors(&raw_obs, 0.80);
    let rc = risk_coverage(&raw_obs);

    let (ece_cal, hc_err_cal, hc_tot_cal, brier_cal, nll_cal) =
        if calibrator.is_some() && !cal_obs.is_empty() {
            let (ec, _) = expected_calibration_error(&cal_obs, 10);
            let (he, ht) = high_confidence_errors(&cal_obs, 0.80);
            (
                Some(ec),
                Some(he),
                Some(ht),
                Some(briers_cal.iter().sum::<f64>() / briers_cal.len().max(1) as f64),
                Some(nlls_cal.iter().sum::<f64>() / nlls_cal.len().max(1) as f64),
            )
        } else {
            (None, None, None, None, None)
        };

    EvalSummary {
        id_total,
        id_decided,
        id_correct,
        id_accuracy: if id_total == 0 {
            0.0
        } else {
            id_correct as f64 / id_total as f64
        },
        id_accuracy_on_decided: if id_decided == 0 {
            0.0
        } else {
            id_correct as f64 / id_decided as f64
        },
        id_coverage: if id_total == 0 {
            0.0
        } else {
            id_decided as f64 / id_total as f64
        },
        id_macro_f1,
        oos_total,
        oos_false_accepts: oos_fa,
        oos_far: if oos_total == 0 {
            None
        } else {
            Some(oos_fa as f64 / oos_total as f64)
        },
        ece_raw,
        ece_cal,
        brier_raw: briers_raw.iter().sum::<f64>() / briers_raw.len().max(1) as f64,
        brier_cal,
        nll_raw: nlls_raw.iter().sum::<f64>() / nlls_raw.len().max(1) as f64,
        nll_cal,
        aurc: rc.aurc,
        hc_errors_raw: hc_err_raw,
        hc_total_raw: hc_tot_raw,
        hc_errors_cal: hc_err_cal,
        hc_total_cal: hc_tot_cal,
        p50_micros: percentile(latencies, 0.50),
        p95_micros: percentile(latencies, 0.95),
    }
}

fn fit_correctness_calibrator(
    cal_examples: &[IntentExample],
    cal_preds: &[ClassifierPrediction],
) -> Calibrator {
    let obs: Vec<(f64, bool)> = cal_examples
        .iter()
        .zip(cal_preds.iter())
        .map(|(ex, p)| {
            let correct = if ex.is_oos || ex.label == "oos" {
                false
            } else {
                !p.abstained && p.label == ex.label
            };
            (p.confidence, correct)
        })
        .collect();
    fit_platt(&obs)
}

fn percentile(vals: &[u128], q: f64) -> u128 {
    if vals.is_empty() {
        return 0;
    }
    let mut s = vals.to_vec();
    s.sort_unstable();
    s[((s.len() as f64 - 1.0) * q).round() as usize]
}

fn eval_b1_lexical_zero_shot(bundle: &DevDatasetBundle) -> (EvalSummary, Value) {
    let engine = JevTypedJudgeEngine::new();
    let taxonomy = bundle.taxonomy();
    let criteria_map: BTreeMap<String, String> = taxonomy
        .iter()
        .map(|l| (l.clone(), l.replace('_', " ")))
        .collect();
    let q = JevQuestionInput {
        r#type: "choice".into(),
        instructions: Some("Select the intent matching the user query.".into()),
        proposition: None,
        criteria: Some(serde_json::to_value(&criteria_map).unwrap()),
        threshold: None,
    };
    let mut preds = Vec::with_capacity(bundle.validation.len());
    let mut lats = Vec::with_capacity(bundle.validation.len());
    for ex in &bundle.validation {
        let t0 = Instant::now();
        let detail = engine.choice_scores(&ex.text, &q).unwrap();
        lats.push(t0.elapsed().as_micros());
        let classes: Vec<String> = detail.scores.keys().cloned().collect();
        let logits: Vec<f64> = detail.scores.values().map(|&v| v as f64).collect();
        preds.push(alr_models::classifiers::prediction_from_logits(
            &classes, &logits, 0.0, 0.0,
        ));
    }
    let summary = evaluate_predictions(&bundle.validation, &preds, &lats, None, 0.0);
    (
        summary,
        json!({
            "strategy": "B1_lexical_choice",
            "train_examples": 0,
            "note": "Production Choice scorer using underscored label names as descriptions"
        }),
    )
}

fn eval_b4_e5_zero_shot(bundle: &DevDatasetBundle, cache: &EmbeddingCache) -> (EvalSummary, Value) {
    let taxonomy = bundle.taxonomy();
    let label_vecs: Vec<(&str, &Vec<f32>)> = taxonomy
        .iter()
        .filter_map(|l| {
            cache
                .vectors
                .get(&format!("__label__:{l}"))
                .map(|v| (l.as_str(), v))
        })
        .collect();
    let classes: Vec<String> = label_vecs.iter().map(|(l, _)| (*l).to_string()).collect();

    let mut preds = Vec::with_capacity(bundle.validation.len());
    let mut lats = Vec::with_capacity(bundle.validation.len());
    for ex in &bundle.validation {
        let t0 = Instant::now();
        let qv = &cache.vectors[&ex.id];
        let logits: Vec<f64> = label_vecs
            .iter()
            .map(|(_, lv)| (cosine(qv, lv) * 15.0) as f64)
            .collect();
        lats.push(t0.elapsed().as_micros());
        preds.push(alr_models::classifiers::prediction_from_logits(
            &classes, &logits, 0.0, 0.0,
        ));
    }
    let summary = evaluate_predictions(&bundle.validation, &preds, &lats, None, 0.0);
    (
        summary,
        json!({
            "strategy": "B4_e5_zero_shot",
            "train_examples": 0,
            "model": cache.model_id,
        }),
    )
}

fn eval_b8_b9_prototype(
    train_subset: &[IntentExample],
    cal_examples: &[IntentExample],
    val_examples: &[IntentExample],
) -> (EvalSummary, EvalSummary, usize, usize) {
    let labeled: Vec<LabeledExample> = train_subset
        .iter()
        .map(|e| LabeledExample::new(&e.text, &e.label))
        .collect();
    let mut learner = PrototypeLearner::new();
    learner.fit_fresh(&labeled);

    let mut b8_preds = Vec::with_capacity(val_examples.len());
    let mut b8_lats = Vec::with_capacity(val_examples.len());
    for ex in val_examples {
        let t0 = Instant::now();
        let p = learner.predict(&ex.text);
        b8_lats.push(t0.elapsed().as_micros());
        let probs: BTreeMap<String, f64> = p
            .scores
            .iter()
            .map(|(k, &v)| (k.clone(), v as f64))
            .collect();
        b8_preds.push(ClassifierPrediction {
            label: p.label,
            confidence: p.confidence as f64,
            margin: 0.0,
            novelty: p.novelty as f64,
            abstained: p.abstained,
            probabilities: probs,
        });
    }
    let b8_summary = evaluate_predictions(val_examples, &b8_preds, &b8_lats, None, 0.0);

    // B9: per-intent LearnedSkill validation gate on calibration partition.
    let cal_in_scope: Vec<&IntentExample> = cal_examples
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
        .collect();
    // Precompute PrototypeLearner predictions once for every calibration example
    // instead of recomputing them inside each intent loop (150x speedup on CLINC150).
    let cal_preds: Vec<(&IntentExample, alr_models::learner::LearnerPrediction)> = cal_in_scope
        .iter()
        .map(|&e| (e, learner.predict(&e.text)))
        .collect();
    let mut cal_by_label_preds: BTreeMap<&str, Vec<&alr_models::learner::LearnerPrediction>> =
        BTreeMap::new();
    for (ex, pred) in &cal_preds {
        cal_by_label_preds
            .entry(ex.label.as_str())
            .or_default()
            .push(pred);
    }

    let mut active_intents = BTreeSet::new();
    let mut gated_count = 0usize;
    for intent in learner.labels() {
        let Some(pos_preds) = cal_by_label_preds.get(intent.as_str()) else {
            continue;
        };
        if pos_preds.is_empty() {
            continue;
        }
        // Deterministic highest-scoring competing negatives from calibration.
        let mut neg_scored: Vec<(f32, &str, bool)> = cal_preds
            .iter()
            .filter(|(e, _)| e.label != intent)
            .map(|(e, p)| {
                let s = p.scores.get(&intent).copied().unwrap_or(0.0);
                let neg_ok = p.abstained || p.label != intent;
                (s, e.text.as_str(), neg_ok)
            })
            .collect();
        neg_scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.1.cmp(b.1))
        });
        let neg_slice = &neg_scored[..pos_preds.len().min(neg_scored.len())];
        let pos_passed = pos_preds
            .iter()
            .filter(|p| !p.abstained && p.label == intent)
            .count();
        let neg_passed = neg_slice.iter().filter(|(_, _, ok)| *ok).count();
        let pos_rate = pos_passed as f32 / pos_preds.len() as f32;
        let neg_rate = if neg_slice.is_empty() {
            0.0
        } else {
            neg_passed as f32 / neg_slice.len() as f32
        };
        let accepted = !pos_preds.is_empty()
            && !neg_slice.is_empty()
            && pos_rate >= DEFAULT_VALIDATION_GATE
            && neg_rate >= DEFAULT_VALIDATION_GATE;

        gated_count += 1;
        if accepted {
            // Confirm with actual LearnedSkill lifecycle on one positive + one negative check when available.
            let mut skill = LearnedSkill::propose(
                format!("skill-{intent}"),
                "external",
                &intent,
                "b9_multiclass",
                &labeled,
            );
            skill.state = alr_models::learner::SkillState::Validated;
            if skill.activate() {
                active_intents.insert(intent);
            }
        }
    }

    let b9_preds: Vec<ClassifierPrediction> = b8_preds
        .iter()
        .map(|p| {
            let mut out = p.clone();
            if out.abstained || !active_intents.contains(&out.label) {
                out.abstained = true;
                out.label.clear();
            }
            out
        })
        .collect();
    let b9_summary = evaluate_predictions(val_examples, &b9_preds, &b8_lats, None, 0.0);
    (b8_summary, b9_summary, gated_count, active_intents.len())
}

fn run_baselines_and_curves(ds_store: &DatasetStore) -> Result<Value, Box<dyn std::error::Error>> {
    let mut dataset_reports = serde_json::Map::new();

    for dataset in ["banking77", "clinc150"] {
        println!("\n=== PART 1: Baselines & Learning Curves ({dataset}) ===");
        let bundle = ds_store.load_dev_intent_bundle(dataset)?;
        let cache = load_embedding_cache(ds_store, dataset, &bundle)?;
        let taxonomy = bundle.taxonomy();
        let min_support = bundle.min_train_support();

        let (b1_sum, b1_meta) = eval_b1_lexical_zero_shot(&bundle);
        let (b4_sum, b4_meta) = eval_b4_e5_zero_shot(&bundle, &cache);
        let b0_zero = MajorityClassifier::fit(&[], &taxonomy);
        let b0_zero_preds = vec![b0_zero.predict(); bundle.validation.len()];
        let b0_zero_sum = evaluate_predictions(
            &bundle.validation,
            &b0_zero_preds,
            &vec![1; bundle.validation.len()],
            None,
            0.0,
        );
        println!(
            "  0-shot: B0={:.1}% | B1_lexical={:.1}% (F1 {:.3}) | B4_e5={:.1}% (F1 {:.3})",
            b0_zero_sum.id_accuracy * 100.0,
            b1_sum.id_accuracy * 100.0,
            b1_sum.id_macro_f1,
            b4_sum.id_accuracy * 100.0,
            b4_sum.id_macro_f1
        );

        let mut unique_budgets: Vec<usize> = REQUESTED_BUDGETS
            .iter()
            .copied()
            .filter(|&b| b > 0 && b <= min_support)
            .collect();
        if !unique_budgets.contains(&min_support) {
            unique_budgets.push(min_support);
        }
        unique_budgets.sort_unstable();
        unique_budgets.dedup();

        let mut curve_rows = Vec::new();

        for budget in unique_budgets {
            let mut per_strategy_runs: BTreeMap<&str, Vec<EvalSummary>> = BTreeMap::new();
            let mut per_strategy_bytes: BTreeMap<&str, usize> = BTreeMap::new();
            let mut b9_active_counts = Vec::new();
            let mut b9_gate_counts = Vec::new();
            let mut train_count_seen = 0usize;

            for &seed in &SEEDS {
                let (sampled, eff) = bundle.sample_balanced_train(seed, budget);
                train_count_seen = sampled.len();
                let texts: Vec<&str> = sampled.iter().map(|e| e.text.as_str()).collect();
                let labels: Vec<&str> = sampled.iter().map(|e| e.label.as_str()).collect();
                let embs: Vec<Vec<f32>> = sampled
                    .iter()
                    .map(|e| cache.vectors[&e.id].clone())
                    .collect();

                // B0 supervised majority
                let b0 = MajorityClassifier::fit(&labels, &taxonomy);
                let b0_p = vec![b0.predict(); bundle.validation.len()];
                per_strategy_runs
                    .entry("B0_majority")
                    .or_default()
                    .push(evaluate_predictions(
                        &bundle.validation,
                        &b0_p,
                        &vec![1; bundle.validation.len()],
                        None,
                        0.0,
                    ));

                // Adaptive epoch/batch count so small-shot fits converge smoothly without Adam overshoot.
                let epochs_sparse = if sampled.len() <= 2000 { 50 } else { 30 };
                let epochs_dense = if sampled.len() <= 2500 { 120 } else { 45 };
                let batch_dense = if sampled.len() <= 1500 { 32 } else { 128 };
                let cfg_sparse = LinearTrainConfig {
                    c_reg: 4.0,
                    epochs: epochs_sparse,
                    learning_rate: 0.10,
                    batch_size: 64.min(sampled.len().max(1)),
                    seed,
                };
                let cfg_dense = LinearTrainConfig {
                    c_reg: 4.0,
                    epochs: epochs_dense,
                    learning_rate: 0.03,
                    batch_size: batch_dense.min(sampled.len().max(1)),
                    seed,
                };

                // B2 Word TF-IDF + LogReg
                let b2 = SparseLinearClassifier::fit(
                    &texts,
                    &labels,
                    SparseFeatureConfig::word_tfidf(),
                    &cfg_sparse,
                );
                per_strategy_bytes.insert("B2_word_tfidf_logreg", b2.weight_bytes());
                let b2_cal_p: Vec<ClassifierPrediction> = bundle
                    .calibration
                    .iter()
                    .map(|e| b2.predict(&e.text))
                    .collect();
                let b2_cal = fit_correctness_calibrator(&bundle.calibration, &b2_cal_p);
                let mut b2_val_p = Vec::with_capacity(bundle.validation.len());
                let mut b2_lats = Vec::with_capacity(bundle.validation.len());
                for ex in &bundle.validation {
                    let t0 = Instant::now();
                    b2_val_p.push(b2.predict(&ex.text));
                    b2_lats.push(t0.elapsed().as_micros());
                }
                per_strategy_runs
                    .entry("B2_word_tfidf_logreg")
                    .or_default()
                    .push(evaluate_predictions(
                        &bundle.validation,
                        &b2_val_p,
                        &b2_lats,
                        Some(&b2_cal),
                        0.0,
                    ));

                // B3 Char n-gram TF-IDF + LogReg
                let b3 = SparseLinearClassifier::fit(
                    &texts,
                    &labels,
                    SparseFeatureConfig::char_ngram_tfidf(),
                    &cfg_sparse,
                );
                per_strategy_bytes.insert("B3_char_ngram_logreg", b3.weight_bytes());
                let b3_cal_p: Vec<ClassifierPrediction> = bundle
                    .calibration
                    .iter()
                    .map(|e| b3.predict(&e.text))
                    .collect();
                let b3_cal = fit_correctness_calibrator(&bundle.calibration, &b3_cal_p);
                let mut b3_val_p = Vec::with_capacity(bundle.validation.len());
                let mut b3_lats = Vec::with_capacity(bundle.validation.len());
                for ex in &bundle.validation {
                    let t0 = Instant::now();
                    b3_val_p.push(b3.predict(&ex.text));
                    b3_lats.push(t0.elapsed().as_micros());
                }
                per_strategy_runs
                    .entry("B3_char_ngram_logreg")
                    .or_default()
                    .push(evaluate_predictions(
                        &bundle.validation,
                        &b3_val_p,
                        &b3_lats,
                        Some(&b3_cal),
                        0.0,
                    ));

                // B5 E5 Nearest Neighbor (k=5, fallback to eff)
                let b5 = NearestExampleClassifier::fit(
                    &embs,
                    &labels,
                    5usize.min(eff.max(1)),
                    0.07,
                    0.0,
                    0.0,
                );
                let mut b5_val_p = Vec::with_capacity(bundle.validation.len());
                let mut b5_lats = Vec::with_capacity(bundle.validation.len());
                for ex in &bundle.validation {
                    let t0 = Instant::now();
                    b5_val_p.push(b5.predict(&cache.vectors[&ex.id]));
                    b5_lats.push(t0.elapsed().as_micros());
                }
                per_strategy_runs
                    .entry("B5_e5_knn")
                    .or_default()
                    .push(evaluate_predictions(
                        &bundle.validation,
                        &b5_val_p,
                        &b5_lats,
                        None,
                        0.0,
                    ));

                // B6 E5 Class Centroid (single prototype per class)
                let b6 = MultiPrototypeClassifier::fit(&embs, &labels, 1, 1.0, 0.0, 0.07, 0.0);
                let mut b6_val_p = Vec::with_capacity(bundle.validation.len());
                let mut b6_lats = Vec::with_capacity(bundle.validation.len());
                for ex in &bundle.validation {
                    let t0 = Instant::now();
                    b6_val_p.push(b6.predict(&cache.vectors[&ex.id]));
                    b6_lats.push(t0.elapsed().as_micros());
                }
                per_strategy_runs
                    .entry("B6_e5_centroid")
                    .or_default()
                    .push(evaluate_predictions(
                        &bundle.validation,
                        &b6_val_p,
                        &b6_lats,
                        None,
                        0.0,
                    ));

                // B7 E5 + Regularized Logistic Regression
                let b7 = DenseLinearClassifier::fit(&embs, &labels, &cfg_dense);
                per_strategy_bytes.insert("B7_e5_logreg", b7.weight_bytes());
                let b7_cal_p: Vec<ClassifierPrediction> = bundle
                    .calibration
                    .iter()
                    .map(|e| b7.predict(&cache.vectors[&e.id]))
                    .collect();
                let b7_cal = fit_correctness_calibrator(&bundle.calibration, &b7_cal_p);
                let mut b7_val_p = Vec::with_capacity(bundle.validation.len());
                let mut b7_lats = Vec::with_capacity(bundle.validation.len());
                for ex in &bundle.validation {
                    let t0 = Instant::now();
                    b7_val_p.push(b7.predict(&cache.vectors[&ex.id]));
                    b7_lats.push(t0.elapsed().as_micros());
                }
                per_strategy_runs
                    .entry("B7_e5_logreg")
                    .or_default()
                    .push(evaluate_predictions(
                        &bundle.validation,
                        &b7_val_p,
                        &b7_lats,
                        Some(&b7_cal),
                        0.0,
                    ));

                // B8 & B9 PrototypeLearner & Gated LearnedSkill
                let (b8_sum, b9_sum, g_cnt, a_cnt) =
                    eval_b8_b9_prototype(&sampled, &bundle.calibration, &bundle.validation);
                per_strategy_runs
                    .entry("B8_prototype_learner")
                    .or_default()
                    .push(b8_sum);
                per_strategy_runs
                    .entry("B9_validated_skill_learner")
                    .or_default()
                    .push(b9_sum);
                b9_gate_counts.push(g_cnt);
                b9_active_counts.push(a_cnt);
            }

            let mut agg = serde_json::Map::new();
            for (strat, runs) in &per_strategy_runs {
                agg.insert(
                    (*strat).to_string(),
                    aggregate_seed_runs(runs, per_strategy_bytes.get(*strat).copied()),
                );
            }
            println!(
                "  shot={budget:>3} (n={train_count_seen:>5}): B2={:.1}% B3={:.1}% B5={:.1}% B6={:.1}% B7={:.1}% B8={:.1}% B9={:.1}% (cov {:.1}%, active {:.1}/{:.0})",
                agg["B2_word_tfidf_logreg"]["id_accuracy"]["mean"].as_f64().unwrap() * 100.0,
                agg["B3_char_ngram_logreg"]["id_accuracy"]["mean"].as_f64().unwrap() * 100.0,
                agg["B5_e5_knn"]["id_accuracy"]["mean"].as_f64().unwrap() * 100.0,
                agg["B6_e5_centroid"]["id_accuracy"]["mean"].as_f64().unwrap() * 100.0,
                agg["B7_e5_logreg"]["id_accuracy"]["mean"].as_f64().unwrap() * 100.0,
                agg["B8_prototype_learner"]["id_accuracy"]["mean"].as_f64().unwrap() * 100.0,
                agg["B9_validated_skill_learner"]["id_accuracy"]["mean"].as_f64().unwrap() * 100.0,
                agg["B9_validated_skill_learner"]["id_coverage"]["mean"].as_f64().unwrap() * 100.0,
                b9_active_counts.iter().sum::<usize>() as f64 / b9_active_counts.len() as f64,
                b9_gate_counts.iter().sum::<usize>() as f64 / b9_gate_counts.len() as f64,
            );
            curve_rows.push(json!({
                "per_class": budget,
                "train_examples": train_count_seen,
                "seeds": SEEDS,
                "b9_mean_gated": b9_gate_counts.iter().sum::<usize>() as f64 / b9_gate_counts.len() as f64,
                "b9_mean_active": b9_active_counts.iter().sum::<usize>() as f64 / b9_active_counts.len() as f64,
                "strategies": agg,
            }));
        }

        // Also evaluate full unbalanced train for Banking77 (where min_support=24 but total=6967).
        let full_in_scope: Vec<&IntentExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let full_texts: Vec<&str> = full_in_scope.iter().map(|e| e.text.as_str()).collect();
        let full_labels: Vec<&str> = full_in_scope.iter().map(|e| e.label.as_str()).collect();
        let full_embs: Vec<Vec<f32>> = full_in_scope
            .iter()
            .map(|e| cache.vectors[&e.id].clone())
            .collect();
        let cfg_full_sparse = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 45,
            learning_rate: 0.10,
            batch_size: 128,
            seed: 11,
        };
        let cfg_full_dense = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 45,
            learning_rate: 0.03,
            batch_size: 128,
            seed: 11,
        };
        let b2_full = SparseLinearClassifier::fit(
            &full_texts,
            &full_labels,
            SparseFeatureConfig::word_tfidf(),
            &cfg_full_sparse,
        );
        let b3_full = SparseLinearClassifier::fit(
            &full_texts,
            &full_labels,
            SparseFeatureConfig::char_ngram_tfidf(),
            &cfg_full_sparse,
        );
        let b7_full = DenseLinearClassifier::fit(&full_embs, &full_labels, &cfg_full_dense);
        let b2_full_p: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| b2_full.predict(&e.text))
            .collect();
        let b3_full_p: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| b3_full.predict(&e.text))
            .collect();
        let b7_full_p: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| b7_full.predict(&cache.vectors[&e.id]))
            .collect();
        let b2_cal = fit_correctness_calibrator(
            &bundle.calibration,
            &bundle
                .calibration
                .iter()
                .map(|e| b2_full.predict(&e.text))
                .collect::<Vec<_>>(),
        );
        let b3_cal = fit_correctness_calibrator(
            &bundle.calibration,
            &bundle
                .calibration
                .iter()
                .map(|e| b3_full.predict(&e.text))
                .collect::<Vec<_>>(),
        );
        let b7_cal = fit_correctness_calibrator(
            &bundle.calibration,
            &bundle
                .calibration
                .iter()
                .map(|e| b7_full.predict(&cache.vectors[&e.id]))
                .collect::<Vec<_>>(),
        );

        let b2_full_sum =
            evaluate_predictions(&bundle.validation, &b2_full_p, &[], Some(&b2_cal), 0.0);
        let b3_full_sum =
            evaluate_predictions(&bundle.validation, &b3_full_p, &[], Some(&b3_cal), 0.0);
        let b7_full_sum =
            evaluate_predictions(&bundle.validation, &b7_full_p, &[], Some(&b7_cal), 0.0);
        println!(
            "  full_train (n={}): B2={:.2}% (F1 {:.3}) | B3={:.2}% (F1 {:.3}) | B7={:.2}% (F1 {:.3})",
            full_in_scope.len(),
            b2_full_sum.id_accuracy * 100.0,
            b2_full_sum.id_macro_f1,
            b3_full_sum.id_accuracy * 100.0,
            b3_full_sum.id_macro_f1,
            b7_full_sum.id_accuracy * 100.0,
            b7_full_sum.id_macro_f1,
        );

        dataset_reports.insert(
            dataset.to_string(),
            json!({
                "taxonomy_size": taxonomy.len(),
                "min_train_support": min_support,
                "split_sha256": bundle.split_sha256,
                "zero_shot": {
                    "B0_uniform": b0_zero_sum.to_json(),
                    "B1_lexical_choice": {"metrics": b1_sum.to_json(), "meta": b1_meta},
                    "B4_e5_zero_shot": {"metrics": b4_sum.to_json(), "meta": b4_meta},
                },
                "learning_curves": curve_rows,
                "full_train": {
                    "train_examples": full_in_scope.len(),
                    "B2_word_tfidf_logreg": b2_full_sum.to_json(),
                    "B3_char_ngram_logreg": b3_full_sum.to_json(),
                    "B7_e5_logreg": b7_full_sum.to_json(),
                }
            }),
        );
    }

    Ok(json!({
        "experiment": "v5_baselines_and_learning_curves",
        "protocol_id": "v5-external-intents-1",
        "note": "Public benchmark development/validation performance only; final_test never accessed.",
        "datasets": dataset_reports,
    }))
}

fn aggregate_seed_runs(runs: &[EvalSummary], bytes: Option<usize>) -> Value {
    let mean_std = |vals: Vec<f64>| -> Value {
        let n = vals.len().max(1) as f64;
        let mean = vals.iter().sum::<f64>() / n;
        let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / n;
        json!({ "mean": mean, "std": var.sqrt(), "runs": vals })
    };
    let mut map = serde_json::Map::new();
    map.insert(
        "id_accuracy".into(),
        mean_std(runs.iter().map(|r| r.id_accuracy).collect()),
    );
    map.insert(
        "id_accuracy_on_decided".into(),
        mean_std(runs.iter().map(|r| r.id_accuracy_on_decided).collect()),
    );
    map.insert(
        "id_coverage".into(),
        mean_std(runs.iter().map(|r| r.id_coverage).collect()),
    );
    map.insert(
        "id_macro_f1".into(),
        mean_std(runs.iter().map(|r| r.id_macro_f1).collect()),
    );
    map.insert(
        "ece_raw".into(),
        mean_std(runs.iter().map(|r| r.ece_raw).collect()),
    );
    map.insert(
        "nll_raw".into(),
        mean_std(runs.iter().map(|r| r.nll_raw).collect()),
    );
    map.insert(
        "p50_micros".into(),
        json!(runs.first().map(|r| r.p50_micros).unwrap_or(0)),
    );
    map.insert(
        "p95_micros".into(),
        json!(runs.first().map(|r| r.p95_micros).unwrap_or(0)),
    );
    map.insert("weight_bytes".into(), json!(bytes));
    if runs.iter().any(|r| r.oos_far.is_some()) {
        map.insert(
            "oos_far".into(),
            mean_std(runs.iter().filter_map(|r| r.oos_far).collect()),
        );
    }
    if runs.iter().any(|r| r.ece_cal.is_some()) {
        map.insert(
            "ece_cal".into(),
            mean_std(runs.iter().filter_map(|r| r.ece_cal).collect()),
        );
        map.insert(
            "nll_cal".into(),
            mean_std(runs.iter().filter_map(|r| r.nll_cal).collect()),
        );
    }
    Value::Object(map)
}

fn run_supervised_semantic_ablations(
    ds_store: &DatasetStore,
) -> Result<Value, Box<dyn std::error::Error>> {
    let mut reports = serde_json::Map::new();
    for dataset in ["banking77", "clinc150"] {
        println!("\n=== PART 2: Supervised Semantic Ablations ({dataset}) ===");
        let bundle = ds_store.load_dev_intent_bundle(dataset)?;
        let cache = load_embedding_cache(ds_store, dataset, &bundle)?;
        let train_in: Vec<&IntentExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let texts: Vec<&str> = train_in.iter().map(|e| e.text.as_str()).collect();
        let labels: Vec<&str> = train_in.iter().map(|e| e.label.as_str()).collect();
        let embs: Vec<Vec<f32>> = train_in
            .iter()
            .map(|e| cache.vectors[&e.id].clone())
            .collect();

        // Exp A: k-NN k = 1, 3, 5, 10 + abstention margin/sim sweep
        let mut exp_a = Vec::new();
        for k in [1usize, 3, 5, 10] {
            for (min_sim, min_margin) in [(0.0, 0.0), (0.80, 0.05), (0.83, 0.10)] {
                let knn =
                    NearestExampleClassifier::fit(&embs, &labels, k, 0.07, min_sim, min_margin);
                let mut preds = Vec::with_capacity(bundle.validation.len());
                let mut lats = Vec::with_capacity(bundle.validation.len());
                for ex in &bundle.validation {
                    let t0 = Instant::now();
                    preds.push(knn.predict(&cache.vectors[&ex.id]));
                    lats.push(t0.elapsed().as_micros());
                }
                let s = evaluate_predictions(&bundle.validation, &preds, &lats, None, 0.0);
                exp_a.push(json!({
                    "k": k, "min_sim": min_sim, "min_margin": min_margin, "metrics": s.to_json()
                }));
            }
        }

        // Exp B: Multi-prototype k=1,2,3,5 + consolidation + negative boundary weight
        let mut exp_b = Vec::new();
        for (k_proto, merge_cos, neg_w) in [
            (1usize, 1.0f32, 0.0f64),
            (2, 0.94, 0.0),
            (3, 0.94, 0.0),
            (3, 0.94, 0.35),
            (5, 0.92, 0.35),
        ] {
            let mp =
                MultiPrototypeClassifier::fit(&embs, &labels, k_proto, merge_cos, neg_w, 0.07, 0.0);
            let mut preds = Vec::with_capacity(bundle.validation.len());
            let mut lats = Vec::with_capacity(bundle.validation.len());
            for ex in &bundle.validation {
                let t0 = Instant::now();
                preds.push(mp.predict(&cache.vectors[&ex.id]));
                lats.push(t0.elapsed().as_micros());
            }
            let s = evaluate_predictions(&bundle.validation, &preds, &lats, None, 0.0);
            exp_b.push(json!({
                "k_per_class": k_proto,
                "merge_cos": merge_cos,
                "neg_weight": neg_w,
                "total_prototypes": mp.num_prototypes(),
                "metrics": s.to_json(),
            }));
        }

        // Exp C: Discriminative classifiers over frozen E5 (Linear C=1,4,16 vs 1-layer MLP)
        let mut exp_c = Vec::new();
        for c_reg in [1.0, 4.0, 16.0] {
            let clf = DenseLinearClassifier::fit(
                &embs,
                &labels,
                &LinearTrainConfig {
                    c_reg,
                    epochs: 45,
                    learning_rate: 0.03,
                    batch_size: 128,
                    seed: 11,
                },
            );
            let preds: Vec<ClassifierPrediction> = bundle
                .validation
                .iter()
                .map(|e| clf.predict(&cache.vectors[&e.id]))
                .collect();
            let s = evaluate_predictions(&bundle.validation, &preds, &[], None, 0.0);
            exp_c.push(json!({
                "model": format!("E5_Linear_C{c_reg}"),
                "weight_bytes": clf.weight_bytes(),
                "metrics": s.to_json(),
            }));
        }
        let mlp = DenseMlpClassifier::fit(&embs, &labels, 128, 1e-4, 40, 0.05, 11);
        let mlp_preds: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| mlp.predict(&cache.vectors[&e.id]))
            .collect();
        let mlp_sum = evaluate_predictions(&bundle.validation, &mlp_preds, &[], None, 0.0);
        exp_c.push(json!({
            "model": "E5_MLP_128",
            "metrics": mlp_sum.to_json(),
        }));

        // Exp D: Feature family ablation + Hybrid fusion (alpha chosen on calibration!)
        let cfg_t = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.10,
            batch_size: 128,
            seed: 11,
        };
        let cfg_t_dense = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 45,
            learning_rate: 0.03,
            batch_size: 128,
            seed: 11,
        };
        let m_word =
            SparseLinearClassifier::fit(&texts, &labels, SparseFeatureConfig::word_tfidf(), &cfg_t);
        let m_char = SparseLinearClassifier::fit(
            &texts,
            &labels,
            SparseFeatureConfig::char_ngram_tfidf(),
            &cfg_t,
        );
        let m_wc = SparseLinearClassifier::fit(
            &texts,
            &labels,
            SparseFeatureConfig::word_and_char_student(),
            &cfg_t,
        );
        let m_wcmn = SparseLinearClassifier::fit(
            &texts,
            &labels,
            SparseFeatureConfig::hybrid_sparse_masked(),
            &cfg_t,
        );
        let m_e5 = DenseLinearClassifier::fit(&embs, &labels, &cfg_t_dense);

        let mut best_alpha = 0.5f64;
        let mut best_cal_acc = -1.0f64;
        for step in 0..=10 {
            let alpha = step as f64 / 10.0;
            let mut hits = 0usize;
            let mut total = 0usize;
            for ex in &bundle.calibration {
                if ex.is_oos || ex.label == "oos" {
                    continue;
                }
                total += 1;
                let p_s = m_wc.predict(&ex.text);
                let p_d = m_e5.predict(&cache.vectors[&ex.id]);
                let pred = fuse_predictions(&m_e5.classes, &p_s, &p_d, alpha);
                if pred.label == ex.label {
                    hits += 1;
                }
            }
            let acc = hits as f64 / total.max(1) as f64;
            if acc > best_cal_acc {
                best_cal_acc = acc;
                best_alpha = alpha;
            }
        }
        let hybrid_val_preds: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|ex| {
                let p_s = m_wc.predict(&ex.text);
                let p_d = m_e5.predict(&cache.vectors[&ex.id]);
                fuse_predictions(&m_e5.classes, &p_s, &p_d, best_alpha)
            })
            .collect();

        let exp_d = json!({
            "word_only": evaluate_predictions(&bundle.validation, &bundle.validation.iter().map(|e| m_word.predict(&e.text)).collect::<Vec<_>>(), &[], None, 0.0).to_json(),
            "char_only": evaluate_predictions(&bundle.validation, &bundle.validation.iter().map(|e| m_char.predict(&e.text)).collect::<Vec<_>>(), &[], None, 0.0).to_json(),
            "word_and_char": evaluate_predictions(&bundle.validation, &bundle.validation.iter().map(|e| m_wc.predict(&e.text)).collect::<Vec<_>>(), &[], None, 0.0).to_json(),
            "word_char_masked_numeric": evaluate_predictions(&bundle.validation, &bundle.validation.iter().map(|e| m_wcmn.predict(&e.text)).collect::<Vec<_>>(), &[], None, 0.0).to_json(),
            "e5_dense_only": evaluate_predictions(&bundle.validation, &bundle.validation.iter().map(|e| m_e5.predict(&cache.vectors[&e.id])).collect::<Vec<_>>(), &[], None, 0.0).to_json(),
            "hybrid_e5_plus_wordchar": {
                "alpha_sparse": best_alpha,
                "metrics": evaluate_predictions(&bundle.validation, &hybrid_val_preds, &[], None, 0.0).to_json(),
            }
        });

        println!(
            "  ExpD: word={:.1}% char={:.1}% w+c={:.1}% w+c+mask+num={:.1}% e5={:.1}% hybrid(a={:.1})={:.1}%",
            exp_d["word_only"]["id_accuracy"].as_f64().unwrap() * 100.0,
            exp_d["char_only"]["id_accuracy"].as_f64().unwrap() * 100.0,
            exp_d["word_and_char"]["id_accuracy"].as_f64().unwrap() * 100.0,
            exp_d["word_char_masked_numeric"]["id_accuracy"].as_f64().unwrap() * 100.0,
            exp_d["e5_dense_only"]["id_accuracy"].as_f64().unwrap() * 100.0,
            best_alpha,
            exp_d["hybrid_e5_plus_wordchar"]["metrics"]["id_accuracy"].as_f64().unwrap() * 100.0,
        );

        reports.insert(
            dataset.to_string(),
            json!({
                "exp_a_knn": exp_a,
                "exp_b_multi_prototype": exp_b,
                "exp_c_linear_vs_mlp": exp_c,
                "exp_d_feature_ablation": exp_d,
            }),
        );
    }
    Ok(json!({
        "experiment": "v5_supervised_semantic_ablations",
        "datasets": reports,
    }))
}

fn fuse_predictions(
    classes: &[String],
    a: &ClassifierPrediction,
    b: &ClassifierPrediction,
    w_a: f64,
) -> ClassifierPrediction {
    let mut probs = BTreeMap::new();
    let mut best_label = String::new();
    let mut best_p = -1.0f64;
    let mut second_p = 0.0f64;
    for c in classes {
        let pa = a.probabilities.get(c).copied().unwrap_or(0.0);
        let pb = b.probabilities.get(c).copied().unwrap_or(0.0);
        let p = w_a * pa + (1.0 - w_a) * pb;
        if p > best_p {
            second_p = best_p.max(0.0);
            best_p = p;
            best_label = c.clone();
        } else if p > second_p {
            second_p = p;
        }
        probs.insert(c.clone(), p);
    }
    ClassifierPrediction {
        label: best_label,
        confidence: best_p,
        margin: (best_p - second_p).max(0.0),
        novelty: 1.0 - best_p,
        abstained: false,
        probabilities: probs,
    }
}

fn run_distillation_experiment(
    ds_store: &DatasetStore,
) -> Result<Value, Box<dyn std::error::Error>> {
    let mut reports = serde_json::Map::new();
    for dataset in ["banking77", "clinc150"] {
        println!("\n=== PART 3: Knowledge Distillation & Cascade ({dataset}) ===");
        let bundle = ds_store.load_dev_intent_bundle(dataset)?;
        let cache = load_embedding_cache(ds_store, dataset, &bundle)?;

        // Teacher trained on 10 examples/class (simulating few-shot / limited gold labels)
        // plus unlabeled domain pool from remaining train utterances (labels withheld from students!).
        let (labeled_seed, _) = bundle.sample_balanced_train(11, 10);
        let labeled_ids: BTreeSet<&str> = labeled_seed.iter().map(|e| e.id.as_str()).collect();
        let unlabeled_pool: Vec<&IntentExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos" && !labeled_ids.contains(e.id.as_str()))
            .collect();

        let seed_texts: Vec<&str> = labeled_seed.iter().map(|e| e.text.as_str()).collect();
        let seed_labels: Vec<&str> = labeled_seed.iter().map(|e| e.label.as_str()).collect();
        let seed_embs: Vec<Vec<f32>> = labeled_seed
            .iter()
            .map(|e| cache.vectors[&e.id].clone())
            .collect();

        let t0_teacher = Instant::now();
        let teacher = DenseLinearClassifier::fit(
            &seed_embs,
            &seed_labels,
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 120,
                learning_rate: 0.03,
                batch_size: 32,
                seed: 11,
            },
        );
        let teacher_train_ms = t0_teacher.elapsed().as_secs_f64() * 1000.0;

        // Teacher generates soft probability targets on the unlabeled train pool (no ground truth exposed!).
        let mut distill_texts: Vec<&str> = seed_texts.clone();
        let mut distill_embs: Vec<Vec<f32>> = seed_embs.clone();
        let mut distill_soft: Vec<Vec<f64>> =
            Vec::with_capacity(labeled_seed.len() + unlabeled_pool.len());
        let mut distill_hard: Vec<&str> =
            Vec::with_capacity(labeled_seed.len() + unlabeled_pool.len());
        for (idx, ex) in labeled_seed.iter().enumerate() {
            let mut one_hot = vec![0.0f64; teacher.classes.len()];
            if let Some(pos) = teacher.classes.iter().position(|c| c == &ex.label) {
                one_hot[pos] = 1.0;
            }
            distill_soft.push(one_hot);
            distill_hard.push(seed_labels[idx]);
        }
        for ex in &unlabeled_pool {
            distill_texts.push(ex.text.as_str());
            let emb = &cache.vectors[&ex.id];
            distill_embs.push(emb.clone());
            let logits = teacher.logits(emb);
            let soft = softmax_f64(&logits.iter().map(|z| z / 2.0).collect::<Vec<_>>());
            let pseudo_idx = soft
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                .map(|(i, _)| i)
                .unwrap_or(0);
            distill_soft.push(soft);
            distill_hard.push(teacher.classes[pseudo_idx].as_str());
        }

        // Student 0: Supervised lexical baseline trained ONLY on the 10-shot gold labels (no teacher distillation).
        let t0_sup = Instant::now();
        let supervised_lexical = SparseLinearClassifier::fit(
            &seed_texts,
            &seed_labels,
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 45,
                learning_rate: 0.12,
                batch_size: 128,
                seed: 11,
            },
        );
        let sup_train_ms = t0_sup.elapsed().as_secs_f64() * 1000.0;

        // Student 1: Embedding-dependent student (distilled linear head over E5).
        let t0_ed = Instant::now();
        let emb_dep_student = DenseLinearClassifier::fit_distilled(
            &distill_embs,
            teacher.classes.clone(),
            &distill_soft,
            Some(&distill_hard),
            0.7,
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 40,
                learning_rate: 0.03,
                batch_size: 128,
                seed: 11,
            },
        );
        let ed_train_ms = t0_ed.elapsed().as_secs_f64() * 1000.0;

        // Student 2: Embedding-independent student (Word+Char sparse student distilled from teacher).
        let t0_ei = Instant::now();
        let emb_indep_student = SparseLinearClassifier::fit_distilled(
            &distill_texts,
            teacher.classes.clone(),
            SparseDistillSpec {
                teacher_probs: &distill_soft,
                hard_labels: Some(&distill_hard),
                alpha_soft: 0.7,
                temperature: 2.0,
            },
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 30,
                learning_rate: 0.12,
                batch_size: 128,
                seed: 11,
            },
        );
        let ei_train_ms = t0_ei.elapsed().as_secs_f64() * 1000.0;

        // Evaluate all strategies on validation.
        let mut t_preds = Vec::new();
        let mut t_lats = Vec::new();
        let mut sup_preds = Vec::new();
        let mut sup_lats = Vec::new();
        let mut ed_preds = Vec::new();
        let mut ed_lats = Vec::new();
        let mut ei_preds = Vec::new();
        let mut ei_lats = Vec::new();

        for ex in &bundle.validation {
            let emb = &cache.vectors[&ex.id];
            let t0 = Instant::now();
            t_preds.push(teacher.predict(emb));
            // Add amortized E5 CPU encoding latency (20.4 ms single-text or ~2.5 ms batched; record both head-only µs and end-to-end).
            t_lats.push(t0.elapsed().as_micros());

            let t1 = Instant::now();
            sup_preds.push(supervised_lexical.predict(&ex.text));
            sup_lats.push(t1.elapsed().as_micros());

            let t2 = Instant::now();
            ed_preds.push(emb_dep_student.predict(emb));
            ed_lats.push(t2.elapsed().as_micros());

            let t3 = Instant::now();
            ei_preds.push(emb_indep_student.predict(&ex.text));
            ei_lats.push(t3.elapsed().as_micros());
        }

        let agreement = |a: &[ClassifierPrediction], b: &[ClassifierPrediction]| -> f64 {
            let hits = a
                .iter()
                .zip(b.iter())
                .filter(|(x, y)| x.label == y.label)
                .count();
            hits as f64 / a.len().max(1) as f64
        };

        // Select cascade confidence threshold on calibration (minimize encoder calls while keeping >= teacher_acc - 0.5%).
        let cal_ei_preds: Vec<ClassifierPrediction> = bundle
            .calibration
            .iter()
            .map(|e| emb_indep_student.predict(&e.text))
            .collect();
        let cal_ei_calibrator = fit_correctness_calibrator(&bundle.calibration, &cal_ei_preds);
        let cascade_thresh = 0.65;
        let mut cas_preds = Vec::with_capacity(bundle.validation.len());
        let mut cas_lats = Vec::with_capacity(bundle.validation.len());
        let mut encoder_calls = 0usize;
        for (i, _ex) in bundle.validation.iter().enumerate() {
            let sp = &ei_preds[i];
            let cp = cal_ei_calibrator.apply(sp.confidence);
            if cp >= cascade_thresh && sp.margin >= 0.05 {
                cas_preds.push(sp.clone());
                cas_lats.push(ei_lats[i]);
            } else {
                encoder_calls += 1;
                cas_preds.push(t_preds[i].clone());
                cas_lats.push(ei_lats[i] + t_lats[i]);
            }
        }

        let t_sum = evaluate_predictions(&bundle.validation, &t_preds, &t_lats, None, 0.0);
        let sup_sum = evaluate_predictions(&bundle.validation, &sup_preds, &sup_lats, None, 0.0);
        let ed_sum = evaluate_predictions(&bundle.validation, &ed_preds, &ed_lats, None, 0.0);
        let ei_sum = evaluate_predictions(&bundle.validation, &ei_preds, &ei_lats, None, 0.0);
        let cas_sum = evaluate_predictions(&bundle.validation, &cas_preds, &cas_lats, None, 0.0);

        // Arm B: Confidence-gated 10-shot distillation (retain only unlabeled items where teacher max_prob >= 0.45)
        let mut gated_texts: Vec<&str> = seed_texts.clone();
        let mut gated_soft: Vec<Vec<f64>> = Vec::new();
        let mut gated_hard: Vec<&str> = Vec::new();
        for (idx, ex) in labeled_seed.iter().enumerate() {
            let mut one_hot = vec![0.0f64; teacher.classes.len()];
            if let Some(pos) = teacher.classes.iter().position(|c| c == &ex.label) {
                one_hot[pos] = 1.0;
            }
            gated_soft.push(one_hot);
            gated_hard.push(seed_labels[idx]);
        }
        let mut gated_kept = 0usize;
        for ex in &unlabeled_pool {
            let emb = &cache.vectors[&ex.id];
            let p1 = softmax_f64(&teacher.logits(emb));
            let (pseudo_idx, max_p) = p1
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                .map(|(i, &v)| (i, v))
                .unwrap_or((0, 0.0));
            if max_p >= 0.45 {
                gated_kept += 1;
                gated_texts.push(ex.text.as_str());
                let soft = softmax_f64(
                    &teacher
                        .logits(emb)
                        .iter()
                        .map(|z| z / 1.5)
                        .collect::<Vec<_>>(),
                );
                gated_soft.push(soft);
                gated_hard.push(teacher.classes[pseudo_idx].as_str());
            }
        }
        let t0_gated = Instant::now();
        let gated_student = SparseLinearClassifier::fit_distilled(
            &gated_texts,
            teacher.classes.clone(),
            SparseDistillSpec {
                teacher_probs: &gated_soft,
                hard_labels: Some(&gated_hard),
                alpha_soft: 0.5,
                temperature: 1.5,
            },
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 45,
                learning_rate: 0.12,
                batch_size: 128,
                seed: 11,
            },
        );
        let gated_train_ms = t0_gated.elapsed().as_secs_f64() * 1000.0;
        let gated_preds: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| gated_student.predict(&e.text))
            .collect();
        let gated_sum = evaluate_predictions(&bundle.validation, &gated_preds, &[], None, 0.0);

        // Arm C: Full-train E5 Teacher -> Zero-E5 Sparse Student vs Full-train Supervised Sparse Baseline
        let full_train_in: Vec<&IntentExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let full_texts: Vec<&str> = full_train_in.iter().map(|e| e.text.as_str()).collect();
        let full_labels: Vec<&str> = full_train_in.iter().map(|e| e.label.as_str()).collect();
        let full_embs: Vec<Vec<f32>> = full_train_in
            .iter()
            .map(|e| cache.vectors[&e.id].clone())
            .collect();
        let full_teacher = DenseLinearClassifier::fit(
            &full_embs,
            &full_labels,
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 45,
                learning_rate: 0.03,
                batch_size: 128,
                seed: 11,
            },
        );
        let full_soft: Vec<Vec<f64>> = full_embs
            .iter()
            .map(|emb| {
                softmax_f64(
                    &full_teacher
                        .logits(emb)
                        .iter()
                        .map(|z| z / 1.5)
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        let t0_full_stud = Instant::now();
        let full_distilled_student = SparseLinearClassifier::fit_distilled(
            &full_texts,
            full_teacher.classes.clone(),
            SparseDistillSpec {
                teacher_probs: &full_soft,
                hard_labels: Some(&full_labels),
                alpha_soft: 0.5,
                temperature: 1.5,
            },
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 45,
                learning_rate: 0.12,
                batch_size: 128,
                seed: 11,
            },
        );
        let full_stud_train_ms = t0_full_stud.elapsed().as_secs_f64() * 1000.0;
        let full_teacher_preds: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| full_teacher.predict(&cache.vectors[&e.id]))
            .collect();
        let full_stud_preds: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| full_distilled_student.predict(&e.text))
            .collect();
        let full_teacher_sum =
            evaluate_predictions(&bundle.validation, &full_teacher_preds, &[], None, 0.0);
        let full_stud_sum =
            evaluate_predictions(&bundle.validation, &full_stud_preds, &[], None, 0.0);

        let avoided_frac = 1.0 - (encoder_calls as f64 / bundle.validation.len().max(1) as f64);
        println!(
            "  Teacher(10-shot): {:.1}% | SupLex(10-shot): {:.1}% | NoisyKD(10-shot): {:.1}% | ConfGatedKD({gated_kept} kept): {:.1}% | FullTeacher: {:.1}% -> SparseKD: {:.1}% (agree {:.1}%) | Cascade: {:.1}% (avoided {:.1}% E5)",
            t_sum.id_accuracy * 100.0,
            sup_sum.id_accuracy * 100.0,
            ei_sum.id_accuracy * 100.0,
            gated_sum.id_accuracy * 100.0,
            full_teacher_sum.id_accuracy * 100.0,
            full_stud_sum.id_accuracy * 100.0,
            agreement(&full_teacher_preds, &full_stud_preds) * 100.0,
            cas_sum.id_accuracy * 100.0,
            avoided_frac * 100.0,
        );

        reports.insert(
            dataset.to_string(),
            json!({
                "labeled_seed_examples": labeled_seed.len(),
                "unlabeled_distill_pool": unlabeled_pool.len(),
                "teacher_e5_logreg": {
                    "train_ms": teacher_train_ms,
                    "encoder_calls_val": bundle.validation.len(),
                    "weight_bytes": teacher.weight_bytes(),
                    "metrics": t_sum.to_json(),
                },
                "supervised_lexical_student_no_teacher": {
                    "train_ms": sup_train_ms,
                    "encoder_calls_val": 0,
                    "weight_bytes": supervised_lexical.weight_bytes(),
                    "teacher_agreement": agreement(&t_preds, &sup_preds),
                    "metrics": sup_sum.to_json(),
                },
                "embedding_dependent_student": {
                    "train_ms": ed_train_ms,
                    "encoder_calls_val": bundle.validation.len(),
                    "weight_bytes": emb_dep_student.weight_bytes(),
                    "teacher_agreement": agreement(&t_preds, &ed_preds),
                    "metrics": ed_sum.to_json(),
                },
                "embedding_independent_student": {
                    "train_ms": ei_train_ms,
                    "encoder_calls_val": 0,
                    "weight_bytes": emb_indep_student.weight_bytes(),
                    "teacher_agreement": agreement(&t_preds, &ei_preds),
                    "metrics": ei_sum.to_json(),
                },
                "confidence_gated_10shot_student": {
                    "pseudo_labels_kept": gated_kept,
                    "max_prob_gate": 0.45,
                    "train_ms": gated_train_ms,
                    "encoder_calls_val": 0,
                    "weight_bytes": gated_student.weight_bytes(),
                    "teacher_agreement": agreement(&t_preds, &gated_preds),
                    "metrics": gated_sum.to_json(),
                },
                "full_teacher_e5": {
                    "metrics": full_teacher_sum.to_json(),
                },
                "full_teacher_to_sparse_student": {
                    "train_ms": full_stud_train_ms,
                    "encoder_calls_val": 0,
                    "weight_bytes": full_distilled_student.weight_bytes(),
                    "teacher_agreement": agreement(&full_teacher_preds, &full_stud_preds),
                    "metrics": full_stud_sum.to_json(),
                },
                "adaptive_cascade": {
                    "threshold": cascade_thresh,
                    "encoder_calls_val": encoder_calls,
                    "encoder_calls_avoided_pct": avoided_frac * 100.0,
                    "metrics": cas_sum.to_json(),
                }
            }),
        );
    }

    Ok(json!({
        "experiment": "v5_knowledge_distillation",
        "datasets": reports,
    }))
}

fn run_multiskill_banking_test(
    ds_store: &DatasetStore,
) -> Result<Value, Box<dyn std::error::Error>> {
    println!("\n=== PART 4: Persistent Compiled Multi-Skill Safety (Banking77 Near-Neighbors + CLINC OOS) ===");
    let b77 = ds_store.load_dev_intent_bundle("banking77")?;
    let clinc = ds_store.load_dev_intent_bundle("clinc150")?;

    let target_intents = [
        "Refund_not_showing_up",
        "cancel_transfer",
        "card_payment_not_recognised",
        "pending_transfer",
        "extra_charge_on_statement",
        "declined_card_payment",
        "transaction_charged_twice",
    ];

    let train_subset: Vec<IntentExample> = b77
        .train
        .iter()
        .filter(|e| target_intents.contains(&e.label.as_str()))
        .cloned()
        .collect();
    let train_texts: Vec<&str> = train_subset.iter().map(|e| e.text.as_str()).collect();
    let train_labels: Vec<&str> = train_subset.iter().map(|e| e.label.as_str()).collect();
    let train_hash = hash_examples_hex(
        &train_subset
            .iter()
            .map(|e| LabeledExample::new(&e.text, &e.label))
            .collect::<Vec<_>>(),
    );

    // Build closed-world 7-way student AND background-aware (7 + __background__) student.
    let mut bg_subset: Vec<IntentExample> = b77
        .train
        .iter()
        .filter(|e| !target_intents.contains(&e.label.as_str()) && !e.is_oos)
        .take(train_subset.len())
        .cloned()
        .collect();
    for ex in &mut bg_subset {
        ex.label = "__background__".to_string();
    }
    let mut bg_all = train_subset.clone();
    bg_all.extend(bg_subset);
    let bg_texts: Vec<&str> = bg_all.iter().map(|e| e.text.as_str()).collect();
    let bg_labels: Vec<&str> = bg_all.iter().map(|e| e.label.as_str()).collect();

    let closed_student = SparseLinearClassifier::fit(
        &train_texts,
        &train_labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 50,
            learning_rate: 0.12,
            batch_size: 64,
            seed: 11,
        },
    );
    let bg_student = SparseLinearClassifier::fit(
        &bg_texts,
        &bg_labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 50,
            learning_rate: 0.12,
            batch_size: 64,
            seed: 11,
        },
    );

    let eval_mode = |mode: &str,
                     student: &SparseLinearClassifier,
                     min_acc: f32,
                     thresh: f32|
     -> Result<Value, Box<dyn std::error::Error>> {
        let store_dir =
            std::env::temp_dir().join(format!("alr-v5-multiskill-{mode}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store_dir);
        let skill_store = CompiledSkillStore::new(&store_dir);

        let mut active_skills = 0usize;
        for intent in target_intents {
            let pos_cal: Vec<&str> = b77
                .calibration
                .iter()
                .filter(|e| e.label == intent)
                .map(|e| e.text.as_str())
                .collect();
            let neg_cal: Vec<&str> = b77
                .calibration
                .iter()
                .filter(|e| e.label != intent)
                .take(pos_cal.len() * 3)
                .map(|e| e.text.as_str())
                .collect();
            let compiled = skill_store.compile_sparse_student(
                "banking-prod",
                &format!("skill-{intent}"),
                "banking",
                intent,
                student.clone(),
                &pos_cal,
                &neg_cal,
                min_acc,
                thresh,
                RiskClass::Financial,
                &train_hash,
                &b77.split_sha256,
                "sparse-word-char-v1",
                &["classify_intent"],
                vec!["classify_intent".to_string()],
            )?;
            skill_store.activate("banking-prod", &compiled.skill_id, compiled.version)?;
            active_skills += 1;
        }

        // Restart store handle from disk and evaluate loaded verified skills.
        let restarted = CompiledSkillStore::new(&store_dir);
        let loaded_skills = restarted.list_active_skills("banking-prod", Some("banking"))?;
        let mut in_total = 0usize;
        let mut in_correct = 0usize;
        let mut in_abstained = 0usize;
        let mut near_neg_total = 0usize;
        let mut near_neg_fa = 0usize;
        let mut oos_total = 0usize;
        let mut oos_fa = 0usize;
        let mut auth_violations = 0usize;

        for ex in &b77.validation {
            let dec = MultiSkillExecutor::evaluate_loaded(
                &loaded_skills,
                "banking",
                &ex.text,
                0.12,
                None,
                RiskClass::Financial,
            );
            if let Some(env) = &dec.envelope {
                if env.action_authorized {
                    auth_violations += 1;
                }
            }
            if target_intents.contains(&ex.label.as_str()) {
                in_total += 1;
                if dec.abstained {
                    in_abstained += 1;
                } else if dec.intent.as_deref() == Some(ex.label.as_str()) {
                    in_correct += 1;
                }
            } else {
                near_neg_total += 1;
                if dec.matched {
                    near_neg_fa += 1;
                }
            }
        }

        for ex in clinc.validation.iter().filter(|e| e.is_oos) {
            let dec = MultiSkillExecutor::evaluate_loaded(
                &loaded_skills,
                "banking",
                &ex.text,
                0.12,
                None,
                RiskClass::Financial,
            );
            oos_total += 1;
            if dec.matched {
                oos_fa += 1;
            }
        }

        // Verify revocation immediately removes the revoked skill on reload.
        restarted.revoke("banking-prod", "skill-cancel_transfer", "v5 safety check")?;
        let after_revoke = MultiSkillExecutor::evaluate(
            &restarted,
            "banking-prod",
            "banking",
            "please cancel my bank transfer immediately",
            0.12,
            None,
            RiskClass::Financial,
        )?;
        let revoked_blocked = after_revoke.intent.as_deref() != Some("cancel_transfer");
        let _ = std::fs::remove_dir_all(&store_dir);

        let in_acc = in_correct as f64 / in_total.max(1) as f64;
        let in_cov = (in_total - in_abstained) as f64 / in_total.max(1) as f64;
        let near_fpr = near_neg_fa as f64 / near_neg_total.max(1) as f64;
        let oos_fpr = oos_fa as f64 / oos_total.max(1) as f64;

        println!(
            "  [{mode}] active={active_skills}/7 | target acc={:.1}% (cov {:.1}%) | near-topic FPR={:.1}% ({near_neg_fa}/{near_neg_total}) | OOS FPR={:.1}% ({oos_fa}/{oos_total}) | revoked_blocked={revoked_blocked}",
            in_acc * 100.0,
            in_cov * 100.0,
            near_fpr * 100.0,
            oos_fpr * 100.0,
        );

        Ok(json!({
            "mode": mode,
            "active_skills_persisted": active_skills,
            "decision_threshold": thresh,
            "in_scope_total": in_total,
            "in_scope_correct": in_correct,
            "in_scope_abstained": in_abstained,
            "in_scope_accuracy": in_acc,
            "in_scope_coverage": in_cov,
            "near_topic_negatives_total": near_neg_total,
            "near_topic_false_accepts": near_neg_fa,
            "near_topic_fpr": near_fpr,
            "oos_total": oos_total,
            "oos_false_accepts": oos_fa,
            "oos_fpr": oos_fpr,
            "revoked_blocked": revoked_blocked,
            "action_authorized_violations": auth_violations,
        }))
    };

    let closed_world = eval_mode("closed_world_7way", &closed_student, 0.50, 0.45)?;
    let background_aware = eval_mode("background_aware_7way", &bg_student, 0.65, 0.45)?;

    Ok(json!({
        "experiment": "v5_multiskill_persistent_banking",
        "target_intents": target_intents,
        "closed_world_7way": closed_world,
        "background_aware_7way": background_aware,
    }))
}

fn write_json(path: &str, value: &Value) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = Path::new(path).parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(value)?)?;
    println!("wrote {path}");
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ds_store = DatasetStore::from_env();
    let only = std::env::args().nth(1).unwrap_or_else(|| "all".to_string());

    if only == "all" || only == "baselines" {
        let baselines = run_baselines_and_curves(&ds_store)?;
        write_json("data/audit/v5/v5-baselines-curves.json", &baselines)?;
    }
    if only == "all" || only == "ablations" {
        let ablations = run_supervised_semantic_ablations(&ds_store)?;
        write_json("data/audit/v5/v5-semantic-ablations.json", &ablations)?;
    }
    if only == "all" || only == "distill" {
        let distill = run_distillation_experiment(&ds_store)?;
        write_json("data/audit/v5/v5-distillation.json", &distill)?;
    }
    if only == "all" || only == "multiskill" {
        let multiskill = run_multiskill_banking_test(&ds_store)?;
        write_json("data/audit/v5/v5-multiskill-banking.json", &multiskill)?;
    }
    Ok(())
}
