//! V5 Noul Diagnosis, Task-Type Routing, Hypothesis Formulations & ASSIN 2 Evaluation (§13).
//!
//! Runs strictly against:
//! - ASSIN 2 development splits (`train`, `calibration`, `validation`; never `final_test`).
//! - Kit-JEV v2 `dev`, `calibration`, `validation`, `historical_holdout` (explicitly skipping `sealed_final`).
//!
//! Outputs `data/audit/v5/v5-noul-assin2.json`.

use alr_cli::kit_eval::compare;
use alr_cli::kit_jev::load_catalog;
use alr_models::classifiers::{DenseLinearClassifier, LinearTrainConfig};
use alr_models::cognitive::{
    brier_binary, expected_calibration_error, ordinal_errors, spearman, ConfidenceObservation,
};
use alr_models::external_datasets::{Assin2Entailment, DatasetStore};
use alr_models::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevQuestionInput, JevTypedJudgeEngine,
};
use alr_models::noul_router::{
    classify_noul_task, formulate_hypotheses, route_noul_task, NoulBinaryDomainClassifier,
    NoulHypothesisFormulation, NoulTaskType,
};
use alr_semantic::encoder::cosine;
use alr_semantic::{EntailmentBackend, EntailmentLabel, ModelStore, NliOnnxBackend};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::time::Instant;

#[derive(Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

#[derive(Default, Clone, Debug)]
struct BinaryMetrics {
    total: usize,
    decided: usize,
    correct: usize,
    aff_predicted: usize,
    aff_true: usize,
    tp: usize,
    fp: usize,
    fn_cnt: usize,
    accuracy: f64,
    accuracy_on_decided: f64,
    coverage: f64,
    affirmative_precision: f64,
    affirmative_recall: f64,
    f1: f64,
    roc_auc: f64,
    brier: f64,
    nll: f64,
    ece: f64,
    p50_micros: u128,
}

impl BinaryMetrics {
    fn to_json(&self) -> Value {
        json!({
            "total": self.total,
            "decided": self.decided,
            "correct": self.correct,
            "aff_predicted": self.aff_predicted,
            "aff_true": self.aff_true,
            "tp": self.tp,
            "fp": self.fp,
            "fn": self.fn_cnt,
            "accuracy": self.accuracy,
            "accuracy_on_decided": self.accuracy_on_decided,
            "coverage": self.coverage,
            "affirmative_precision": self.affirmative_precision,
            "affirmative_recall": self.affirmative_recall,
            "f1": self.f1,
            "roc_auc": self.roc_auc,
            "brier": self.brier,
            "nll": self.nll,
            "ece": self.ece,
            "p50_micros": self.p50_micros,
        })
    }
}

fn roc_auc(scores: &[(f64, bool)]) -> f64 {
    let n_pos = scores.iter().filter(|(_, y)| *y).count();
    let n_neg = scores.len().saturating_sub(n_pos);
    if n_pos == 0 || n_neg == 0 {
        return 0.5;
    }
    let mut sorted = scores.to_vec();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut rank_sum_pos = 0.0f64;
    let mut i = 0usize;
    while i < sorted.len() {
        let mut j = i + 1;
        while j < sorted.len() && (sorted[j].0 - sorted[i].0).abs() <= 1e-12 {
            j += 1;
        }
        let avg_rank = 0.5 * ((i + 1) as f64 + j as f64);
        let pos_in_tie = sorted[i..j].iter().filter(|(_, y)| *y).count();
        rank_sum_pos += (pos_in_tie as f64) * avg_rank;
        i = j;
    }
    let u = rank_sum_pos - (n_pos as f64) * ((n_pos as f64) + 1.0) / 2.0;
    u / (n_pos as f64 * n_neg as f64)
}

fn compute_binary_metrics(
    truths: &[bool],
    preds: &[Option<bool>],
    p_yes: &[f64],
    latencies_micros: &[u128],
) -> BinaryMetrics {
    let total = truths.len();
    let mut decided = 0usize;
    let mut correct = 0usize;
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut fn_cnt = 0usize;
    let mut aff_true = 0usize;
    let mut obs: Vec<ConfidenceObservation> = Vec::with_capacity(total);
    let mut brier_obs: Vec<(f64, bool)> = Vec::with_capacity(total);
    let mut nll_sum = 0.0f64;

    for i in 0..total {
        let y = truths[i];
        if y {
            aff_true += 1;
        }
        let py = p_yes[i].clamp(1e-6, 1.0 - 1e-6);
        brier_obs.push((py, y));
        nll_sum += if y { -py.ln() } else { -(1.0 - py).ln() };
        match preds[i] {
            Some(pred_yes) => {
                decided += 1;
                let is_ok = pred_yes == y;
                if is_ok {
                    correct += 1;
                }
                if pred_yes && y {
                    tp += 1;
                } else if pred_yes && !y {
                    fp += 1;
                } else if !pred_yes && y {
                    fn_cnt += 1;
                }
                let conf = if pred_yes { py } else { 1.0 - py };
                obs.push(ConfidenceObservation {
                    confidence: conf.clamp(0.0, 1.0),
                    correct: is_ok,
                });
            }
            None => {
                if y {
                    fn_cnt += 1;
                }
            }
        }
    }

    let aff_predicted = tp + fp;
    let aff_prec = if aff_predicted == 0 {
        0.0
    } else {
        tp as f64 / aff_predicted as f64
    };
    let aff_rec = if aff_true == 0 {
        0.0
    } else {
        tp as f64 / aff_true as f64
    };
    let f1 = if aff_prec + aff_rec > 0.0 {
        2.0 * aff_prec * aff_rec / (aff_prec + aff_rec)
    } else {
        0.0
    };
    let mut sorted_lat = latencies_micros.to_vec();
    sorted_lat.sort_unstable();
    let p50_micros = sorted_lat.get(sorted_lat.len() / 2).copied().unwrap_or(0);

    let brier_mean = if brier_obs.is_empty() {
        0.0
    } else {
        brier_obs
            .iter()
            .map(|&(p, y)| brier_binary(p, y))
            .sum::<f64>()
            / brier_obs.len() as f64
    };
    BinaryMetrics {
        total,
        decided,
        correct,
        aff_predicted,
        aff_true,
        tp,
        fp,
        fn_cnt,
        accuracy: correct as f64 / total.max(1) as f64,
        accuracy_on_decided: correct as f64 / decided.max(1) as f64,
        coverage: decided as f64 / total.max(1) as f64,
        affirmative_precision: aff_prec,
        affirmative_recall: aff_rec,
        f1,
        roc_auc: roc_auc(&brier_obs),
        brier: brier_mean,
        nll: nll_sum / total.max(1) as f64,
        ece: expected_calibration_error(&obs, 10).0,
        p50_micros,
    }
}

