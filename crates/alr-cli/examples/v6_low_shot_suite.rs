//! V6 P1 Runner (§9 Low-Shot Learning Breakthrough).
//!
//! Runs strictly on `dev_export` (`train` gold seed + remaining `train` unlabeled pool + `validation`).
//! Compares 7 strategies across budgets `[1, 3, 5, 10, 20, 50]` and 3 seeds `[11, 23, 37]` on
//! Banking77 and CLINC150 without touching `final_test`.

use alr_models::external_datasets::{sha256_seeded, DatasetStore, IntentExample};
use alr_models::low_shot::{run_low_shot_comparison, LowShotRunMetrics};
use serde::Deserialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const BUDGETS: [usize; 6] = [1, 3, 5, 10, 20, 50];
const SEEDS: [u64; 3] = [11, 23, 37];

#[derive(Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

fn sample_per_class_up_to<'a>(
    train: &'a [IntentExample],
    seed: u64,
    cap: usize,
) -> (Vec<&'a IntentExample>, Vec<&'a IntentExample>) {
    let mut by_lbl: BTreeMap<&str, Vec<&'a IntentExample>> = BTreeMap::new();
    for ex in train {
        if ex.is_oos || ex.label == "oos" {
            continue;
        }
        by_lbl.entry(ex.label.as_str()).or_default().push(ex);
    }
    let mut gold = Vec::new();
    let mut pool = Vec::new();
    for (_lbl, mut group) in by_lbl {
        group.sort_by(|a, b| {
            let ha = sha256_seeded(seed, &a.text);
            let hb = sha256_seeded(seed, &b.text);
            ha.cmp(&hb).then_with(|| a.id.cmp(&b.id))
        });
        let take_n = cap.min(group.len());
        for (i, ex) in group.into_iter().enumerate() {
            if i < take_n {
                gold.push(ex);
            } else {
                pool.push(ex);
            }
        }
    }
    (gold, pool)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== V6 P1: Low-Shot Learning & Selective Distillation (§9) ===");
    let arg_mode = std::env::args().nth(1).unwrap_or_else(|| "all".to_string());
    let quick = arg_mode == "quick";
    let datasets: &[&str] = if quick {
        &["banking77"]
    } else {
        &["banking77", "clinc150"]
    };
    let budgets: &[usize] = if quick { &[5, 10] } else { &BUDGETS };
    let seeds: &[u64] = if quick { &[11] } else { &SEEDS };

    let ds_store = DatasetStore::from_env();
    let mut ds_reports = BTreeMap::new();

    for &ds in datasets {
        let bundle = ds_store.load_dev_intent_bundle(ds)?;
        let cache_raw =
            std::fs::read_to_string(ds_store.dev_export_dir(ds).join("e5_small_dev_cache.json"))?;
        let cache: EmbeddingCache = serde_json::from_str(&cache_raw)?;
        if cache.split_sha256 != bundle.split_sha256 {
            return Err("cache hash mismatch".into());
        }

        let val_in: Vec<&IntentExample> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let val_texts: Vec<&str> = val_in.iter().map(|e| e.text.as_str()).collect();
        let val_labels: Vec<&str> = val_in.iter().map(|e| e.label.as_str()).collect();
        let val_embs: Vec<Vec<f32>> = val_in
            .iter()
            .map(|e| cache.vectors[&e.id].clone())
            .collect();

        let mut all_runs: Vec<LowShotRunMetrics> = Vec::new();
        let mut budget_summaries = Vec::new();

        for &budget in budgets {
            let mut per_strat: BTreeMap<String, Vec<LowShotRunMetrics>> = BTreeMap::new();
            let mut eff_gold_sum = 0usize;
            for &seed in seeds {
                let (gold, pool) = sample_per_class_up_to(&bundle.train, seed, budget);
                eff_gold_sum += gold.len();
                let gold_ids: BTreeSet<&str> = gold.iter().map(|e| e.id.as_str()).collect();
                assert!(pool.iter().all(|e| !gold_ids.contains(e.id.as_str())));

                let gold_texts: Vec<&str> = gold.iter().map(|e| e.text.as_str()).collect();
                let gold_labels: Vec<&str> = gold.iter().map(|e| e.label.as_str()).collect();
                let gold_embs: Vec<Vec<f32>> =
                    gold.iter().map(|e| cache.vectors[&e.id].clone()).collect();

                let pool_texts: Vec<&str> = pool.iter().map(|e| e.text.as_str()).collect();
                let pool_truth: Vec<&str> = pool.iter().map(|e| e.label.as_str()).collect();
                let pool_embs: Vec<Vec<f32>> =
                    pool.iter().map(|e| cache.vectors[&e.id].clone()).collect();

                let metrics = run_low_shot_comparison(
                    budget,
                    seed,
                    &gold_texts,
                    &gold_labels,
                    &gold_embs,
                    &pool_texts,
                    &pool_truth,
                    &pool_embs,
                    &val_texts,
                    &val_labels,
                    &val_embs,
                );
                for m in metrics {
                    per_strat
                        .entry(m.strategy.clone())
                        .or_default()
                        .push(m.clone());
                    all_runs.push(m);
                }
            }

            let mut agg_rows = Vec::new();
            println!(
                "\n  [{ds}] budget={budget} (mean gold={:.0}):",
                eff_gold_sum as f64 / seeds.len() as f64
            );
            for (strat, rows) in &per_strat {
                let n = rows.len() as f64;
                let mean = |f: fn(&LowShotRunMetrics) -> f64| -> f64 {
                    rows.iter().map(f).sum::<f64>() / n
                };
                let stu_acc = mean(|r| r.student_val_accuracy);
                let teach_acc = mean(|r| r.teacher_val_accuracy);
                let gain = mean(|r| r.distillation_gain_vs_sup);
                let p_prec = mean(|r| r.pseudo_precision);
                let p_acc = mean(|r| r.pseudo_accepted as f64);
                let p_cov = mean(|r| r.per_class_pseudo_coverage);
                let t_ms = mean(|r| r.train_ms);
                let neg_cnt = rows.iter().filter(|r| r.negative_transfer).count();
                println!(
                    "    {:<30} stu={:.2}% teach={:.2}% gain={:+.2}% pseudo={:.0} (prec={:.1}%, cls_cov={:.1}%) ms={:.0} neg={neg_cnt}/{}",
                    strat,
                    stu_acc * 100.0,
                    teach_acc * 100.0,
                    gain * 100.0,
                    p_acc,
                    p_prec * 100.0,
                    p_cov * 100.0,
                    t_ms,
                    rows.len(),
                );
                agg_rows.push(json!({
                    "strategy": strat,
                    "teacher_val_accuracy": teach_acc,
                    "student_val_accuracy": stu_acc,
                    "distillation_gain_vs_sup": gain,
                    "pseudo_accepted": p_acc,
                    "pseudo_precision": p_prec,
                    "per_class_pseudo_coverage": p_cov,
                    "train_ms": t_ms,
                    "negative_transfer_runs": neg_cnt,
                }));
            }
            budget_summaries.push(json!({
                "requested_shots_per_class": budget,
                "mean_gold_examples": eff_gold_sum as f64 / seeds.len() as f64,
                "strategies": agg_rows,
            }));
        }

        ds_reports.insert(
            ds.to_string(),
            json!({
                "budgets": budget_summaries,
                "raw_runs": all_runs,
            }),
        );
    }

    let report = json!({
        "experiment": "v6_p1_low_shot_selective_distillation",
        "budgets": budgets,
        "seeds": seeds,
        "datasets": ds_reports,
    });
    let out = Path::new("data/audit/v6/v6-low-shot-distillation.json");
    if let Some(p) = out.parent() {
        std::fs::create_dir_all(p)?;
    }
    std::fs::write(out, serde_json::to_vec_pretty(&report)?)?;
    println!("wrote {}", out.display());
    Ok(())
}
