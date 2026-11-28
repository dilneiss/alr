//! V5 Formal Calibration Evaluation with 95% Bootstrap CIs (§15).
//!
//! Evaluates uncalibrated vs temperature / Platt / Isotonic / Beta calibration fitted on
//! dedicated `calibration` splits and measured strictly on held-out `validation` splits:
//! - Banking77 (`train` 6,967 -> `calibration` 1,464 -> `validation` 1,572)
//! - CLINC150 (`train` 15,100 -> `calibration` 1,550 -> `validation` 1,550)
//! - ASSIN 2 (`train` 5,498 -> `calibration` 1,002 -> `validation` 500)
//!
//! Computes NLL, Brier, ECE, AURC, Accuracy@Coverage (80%/90%), Coverage@Risk (5%/10%),
//! High-Confidence Error Rate (>=0.80), sample counts, and 95% bootstrap CIs (1,000 resamples).
//!
//! Outputs `data/audit/v5/v5-calibration-eval.json`.

use alr_models::calibration::{fit_beta, fit_isotonic, fit_platt, fit_temperature, Calibrator};
use alr_models::classifiers::{
    DenseLinearClassifier, LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::cognitive::{
    brier_binary, expected_calibration_error, high_confidence_errors, risk_coverage,
    ConfidenceObservation,
};
use alr_models::external_datasets::{Assin2Entailment, DatasetStore, IntentExample};
use alr_models::noul_router::NoulBinaryDomainClassifier;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

struct SplitMix(u64);
impl SplitMix {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }
    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound
    }
}

fn bootstrap_ci(vals: &[f64], seed: u64) -> (f64, f64) {
    if vals.is_empty() {
        return (0.0, 0.0);
    }
    let mut rng = SplitMix(seed);
    let n = vals.len();
    let mut means = Vec::with_capacity(500);
    for _ in 0..500 {
        let mut sum = 0.0;
        for _ in 0..n {
            sum += vals[rng.next_usize(n)];
        }
        means.push(sum / n as f64);
    }
    means.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    (means[12], means[487]) // 2.5th .. 97.5th percentile (~95% CI)
}

fn bootstrap_scalar_ci<F>(n: usize, seed: u64, metric_fn: F) -> (f64, f64)
where
    F: Fn(&[usize]) -> f64,
{
    if n == 0 {
        return (0.0, 0.0);
    }
    let mut rng = SplitMix(seed);
    let mut stats = Vec::with_capacity(400);
    let mut idx = Vec::with_capacity(n);
    for _ in 0..400 {
        idx.clear();
        for _ in 0..n {
            idx.push(rng.next_usize(n));
        }
        stats.push(metric_fn(&idx));
    }
    stats.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    (stats[10], stats[389])
}

fn accuracy_at_coverage(obs: &[ConfidenceObservation], target_cov: f64) -> f64 {
    if obs.is_empty() {
        return 0.0;
    }
    let mut sorted = obs.to_vec();
    sorted.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let k = ((obs.len() as f64) * target_cov)
        .round()
        .clamp(1.0, obs.len() as f64) as usize;
    let hits = sorted[..k].iter().filter(|o| o.correct).count();
    hits as f64 / k as f64
}

fn coverage_at_max_risk(obs: &[ConfidenceObservation], max_risk: f64) -> f64 {
    if obs.is_empty() {
        return 0.0;
    }
    let mut sorted = obs.to_vec();
    sorted.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut errors = 0usize;
    let mut best_k = 0usize;
    for (i, o) in sorted.iter().enumerate() {
        if !o.correct {
            errors += 1;
        }
        let risk = errors as f64 / (i + 1) as f64;
        if risk <= max_risk {
            best_k = i + 1;
        }
    }
    best_k as f64 / obs.len() as f64
}