fn jaccard_overlap(a: &str, b: &str) -> f64 {
    let tok = |s: &str| -> BTreeSet<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.len() >= 2)
            .map(|w| w.to_ascii_lowercase())
            .collect()
    };
    let ta = tok(a);
    let tb = tok(b);
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count() as f64;
    let union = ta.union(&tb).count() as f64;
    inter / union.max(1.0)
}

fn tune_cutoff_on_calibration(scores: &[f64], truths: &[bool]) -> f64 {
    let mut best_t = 0.5f64;
    let mut best_acc = -1.0f64;
    for step in 5..95 {
        let t = step as f64 / 100.0;
        let hits = scores
            .iter()
            .zip(truths.iter())
            .filter(|(&s, &y)| (s >= t) == y)
            .count();
        let acc = hits as f64 / scores.len().max(1) as f64;
        if acc > best_acc {
            best_acc = acc;
            best_t = t;
        }
    }
    best_t
}

fn e5_pair_features(p: &[f32], h: &[f32]) -> Vec<f32> {
    let d = p.len().min(h.len());
    let mut out = Vec::with_capacity(d * 2 + 1);
    for i in 0..d {
        out.push(p[i] * h[i]);
    }
    for i in 0..d {
        out.push((p[i] - h[i]).abs());
    }
    out.push(cosine(p, h));
    out
}

fn pearson(x: &[f64], y: &[f64]) -> f64 {
    if x.len() != y.len() || x.is_empty() {
        return 0.0;
    }
    let n = x.len() as f64;
    let mx = x.iter().sum::<f64>() / n;
    let my = y.iter().sum::<f64>() / n;
    let mut num = 0.0;
    let mut vx = 0.0;
    let mut vy = 0.0;
    for i in 0..x.len() {
        let dx = x[i] - mx;
        let dy = y[i] - my;
        num += dx * dy;
        vx += dx * dx;
        vy += dy * dy;
    }
    let denom = (vx * vy).sqrt();
    if denom <= 1e-12 {
        0.0
    } else {
        num / denom
    }
}

