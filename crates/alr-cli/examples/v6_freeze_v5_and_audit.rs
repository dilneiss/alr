//! V6 P0 Runner (§4, §5, §6):
//! 1. Reconstruct and freeze the exact V5 candidate artifacts strictly from `dev_export`
//!    (`train` + `calibration`), emitting `models/frozen/v5/submission-manifest.json`
//!    and `models/frozen/v5/v5-baseline-manifest.json` without ever touching `sealed_final`.
//! 2. Audit V5 evidence comparability (§6), comparing exact `SparseKD` (`word_and_char_student`)
//!    vs the `v5_perf_bench` supervised `hybrid_sparse_masked` model, E5 single vs batch CPU
//!    under equivalent preprocessing, training/calibration split separation, and QPS vs p50.

use alr_models::calibration::{fit_isotonic, fit_platt, fit_temperature, Calibrator};
use alr_models::classifiers::{
    softmax_f64, ClassifierPrediction, DenseLinearClassifier, LinearTrainConfig, SparseDistillSpec,
    SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::cognitive::{
    brier_binary, expected_calibration_error, ConfidenceObservation, ConfusionMatrix,
};
use alr_models::external_datasets::{sha256_file, Assin2Entailment, DatasetStore, IntentExample};
use alr_models::frozen_candidate::{
    compute_worktree_snapshot_id, FrozenCalibratorArtifact, FrozenCandidateSpec,
    FrozenModelArtifact, FrozenSubmissionManifest, ValidationPredictionRecord,
    SUBMISSION_MANIFEST_SCHEMA,
};
use alr_models::noul_router::NoulBinaryDomainClassifier;
use alr_semantic::encoder::EncodeMode;
use alr_semantic::{E5OnnxEncoder, ModelStore};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

#[derive(Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    model_id: String,
    model_manifest_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

fn percentile_u128(sorted: &[u128], p: usize) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[((sorted.len() - 1) * p) / 100]
}

fn bench_sparse(clf: &SparseLinearClassifier, texts: &[&str]) -> Value {
    for q in texts.iter().take(64) {
        let _ = clf.predict(q);
    }
    let mut lats = Vec::with_capacity(texts.len());
    for q in texts {
        let t0 = Instant::now();
        let _ = clf.predict(q);
        lats.push(t0.elapsed().as_micros());
    }
    lats.sort_unstable();
    let total_us: u128 = lats.iter().sum();
    let mean_us = total_us as f64 / lats.len().max(1) as f64;
    let p50 = percentile_u128(&lats, 50);
    let qps_from_mean = if total_us == 0 {
        0.0
    } else {
        lats.len() as f64 / (total_us as f64 / 1_000_000.0)
    };
    let implied_qps_from_p50 = if p50 == 0 {
        0.0
    } else {
        1_000_000.0 / p50 as f64
    };
    json!({
        "n": lats.len(),
        "vocab_features": clf.vectorizer.num_features(),
        "classes": clf.classes.len(),
        "weight_ram_bytes": clf.weight_bytes(),
        "weight_ram_mb": clf.weight_bytes() as f64 / (1024.0 * 1024.0),
        "p50_us": p50,
        "p95_us": percentile_u128(&lats, 95),
        "p99_us": percentile_u128(&lats, 99),
        "mean_us": mean_us,
        "throughput_qps_mean": qps_from_mean,
        "implied_qps_from_p50": implied_qps_from_p50,
    })
}

fn select_calibrator_on_split(
    pairs_fit: &[(f64, bool)],
    pairs_select: &[(f64, bool)],
) -> (Calibrator, f64, f64) {
    let candidates = [
        Calibrator::Identity,
        fit_temperature(pairs_fit),
        fit_platt(pairs_fit),
        fit_isotonic(pairs_fit),
    ];
    let mut best = Calibrator::Identity;
    let mut best_nll = f64::INFINITY;
    let mut best_ece = f64::INFINITY;
    for cand in candidates {
        if !cand.is_monotone() {
            continue;
        }
        let mut nll = 0.0;
        let mut obs = Vec::with_capacity(pairs_select.len());
        for &(raw, y) in pairs_select {
            let q = cand.apply(raw).clamp(1e-6, 1.0 - 1e-6);
            nll += if y { -q.ln() } else { -(1.0 - q).ln() };
            obs.push(ConfidenceObservation::new(q, y));
        }
        let mean_nll = nll / pairs_select.len().max(1) as f64;
        let (ece, _) = expected_calibration_error(&obs, 10);
        if mean_nll.is_finite() && mean_nll < best_nll {
            best_nll = mean_nll;
            best_ece = ece;
            best = cand;
        }
    }
    (best, best_nll, best_ece)
}