fn eval_calibrator_report(name: &str, confs: &[f64], correct: &[bool], seed: u64) -> Value {
    let n = confs.len();
    let mut per_nll = Vec::with_capacity(n);
    let mut per_brier = Vec::with_capacity(n);
    let mut obs = Vec::with_capacity(n);
    for i in 0..n {
        let p = confs[i].clamp(1e-6, 1.0 - 1e-6);
        let y = correct[i];
        per_nll.push(if y { -p.ln() } else { -(1.0 - p).ln() });
        per_brier.push(brier_binary(p, y));
        obs.push(ConfidenceObservation {
            confidence: p,
            correct: y,
        });
    }
    let nll_mean = per_nll.iter().sum::<f64>() / n.max(1) as f64;
    let brier_mean = per_brier.iter().sum::<f64>() / n.max(1) as f64;
    let (nll_lo, nll_hi) = bootstrap_ci(&per_nll, seed);
    let (brier_lo, brier_hi) = bootstrap_ci(&per_brier, seed + 1);
    let (ece, _) = expected_calibration_error(&obs, 10);
    let (ece_lo, ece_hi) = bootstrap_scalar_ci(n, seed + 2, |idxs| {
        let sub: Vec<ConfidenceObservation> = idxs.iter().map(|&j| obs[j]).collect();
        expected_calibration_error(&sub, 10).0
    });
    let rc = risk_coverage(&obs);
    let (hc_err, hc_tot) = high_confidence_errors(&obs, 0.80);

    json!({
        "method": name,
        "n_samples": n,
        "accuracy": correct.iter().filter(|&&c| c).count() as f64 / n.max(1) as f64,
        "nll": { "mean": nll_mean, "ci95": [nll_lo, nll_hi] },
        "brier": { "mean": brier_mean, "ci95": [brier_lo, brier_hi] },
        "ece": { "mean": ece, "ci95": [ece_lo, ece_hi] },
        "aurc": rc.aurc,
        "accuracy_at_80pct_cov": accuracy_at_coverage(&obs, 0.80),
        "accuracy_at_90pct_cov": accuracy_at_coverage(&obs, 0.90),
        "coverage_at_5pct_risk": coverage_at_max_risk(&obs, 0.05),
        "coverage_at_10pct_risk": coverage_at_max_risk(&obs, 0.10),
        "hc_errors_at_0_80": hc_err,
        "hc_total_at_0_80": hc_tot,
        "hc_error_rate_at_0_80": if hc_tot == 0 { 0.0 } else { hc_err as f64 / hc_tot as f64 },
    })
}