fn eval_assin2(
    ds_store: &DatasetStore,
    model_store: &ModelStore,
) -> Result<Value, Box<dyn std::error::Error>> {
    println!("\n=== PART A: ASSIN 2 Brazilian Portuguese (Train / Cal / Val ONLY) ===");
    let bundle = ds_store.load_dev_assin2_bundle()?;
    let cache_raw = std::fs::read_to_string(
        ds_store
            .dev_export_dir("assin2")
            .join("e5_small_dev_cache.json"),
    )?;
    let cache: EmbeddingCache = serde_json::from_str(&cache_raw)?;
    if cache.split_sha256 != bundle.split_sha256 {
        return Err("ASSIN 2 embedding cache digest mismatch".into());
    }

    let val_truth: Vec<bool> = bundle
        .validation
        .iter()
        .map(|p| p.entailment == Assin2Entailment::Entailment)
        .collect();
    let cal_truth: Vec<bool> = bundle
        .calibration
        .iter()
        .map(|p| p.entailment == Assin2Entailment::Entailment)
        .collect();

    // 1. Lexical Jaccard overlap baseline (threshold tuned on calibration).
    let cal_lex: Vec<f64> = bundle
        .calibration
        .iter()
        .map(|p| jaccard_overlap(&p.premise, &p.hypothesis))
        .collect();
    let lex_t = tune_cutoff_on_calibration(&cal_lex, &cal_truth);
    let mut val_lex_probs = Vec::with_capacity(bundle.validation.len());
    let mut val_lex_preds = Vec::with_capacity(bundle.validation.len());
    let mut val_lex_lats = Vec::with_capacity(bundle.validation.len());
    for p in &bundle.validation {
        let t0 = Instant::now();
        let sc = jaccard_overlap(&p.premise, &p.hypothesis);
        val_lex_lats.push(t0.elapsed().as_micros());
        val_lex_probs.push(((sc - lex_t) * 4.0).clamp(-6.0, 6.0));
        val_lex_preds.push(Some(sc >= lex_t));
    }
    let val_lex_probs: Vec<f64> = val_lex_probs
        .into_iter()
        .map(|z| 1.0 / (1.0 + (-z).exp()))
        .collect();
    let lex_metrics =
        compute_binary_metrics(&val_truth, &val_lex_preds, &val_lex_probs, &val_lex_lats);
    println!(
        "  ASSIN2 Lexical Overlap: acc={:.1}% aff_prec={:.1}% auc={:.3} p50={}µs",
        lex_metrics.accuracy * 100.0,
        lex_metrics.affirmative_precision * 100.0,
        lex_metrics.roc_auc,
        lex_metrics.p50_micros
    );

    // 2. Zero-shot E5 cosine thresholded on calibration.
    let cal_cos: Vec<f64> = bundle
        .calibration
        .iter()
        .map(|p| {
            let ep = &cache.vectors[&format!("{}:p", p.id)];
            let eh = &cache.vectors[&format!("{}:h", p.id)];
            ((cosine(ep, eh) as f64) + 1.0) * 0.5
        })
        .collect();
    let cos_t = tune_cutoff_on_calibration(&cal_cos, &cal_truth);
    let val_cos_scores: Vec<f64> = bundle
        .validation
        .iter()
        .map(|p| {
            let ep = &cache.vectors[&format!("{}:p", p.id)];
            let eh = &cache.vectors[&format!("{}:h", p.id)];
            ((cosine(ep, eh) as f64) + 1.0) * 0.5
        })
        .collect();
    let val_cos_preds: Vec<Option<bool>> =
        val_cos_scores.iter().map(|&s| Some(s >= cos_t)).collect();
    let val_cos_probs: Vec<f64> = val_cos_scores
        .iter()
        .map(|&s| 1.0 / (1.0 + (-(s - cos_t) * 12.0).exp()))
        .collect();
    let cos_metrics = compute_binary_metrics(&val_truth, &val_cos_preds, &val_cos_probs, &[]);
    println!(
        "  ASSIN2 E5 Cosine ZS:    acc={:.1}% aff_prec={:.1}% auc={:.3}",
        cos_metrics.accuracy * 100.0,
        cos_metrics.affirmative_precision * 100.0,
        cos_metrics.roc_auc,
    );

    // 3. Learned Sparse Binary Domain Classifier (trained strictly on ASSIN2 dev train 5,498 pairs).
    let train_pairs: Vec<(&str, &str, Option<&str>, bool)> = bundle
        .train
        .iter()
        .map(|p| {
            (
                p.premise.as_str(),
                p.hypothesis.as_str(),
                None,
                p.entailment == Assin2Entailment::Entailment,
            )
        })
        .collect();
    let t_sparse = Instant::now();
    let sparse_clf = NoulBinaryDomainClassifier::fit(&train_pairs, 0.5, 11);
    let sparse_train_ms = t_sparse.elapsed().as_secs_f64() * 1000.0;
    let cal_sp_probs: Vec<f64> = bundle
        .calibration
        .iter()
        .map(|p| sparse_clf.predict_proba(&p.premise, &p.hypothesis, None).0)
        .collect();
    let sp_t = tune_cutoff_on_calibration(&cal_sp_probs, &cal_truth);
    let mut sp_probs = Vec::with_capacity(bundle.validation.len());
    let mut sp_preds = Vec::with_capacity(bundle.validation.len());
    let mut sp_lats = Vec::with_capacity(bundle.validation.len());
    for p in &bundle.validation {
        let t0 = Instant::now();
        let py = sparse_clf.predict_proba(&p.premise, &p.hypothesis, None).0;
        sp_lats.push(t0.elapsed().as_micros());
        sp_probs.push(py);
        sp_preds.push(Some(py >= sp_t));
    }
    let sparse_metrics = compute_binary_metrics(&val_truth, &sp_preds, &sp_probs, &sp_lats);
    println!(
        "  ASSIN2 Sparse Binary:   acc={:.1}% aff_prec={:.1}% auc={:.3} (train {sparse_train_ms:.0}ms, p50={}µs)",
        sparse_metrics.accuracy * 100.0,
        sparse_metrics.affirmative_precision * 100.0,
        sparse_metrics.roc_auc,
        sparse_metrics.p50_micros
    );

    // 4. Learned E5-Pair Logistic Regression (769d: [ep*eh, |ep-eh|, cos]).
    let train_e5_feats: Vec<Vec<f32>> = bundle
        .train
        .iter()
        .map(|p| {
            e5_pair_features(
                &cache.vectors[&format!("{}:p", p.id)],
                &cache.vectors[&format!("{}:h", p.id)],
            )
        })
        .collect();
    let train_e5_labels: Vec<&str> = bundle
        .train
        .iter()
        .map(|p| {
            if p.entailment == Assin2Entailment::Entailment {
                "YES"
            } else {
                "NO"
            }
        })
        .collect();
    let t_e5 = Instant::now();
    let e5_pair_clf = DenseLinearClassifier::fit(
        &train_e5_feats,
        &train_e5_labels,
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.04,
            batch_size: 128,
            seed: 11,
        },
    );
    let e5_pair_train_ms = t_e5.elapsed().as_secs_f64() * 1000.0;
    let cal_e5_probs: Vec<f64> = bundle
        .calibration
        .iter()
        .map(|p| {
            let feat = e5_pair_features(
                &cache.vectors[&format!("{}:p", p.id)],
                &cache.vectors[&format!("{}:h", p.id)],
            );
            e5_pair_clf
                .predict(&feat)
                .probabilities
                .get("YES")
                .copied()
                .unwrap_or(0.0)
        })
        .collect();
    let e5_t = tune_cutoff_on_calibration(&cal_e5_probs, &cal_truth);
    let val_e5_probs: Vec<f64> = bundle
        .validation
        .iter()
        .map(|p| {
            let feat = e5_pair_features(
                &cache.vectors[&format!("{}:p", p.id)],
                &cache.vectors[&format!("{}:h", p.id)],
            );
            e5_pair_clf
                .predict(&feat)
                .probabilities
                .get("YES")
                .copied()
                .unwrap_or(0.0)
        })
        .collect();
    let val_e5_preds: Vec<Option<bool>> = val_e5_probs.iter().map(|&p| Some(p >= e5_t)).collect();
    let e5_pair_metrics = compute_binary_metrics(&val_truth, &val_e5_preds, &val_e5_probs, &[]);
    println!(
        "  ASSIN2 E5-Pair LogReg:  acc={:.1}% aff_prec={:.1}% auc={:.3} (train {e5_pair_train_ms:.0}ms)",
        e5_pair_metrics.accuracy * 100.0,
        e5_pair_metrics.affirmative_precision * 100.0,
        e5_pair_metrics.roc_auc
    );

    // 5. Real ONNX NLI backends on ASSIN 2 validation (500 pairs) + hypothesis comparison.
    let mut nli_reports = serde_json::Map::new();
    for slug in ["minilmv2-l6-mnli", "mdeberta-mnli"] {
        if let Ok(nli) = NliOnnxBackend::load(model_store, slug, 4) {
            let cal_pairs: Vec<(String, String)> = bundle
                .calibration
                .iter()
                .take(250)
                .map(|p| (p.premise.clone(), p.hypothesis.clone()))
                .collect();
            let val_pairs: Vec<(String, String)> = bundle
                .validation
                .iter()
                .map(|p| (p.premise.clone(), p.hypothesis.clone()))
                .collect();
            let cal_out = nli.infer_batch(&cal_pairs)?;
            let cal_scores: Vec<f64> = cal_out
                .iter()
                .map(|r| {
                    let pe = r.probability(EntailmentLabel::Entailment);
                    let pc = r.probability(EntailmentLabel::Contradiction);
                    (pe / (pe + pc + 1e-6)).clamp(0.0, 1.0)
                })
                .collect();
            let cal_sub_truth: Vec<bool> =
                cal_truth.iter().take(cal_pairs.len()).copied().collect();
            let nli_t = tune_cutoff_on_calibration(&cal_scores, &cal_sub_truth);

            let t0 = Instant::now();
            let val_out = nli.infer_batch(&val_pairs)?;
            let batch_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let per_pair_us = ((batch_ms * 1000.0) / val_pairs.len().max(1) as f64) as u128;

            let val_ent_only: Vec<f64> = val_out
                .iter()
                .map(|r| r.probability(EntailmentLabel::Entailment))
                .collect();
            let val_ratio: Vec<f64> = val_out
                .iter()
                .map(|r| {
                    let pe = r.probability(EntailmentLabel::Entailment);
                    let pc = r.probability(EntailmentLabel::Contradiction);
                    (pe / (pe + pc + 1e-6)).clamp(0.0, 1.0)
                })
                .collect();
            let preds_default: Vec<Option<bool>> =
                val_ent_only.iter().map(|&p| Some(p >= 0.5)).collect();
            let preds_tuned: Vec<Option<bool>> =
                val_ratio.iter().map(|&p| Some(p >= nli_t)).collect();
            let lat_vec = vec![per_pair_us; val_pairs.len()];
            let m_def = compute_binary_metrics(&val_truth, &preds_default, &val_ent_only, &lat_vec);
            let m_tuned = compute_binary_metrics(&val_truth, &preds_tuned, &val_ratio, &lat_vec);
            println!(
                "  ASSIN2 NLI ({slug}): raw_0.5 acc={:.1}% auc={:.3} | cal_ratio acc={:.1}% aff_prec={:.1}% auc={:.3} ({:.1}ms/pair)",
                m_def.accuracy * 100.0,
                m_def.roc_auc,
                m_tuned.accuracy * 100.0,
                m_tuned.affirmative_precision * 100.0,
                m_tuned.roc_auc,
                batch_ms / val_pairs.len().max(1) as f64
            );
            nli_reports.insert(
                slug.to_string(),
                json!({
                    "note": "ASSIN 2 only provides Entailment and None; no contradiction labels synthesized.",
                    "batch_ms": batch_ms,
                    "calibrated_ratio_threshold": nli_t,
                    "entailment_0_5": m_def.to_json(),
                    "entailment_vs_contradiction_calibrated": m_tuned.to_json(),
                }),
            );
        }
    }

    // 6. ASSIN 2 Semantic Similarity (1.0 .. 5.0) regression on validation.
    let sim_true: Vec<f64> = bundle.validation.iter().map(|p| p.similarity).collect();
    // Fit simple 1D linear scaling sim = a * cos(p,h) + b on train.
    let (mut sx, mut sy, mut sxx, mut sxy) = (0.0, 0.0, 0.0, 0.0);
    for p in &bundle.train {
        let c = cosine(
            &cache.vectors[&format!("{}:p", p.id)],
            &cache.vectors[&format!("{}:h", p.id)],
        ) as f64;
        sx += c;
        sy += p.similarity;
        sxx += c * c;
        sxy += c * p.similarity;
    }
    let nf = bundle.train.len().max(1) as f64;
    let slope = (nf * sxy - sx * sy) / (nf * sxx - sx * sx).max(1e-9);
    let intercept = (sy - slope * sx) / nf;
    let sim_pred_cos: Vec<f64> = bundle
        .validation
        .iter()
        .map(|p| {
            let c = cosine(
                &cache.vectors[&format!("{}:p", p.id)],
                &cache.vectors[&format!("{}:h", p.id)],
            ) as f64;
            (slope * c + intercept).clamp(1.0, 5.0)
        })
        .collect();
    let (cos_mae, cos_rmse, _) =
        ordinal_errors(sim_pred_cos.iter().zip(sim_true.iter()).map(|(a, b)| a - b));
    let cos_pearson = pearson(&sim_pred_cos, &sim_true);
    let cos_spearman = spearman(&sim_pred_cos, &sim_true).unwrap_or(0.0);

    // Trained linear regression over E5 pair features via MSE gradient descent on ASSIN2 train.
    let dim = train_e5_feats.first().map(|v| v.len()).unwrap_or(0);
    let mut reg_w = vec![0.0f64; dim];
    let mut reg_b = 3.0f64;
    let lr = 0.02;
    let l2 = 1e-4;
    for _epoch in 0..25 {
        for (idx, feat) in train_e5_feats.iter().enumerate() {
            let mut pred = reg_b;
            for j in 0..dim {
                pred += reg_w[j] * feat[j] as f64;
            }
            let err = pred - bundle.train[idx].similarity;
            reg_b -= lr * err;
            for j in 0..dim {
                reg_w[j] = reg_w[j] * (1.0 - lr * l2) - lr * err * feat[j] as f64;
            }
        }
    }
    let sim_pred_pair: Vec<f64> = bundle
        .validation
        .iter()
        .map(|p| {
            let feat = e5_pair_features(
                &cache.vectors[&format!("{}:p", p.id)],
                &cache.vectors[&format!("{}:h", p.id)],
            );
            let mut pred = reg_b;
            for j in 0..dim {
                pred += reg_w[j] * feat[j] as f64;
            }
            pred.clamp(1.0, 5.0)
        })
        .collect();
    let (pair_mae, pair_rmse, _) = ordinal_errors(
        sim_pred_pair
            .iter()
            .zip(sim_true.iter())
            .map(|(a, b)| a - b),
    );
    let pair_pearson = pearson(&sim_pred_pair, &sim_true);
    let pair_spearman = spearman(&sim_pred_pair, &sim_true).unwrap_or(0.0);
    println!(
        "  ASSIN2 Similarity (1..5): E5 Cosine r={cos_pearson:.3} rho={cos_spearman:.3} MAE={cos_mae:.3} | Trained E5-Pair r={pair_pearson:.3} rho={pair_spearman:.3} MAE={pair_mae:.3}"
    );

    Ok(json!({
        "train_count": bundle.train.len(),
        "calibration_count": bundle.calibration.len(),
        "validation_count": bundle.validation.len(),
        "entailment_binary_only_note": "Original ASSIN 2 labels (Entailment vs None) preserved without synthesizing contradictions.",
        "lexical_overlap": lex_metrics.to_json(),
        "e5_cosine_zero_shot": cos_metrics.to_json(),
        "trained_sparse_binary": sparse_metrics.to_json(),
        "trained_e5_pair_logreg": e5_pair_metrics.to_json(),
        "nli_models": nli_reports,
        "similarity_1_to_5": {
            "e5_cosine_rescaled": {
                "pearson": cos_pearson,
                "spearman": cos_spearman,
                "mae": cos_mae,
                "rmse": cos_rmse,
            },
            "trained_e5_pair_regression": {
                "pearson": pair_pearson,
                "spearman": pair_spearman,
                "mae": pair_mae,
                "rmse": pair_rmse,
            }
        }
    }))
}