fn eval_intent_validation(
    items: &[IntentExample],
    preds: &[ClassifierPrediction],
    cal: &Calibrator,
    oos_threshold: Option<f64>,
) -> (Value, Vec<ValidationPredictionRecord>) {
    let mut in_tot = 0usize;
    let mut in_ok = 0usize;
    let mut in_abs = 0usize;
    let mut oos_tot = 0usize;
    let mut oos_fa = 0usize;
    let mut cm = ConfusionMatrix::default();
    let mut obs = Vec::new();
    let mut briers = Vec::new();
    let mut rows = Vec::with_capacity(items.len());

    for (ex, p) in items.iter().zip(preds.iter()) {
        let cal_p = cal.apply(p.confidence);
        let abstained = oos_threshold.is_some_and(|t| cal_p < t);
        rows.push(ValidationPredictionRecord {
            id: ex.id.clone(),
            truth: if ex.is_oos || ex.label == "oos" {
                "__oos_redacted__".to_string()
            } else {
                ex.label.clone()
            },
            predicted: if abstained {
                "__abstain__".to_string()
            } else {
                p.label.clone()
            },
            raw_prob: p.confidence,
            calibrated_prob: cal_p,
            abstained,
        });
        if ex.is_oos || ex.label == "oos" {
            oos_tot += 1;
            if !abstained {
                oos_fa += 1;
            }
        } else {
            in_tot += 1;
            if abstained {
                in_abs += 1;
            } else {
                cm.add(&ex.label, &p.label);
                let ok = p.label == ex.label;
                if ok {
                    in_ok += 1;
                }
                obs.push(ConfidenceObservation::new(cal_p, ok));
                briers.push(brier_binary(cal_p, ok));
            }
        }
    }
    let decided = in_tot.saturating_sub(in_abs);
    let (ece, _) = expected_calibration_error(&obs, 10);
    let brier = briers.iter().sum::<f64>() / briers.len().max(1) as f64;
    let json = json!({
        "in_scope_total": in_tot,
        "in_scope_decided": decided,
        "in_scope_correct": in_ok,
        "raw_agreement": in_ok as f64 / in_tot.max(1) as f64,
        "selective_accuracy": in_ok as f64 / decided.max(1) as f64,
        "coverage": decided as f64 / in_tot.max(1) as f64,
        "macro_f1": cm.macro_f1().unwrap_or(0.0),
        "calibrated_ece": ece,
        "top_label_brier": brier,
        "oos_total": oos_tot,
        "oos_false_accepts": oos_fa,
        "oos_far": if oos_tot == 0 { Value::Null } else { json!(oos_fa as f64 / oos_tot as f64) },
    });
    (json, rows)
}