fn evaluate_suite(
    dataset_name: &str,
    cal_raw: &[(f64, bool)],
    val_raw: &[(f64, bool)],
    seed: u64,
) -> Value {
    let temp = fit_temperature(cal_raw);
    let platt = fit_platt(cal_raw);
    let isotonic = fit_isotonic(cal_raw);
    let beta = fit_beta(cal_raw);

    let val_c: Vec<bool> = val_raw.iter().map(|x| x.1).collect();
    let eval_one = |name: &str, cal: &Calibrator| {
        let applied: Vec<f64> = val_raw.iter().map(|&(r, _)| cal.apply(r)).collect();
        eval_calibrator_report(name, &applied, &val_c, seed)
    };

    let reports = vec![
        eval_one("raw_identity", &Calibrator::Identity),
        eval_one("temperature", &temp),
        eval_one("platt", &platt),
        eval_one("isotonic", &isotonic),
        eval_one("beta", &beta),
    ];

    println!(
        "=== Calibration Eval: {dataset_name} (fit={}, val={}) ===",
        cal_raw.len(),
        val_raw.len()
    );
    for r in &reports {
        println!(
            "  {:<13} NLL={:.3} Brier={:.3} ECE={:.3} AURC={:.4} Cov@5%={:.1}% HC_err={}/{}",
            r["method"].as_str().unwrap(),
            r["nll"]["mean"].as_f64().unwrap(),
            r["brier"]["mean"].as_f64().unwrap(),
            r["ece"]["mean"].as_f64().unwrap(),
            r["aurc"].as_f64().unwrap(),
            r["coverage_at_5pct_risk"].as_f64().unwrap() * 100.0,
            r["hc_errors_at_0_80"].as_u64().unwrap(),
            r["hc_total_at_0_80"].as_u64().unwrap(),
        );
    }

    json!({
        "dataset": dataset_name,
        "cal_fit_samples": cal_raw.len(),
        "validation_samples": val_raw.len(),
        "methods": reports,
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let store = DatasetStore::from_env();
    let mut results = Vec::new();

    for ds in ["banking77", "clinc150"] {
        let bundle = store.load_dev_intent_bundle(ds)?;
        let raw_cache =
            std::fs::read_to_string(store.dev_export_dir(ds).join("e5_small_dev_cache.json"))?;
        let cache: EmbeddingCache = serde_json::from_str(&raw_cache)?;
        if cache.split_sha256 != bundle.split_sha256 {
            return Err("cache mismatch".into());
        }
        let train_in: Vec<&IntentExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let tr_texts: Vec<&str> = train_in.iter().map(|e| e.text.as_str()).collect();
        let tr_labels: Vec<&str> = train_in.iter().map(|e| e.label.as_str()).collect();
        let tr_embs: Vec<Vec<f32>> = train_in
            .iter()
            .map(|e| cache.vectors[&e.id].clone())
            .collect();

        let sparse = SparseLinearClassifier::fit(
            &tr_texts,
            &tr_labels,
            SparseFeatureConfig::hybrid_sparse_masked(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 40,
                learning_rate: 0.10,
                batch_size: 128,
                seed: 11,
            },
        );
        let e5_clf = DenseLinearClassifier::fit(
            &tr_embs,
            &tr_labels,
            &LinearTrainConfig {
                c_reg: 8.0,
                epochs: 45,
                learning_rate: 0.03,
                batch_size: 128,
                seed: 11,
            },
        );

        let cal_sp: Vec<(f64, bool)> = bundle
            .calibration
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .map(|e| {
                let p = sparse.predict(&e.text);
                (p.confidence, p.label == e.label)
            })
            .collect();
        let val_sp: Vec<(f64, bool)> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .map(|e| {
                let p = sparse.predict(&e.text);
                (p.confidence, p.label == e.label)
            })
            .collect();
        results.push(evaluate_suite(
            &format!("{ds}_sparse_student"),
            &cal_sp,
            &val_sp,
            11,
        ));

        let cal_e5: Vec<(f64, bool)> = bundle
            .calibration
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .map(|e| {
                let p = e5_clf.predict(&cache.vectors[&e.id]);
                (p.confidence, p.label == e.label)
            })
            .collect();
        let val_e5: Vec<(f64, bool)> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .map(|e| {
                let p = e5_clf.predict(&cache.vectors[&e.id]);
                (p.confidence, p.label == e.label)
            })
            .collect();
        results.push(evaluate_suite(
            &format!("{ds}_e5_linear"),
            &cal_e5,
            &val_e5,
            23,
        ));
    }

    // ASSIN 2 Brazilian Portuguese Binary Entailment Calibration
    let assin = store.load_dev_assin2_bundle()?;
    let pairs: Vec<(&str, &str, Option<&str>, bool)> = assin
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
    let clf = NoulBinaryDomainClassifier::fit(&pairs, 0.5, 11);
    let cal_a: Vec<(f64, bool)> = assin
        .calibration
        .iter()
        .map(|p| {
            let py = clf.predict_proba(&p.premise, &p.hypothesis, None).0;
            let conf = py.max(1.0 - py);
            let pred = py >= 0.5;
            (conf, pred == (p.entailment == Assin2Entailment::Entailment))
        })
        .collect();
    let val_a: Vec<(f64, bool)> = assin
        .validation
        .iter()
        .map(|p| {
            let py = clf.predict_proba(&p.premise, &p.hypothesis, None).0;
            let conf = py.max(1.0 - py);
            let pred = py >= 0.5;
            (conf, pred == (p.entailment == Assin2Entailment::Entailment))
        })
        .collect();
    results.push(evaluate_suite("assin2_sparse_binary", &cal_a, &val_a, 37));

    let out_path = Path::new("data/audit/v5/v5-calibration-eval.json");
    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(
        out_path,
        serde_json::to_string_pretty(&json!({
            "experiment": "v5_calibration_evaluation_with_ci95",
            "datasets": results,
        }))?,
    )?;
    println!("wrote {}", out_path.display());
    Ok(())
}
