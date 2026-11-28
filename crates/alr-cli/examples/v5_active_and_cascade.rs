//! V5 Adaptive Cascade (§16) & Active Learning (§17) Experiments.
//!
//! Runs strictly on development exports (`train`, `calibration`, `validation`),
//! never reading `sealed_final` or external `final_test`.
//!
//! Outputs:
//! - `data/audit/v5/v5-adaptive-cascade.json`
//! - `data/audit/v5/v5-active-learning.json`

use alr_models::calibration::{fit_platt, Calibrator};
use alr_models::classifiers::{
    select_active_batch, softmax_f64, ActiveQueryStrategy, ClassifierPrediction,
    DenseLinearClassifier, LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::external_datasets::{DatasetStore, DevDatasetBundle, IntentExample};
use alr_models::learner::{LabeledExample, PrototypeLearner};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

#[derive(Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

fn load_cache(
    store: &DatasetStore,
    ds: &str,
    split_sha: &str,
) -> Result<EmbeddingCache, Box<dyn std::error::Error>> {
    let raw = std::fs::read_to_string(store.dev_export_dir(ds).join("e5_small_dev_cache.json"))?;
    let c: EmbeddingCache = serde_json::from_str(&raw)?;
    if c.split_sha256 != split_sha {
        return Err(format!("cache digest mismatch for {ds}").into());
    }
    Ok(c)
}

fn macro_f1(truths: &[&str], preds: &[Option<&str>]) -> f64 {
    let mut classes = BTreeSet::new();
    for &t in truths {
        classes.insert(t);
    }
    if classes.is_empty() {
        return 0.0;
    }
    let mut f1_sum = 0.0;
    for cls in &classes {
        let mut tp = 0usize;
        let mut fp = 0usize;
        let mut fn_c = 0usize;
        for (i, &t) in truths.iter().enumerate() {
            let p = preds[i];
            if p == Some(*cls) && t == *cls {
                tp += 1;
            } else if p == Some(*cls) && t != *cls {
                fp += 1;
            } else if p != Some(*cls) && t == *cls {
                fn_c += 1;
            }
        }
        let prec = if tp + fp == 0 {
            0.0
        } else {
            tp as f64 / (tp + fp) as f64
        };
        let rec = if tp + fn_c == 0 {
            0.0
        } else {
            tp as f64 / (tp + fn_c) as f64
        };
        if prec + rec > 0.0 {
            f1_sum += 2.0 * prec * rec / (prec + rec);
        }
    }
    f1_sum / classes.len() as f64
}

fn fuse_preds(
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

fn fit_cal(cal_items: &[IntentExample], preds: &[ClassifierPrediction]) -> Calibrator {
    let obs: Vec<(f64, bool)> = cal_items
        .iter()
        .zip(preds.iter())
        .filter(|(ex, _)| !ex.is_oos && ex.label != "oos")
        .map(|(ex, p)| (p.confidence, p.label == ex.label))
        .collect();
    fit_platt(&obs)
}

fn eval_cascade_profile(
    name: &str,
    val: &[IntentExample],
    decisions: &[Option<String>],
    lenses_micros: &[u128],
    encoder_calls: usize,
) -> Value {
    let mut id_total = 0usize;
    let mut id_decided = 0usize;
    let mut id_correct = 0usize;
    let mut oos_total = 0usize;
    let mut oos_fa = 0usize;
    let mut id_truths = Vec::new();
    let mut id_pred_opts: Vec<Option<&str>> = Vec::new();

    for (i, ex) in val.iter().enumerate() {
        let dec = decisions[i].as_deref();
        if ex.is_oos || ex.label == "oos" {
            oos_total += 1;
            if dec.is_some() {
                oos_fa += 1;
            }
        } else {
            id_total += 1;
            id_truths.push(ex.label.as_str());
            id_pred_opts.push(dec);
            if let Some(p) = dec {
                id_decided += 1;
                if p == ex.label {
                    id_correct += 1;
                }
            }
        }
    }

    let mut lats = lenses_micros.to_vec();
    lats.sort_unstable();
    let p50 = lats.get(lats.len() / 2).copied().unwrap_or(0);
    let p95 = lats.get((lats.len() * 95) / 100).copied().unwrap_or(0);
    let mean_us = lats.iter().sum::<u128>() as f64 / lats.len().max(1) as f64;
    let id_acc = id_correct as f64 / id_total.max(1) as f64;
    let esc_rate = encoder_calls as f64 / val.len().max(1) as f64;
    let f1 = macro_f1(&id_truths, &id_pred_opts);

    println!(
        "  [{name:<9}] id_acc={:.1}% cov={:.1}% f1={:.3} oos_far={:?} e5_calls={}/{} ({:.1}%) p50={}µs p95={}µs",
        id_acc * 100.0,
        (id_decided as f64 / id_total.max(1) as f64) * 100.0,
        f1,
        if oos_total == 0 { None } else { Some((oos_fa as f64 / oos_total as f64 * 1000.0).round() / 10.0) },
        encoder_calls,
        val.len(),
        esc_rate * 100.0,
        p50,
        p95,
    );

    json!({
        "profile": name,
        "id_total": id_total,
        "id_decided": id_decided,
        "id_correct": id_correct,
        "id_accuracy": id_acc,
        "id_coverage": id_decided as f64 / id_total.max(1) as f64,
        "macro_f1": f1,
        "oos_total": oos_total,
        "oos_false_accepts": oos_fa,
        "oos_far": if oos_total == 0 { Value::Null } else { json!(oos_fa as f64 / oos_total as f64) },
        "encoder_calls": encoder_calls,
        "escalation_rate": esc_rate,
        "e5_avoided_pct": (1.0 - esc_rate) * 100.0,
        "head_p50_micros": p50,
        "head_p95_micros": p95,
        "estimated_end_to_end_mean_ms_at_20ms_e5": (mean_us / 1000.0) + esc_rate * 20.4,
    })
}

fn run_adaptive_cascade(ds_store: &DatasetStore) -> Result<Value, Box<dyn std::error::Error>> {
    let mut ds_reports = serde_json::Map::new();
    for ds in ["banking77", "clinc150"] {
        println!("\n=== PART 1 (§16): Adaptive Cascade Profiles ({ds}) ===");
        let bundle = ds_store.load_dev_intent_bundle(ds)?;
        let cache = load_cache(ds_store, ds, &bundle.split_sha256)?;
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

        // Minimal profile learner (PrototypeLearner)
        let mut proto = PrototypeLearner::new().with_min_similarity(0.0);
        let proto_ex: Vec<LabeledExample> = train_in
            .iter()
            .map(|e| LabeledExample::new(&e.text, &e.label))
            .collect();
        proto.fit_fresh(&proto_ex);

        // Fast sparse student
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
        // Accurate dense E5 linear classifier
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

        let cal_sparse_preds: Vec<ClassifierPrediction> = bundle
            .calibration
            .iter()
            .map(|e| sparse.predict(&e.text))
            .collect();
        let cal_sparse = fit_cal(&bundle.calibration, &cal_sparse_preds);

        // Tune Balanced confidence threshold & Adaptive OOS novelty threshold strictly on calibration!
        let mut best_bal_t = 0.65f64;
        let mut best_bal_score = -1.0f64;
        for cand_t in [0.45, 0.55, 0.65, 0.72, 0.80, 0.85] {
            let mut hits = 0usize;
            let mut fast_count = 0usize;
            for (i, ex) in bundle.calibration.iter().enumerate() {
                if ex.is_oos || ex.label == "oos" {
                    continue;
                }
                let p = &cal_sparse_preds[i];
                let cp = cal_sparse.apply(p.confidence);
                let pred = if cp >= cand_t && p.margin >= 0.06 {
                    fast_count += 1;
                    p.label.as_str()
                } else {
                    ""
                };
                if pred == ex.label {
                    hits += 1;
                }
            }
            // Prefer threshold achieving high accuracy while keeping meaningful fast-exit coverage.
            let acc_frac = hits as f64 / bundle.calibration.len().max(1) as f64;
            let utility =
                acc_frac + 0.05 * (fast_count as f64 / bundle.calibration.len().max(1) as f64);
            if utility > best_bal_score && fast_count > 0 {
                best_bal_score = utility;
                best_bal_t = cand_t;
            }
        }

        let hyb_alpha = 0.25f64;
        let cal_hyb_preds: Vec<ClassifierPrediction> = bundle
            .calibration
            .iter()
            .enumerate()
            .map(|(i, e)| {
                fuse_preds(
                    &e5_clf.classes,
                    &cal_sparse_preds[i],
                    &e5_clf.predict(&cache.vectors[&e.id]),
                    hyb_alpha,
                )
            })
            .collect();
        let cal_hyb = fit_cal(&bundle.calibration, &cal_hyb_preds);
        // Pick OOS abstention confidence gate on calibration maximizing ID-recall - OOS-FA if OOS exists in cal.
        let mut best_oos_gate = 0.0f64;
        let has_oos_in_cal = bundle
            .calibration
            .iter()
            .any(|e| e.is_oos || e.label == "oos");
        if has_oos_in_cal {
            let mut best_j = -1.0f64;
            for g in [0.15, 0.25, 0.35, 0.45, 0.55, 0.65] {
                let mut id_hit = 0usize;
                let mut id_n = 0usize;
                let mut oos_fa = 0usize;
                let mut oos_n = 0usize;
                for (i, ex) in bundle.calibration.iter().enumerate() {
                    let cp = cal_hyb.apply(cal_hyb_preds[i].confidence);
                    if ex.is_oos || ex.label == "oos" {
                        oos_n += 1;
                        if cp >= g {
                            oos_fa += 1;
                        }
                    } else {
                        id_n += 1;
                        if cp >= g && cal_hyb_preds[i].label == ex.label {
                            id_hit += 1;
                        }
                    }
                }
                let j =
                    (id_hit as f64 / id_n.max(1) as f64) - (oos_fa as f64 / oos_n.max(1) as f64);
                if j > best_j {
                    best_j = j;
                    best_oos_gate = g;
                }
            }
        }

        // Run all 5 profiles on validation!
        let n = bundle.validation.len();
        let mut min_dec = Vec::with_capacity(n);
        let mut min_lat = Vec::with_capacity(n);
        let mut fast_dec = Vec::with_capacity(n);
        let mut fast_lat = Vec::with_capacity(n);
        let mut bal_dec = Vec::with_capacity(n);
        let mut bal_lat = Vec::with_capacity(n);
        let mut bal_e5 = 0usize;
        let mut acc_dec = Vec::with_capacity(n);
        let mut acc_lat = Vec::with_capacity(n);
        let mut adap_dec = Vec::with_capacity(n);
        let mut adap_lat = Vec::with_capacity(n);
        let mut adap_e5 = 0usize;

        for ex in &bundle.validation {
            let t0 = Instant::now();
            let mp = proto.predict(&ex.text);
            min_lat.push(t0.elapsed().as_micros());
            min_dec.push(if mp.abstained { None } else { Some(mp.label) });

            let t1 = Instant::now();
            let sp = sparse.predict(&ex.text);
            let s_us = t1.elapsed().as_micros();
            fast_lat.push(s_us);
            fast_dec.push(Some(sp.label.clone()));

            let t2 = Instant::now();
            let dp = e5_clf.predict(&cache.vectors[&ex.id]);
            let hp = fuse_preds(&e5_clf.classes, &sp, &dp, hyb_alpha);
            let h_us = t2.elapsed().as_micros();
            acc_lat.push(s_us + h_us);
            acc_dec.push(Some(hp.label.clone()));

            let scp = cal_sparse.apply(sp.confidence);
            if scp >= best_bal_t && sp.margin >= 0.06 {
                bal_dec.push(Some(sp.label.clone()));
                bal_lat.push(s_us);
            } else {
                bal_e5 += 1;
                bal_dec.push(Some(hp.label.clone()));
                bal_lat.push(s_us + h_us);
            }

            // Adaptive: fast path if confident AND high margin; otherwise escalate to hybrid & abstain if below OOS gate.
            if scp >= best_bal_t && sp.margin >= 0.08 {
                adap_dec.push(Some(sp.label));
                adap_lat.push(s_us);
            } else {
                adap_e5 += 1;
                let hcp = cal_hyb.apply(hp.confidence);
                if has_oos_in_cal && hcp < best_oos_gate {
                    adap_dec.push(None);
                } else {
                    adap_dec.push(Some(hp.label));
                }
                adap_lat.push(s_us + h_us);
            }
        }

        let profiles = vec![
            eval_cascade_profile("minimal", &bundle.validation, &min_dec, &min_lat, 0),
            eval_cascade_profile("fast", &bundle.validation, &fast_dec, &fast_lat, 0),
            eval_cascade_profile("balanced", &bundle.validation, &bal_dec, &bal_lat, bal_e5),
            eval_cascade_profile("accurate", &bundle.validation, &acc_dec, &acc_lat, n),
            eval_cascade_profile(
                "adaptive",
                &bundle.validation,
                &adap_dec,
                &adap_lat,
                adap_e5,
            ),
        ];

        ds_reports.insert(
            ds.to_string(),
            json!({
                "calibration_tuned_fast_conf_gate": best_bal_t,
                "calibration_tuned_oos_gate": best_oos_gate,
                "profiles": profiles,
            }),
        );
    }

    Ok(json!({
        "experiment": "v5_adaptive_cascade",
        "e5_reference_cpu_ms_per_text": 20.4,
        "datasets": ds_reports,
    }))
}

fn run_active_learning(ds_store: &DatasetStore) -> Result<Value, Box<dyn std::error::Error>> {
    let mut ds_reports = serde_json::Map::new();
    let seeds = [11u64, 23, 37];
    let strategies = [
        ActiveQueryStrategy::Random,
        ActiveQueryStrategy::Uncertainty,
        ActiveQueryStrategy::Margin,
        ActiveQueryStrategy::Diversity,
        ActiveQueryStrategy::RepresentativeCluster,
        ActiveQueryStrategy::HybridUncertaintyDiversity,
    ];

    for ds in ["banking77", "clinc150"] {
        println!("\n=== PART 2 (§17): Active Learning Study ({ds}) ===");
        let bundle: DevDatasetBundle = ds_store.load_dev_intent_bundle(ds)?;
        let cache = load_cache(ds_store, ds, &bundle.split_sha256)?;
        let all_train: Vec<&IntentExample> = bundle
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let val_id: Vec<&IntentExample> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let n_classes = bundle.taxonomy().len();
        let target_totals: Vec<usize> = [2usize, 4, 6, 8, 12, 16]
            .iter()
            .map(|&k| k * n_classes)
            .collect();

        let mut strat_map = serde_json::Map::new();
        for &strat in &strategies {
            let mut per_step_accs: Vec<Vec<f64>> = vec![Vec::new(); target_totals.len()];
            let mut per_step_f1s: Vec<Vec<f64>> = vec![Vec::new(); target_totals.len()];

            for &seed in &seeds {
                let (init_seed, _) = bundle.sample_balanced_train(seed, 2);
                let mut labeled_ids: BTreeSet<String> =
                    init_seed.iter().map(|e| e.id.clone()).collect();
                let mut labeled_idx: Vec<usize> = all_train
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| labeled_ids.contains(&e.id))
                    .map(|(i, _)| i)
                    .collect();

                for (step_i, &_target_n) in target_totals.iter().enumerate() {
                    let cur_embs: Vec<Vec<f32>> = labeled_idx
                        .iter()
                        .map(|&i| cache.vectors[&all_train[i].id].clone())
                        .collect();
                    let cur_labels: Vec<&str> = labeled_idx
                        .iter()
                        .map(|&i| all_train[i].label.as_str())
                        .collect();

                    let clf = DenseLinearClassifier::fit(
                        &cur_embs,
                        &cur_labels,
                        &LinearTrainConfig {
                            c_reg: 4.0,
                            epochs: 40,
                            learning_rate: 0.04,
                            batch_size: 64,
                            seed,
                        },
                    );
                    let mut val_truths = Vec::with_capacity(val_id.len());
                    let mut val_preds: Vec<Option<&str>> = Vec::with_capacity(val_id.len());
                    let mut hits = 0usize;
                    let mut chosen_labels = Vec::with_capacity(val_id.len());
                    for ex in &val_id {
                        let pred = clf.predict(&cache.vectors[&ex.id]);
                        if pred.label == ex.label {
                            hits += 1;
                        }
                        val_truths.push(ex.label.as_str());
                        chosen_labels.push(pred.label);
                    }
                    for l in &chosen_labels {
                        val_preds.push(Some(l.as_str()));
                    }
                    per_step_accs[step_i].push(hits as f64 / val_id.len().max(1) as f64);
                    per_step_f1s[step_i].push(macro_f1(&val_truths, &val_preds));

                    // Query next batch if more rounds remain.
                    if let Some(&next_target) = target_totals.get(step_i + 1) {
                        let need = next_target.saturating_sub(labeled_idx.len());
                        if need > 0 {
                            // Deterministically hash-order candidate pool across ALL classes before capping.
                            let mut keyed: Vec<(u64, usize)> = all_train
                                .iter()
                                .enumerate()
                                .filter(|(_, e)| !labeled_ids.contains(&e.id))
                                .map(|(i, _)| {
                                    let mut x = (i as u64).wrapping_mul(0x9e3779b97f4a7c15) ^ seed;
                                    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
                                    (x ^ (x >> 27), i)
                                })
                                .collect();
                            keyed.sort_unstable();
                            let cand_indices: Vec<usize> =
                                keyed.into_iter().take(4000).map(|x| x.1).collect();
                            let pool_vecs: Vec<Vec<f32>> = cand_indices
                                .iter()
                                .map(|&i| cache.vectors[&all_train[i].id].clone())
                                .collect();
                            let pool_probs: Vec<Vec<f64>> = pool_vecs
                                .iter()
                                .map(|v| softmax_f64(&clf.logits(v)))
                                .collect();
                            let picked = select_active_batch(
                                strat,
                                &cand_indices,
                                &pool_probs,
                                &pool_vecs,
                                &cur_embs,
                                need,
                                seed + step_i as u64,
                            );
                            for idx in picked {
                                if labeled_ids.insert(all_train[idx].id.clone()) {
                                    labeled_idx.push(idx);
                                }
                            }
                        }
                    }
                }
            }

            let step_rows: Vec<Value> = target_totals
                .iter()
                .enumerate()
                .map(|(i, &tot)| {
                    let mean_a = per_step_accs[i].iter().sum::<f64>() / seeds.len() as f64;
                    let mean_f = per_step_f1s[i].iter().sum::<f64>() / seeds.len() as f64;
                    json!({
                        "total_labels": tot,
                        "mean_per_class": tot as f64 / n_classes as f64,
                        "val_accuracy_mean": mean_a,
                        "macro_f1_mean": mean_f,
                    })
                })
                .collect();
            let last = step_rows.last().unwrap();
            println!(
                "  {:<28} 2-shot={:.1}% -> 16-shot({} labels)={:.1}% (F1 {:.3})",
                strat.as_str(),
                step_rows[0]["val_accuracy_mean"].as_f64().unwrap() * 100.0,
                target_totals.last().unwrap(),
                last["val_accuracy_mean"].as_f64().unwrap() * 100.0,
                last["macro_f1_mean"].as_f64().unwrap(),
            );
            strat_map.insert(strat.as_str().to_string(), Value::Array(step_rows));
        }

        ds_reports.insert(
            ds.to_string(),
            json!({
                "taxonomy_size": n_classes,
                "seeds": seeds,
                "strategies": strat_map,
            }),
        );
    }

    Ok(json!({
        "experiment": "v5_active_learning",
        "datasets": ds_reports,
    }))
}

fn write_json(path: &str, v: &Value) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(p) = Path::new(path).parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(v)?)?;
    println!("wrote {path}");
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ds_store = DatasetStore::from_env();
    let mode = std::env::args().nth(1).unwrap_or_else(|| "all".to_string());
    if mode == "all" || mode == "cascade" {
        let cascade = run_adaptive_cascade(&ds_store)?;
        write_json("data/audit/v5/v5-adaptive-cascade.json", &cascade)?;
    }
    if mode == "all" || mode == "active" {
        let active = run_active_learning(&ds_store)?;
        write_json("data/audit/v5/v5-active-learning.json", &active)?;
    }
    Ok(())
}