#[derive(Clone)]
struct NoulCaseRecord {
    app_id: String,
    partition: String,
    state_text: String,
    request: JevDecisionRequest,
    question_id: String,
    question: JevQuestionInput,
    truth: bool,
    task_type: NoulTaskType,
}

fn load_kit_noul_records() -> Result<(Vec<NoulCaseRecord>, Vec<String>), Box<dyn std::error::Error>>
{
    let catalog = load_catalog().map_err(|e| e.to_string())?;
    let split_raw = std::fs::read_to_string("data/splits/kit-jev-v2.json")?;
    let split_json: Value = serde_json::from_str(&split_raw)?;
    let mut app_to_part: HashMap<String, String> = HashMap::new();
    let mut skipped_partitions = Vec::new();
    if let Some(parts) = split_json["parts"].as_object() {
        for (part_name, part_val) in parts {
            // Structural exclusion: sealed_final is spent and must NEVER be loaded by development runners.
            if part_name == "sealed_final" {
                skipped_partitions.push(part_name.clone());
                continue;
            }
            if let Some(apps) = part_val["apps"].as_array() {
                for app in apps {
                    if let Some(id) = app.as_str() {
                        app_to_part.insert(id.to_string(), part_name.clone());
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    for app in &catalog.apps {
        let Some(part) = app_to_part.get(&app.id) else {
            continue;
        };
        if part == "sealed_final" {
            continue;
        }
        for case in &app.casos {
            let state_text = serde_json::to_string(&case.request.state).unwrap_or_default();
            for (qid, q) in &case.request.questions {
                if q.r#type != "noul" {
                    continue;
                }
                let Some(exp_val) = case.esperado.get(qid) else {
                    continue;
                };
                let Some(truth) = exp_val.as_bool() else {
                    continue;
                };
                let prop = q.proposition.as_deref().or(q.instructions.as_deref());
                let crit_str = q.criteria.as_ref().map(|v| v.to_string());
                let task_type = classify_noul_task(prop, crit_str.as_deref(), &state_text);
                out.push(NoulCaseRecord {
                    app_id: app.id.clone(),
                    partition: part.clone(),
                    state_text: state_text.clone(),
                    request: case.request.clone(),
                    question_id: qid.clone(),
                    question: q.clone(),
                    truth,
                    task_type,
                });
            }
        }
    }
    Ok((out, skipped_partitions))
}

fn eval_kit_noul(model_store: &ModelStore) -> Result<Value, Box<dyn std::error::Error>> {
    println!(
        "\n=== PART B: Kit-JEV Noul Task Routing, Formulations & Binary Domain Classifier ==="
    );
    let (records, skipped_parts) = load_kit_noul_records()?;
    let engine = JevTypedJudgeEngine::new();

    // Verify we preserve proposition/criteria AND measure V4's dropped-fields discrepancy explicitly.
    let mut full_truth = Vec::new();
    let mut full_preds = Vec::new();
    let mut full_py = Vec::new();
    let mut full_lats = Vec::new();
    let mut dropped_preds = Vec::new();
    let mut task_counts: BTreeMap<String, usize> = BTreeMap::new();

    for rec in &records {
        *task_counts
            .entry(rec.task_type.as_str().to_string())
            .or_insert(0) += 1;

        let mut single_q = HashMap::new();
        single_q.insert(rec.question_id.clone(), rec.question.clone());
        let req_full = JevDecisionRequest {
            model: rec.request.model.clone(),
            state: rec.request.state.clone(),
            questions: single_q,
        };
        let t0 = Instant::now();
        let resp_full = engine.evaluate(&req_full)?;
        full_lats.push(t0.elapsed().as_micros());
        let (p_full, py) = match resp_full.answers.get(&rec.question_id) {
            Some(JevAnswerOutput::Noul { noul }) => {
                let outcome = compare(
                    &JevAnswerOutput::Noul { noul: *noul },
                    &json!(rec.truth),
                    "noul",
                );
                let opt_b = match outcome {
                    alr_cli::kit_eval::Outcome::Abstain => None,
                    _ => Some(*noul > 0.5),
                };
                (opt_b, *noul as f64)
            }
            _ => (None, 0.5),
        };
        full_truth.push(rec.truth);
        full_preds.push(p_full);
        full_py.push(py);

        // V4 reproduction: proposition=None, criteria=None (explains 324/416 vs 317/416 delta).
        let mut dropped_q = rec.question.clone();
        dropped_q.proposition = None;
        dropped_q.criteria = None;
        let mut sq_drop = HashMap::new();
        sq_drop.insert(rec.question_id.clone(), dropped_q);
        let req_drop = JevDecisionRequest {
            model: rec.request.model.clone(),
            state: rec.request.state.clone(),
            questions: sq_drop,
        };
        let resp_drop = engine.evaluate(&req_drop)?;
        let p_drop = match resp_drop.answers.get(&rec.question_id) {
            Some(JevAnswerOutput::Noul { noul }) => {
                if (*noul - 0.5).abs() <= 1e-6 {
                    None
                } else {
                    Some(*noul > 0.5)
                }
            }
            _ => None,
        };
        dropped_preds.push(p_drop);
    }

    let full_m = compute_binary_metrics(&full_truth, &full_preds, &full_py, &full_lats);
    let drop_m = compute_binary_metrics(&full_truth, &dropped_preds, &full_py, &[]);
    println!(
        "  Kit-JEV N (excl sealed_final={skipped_parts:?}): {} checks | Full Lex acc={:.1}% (cov {:.1}%, {}/{}) aff_prec={:.1}% auc={:.3} | V4-dropped cov={:.1}% ({}/{})",
        records.len(),
        full_m.accuracy * 100.0,
        full_m.coverage * 100.0,
        full_m.decided,
        full_m.total,
        full_m.affirmative_precision * 100.0,
        full_m.roc_auc,
        drop_m.coverage * 100.0,
        drop_m.decided,
        drop_m.total
    );

    // Train NoulBinaryDomainClassifier strictly on dev + calibration, evaluate on validation + holdout.
    let train_recs: Vec<&NoulCaseRecord> = records
        .iter()
        .filter(|r| r.partition == "dev" || r.partition == "calibration")
        .collect();
    let eval_recs: Vec<&NoulCaseRecord> = records
        .iter()
        .filter(|r| r.partition == "validation" || r.partition == "historical_holdout")
        .collect();

    let train_pairs: Vec<(String, String, Option<String>, bool)> = train_recs
        .iter()
        .map(|r| {
            let prop = r
                .question
                .proposition
                .clone()
                .or_else(|| r.question.instructions.clone())
                .unwrap_or_default();
            let crit = r.question.criteria.as_ref().map(|v| v.to_string());
            (r.state_text.clone(), prop, crit, r.truth)
        })
        .collect();
    let pair_refs: Vec<(&str, &str, Option<&str>, bool)> = train_pairs
        .iter()
        .map(|(s, p, c, y)| (s.as_str(), p.as_str(), c.as_deref(), *y))
        .collect();
    let binary_clf = NoulBinaryDomainClassifier::fit(&pair_refs, 0.5, 11);

    let eval_truth: Vec<bool> = eval_recs.iter().map(|r| r.truth).collect();
    let mut bin_preds = Vec::new();
    let mut bin_py = Vec::new();
    let mut lex_eval_preds = Vec::new();
    let mut lex_eval_py = Vec::new();
    let mut hybrid_preds = Vec::new();
    let mut hybrid_py = Vec::new();

    for (idx, rec) in eval_recs.iter().enumerate() {
        let orig_idx = records
            .iter()
            .position(|r| {
                r.app_id == rec.app_id
                    && r.question_id == rec.question_id
                    && r.state_text == rec.state_text
            })
            .unwrap_or(idx);
        let lp = full_preds[orig_idx];
        let lpy = full_py[orig_idx];
        lex_eval_preds.push(lp);
        lex_eval_py.push(lpy);

        let prop = rec
            .question
            .proposition
            .as_deref()
            .or(rec.question.instructions.as_deref())
            .unwrap_or_default();
        let crit = rec.question.criteria.as_ref().map(|v| v.to_string());
        let (bpred, bpy) =
            binary_clf.predict_with_abstain(&rec.state_text, prop, crit.as_deref(), 0.08);
        bin_preds.push(bpred);
        bin_py.push(bpy);

        // Task-routed hybrid: trust deterministic/lexical when not abstaining on Numeric/Temporal/Auth/Attr;
        // consult trained binary classifier + abstain band for Policy / TextualEntailment or lexical abstentions.
        let route = route_noul_task(Some(prop), crit.as_deref(), &rec.state_text, true);
        let (hp, hpy) = match route.task_type {
            NoulTaskType::NumericPredicate
            | NoulTaskType::TemporalCondition
            | NoulTaskType::AuthorizationRisk
            | NoulTaskType::AttributePresence => {
                if lp.is_some() {
                    (lp, lpy)
                } else {
                    (bpred, bpy)
                }
            }
            NoulTaskType::GeneralPolicy
            | NoulTaskType::DomainBinaryIntent
            | NoulTaskType::TextualEntailment => {
                if let Some(lex_b) = lp {
                    if (lpy - 0.5).abs() >= 0.25 {
                        (Some(lex_b), lpy)
                    } else {
                        (bpred, 0.5 * lpy + 0.5 * bpy)
                    }
                } else {
                    (bpred, bpy)
                }
            }
        };
        hybrid_preds.push(hp);
        hybrid_py.push(hpy);
    }

    let eval_lex_m = compute_binary_metrics(&eval_truth, &lex_eval_preds, &lex_eval_py, &[]);
    let eval_bin_m = compute_binary_metrics(&eval_truth, &bin_preds, &bin_py, &[]);
    let eval_hyb_m = compute_binary_metrics(&eval_truth, &hybrid_preds, &hybrid_py, &[]);
    println!(
        "  Kit Val+Holdout ({} checks): Lexical acc={:.1}% aff_prec={:.1}% cov={:.1}% auc={:.3} | TrainedBinary acc={:.1}% aff_prec={:.1}% auc={:.3} | TaskRoutedHybrid acc={:.1}% aff_prec={:.1}% auc={:.3}",
        eval_recs.len(),
        eval_lex_m.accuracy * 100.0,
        eval_lex_m.affirmative_precision * 100.0,
        eval_lex_m.coverage * 100.0,
        eval_lex_m.roc_auc,
        eval_bin_m.accuracy * 100.0,
        eval_bin_m.affirmative_precision * 100.0,
        eval_bin_m.roc_auc,
        eval_hyb_m.accuracy * 100.0,
        eval_hyb_m.affirmative_precision * 100.0,
        eval_hyb_m.roc_auc,
    );

    // Hypothesis formulation comparison on all non-sealed Kit-JEV Noul checks using MiniLMv2 NLI.
    let mut nli_formulations = serde_json::Map::new();
    if let Ok(nli) = NliOnnxBackend::load(model_store, "minilmv2-l6-mnli", 4) {
        let forms = [
            ("raw_proposition", NoulHypothesisFormulation::RawProposition),
            (
                "declarative",
                NoulHypothesisFormulation::DeclarativeStatement,
            ),
            (
                "subject_predicate_object",
                NoulHypothesisFormulation::SubjectPredicateObject,
            ),
            (
                "positive_negative_pair",
                NoulHypothesisFormulation::PositiveNegativePair,
            ),
            ("multi_clause", NoulHypothesisFormulation::MultiClause),
        ];
        for (fname, fkind) in forms {
            let mut pos_pairs = Vec::with_capacity(records.len());
            let mut clause_map: Vec<(usize, usize)> = Vec::with_capacity(records.len());
            let mut neg_pairs: Vec<(String, String)> = Vec::new();
            let mut neg_map: Vec<Option<usize>> = Vec::with_capacity(records.len());
            for rec in &records {
                let prop = rec
                    .question
                    .proposition
                    .as_deref()
                    .or(rec.question.instructions.as_deref())
                    .unwrap_or_default();
                let crit = rec.question.criteria.as_ref().map(|v| v.to_string());
                let form = formulate_hypotheses(prop, crit.as_deref(), fkind);
                let start = pos_pairs.len();
                for c in &form.positive_clauses {
                    pos_pairs.push((rec.state_text.clone(), c.clone()));
                }
                let end = pos_pairs.len();
                clause_map.push((start, end));
                if let Some(nh) = form.negative_hypothesis {
                    neg_map.push(Some(neg_pairs.len()));
                    neg_pairs.push((rec.state_text.clone(), nh));
                } else {
                    neg_map.push(None);
                }
            }
            let pos_res = nli.infer_batch(&pos_pairs)?;
            let neg_res = if neg_pairs.is_empty() {
                Vec::new()
            } else {
                nli.infer_batch(&neg_pairs)?
            };
            let mut scores = Vec::with_capacity(records.len());
            let mut preds = Vec::with_capacity(records.len());
            for i in 0..records.len() {
                let (st, en) = clause_map[i];
                let min_ent = pos_res[st..en]
                    .iter()
                    .map(|r| {
                        let pe = r.probability(EntailmentLabel::Entailment);
                        let pc = r.probability(EntailmentLabel::Contradiction);
                        pe / (pe + pc + 1e-6)
                    })
                    .fold(1.0f64, f64::min);
                let sc = if let Some(ni) = neg_map[i] {
                    let pe_neg = neg_res[ni].probability(EntailmentLabel::Entailment);
                    (0.5 + 0.5 * (min_ent - pe_neg)).clamp(0.0, 1.0)
                } else {
                    min_ent
                };
                scores.push(sc);
                preds.push(if (sc - 0.5).abs() < 0.05 {
                    None
                } else {
                    Some(sc >= 0.5)
                });
            }
            let m = compute_binary_metrics(&full_truth, &preds, &scores, &[]);
            println!(
                "  NLI Formulation [{fname:<24}]: acc={:.1}% aff_prec={:.1}% cov={:.1}% auc={:.3}",
                m.accuracy * 100.0,
                m.affirmative_precision * 100.0,
                m.coverage * 100.0,
                m.roc_auc
            );
            nli_formulations.insert(fname.to_string(), m.to_json());
        }
    }

    // Per-task-type breakdown on full lexical vs NLI (if available) + task counts.
    let mut by_task = serde_json::Map::new();
    for task_name in task_counts.keys() {
        let idxs: Vec<usize> = records
            .iter()
            .enumerate()
            .filter(|(_, r)| r.task_type.as_str() == task_name)
            .map(|(i, _)| i)
            .collect();
        let sub_t: Vec<bool> = idxs.iter().map(|&i| full_truth[i]).collect();
        let sub_p: Vec<Option<bool>> = idxs.iter().map(|&i| full_preds[i]).collect();
        let sub_py: Vec<f64> = idxs.iter().map(|&i| full_py[i]).collect();
        by_task.insert(
            task_name.clone(),
            compute_binary_metrics(&sub_t, &sub_p, &sub_py, &[]).to_json(),
        );
    }

    Ok(json!({
        "total_checks_excluding_sealed": records.len(),
        "skipped_partitions": skipped_parts,
        "task_counts": task_counts,
        "all_checks_lexical_full": full_m.to_json(),
        "all_checks_v4_dropped_fields_repro": drop_m.to_json(),
        "by_task_type_lexical": by_task,
        "dev_train_count": train_recs.len(),
        "val_plus_holdout_count": eval_recs.len(),
        "val_plus_holdout": {
            "lexical": eval_lex_m.to_json(),
            "trained_binary_domain": eval_bin_m.to_json(),
            "task_routed_hybrid": eval_hyb_m.to_json(),
        },
        "nli_hypothesis_formulations_minilmv2": nli_formulations,
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ds_store = DatasetStore::from_env();
    let model_store = ModelStore::from_env();

    let assin2 = eval_assin2(&ds_store, &model_store)?;
    let kit_noul = eval_kit_noul(&model_store)?;

    let report = json!({
        "experiment": "v5_noul_routing_and_assin2",
        "assin2": assin2,
        "kit_jev_noul": kit_noul,
    });
    let out_path = Path::new("data/audit/v5/v5-noul-assin2.json");
    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(out_path, serde_json::to_string_pretty(&report)?)?;
    println!("wrote {}", out_path.display());
    Ok(())
}