fn write_val_predictions(
    path: &Path,
    rows: &[ValidationPredictionRecord],
) -> Result<String, Box<dyn std::error::Error>> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut s = String::new();
    for r in rows {
        s.push_str(&serde_json::to_string(r)?);
        s.push('\n');
    }
    std::fs::write(path, s)?;
    Ok(sha256_file(path)?.0)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== V6 P0: Freeze V5 Baseline + Evidence Comparability Audit ===");
    let ds_store = DatasetStore::from_env();
    let model_store = ModelStore::from_env();
    let e5_manifest = model_store.manifest("e5-small")?;
    let e5_manifest_sha = e5_manifest.compute_sha256();
    let repo_root = Path::new(".");
    let (git_revision, snapshot_id) = compute_worktree_snapshot_id(repo_root)?;
    let rustc_out = std::process::Command::new("rustc")
        .arg("--version")
        .output()?;
    let toolchain = String::from_utf8_lossy(&rustc_out.stdout)
        .trim()
        .to_string();
    let hardware = json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "logical_cpus": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
    });

    let frozen_root = Path::new("models/frozen/v5");
    std::fs::create_dir_all(frozen_root.join("artifacts"))?;
    std::fs::create_dir_all(frozen_root.join("calibrators"))?;
    std::fs::create_dir_all(frozen_root.join("val_predictions"))?;

    let mut primary_candidates = Vec::new();
    let mut reference_candidates = Vec::new();
    let mut comparability_datasets = BTreeMap::new();

    for ds in ["banking77", "clinc150"] {
        let bundle = ds_store.load_dev_intent_bundle(ds)?;
        let cache_raw =
            std::fs::read_to_string(ds_store.dev_export_dir(ds).join("e5_small_dev_cache.json"))?;
        let cache: EmbeddingCache = serde_json::from_str(&cache_raw)?;
        if cache.split_sha256 != bundle.split_sha256 {
            return Err(format!("E5 cache split hash mismatch for {ds}").into());
        }
        // Verify zero unseen/final IDs inside dev cache.
        let mut dev_ids: BTreeSet<&str> = BTreeSet::new();
        for ex in bundle
            .train
            .iter()
            .chain(&bundle.calibration)
            .chain(&bundle.validation)
        {
            dev_ids.insert(ex.id.as_str());
        }
        let extra_cache_keys = cache
            .vectors
            .keys()
            .filter(|k| !dev_ids.contains(k.as_str()))
            .count();

        let tr_in: Vec<&IntentExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let tr_texts: Vec<&str> = tr_in.iter().map(|e| e.text.as_str()).collect();
        let tr_labels: Vec<&str> = tr_in.iter().map(|e| e.label.as_str()).collect();
        let tr_embs: Vec<Vec<f32>> = tr_in.iter().map(|e| cache.vectors[&e.id].clone()).collect();

        // A. Exact V5 Teacher E5 LogReg (distillation teacher: c_reg=4.0; CLINC dense ref: c_reg=16.0).
        let teacher_cfg = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 45,
            learning_rate: 0.03,
            batch_size: 128,
            seed: 11,
        };
        let teacher = DenseLinearClassifier::fit(&tr_embs, &tr_labels, &teacher_cfg);
        let teacher_rel = format!("artifacts/{ds}_v5_teacher_e5.artifact.json");
        let teacher_art = FrozenModelArtifact::DenseE5Linear {
            dataset_id: ds.to_string(),
            model_id: cache.model_id.clone(),
            model_manifest_sha256: cache.model_manifest_sha256.clone(),
            oos_threshold: None,
            classifier: teacher.clone(),
        };
        std::fs::write(
            frozen_root.join(&teacher_rel),
            serde_json::to_vec(&teacher_art)?,
        )?;
        let (teacher_sha, _) = sha256_file(&frozen_root.join(&teacher_rel))?;

        let soft_targets: Vec<Vec<f64>> = tr_embs
            .iter()
            .map(|emb| {
                softmax_f64(
                    &teacher
                        .logits(emb)
                        .iter()
                        .map(|z| z / 1.5)
                        .collect::<Vec<_>>(),
                )
            })
            .collect();

        // B. Exact V5 Distilled SparseKD (`word_and_char_student`, alpha=0.5, T=1.5, epochs=45, lr=0.12).
        let kd_cfg = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 45,
            learning_rate: 0.12,
            batch_size: 128,
            seed: 11,
        };
        let t0_kd = Instant::now();
        let sparse_kd = SparseLinearClassifier::fit_distilled(
            &tr_texts,
            teacher.classes.clone(),
            SparseDistillSpec {
                teacher_probs: &soft_targets,
                hard_labels: Some(&tr_labels),
                alpha_soft: 0.5,
                temperature: 1.5,
            },
            SparseFeatureConfig::word_and_char_student(),
            &kd_cfg,
        );
        let kd_fit_ms = t0_kd.elapsed().as_secs_f64() * 1000.0;

        // Fit & select calibrator strictly inside `calibration` split (70% fit / 30% select; zero validation touch).
        let cal_in: Vec<&IntentExample> = bundle
            .calibration
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let split_pt = (cal_in.len() * 7) / 10;
        let cal_pairs: Vec<(f64, bool)> = cal_in
            .iter()
            .map(|ex| {
                let p = sparse_kd.predict(&ex.text);
                (p.confidence, p.label == ex.label)
            })
            .collect();
        let (kd_cal, cal_nll, cal_ece) =
            select_calibrator_on_split(&cal_pairs[..split_pt], &cal_pairs[split_pt..]);

        let oos_thr = if ds == "clinc150" { Some(0.65) } else { None };
        let kd_art_rel = format!("artifacts/{ds}_v5_sparse_kd.artifact.json");
        let kd_art = FrozenModelArtifact::SparseLinear {
            dataset_id: ds.to_string(),
            feature_label: "word_and_char_student".to_string(),
            oos_threshold: oos_thr,
            classifier: sparse_kd.clone(),
        };
        std::fs::write(frozen_root.join(&kd_art_rel), serde_json::to_vec(&kd_art)?)?;
        let (kd_art_sha, kd_art_bytes) = sha256_file(&frozen_root.join(&kd_art_rel))?;

        let kd_cal_rel = format!("calibrators/{ds}_v5_sparse_kd.cal.json");
        let kd_cal_art = FrozenCalibratorArtifact {
            schema: 1,
            candidate_id: format!("{ds}_v5_sparse_kd"),
            dataset_id: ds.to_string(),
            fitted_on_split: format!(
                "calibration[0..{split_pt}] / selected[{split_pt}..{}]",
                cal_pairs.len()
            ),
            selection_basis: "lowest_held_out_cal_select_nll_with_monotonicity_guard".to_string(),
            calibrator: kd_cal.clone(),
            cal_samples: cal_pairs.len(),
            cal_nll,
            cal_ece,
        };
        std::fs::write(
            frozen_root.join(&kd_cal_rel),
            serde_json::to_vec_pretty(&kd_cal_art)?,
        )?;
        let (kd_cal_sha, _) = sha256_file(&frozen_root.join(&kd_cal_rel))?;

        let kd_val_preds: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| sparse_kd.predict(&e.text))
            .collect();
        let (kd_val_metrics, kd_val_rows) =
            eval_intent_validation(&bundle.validation, &kd_val_preds, &kd_cal, oos_thr);
        let kd_pred_rel = format!("val_predictions/{ds}_v5_sparse_kd.jsonl");
        let kd_pred_sha = write_val_predictions(&frozen_root.join(&kd_pred_rel), &kd_val_rows)?;
        // Also measure closed-world top-1 without OOS cutoff on validation for exact V5 parity check.
        let (kd_val_no_oos, _) =
            eval_intent_validation(&bundle.validation, &kd_val_preds, &kd_cal, None);

        // C. Comparability reference: V5 perf_bench supervised `hybrid_sparse_masked` (`epochs=40, lr=0.10`).
        let sup_cfg = LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.10,
            batch_size: 128,
            seed: 11,
        };
        let t0_sup = Instant::now();
        let sup_masked = SparseLinearClassifier::fit(
            &tr_texts,
            &tr_labels,
            SparseFeatureConfig::hybrid_sparse_masked(),
            &sup_cfg,
        );
        let sup_fit_ms = t0_sup.elapsed().as_secs_f64() * 1000.0;
        let sup_val_preds: Vec<ClassifierPrediction> = bundle
            .validation
            .iter()
            .map(|e| sup_masked.predict(&e.text))
            .collect();
        let (sup_val_metrics, _) = eval_intent_validation(
            &bundle.validation,
            &sup_val_preds,
            &Calibrator::Identity,
            None,
        );

        let val_text_refs: Vec<&str> = bundle.validation.iter().map(|e| e.text.as_str()).collect();
        let kd_bench = bench_sparse(&sparse_kd, &val_text_refs);
        let sup_bench = bench_sparse(&sup_masked, &val_text_refs);
        let sup_disk_bytes = serde_json::to_vec(&sup_masked)?.len() as u64;

        println!(
            "  {ds}: SparseKD acc={:.2}% (cal_ece={:.4}, disk={:.2} MB, ram={:.2} MB, p50={}µs) | SupMasked(v5_perf) acc={:.2}% (ram={:.2} MB, p50={}µs)",
            kd_val_no_oos["raw_agreement"].as_f64().unwrap() * 100.0,
            kd_val_metrics["calibrated_ece"].as_f64().unwrap(),
            kd_art_bytes as f64 / (1024.0 * 1024.0),
            sparse_kd.weight_bytes() as f64 / (1024.0 * 1024.0),
            kd_bench["p50_us"],
            sup_val_metrics["raw_agreement"].as_f64().unwrap() * 100.0,
            sup_masked.weight_bytes() as f64 / (1024.0 * 1024.0),
            sup_bench["p50_us"],
        );

        comparability_datasets.insert(
            ds.to_string(),
            json!({
                "train_in_scope_count": tr_texts.len(),
                "cal_in_scope_count": cal_in.len(),
                "validation_total_count": bundle.validation.len(),
                "dev_cache_extra_non_dev_keys": extra_cache_keys,
                "sparse_kd_word_and_char": {
                    "fit_ms": kd_fit_ms,
                    "artifact_disk_bytes": kd_art_bytes,
                    "benchmark": kd_bench,
                    "validation_top1": kd_val_no_oos,
                    "validation_with_frozen_gate": kd_val_metrics,
                },
                "sup_hybrid_sparse_masked_v5_perf_config": {
                    "fit_ms": sup_fit_ms,
                    "artifact_disk_bytes": sup_disk_bytes,
                    "benchmark": sup_bench,
                    "validation_top1": sup_val_metrics,
                },
            }),
        );

        primary_candidates.push(FrozenCandidateSpec {
            candidate_id: format!("{ds}_v5_sparse_kd"),
            dataset_id: ds.to_string(),
            status: "reconstructed_from_v5_protocol".to_string(),
            artifact_kind: "sparse_kd_word_and_char".to_string(),
            artifact_path: kd_art_rel,
            artifact_sha256: kd_art_sha,
            artifact_bytes: kd_art_bytes,
            weight_ram_bytes: sparse_kd.weight_bytes(),
            teacher_artifact_path: Some(teacher_rel),
            teacher_artifact_sha256: Some(teacher_sha),
            calibrator_path: kd_cal_rel,
            calibrator_sha256: kd_cal_sha,
            calibrator_method: kd_cal.method_name().to_string(),
            thresholds: json!({"oos_threshold": oos_thr, "abstain_policy": if oos_thr.is_some() { "cal_prob < 0.65" } else { "closed_world" }}),
            training_config: json!({
                "alpha_soft": 0.5,
                "temperature": 1.5,
                "c_reg": 4.0,
                "epochs": 45,
                "learning_rate": 0.12,
                "batch_size": 128,
                "seed": 11,
                "teacher_c_reg": 4.0
            }),
            feature_config: serde_json::to_value(SparseFeatureConfig::word_and_char_student())?,
            model_revision: "alr-v5-sparse-kd".to_string(),
            dataset_manifest_sha256: bundle.manifest.canonical_sha256(),
            dev_split_sha256: bundle.split_sha256.clone(),
            val_predictions_path: Some(kd_pred_rel),
            val_predictions_sha256: Some(kd_pred_sha),
            validation_metrics: json!({
                "closed_world_top1": kd_val_no_oos,
                "frozen_gate_eval": kd_val_metrics,
            }),
        });

        // D. Also freeze Dense E5 C=16.0 reference for CLINC150 in `reference-e5-manifest.json`.
        if ds == "clinc150" {
            let dense_cfg = LinearTrainConfig {
                c_reg: 16.0,
                epochs: 45,
                learning_rate: 0.03,
                batch_size: 128,
                seed: 11,
            };
            let dense_e5 = DenseLinearClassifier::fit(&tr_embs, &tr_labels, &dense_cfg);
            let e5_cal_pairs: Vec<(f64, bool)> = cal_in
                .iter()
                .map(|ex| {
                    let p = dense_e5.predict(&cache.vectors[&ex.id]);
                    (p.confidence, p.label == ex.label)
                })
                .collect();
            let (e5_cal, e5_cnll, e5_cece) =
                select_calibrator_on_split(&e5_cal_pairs[..split_pt], &e5_cal_pairs[split_pt..]);
            let e5_art_rel = "artifacts/clinc150_v5_e5_linear_c16.artifact.json".to_string();
            let e5_art = FrozenModelArtifact::DenseE5Linear {
                dataset_id: "clinc150".to_string(),
                model_id: cache.model_id.clone(),
                model_manifest_sha256: e5_manifest_sha.clone(),
                oos_threshold: Some(0.65),
                classifier: dense_e5.clone(),
            };
            std::fs::write(frozen_root.join(&e5_art_rel), serde_json::to_vec(&e5_art)?)?;
            let (e5_art_sha, e5_art_bytes) = sha256_file(&frozen_root.join(&e5_art_rel))?;

            let e5_cal_rel = "calibrators/clinc150_v5_e5_linear.cal.json".to_string();
            let e5_cal_art = FrozenCalibratorArtifact {
                schema: 1,
                candidate_id: "clinc150_v5_e5_linear_c16".to_string(),
                dataset_id: "clinc150".to_string(),
                fitted_on_split: format!(
                    "calibration[0..{split_pt}] / selected[{split_pt}..{}]",
                    e5_cal_pairs.len()
                ),
                selection_basis: "lowest_held_out_cal_select_nll_with_monotonicity_guard"
                    .to_string(),
                calibrator: e5_cal.clone(),
                cal_samples: e5_cal_pairs.len(),
                cal_nll: e5_cnll,
                cal_ece: e5_cece,
            };
            std::fs::write(
                frozen_root.join(&e5_cal_rel),
                serde_json::to_vec_pretty(&e5_cal_art)?,
            )?;
            let (e5_cal_sha, _) = sha256_file(&frozen_root.join(&e5_cal_rel))?;
            let e5_val_preds: Vec<ClassifierPrediction> = bundle
                .validation
                .iter()
                .map(|e| dense_e5.predict(&cache.vectors[&e.id]))
                .collect();
            let (e5_val_no_oos, _) =
                eval_intent_validation(&bundle.validation, &e5_val_preds, &e5_cal, None);
            reference_candidates.push(FrozenCandidateSpec {
                candidate_id: "clinc150_v5_e5_linear_c16".to_string(),
                dataset_id: "clinc150".to_string(),
                status: "reconstructed_from_v5_protocol".to_string(),
                artifact_kind: "dense_e5_linear".to_string(),
                artifact_path: e5_art_rel,
                artifact_sha256: e5_art_sha,
                artifact_bytes: e5_art_bytes,
                weight_ram_bytes: dense_e5.weight_bytes(),
                teacher_artifact_path: None,
                teacher_artifact_sha256: None,
                calibrator_path: e5_cal_rel,
                calibrator_sha256: e5_cal_sha,
                calibrator_method: e5_cal.method_name().to_string(),
                thresholds: json!({"oos_threshold": 0.65}),
                training_config: serde_json::to_value(dense_cfg)?,
                feature_config: json!({"encoder": "e5-small", "dim": 384, "model_manifest_sha256": e5_manifest_sha}),
                model_revision: "alr-v5-e5-linear-c16".to_string(),
                dataset_manifest_sha256: bundle.manifest.canonical_sha256(),
                dev_split_sha256: bundle.split_sha256.clone(),
                val_predictions_path: None,
                val_predictions_sha256: None,
                validation_metrics: json!({"closed_world_top1": e5_val_no_oos}),
            });
        }
    }

    // E. Freeze ASSIN 2 V5 Sparse Binary Classifier (`NoulBinaryDomainClassifier`).
    let assin = ds_store.load_dev_assin2_bundle()?;
    let assin_pairs: Vec<(&str, &str, Option<&str>, bool)> = assin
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
    let assin_clf = NoulBinaryDomainClassifier::fit(&assin_pairs, 0.5, 11);
    let cal_probs_a: Vec<(f64, bool)> = assin
        .calibration
        .iter()
        .map(|p| {
            let py = assin_clf.predict_proba(&p.premise, &p.hypothesis, None).0;
            (py, p.entailment == Assin2Entailment::Entailment)
        })
        .collect();
    let mut best_cut = 0.5;
    let mut best_cut_acc = -1.0f64;
    for step in 25..=75 {
        let t = step as f64 / 100.0;
        let ok = cal_probs_a
            .iter()
            .filter(|&&(py, y)| (py >= t) == y)
            .count();
        let acc = ok as f64 / cal_probs_a.len().max(1) as f64;
        if acc > best_cut_acc {
            best_cut_acc = acc;
            best_cut = t;
        }
    }
    let cal_conf_a: Vec<(f64, bool)> = cal_probs_a
        .iter()
        .map(|&(py, y)| (py.max(1.0 - py), (py >= best_cut) == y))
        .collect();
    let split_a = (cal_conf_a.len() * 7) / 10;
    let (assin_cal, a_cnll, a_cece) =
        select_calibrator_on_split(&cal_conf_a[..split_a], &cal_conf_a[split_a..]);

    let mut a_ok = 0usize;
    let mut a_aff_tp = 0usize;
    let mut a_aff_fp = 0usize;
    let mut a_lats = Vec::with_capacity(assin.validation.len());
    let mut a_obs = Vec::with_capacity(assin.validation.len());
    let mut a_rows = Vec::with_capacity(assin.validation.len());
    for p in &assin.validation {
        let t0 = Instant::now();
        let (py, _) = assin_clf.predict_proba(&p.premise, &p.hypothesis, None);
        a_lats.push(t0.elapsed().as_micros());
        let yhat = py >= best_cut;
        let y = p.entailment == Assin2Entailment::Entailment;
        if yhat == y {
            a_ok += 1;
        }
        if yhat && y {
            a_aff_tp += 1;
        } else if yhat && !y {
            a_aff_fp += 1;
        }
        let cal_c = assin_cal.apply(py.max(1.0 - py));
        a_obs.push(ConfidenceObservation::new(cal_c, yhat == y));
        a_rows.push(ValidationPredictionRecord {
            id: p.id.clone(),
            truth: p.entailment.as_str().to_string(),
            predicted: if yhat { "Entailment" } else { "None" }.to_string(),
            raw_prob: py,
            calibrated_prob: cal_c,
            abstained: false,
        });
    }
    a_lats.sort_unstable();
    let (a_ece, _) = expected_calibration_error(&a_obs, 10);
    let a_art_rel = "artifacts/assin2_v5_sparse_binary.artifact.json".to_string();
    let a_art = FrozenModelArtifact::NoulBinarySparse {
        dataset_id: "assin2".to_string(),
        cutoff: best_cut,
        classifier: assin_clf.clone(),
    };
    std::fs::write(frozen_root.join(&a_art_rel), serde_json::to_vec(&a_art)?)?;
    let (a_art_sha, a_art_bytes) = sha256_file(&frozen_root.join(&a_art_rel))?;
    let a_cal_rel = "calibrators/assin2_v5_sparse_binary.cal.json".to_string();
    let a_cal_art = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: "assin2_v5_sparse_binary".to_string(),
        dataset_id: "assin2".to_string(),
        fitted_on_split: format!(
            "calibration[0..{split_a}] / selected[{split_a}..{}]",
            cal_conf_a.len()
        ),
        selection_basis: "lowest_held_out_cal_select_nll_with_monotonicity_guard".to_string(),
        calibrator: assin_cal.clone(),
        cal_samples: cal_conf_a.len(),
        cal_nll: a_cnll,
        cal_ece: a_cece,
    };
    std::fs::write(
        frozen_root.join(&a_cal_rel),
        serde_json::to_vec_pretty(&a_cal_art)?,
    )?;
    let (a_cal_sha, _) = sha256_file(&frozen_root.join(&a_cal_rel))?;
    let a_pred_rel = "val_predictions/assin2_v5_sparse_binary.jsonl".to_string();
    let a_pred_sha = write_val_predictions(&frozen_root.join(&a_pred_rel), &a_rows)?;
    let a_val_metrics = json!({
        "val_n": assin.validation.len(),
        "accuracy": a_ok as f64 / assin.validation.len().max(1) as f64,
        "affirmative_precision": a_aff_tp as f64 / (a_aff_tp + a_aff_fp).max(1) as f64,
        "calibrated_ece": a_ece,
        "cutoff_cal_tuned": best_cut,
        "p50_us": percentile_u128(&a_lats, 50),
    });
    println!(
        "  assin2: NoulBinarySparse acc={:.2}% aff_prec={:.1}% cal_ece={:.4} cutoff={best_cut:.2} p50={}µs",
        a_val_metrics["accuracy"].as_f64().unwrap() * 100.0,
        a_val_metrics["affirmative_precision"].as_f64().unwrap() * 100.0,
        a_ece,
        a_val_metrics["p50_us"],
    );

    primary_candidates.push(FrozenCandidateSpec {
        candidate_id: "assin2_v5_sparse_binary".to_string(),
        dataset_id: "assin2".to_string(),
        status: "reconstructed_from_v5_protocol".to_string(),
        artifact_kind: "noul_binary_sparse".to_string(),
        artifact_path: a_art_rel,
        artifact_sha256: a_art_sha,
        artifact_bytes: a_art_bytes,
        weight_ram_bytes: assin_clf.classifier.weight_bytes(),
        teacher_artifact_path: None,
        teacher_artifact_sha256: None,
        calibrator_path: a_cal_rel,
        calibrator_sha256: a_cal_sha,
        calibrator_method: assin_cal.method_name().to_string(),
        thresholds: json!({"cutoff": best_cut}),
        training_config: json!({"c_reg": 4.0, "epochs": 40, "learning_rate": 0.10, "batch_size": 64, "seed": 11}),
        feature_config: json!({"format": "format_noul_pair_text + hybrid_sparse_masked"}),
        model_revision: "alr-v5-assin2-sparse".to_string(),
        dataset_manifest_sha256: assin.manifest.canonical_sha256(),
        dev_split_sha256: assin.split_sha256.clone(),
        val_predictions_path: Some(a_pred_rel),
        val_predictions_sha256: Some(a_pred_sha),
        validation_metrics: a_val_metrics.clone(),
    });

    // F. Write verified V5 frozen submission manifests (zero-ONNX primary + E5 dense reference).
    let mut sub_manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v5_frozen_baseline_reconstructed".to_string(),
        git_revision: git_revision.clone(),
        snapshot_id: snapshot_id.clone(),
        toolchain: toolchain.clone(),
        hardware: hardware.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        reconstruction_note: "Exact V5 candidates reconstructed deterministically from `dev_export` using original V5 seeds/hyperparameters because V5 examples saved metric JSONs without persisted `.artifact.json` blobs.".to_string(),
        maintainer_eval_command: "cargo run -p alr-cli --release -- final-eval --manifest models/frozen/v5/submission-manifest.json --out data/audit/v6/v5-final-eval-maintainer.json".to_string(),
        candidates: primary_candidates.clone(),
        manifest_sha256: String::new(),
    };
    sub_manifest.finalize_hash();
    std::fs::write(
        frozen_root.join("submission-manifest.json"),
        serde_json::to_vec_pretty(&sub_manifest)?,
    )?;
    std::fs::write(
        frozen_root.join("v5-baseline-manifest.json"),
        serde_json::to_vec_pretty(&sub_manifest)?,
    )?;

    let mut ref_manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v5_frozen_e5_reference_reconstructed".to_string(),
        git_revision: git_revision.clone(),
        snapshot_id: snapshot_id.clone(),
        toolchain: toolchain.clone(),
        hardware: hardware.clone(),
        created_at: chrono::Utc::now().to_rfc3339(),
        reconstruction_note: "Dense E5 linear reference reconstructed from `dev_export` for maintainer comparison against the zero-ONNX SparseKD primary submission.".to_string(),
        maintainer_eval_command: "cargo run -p alr-cli --release -- final-eval --manifest models/frozen/v5/reference-e5-manifest.json --out data/audit/v6/v5-final-eval-e5-maintainer.json --allow-rerun".to_string(),
        candidates: reference_candidates,
        manifest_sha256: String::new(),
    };
    ref_manifest.finalize_hash();
    std::fs::write(
        frozen_root.join("reference-e5-manifest.json"),
        serde_json::to_vec_pretty(&ref_manifest)?,
    )?;

    // G. ONNX E5 single-query vs batch-32 vs batch-64 timing comparison under identical conditions.
    let e5_bench = if let Ok(e5) = E5OnnxEncoder::load(&model_store, "e5-small", 4) {
        let b77 = ds_store.load_dev_intent_bundle("banking77")?;
        let sample: Vec<String> = b77
            .validation
            .iter()
            .take(64)
            .map(|e| e.text.clone())
            .collect();
        let _ = e5.encode_query(&sample[0])?; // warmup
        let mut s_lats = Vec::with_capacity(sample.len());
        for q in &sample {
            let t0 = Instant::now();
            let _ = e5.encode_query(q)?;
            s_lats.push(t0.elapsed().as_micros());
        }
        s_lats.sort_unstable();
        let s_sum: u128 = s_lats.iter().sum();

        let t32 = Instant::now();
        let _ = e5.encode_batch_mode(&sample[..32], EncodeMode::Query)?;
        let _ = e5.encode_batch_mode(&sample[32..64], EncodeMode::Query)?;
        let ms32 = t32.elapsed().as_secs_f64() * 1000.0;

        let t64 = Instant::now();
        let _ = e5.encode_batch_mode(&sample, EncodeMode::Query)?;
        let ms64 = t64.elapsed().as_secs_f64() * 1000.0;

        json!({
            "intra_threads": 4,
            "n_texts": 64,
            "single_query_p50_ms": percentile_u128(&s_lats, 50) as f64 / 1000.0,
            "single_query_p95_ms": percentile_u128(&s_lats, 95) as f64 / 1000.0,
            "single_query_mean_ms": (s_sum as f64 / 64.0) / 1000.0,
            "batch32_ms_per_text": ms32 / 64.0,
            "batch64_ms_per_text": ms64 / 64.0,
        })
    } else {
        json!({"status": "e5-small model not downloaded"})
    };

    let audit = json!({
        "audit": "v6_p0_v5_evidence_comparability",
        "git_revision": git_revision,
        "snapshot_id": snapshot_id,
        "toolchain": toolchain,
        "hardware": hardware,
        "submission_manifest_sha256": sub_manifest.manifest_sha256,
        "findings": [
            "V5 `v5_perf_bench.rs` and `v5_calibration_eval.rs` evaluated supervised `SparseFeatureConfig::hybrid_sparse_masked` (epochs=40, lr=0.10, `word_char_masked_numeric`) under the label `sparse_student`, whereas `v5_intent_suite.rs` distilled `SparseKD` with `SparseFeatureConfig::word_and_char_student` (epochs=45, lr=0.12, alpha=0.5, T=1.5).",
            "V6 reconstructs both and freezes the exact `SparseKD` artifacts in `models/frozen/v5/submission-manifest.json` with calibrators fitted strictly inside `calibration` (70/30 fit/select), zero `validation` selection leakage, and zero `final_test` exposure.",
            "Throughput (`1e6 / mean_us`) vs reciprocal median (`1e6 / p50_us`) differ whenever latency distributions are right-skewed; both are reported separately below."
        ],
        "datasets": comparability_datasets,
        "assin2_v5_sparse_binary": a_val_metrics,
        "e5_small_onnx_cpu_audit": e5_bench,
    });
    let audit_out = Path::new("data/audit/v6/v5-comparability-audit.json");
    if let Some(p) = audit_out.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(audit_out, serde_json::to_string_pretty(&audit)?)?;
    println!("wrote {}", audit_out.display());
    println!(
        "wrote {}",
        frozen_root.join("submission-manifest.json").display()
    );
    Ok(())
}
