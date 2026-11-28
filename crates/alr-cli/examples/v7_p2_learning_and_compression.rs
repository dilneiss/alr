//! Phase 2 Continual Learning V2, 5-Seed Low-Shot KD, Drift & Governed Non-Blocking Shadow Lifecycle,
//! Memory-Bounded Retention (64 KiB..64 MiB), and Compression V2 (ALRCS2) Benchmark Runner.
//!
//! Strictly uses `dev_export` (`train`, `calibration`, `validation`); never touches `sealed_final` or `final_test`.

#[cfg(feature = "onnx")]
use alr_models::classifiers::DenseLinearClassifier;
use alr_models::classifiers::{
    ContinualTrainSpec, LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::cognitive::ConfusionMatrix;
use alr_models::compiled_store::CompiledSkillStore;
use alr_models::compression::{CompressedSparseClassifier, CompressionPrecision, CompressionSpec};
use alr_models::compression_v2::{
    process_peak_rss_bytes, CompressedSparseV2, CompressionV2Spec, QuantModeV2,
};
use alr_models::continuous_learning::{
    evaluate_shadow_promotion, ApproverRole, ConcurrentSkillRegistry, GovernanceActor,
    PromotionCriteria, ShadowComparisonEvidence,
};
use alr_models::decision_runtime::RiskClass;
use alr_models::drift::{
    evaluate_drift_recovery, DriftAction, DriftBaseline, DriftConfig, DriftDetector,
    DriftObservation, DriftSeverity, ShadowRecoveryValidation,
};
use alr_models::external_datasets::{DatasetStore, DevDatasetBundle, IntentExample};
use alr_models::hierarchical::TaxonomyHierarchy;
use alr_models::learner::{BoundedExampleStore, EvictionPolicy, LabeledExample, PrototypeLearner};
use alr_models::low_shot::{run_low_shot_comparison, LowShotRunMetrics};
#[cfg(feature = "onnx")]
use alr_semantic::{E5OnnxEncoder, ModelStore};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn mean_std(vals: &[f64]) -> (f64, f64) {
    if vals.is_empty() {
        return (0.0, 0.0);
    }
    let m = vals.iter().sum::<f64>() / vals.len() as f64;
    let var = vals.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / vals.len() as f64;
    (m, var.sqrt())
}

const DOMAIN_BATCHES: [&[&str]; 5] = [
    &["banking", "credit_cards"],
    &["work", "travel"],
    &["home", "kitchen_and_dining"],
    &["auto_and_commute", "utility"],
    &["small_talk", "meta"],
];

const SEEDS_5: [u64; 5] = [11, 23, 37, 41, 59];

#[derive(Deserialize)]
struct EmbeddingCache {
    split_sha256: String,
    vectors: BTreeMap<String, Vec<f32>>,
}

fn percentile_u128(sorted: &[u128], pct: usize) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    sorted[((sorted.len() - 1) * pct) / 100]
}

fn eval_sparse_acc(
    clf: &SparseLinearClassifier,
    val_seen: &[&IntentExample],
    val_b0: &[&IntentExample],
    val_oos: &[&IntentExample],
    conf_gate: f64,
) -> (f64, f64, f64, f64, u128) {
    let mut ok = 0usize;
    let mut dec = 0usize;
    let mut lats = Vec::with_capacity(val_seen.len());
    for ex in val_seen {
        let t0 = Instant::now();
        let p = clf.predict(&ex.text);
        lats.push(t0.elapsed().as_micros());
        if p.confidence >= conf_gate {
            dec += 1;
        }
        if p.label == ex.label {
            ok += 1;
        }
    }
    let b0_ok = val_b0
        .iter()
        .filter(|e| clf.predict(&e.text).label == e.label)
        .count();
    let oos_fa = val_oos
        .iter()
        .filter(|e| clf.predict(&e.text).confidence >= conf_gate)
        .count();
    lats.sort_unstable();
    (
        ok as f64 / val_seen.len().max(1) as f64,
        dec as f64 / val_seen.len().max(1) as f64,
        b0_ok as f64 / val_b0.len().max(1) as f64,
        oos_fa as f64 / val_oos.len().max(1) as f64,
        percentile_u128(&lats, 50),
    )
}

struct ContinualSeedOutcome {
    final_acc: f64,
    full_upper_acc: f64,
    gap_vs_full: f64,
    b0_acc: f64,
    b0_forgetting: f64,
    oracle_queries: usize,
    total_arrivals: usize,
    oracle_reduction: f64,
    per_batch_summary: Vec<Value>,
}

fn run_alr_continual_v2_seed(
    clinc: &DevDatasetBundle,
    hierarchy: &TaxonomyHierarchy,
    cache: &EmbeddingCache,
    seed: u64,
    replay_bytes_cap: usize,
    replay_items_cap: usize,
    full_baselines: Option<&[f64; 5]>,
) -> ContinualSeedOutcome {
    let b0_domains: BTreeSet<&str> = DOMAIN_BATCHES[0].iter().copied().collect();
    let mut cumulative_domains: BTreeSet<&str> = BTreeSet::new();
    let mut store =
        BoundedExampleStore::new(replay_items_cap, EvictionPolicy::ClassBalancedReservoir)
            .with_max_bytes(replay_bytes_cap)
            .with_min_per_label_floor(14);
    let mut active_clf: Option<SparseLinearClassifier> = None;
    let mut e5_sums: BTreeMap<String, (Vec<f32>, usize)> = BTreeMap::new();
    let mut oracle_queries = 0usize;
    let mut total_arrivals = 0usize;
    let mut b0_initial: Option<f64> = None;
    let mut per_batch_summary = Vec::new();
    let mut final_acc = 0.0;
    let mut final_b0 = 0.0;

    for (batch_idx, &domains) in DOMAIN_BATCHES.iter().enumerate() {
        let dom_set: BTreeSet<&str> = domains.iter().copied().collect();
        for &d in domains {
            cumulative_domains.insert(d);
        }
        let mut batch_train: Vec<&IntentExample> = clinc
            .train
            .iter()
            .filter(|e| {
                !e.is_oos && e.label != "oos" && dom_set.contains(hierarchy.domain_of(&e.label))
            })
            .collect();
        // Interleave domain arrivals deterministically (real production arrivals are not sorted alphabetically by label!)
        {
            let mut shuf = seed ^ ((batch_idx as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            for i in (1..batch_train.len()).rev() {
                shuf = shuf
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let j = ((shuf >> 32) as usize) % (i + 1);
                batch_train.swap(i, j);
            }
        }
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

        // Stream arrivals cleanly in micro-chunks (100 arrivals/chunk using incremental E5 centroid sums
        // + active Sparse student so once an intent stabilizes >= 4 exemplars, clear paraphrases bypass oracle calls).
        let mut batch_oracle = 0usize;
        let mut batch_self_labeled = 0usize;
        for chunk in batch_train.chunks(100) {
            let norm_protos: Vec<(String, Vec<f32>)> = e5_sums
                .iter()
                .filter(|(_, (_, cnt))| *cnt >= 4)
                .map(|(lbl, (sum, _))| {
                    let norm = sum.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-8);
                    (lbl.clone(), sum.iter().map(|v| v / norm).collect())
                })
                .collect();

            for ex in chunk {
                total_arrivals += 1;
                let sparse_pred = active_clf.as_ref().map(|m| m.predict(&ex.text));
                let e5_proto_pred = if !norm_protos.is_empty() {
                    cache.vectors.get(&ex.id).map(|emb| {
                        let mut best_l = String::new();
                        let mut best_s = f64::NEG_INFINITY;
                        let mut second_s = f64::NEG_INFINITY;
                        for (lbl, cvec) in &norm_protos {
                            let dot: f32 = emb.iter().zip(cvec.iter()).map(|(a, b)| a * b).sum();
                            let d = dot as f64;
                            if d > best_s {
                                second_s = best_s;
                                best_s = d;
                                best_l = lbl.clone();
                            } else if d > second_s {
                                second_s = d;
                            }
                        }
                        (best_l, best_s, (best_s - second_s).max(0.0))
                    })
                } else {
                    None
                };

                let auto_accept = match (&sparse_pred, &e5_proto_pred) {
                    (Some(sp), Some((el, esim, emar))) => {
                        (!sp.abstained
                            && sp.label == *el
                            && sp.confidence >= 0.40
                            && *esim >= 0.77
                            && *emar >= 0.018)
                            || (*esim >= 0.815 && *emar >= 0.028)
                    }
                    (None, Some((_, esim, emar))) => *esim >= 0.81 && *emar >= 0.025,
                    (Some(sp), None) => !sp.abstained && sp.confidence >= 0.78 && sp.margin >= 0.30,
                    (None, None) => false,
                };
                if auto_accept {
                    let lbl = e5_proto_pred
                        .map(|p| p.0)
                        .unwrap_or_else(|| sparse_pred.map(|p| p.label).unwrap_or_default());
                    if !lbl.is_empty() {
                        batch_self_labeled += 1;
                        store.insert(LabeledExample::new(&ex.text, lbl));
                    }
                } else {
                    oracle_queries += 1;
                    batch_oracle += 1;
                    store.insert(LabeledExample::new(&ex.text, &ex.label));
                    if let Some(vec) = cache.vectors.get(&ex.id) {
                        let entry = e5_sums
                            .entry(ex.label.clone())
                            .or_insert_with(|| (vec![0.0f32; vec.len()], 0));
                        for (s, &x) in entry.0.iter_mut().zip(vec.iter()) {
                            *s += x;
                        }
                        entry.1 += 1;
                    }
                }
            }
        }

        // End-of-batch consolidation with EWC + LwF + balanced class weighting over bounded store.
        let t_tr = Instant::now();
        let stored = store.examples();
        let texts: Vec<&str> = stored.iter().map(|e| e.text.as_str()).collect();
        let labels: Vec<&str> = stored.iter().map(|e| e.label.as_str()).collect();
        let cfg = LinearTrainConfig {
            c_reg: 5.0,
            epochs: if batch_idx == 0 { 26 } else { 20 },
            learning_rate: 0.14,
            batch_size: (texts.len() / 16).clamp(32, 128),
            seed: seed + batch_idx as u64,
        };
        let consolidated = SparseLinearClassifier::fit_continual_ewc(
            &texts,
            &labels,
            SparseFeatureConfig::word_and_char_student(),
            &cfg,
            &ContinualTrainSpec {
                prev_model: active_clf.as_ref(),
                ewc_lambda: 0.20,
                soft_alpha: 0.12,
                temperature: 2.0,
                sample_weights: None,
            },
        );
        let train_ms = t_tr.elapsed().as_secs_f64() * 1000.0;
        let (acc, cov, b0_acc, oos_far, p50_us) =
            eval_sparse_acc(&consolidated, &val_seen, &val_b0, &val_oos, 0.50);
        let b0_init = *b0_initial.get_or_insert(b0_acc);
        final_acc = acc;
        final_b0 = b0_acc;
        let upper_acc = full_baselines.map(|u| u[batch_idx]).unwrap_or(acc);
        active_clf = Some(consolidated);
        per_batch_summary.push(json!({
            "batch": batch_idx,
            "cumulative_intents": cumulative_domains.len() * 15,
            "acc": acc,
            "full_upper_acc": upper_acc,
            "gap_vs_full_pp": (upper_acc - acc) * 100.0,
            "cov": cov,
            "b0_acc": b0_acc,
            "b0_forgetting": (b0_init - b0_acc).max(0.0),
            "oos_far": oos_far,
            "batch_oracle_queries": batch_oracle,
            "batch_self_labeled": batch_self_labeled,
            "cumulative_oracle_queries": oracle_queries,
            "cumulative_arrivals": total_arrivals,
            "replay_items": store.len(),
            "replay_bytes": store.estimated_bytes(),
            "train_ms": train_ms,
            "p50_us": p50_us,
        }));
    }

    let full_upper_acc = full_baselines.map(|u| u[4]).unwrap_or(final_acc);
    let b0_init = b0_initial.unwrap_or(final_b0);
    ContinualSeedOutcome {
        final_acc,
        full_upper_acc,
        gap_vs_full: (full_upper_acc - final_acc).max(0.0),
        b0_acc: final_b0,
        b0_forgetting: (b0_init - final_b0).max(0.0),
        oracle_queries,
        total_arrivals,
        oracle_reduction: 1.0 - (oracle_queries as f64 / total_arrivals.max(1) as f64),
        per_batch_summary,
    }
}

fn fit_sparse_baseline(items: &[(&str, &str)], seed: u64) -> SparseLinearClassifier {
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

fn sample_per_class_seed<'a>(
    train: &'a [IntentExample],
    seed: u64,
    shots: usize,
    pool_per_class_cap: Option<usize>,
) -> (Vec<&'a IntentExample>, Vec<&'a IntentExample>) {
    let mut by_lbl: BTreeMap<&str, Vec<&'a IntentExample>> = BTreeMap::new();
    for ex in train {
        if !ex.is_oos && ex.label != "oos" {
            by_lbl.entry(ex.label.as_str()).or_default().push(ex);
        }
    }
    let mut gold = Vec::new();
    let mut pool = Vec::new();
    for (ci, (_, mut items)) in by_lbl.into_iter().enumerate() {
        let mut s = seed ^ ((ci as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15));
        for i in (1..items.len()).rev() {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let j = ((s >> 32) as usize) % (i + 1);
            items.swap(i, j);
        }
        let k = shots.min(items.len());
        gold.extend(items[..k].iter().copied());
        let p_end = match pool_per_class_cap {
            Some(cap) => (k + cap).min(items.len()),
            None => items.len(),
        };
        pool.extend(items[k..p_end].iter().copied());
    }
    (gold, pool)
}

fn run_p2_learning(
    _ds: &DatasetStore,
    b77: &DevDatasetBundle,
    clinc: &DevDatasetBundle,
    b77_cache: &EmbeddingCache,
    clinc_cache: &EmbeddingCache,
) -> Result<Value, Box<dyn std::error::Error>> {
    println!("=== V7 Phase 2.1: Continual Learning V2, 5-Seed KD, Drift & Shadow Governance ===");
    let hierarchy = TaxonomyHierarchy::clinc150_official();

    // 1. Compute full-retraining upper bound & standard V6 reference strategies on seed 11.
    let b0_domains: BTreeSet<&str> = DOMAIN_BATCHES[0].iter().copied().collect();
    let mut cum_domains: BTreeSet<&str> = BTreeSet::new();
    let mut cum_train: Vec<&IntentExample> = Vec::new();
    let mut static_clf: Option<SparseLinearClassifier> = None;
    let mut replay_v6_store =
        BoundedExampleStore::new(2_400, EvictionPolicy::ClassBalancedReservoir)
            .with_max_bytes(512 * 1024)
            .with_min_per_label_floor(4);
    let mut proto_learner = PrototypeLearner::new().with_min_similarity(0.18);
    let mut full_accs = [0.0f64; 5];
    let mut baseline_batch_rows = Vec::new();
    let mut init_b0: BTreeMap<&str, f64> = BTreeMap::new();

    for (batch_idx, &domains) in DOMAIN_BATCHES.iter().enumerate() {
        let dom_set: BTreeSet<&str> = domains.iter().copied().collect();
        for &d in domains {
            cum_domains.insert(d);
        }
        let batch_train: Vec<&IntentExample> = clinc
            .train
            .iter()
            .filter(|e| {
                !e.is_oos && e.label != "oos" && dom_set.contains(hierarchy.domain_of(&e.label))
            })
            .collect();
        cum_train.extend(batch_train.iter().copied());
        let val_seen: Vec<&IntentExample> = clinc
            .validation
            .iter()
            .filter(|e| {
                !e.is_oos && e.label != "oos" && cum_domains.contains(hierarchy.domain_of(&e.label))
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

        let b_pairs: Vec<(&str, &str)> = batch_train
            .iter()
            .map(|e| (e.text.as_str(), e.label.as_str()))
            .collect();
        if static_clf.is_none() {
            static_clf = Some(fit_sparse_baseline(&b_pairs, 11));
        }
        let (st_a, _, st_b0, st_f, _) = eval_sparse_acc(
            static_clf.as_ref().unwrap(),
            &val_seen,
            &val_b0,
            &val_oos,
            0.50,
        );
        let st_i = *init_b0.entry("static").or_insert(st_b0);

        let full_pairs: Vec<(&str, &str)> = cum_train
            .iter()
            .map(|e| (e.text.as_str(), e.label.as_str()))
            .collect();
        let mut full_cfg_epochs = 20usize;
        if full_pairs.len() > 9000 {
            full_cfg_epochs = 18;
        }
        let full_clf = SparseLinearClassifier::fit(
            &full_pairs.iter().map(|x| x.0).collect::<Vec<_>>(),
            &full_pairs.iter().map(|x| x.1).collect::<Vec<_>>(),
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: full_cfg_epochs,
                learning_rate: 0.14,
                batch_size: (full_pairs.len() / 16).clamp(32, 128),
                seed: 11 + batch_idx as u64,
            },
        );
        let (fu_a, _, fu_b0, fu_f, _) =
            eval_sparse_acc(&full_clf, &val_seen, &val_b0, &val_oos, 0.50);
        let fu_i = *init_b0.entry("full").or_insert(fu_b0);
        full_accs[batch_idx] = fu_a;

        let inc_clf = fit_sparse_baseline(&b_pairs, 23 + batch_idx as u64);
        let (in_a, _, in_b0, in_f, _) =
            eval_sparse_acc(&inc_clf, &val_seen, &val_b0, &val_oos, 0.50);
        let in_i = *init_b0.entry("inc").or_insert(in_b0);

        let proto_ex: Vec<LabeledExample> = batch_train
            .iter()
            .map(|e| LabeledExample::new(&e.text, &e.label))
            .collect();
        proto_learner.fit(&proto_ex);
        let pr_ok = val_seen
            .iter()
            .filter(|e| {
                let p = proto_learner.predict(&e.text);
                !p.abstained && p.label == e.label
            })
            .count();
        let pr_b0 = val_b0
            .iter()
            .filter(|e| {
                let p = proto_learner.predict(&e.text);
                !p.abstained && p.label == e.label
            })
            .count() as f64
            / val_b0.len().max(1) as f64;
        let pr_i = *init_b0.entry("proto").or_insert(pr_b0);

        for ex in &batch_train {
            replay_v6_store.insert(LabeledExample::new(&ex.text, &ex.label));
        }
        let rv_ex = replay_v6_store.examples();
        let rv_pairs: Vec<(&str, &str)> = rv_ex
            .iter()
            .map(|e| (e.text.as_str(), e.label.as_str()))
            .collect();
        let rv_clf = fit_sparse_baseline(&rv_pairs, 37 + batch_idx as u64);
        let (rv_a, _, rv_b0, rv_f, _) =
            eval_sparse_acc(&rv_clf, &val_seen, &val_b0, &val_oos, 0.50);
        let rv_i = *init_b0.entry("replay_v6").or_insert(rv_b0);

        baseline_batch_rows.push(json!({
            "batch": batch_idx,
            "1_static_classifier": { "acc": st_a, "b0_forgetting": (st_i - st_b0).max(0.0), "oos_far": st_f },
            "2_full_retraining_upper_bound": { "acc": fu_a, "b0_acc": fu_b0, "b0_forgetting": (fu_i - fu_b0).max(0.0), "oos_far": fu_f },
            "3_incremental_current_only": { "acc": in_a, "b0_forgetting": (in_i - in_b0).max(0.0), "oos_far": in_f },
            "4_prototype_learner": { "acc": pr_ok as f64 / val_seen.len().max(1) as f64, "b0_forgetting": (pr_i - pr_b0).max(0.0) },
            "5_replay_buffer_512kib": { "acc": rv_a, "b0_acc": rv_b0, "b0_forgetting": (rv_i - rv_b0).max(0.0), "oos_far": rv_f },
        }));
    }

    // 2. Run 5-seed Continual Learning V2 (EWC + LwF + Streaming Active Oracle, 2.0 MiB replay cap).
    let mut seed_runs = Vec::new();
    for &s in &SEEDS_5 {
        let res = run_alr_continual_v2_seed(
            clinc,
            &hierarchy,
            clinc_cache,
            s,
            2 * 1024 * 1024,
            9_000,
            Some(&full_accs),
        );
        println!(
            "  [CL-V2 seed={s}] Acc={:.2}% (Full={:.2}%, gap={:.2}pp) | B0_Forget={:.2}% | Oracle={}/{} ({:.1}% reduction)",
            res.final_acc * 100.0,
            res.full_upper_acc * 100.0,
            res.gap_vs_full * 100.0,
            res.b0_forgetting * 100.0,
            res.oracle_queries,
            res.total_arrivals,
            res.oracle_reduction * 100.0,
        );
        seed_runs.push(res);
    }
    let accs_5: Vec<f64> = seed_runs.iter().map(|r| r.final_acc).collect();
    let gaps_5: Vec<f64> = seed_runs.iter().map(|r| r.gap_vs_full).collect();
    let forgets_5: Vec<f64> = seed_runs.iter().map(|r| r.b0_forgetting).collect();
    let reds_5: Vec<f64> = seed_runs.iter().map(|r| r.oracle_reduction).collect();
    let (acc_mean, acc_std) = mean_std(&accs_5);
    let (gap_mean, gap_std) = mean_std(&gaps_5);
    let (fgt_mean, fgt_std) = mean_std(&forgets_5);
    let (red_mean, red_std) = mean_std(&reds_5);

    // 3. Real E5 ONNX Oracle Continual Mode (live CPU E5OnnxEncoder labels incoming uncertain examples without touching gold train labels beyond a 10-shot bootstrap!)
    #[cfg(feature = "onnx")]
    let real_oracle_res: Option<Value> = {
        let store = ModelStore::from_env();
        let e5_live = E5OnnxEncoder::load(&store, "e5-small", 4)?;
        let _ = e5_live.encode_query("warmup continual oracle")?;
        // Use Banking77 validation/train bootstrap (10 gold shots/class on batch_train -> E5 teacher annotates remainder of arriving unlabeled stream using real ONNX CPU calls).
        let (seed_gold, _) = sample_per_class_seed(&clinc.train, 11, 10, None);
        let mut boot_embs = Vec::with_capacity(seed_gold.len());
        let mut boot_lbls = Vec::with_capacity(seed_gold.len());
        for ex in &seed_gold {
            boot_embs.push(clinc_cache.vectors[&ex.id].clone());
            boot_lbls.push(ex.label.as_str());
        }
        let mut e5_proto_map: BTreeMap<String, Vec<f32>> = BTreeMap::new();
        for ex in &seed_gold {
            let v = &clinc_cache.vectors[&ex.id];
            let slot = e5_proto_map
                .entry(ex.label.clone())
                .or_insert_with(|| vec![0.0f32; v.len()]);
            for (s, &x) in slot.iter_mut().zip(v.iter()) {
                *s += x;
            }
        }
        let real_protos: Vec<(String, Vec<f32>)> = e5_proto_map
            .into_iter()
            .map(|(k, mut s)| {
                let n = s.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-8);
                for x in &mut s {
                    *x /= n;
                }
                (k, s)
            })
            .collect();
        let e5_oracle = DenseLinearClassifier::fit(
            &boot_embs,
            &boot_lbls,
            &LinearTrainConfig {
                c_reg: 8.0,
                epochs: 35,
                learning_rate: 0.08,
                batch_size: 64,
                seed: 11,
            },
        );
        let mut real_store =
            BoundedExampleStore::new(9_000, EvictionPolicy::ClassBalancedReservoir)
                .with_max_bytes(2 * 1024 * 1024)
                .with_min_per_label_floor(14);
        for ex in &seed_gold {
            real_store.insert(LabeledExample::new(&ex.text, &ex.label));
        }
        let seed_ids: BTreeSet<&str> = seed_gold.iter().map(|e| e.id.as_str()).collect();
        let mut live_onnx_calls = 0usize;
        let mut accepted_pseudo = 0usize;
        let mut agreed_with_gold_posthoc = 0usize;
        let sample_stream: Vec<&IntentExample> = clinc
            .train
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos" && !seed_ids.contains(e.id.as_str()))
            .take(300)
            .collect();
        let t_real = Instant::now();
        for ex in &sample_stream {
            let emb = e5_live.encode_query(&ex.text)?;
            live_onnx_calls += 1;
            let ep = e5_oracle.predict(&emb);
            let mut best_c = String::new();
            let mut best_s = f64::NEG_INFINITY;
            let mut second_s = f64::NEG_INFINITY;
            for (lbl, pvec) in &real_protos {
                let d = emb.iter().zip(pvec.iter()).map(|(a, b)| a * b).sum::<f32>() as f64;
                if d > best_s {
                    second_s = best_s;
                    best_s = d;
                    best_c = lbl.clone();
                } else if d > second_s {
                    second_s = d;
                }
            }
            let cos_margin = (best_s - second_s).max(0.0);
            if (best_s >= 0.80 && cos_margin >= 0.025)
                || ep.confidence >= 0.14
                || ep.label == best_c && best_s >= 0.78
            {
                let lbl = if ep.confidence >= 0.14 {
                    &ep.label
                } else {
                    &best_c
                };
                accepted_pseudo += 1;
                if lbl == &ex.label {
                    agreed_with_gold_posthoc += 1;
                }
                real_store.insert(LabeledExample::new(&ex.text, lbl));
            }
        }
        let r_stored = real_store.examples();
        let r_t: Vec<&str> = r_stored.iter().map(|e| e.text.as_str()).collect();
        let r_l: Vec<&str> = r_stored.iter().map(|e| e.label.as_str()).collect();
        let r_clf = SparseLinearClassifier::fit(
            &r_t,
            &r_l,
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 26,
                learning_rate: 0.14,
                batch_size: 64,
                seed: 11,
            },
        );
        let val_id: Vec<&IntentExample> = clinc
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let (r_acc, _, _, _, _) = eval_sparse_acc(&r_clf, &val_id, &[], &[], 0.0);
        println!(
            "  [Real E5 ONNX Oracle] calls={live_onnx_calls} accepted={accepted_pseudo} label_prec={:.2}% distilled_val_acc={:.2}% ms={:.0}",
            agreed_with_gold_posthoc as f64 / accepted_pseudo.max(1) as f64 * 100.0,
            r_acc * 100.0,
            t_real.elapsed().as_secs_f64() * 1000.0,
        );
        Some(json!({
            "mode": "real_local_e5_onnx_teacher",
            "bootstrap_gold_per_class": 10,
            "live_onnx_teacher_calls": live_onnx_calls,
            "accepted_teacher_labels": accepted_pseudo,
            "posthoc_label_precision": agreed_with_gold_posthoc as f64 / accepted_pseudo.max(1) as f64,
            "student_val_accuracy": r_acc,
            "elapsed_ms": t_real.elapsed().as_secs_f64() * 1000.0,
        }))
    };
    #[cfg(not(feature = "onnx"))]
    let real_oracle_res: Option<Value> = None;

    // 4. 5-Seed Low-Shot Selective Knowledge Distillation across Banking77 & CLINC150 (5 seeds, bounded unlabeled pool for crisp latency).
    let mut low_shot_summary = BTreeMap::new();
    for (ds_name, bundle, cache) in [
        ("banking77", b77, b77_cache),
        ("clinc150", clinc, clinc_cache),
    ] {
        let val_id: Vec<&IntentExample> = bundle
            .validation
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos")
            .collect();
        let val_t: Vec<&str> = val_id.iter().map(|e| e.text.as_str()).collect();
        let val_l: Vec<&str> = val_id.iter().map(|e| e.label.as_str()).collect();
        let val_e: Vec<Vec<f32>> = val_id
            .iter()
            .map(|e| cache.vectors[&e.id].clone())
            .collect();
        let shot_grid: &[usize] = if ds_name == "banking77" {
            &[5, 10, 20]
        } else {
            &[5, 10]
        };
        let mut shot_rows = Vec::new();
        let pool_cap = if ds_name == "clinc150" {
            Some(15)
        } else {
            None
        };
        for &shots in shot_grid {
            let mut by_strat: BTreeMap<String, Vec<LowShotRunMetrics>> = BTreeMap::new();
            for &seed in &SEEDS_5 {
                let (gold, pool) = sample_per_class_seed(&bundle.train, seed, shots, pool_cap);
                let g_t: Vec<&str> = gold.iter().map(|e| e.text.as_str()).collect();
                let g_l: Vec<&str> = gold.iter().map(|e| e.label.as_str()).collect();
                let g_e: Vec<Vec<f32>> =
                    gold.iter().map(|e| cache.vectors[&e.id].clone()).collect();
                let p_t: Vec<&str> = pool.iter().map(|e| e.text.as_str()).collect();
                let p_l: Vec<&str> = pool.iter().map(|e| e.label.as_str()).collect();
                let p_e: Vec<Vec<f32>> =
                    pool.iter().map(|e| cache.vectors[&e.id].clone()).collect();
                let res = run_low_shot_comparison(
                    shots, seed, &g_t, &g_l, &g_e, &p_t, &p_l, &p_e, &val_t, &val_l, &val_e,
                );
                for m in res {
                    by_strat.entry(m.strategy.clone()).or_default().push(m);
                }
            }
            let mut strat_stats = BTreeMap::new();
            for (name, runs) in by_strat {
                let stu: Vec<f64> = runs.iter().map(|r| r.student_val_accuracy).collect();
                let gains: Vec<f64> = runs.iter().map(|r| r.distillation_gain_vs_sup).collect();
                let precs: Vec<f64> = runs.iter().map(|r| r.pseudo_precision).collect();
                let negs = runs.iter().filter(|r| r.negative_transfer).count();
                let (sm, ss) = mean_std(&stu);
                let (gm, gs) = mean_std(&gains);
                let (pm, _) = mean_std(&precs);
                strat_stats.insert(name, json!({
                    "student_acc_mean": sm, "student_acc_std": ss,
                    "gain_vs_sup_mean": gm, "gain_vs_sup_std": gs,
                    "pseudo_precision_mean": pm, "negative_transfer_runs": negs, "runs": runs.len(),
                }));
            }
            shot_rows.push(json!({ "shots_per_class": shots, "strategies": strat_stats }));
        }
        low_shot_summary.insert(ds_name.to_string(), json!(shot_rows));
    }

    // 5. Governed Non-Blocking Concurrent Shadow Compile + Atomic Snapshot Swap + Abrupt Drift Recovery.
    let shadow_root = std::env::temp_dir().join(format!("alr-v7-shadow-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&shadow_root);
    let cstore = CompiledSkillStore::new(&shadow_root);
    let registry = Arc::new(ConcurrentSkillRegistry::open(
        cstore,
        "tenant-v7",
        "banking",
    )?);
    let b77_act_pos: Vec<&str> = b77
        .train
        .iter()
        .filter(|e| e.label == "activate_my_card")
        .map(|e| e.text.as_str())
        .collect();
    let b77_act_neg: Vec<&str> = b77
        .train
        .iter()
        .filter(|e| e.label != "activate_my_card")
        .take(120)
        .map(|e| e.text.as_str())
        .collect();
    let v1_n = (b77_act_pos.len() / 2).max(10);
    let mut v1_texts: Vec<&str> = b77_act_pos[..v1_n].to_vec();
    let mut v1_labels: Vec<&str> = vec!["activate_my_card"; v1_n];
    v1_texts.extend_from_slice(&b77_act_neg[..60]);
    v1_labels.extend(vec!["__negative__"; 60]);
    let pos_val: Vec<&str> = b77
        .validation
        .iter()
        .filter(|e| e.label == "activate_my_card")
        .take(12)
        .map(|e| e.text.as_str())
        .collect();
    let neg_val: Vec<&str> = b77
        .validation
        .iter()
        .filter(|e| e.label != "activate_my_card")
        .take(24)
        .map(|e| e.text.as_str())
        .collect();
    let v1_stu = SparseLinearClassifier::fit(
        &v1_texts,
        &v1_labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig::default(),
    );
    let sk_v1 = registry.compile_shadow_student(
        "skill-activate-card",
        "activate_my_card",
        v1_stu,
        &pos_val,
        &neg_val,
        0.5,
        0.50,
        RiskClass::Informational,
        "h-v1",
        &b77.split_sha256,
    )?;
    let teacher_actor = GovernanceActor {
        id: "teacher-bot".into(),
        role: ApproverRole::TeacherProposer,
    };
    let val_actor = GovernanceActor {
        id: "val-gate".into(),
        role: ApproverRole::ValidationGate,
    };
    let criteria = PromotionCriteria::for_risk(RiskClass::Informational);
    let self_approval_blocked = evaluate_shadow_promotion(
        &teacher_actor,
        &teacher_actor,
        &ShadowComparisonEvidence {
            candidate_version: sk_v1.version,
            active_version: None,
            candidate_accuracy: 0.99,
            active_accuracy: 0.0,
            candidate_ood_far: 0.01,
            active_ood_far: 1.0,
            candidate_ece: 0.01,
            prior_domain_retention: 1.0,
            candidate_bytes: 1000,
            active_bytes: 0,
            candidate_p50_us: 20,
            active_p50_us: 100,
            validation_dataset_hash: b77.split_sha256.clone(),
            safety_regression: false,
        },
        &criteria,
    )
    .is_err();
    let v1_ev = ShadowComparisonEvidence {
        candidate_version: sk_v1.version,
        active_version: None,
        candidate_accuracy: 0.96,
        active_accuracy: 0.0,
        candidate_ood_far: 0.02,
        active_ood_far: 1.0,
        candidate_ece: 0.01,
        prior_domain_retention: 1.0,
        candidate_bytes: 1200,
        active_bytes: 0,
        candidate_p50_us: 20,
        active_p50_us: 100,
        validation_dataset_hash: b77.split_sha256.clone(),
        safety_regression: false,
    };
    let promo_v1 = registry.promote_shadow_checked(
        "skill-activate-card",
        &teacher_actor,
        &val_actor,
        &v1_ev,
        &criteria,
    )?;

    // Concurrent reads while compiling + swapping v2
    let stop_flag = Arc::new(AtomicBool::new(false));
    let mut readers = Vec::new();
    for _ in 0..4 {
        let reg = Arc::clone(&registry);
        let st = Arc::clone(&stop_flag);
        readers.push(std::thread::spawn(move || {
            let mut lats = Vec::with_capacity(2000);
            while !st.load(Ordering::Relaxed) {
                let qt = Instant::now();
                let d = reg.evaluate(
                    "activate my replacement debit card",
                    0.05,
                    None,
                    RiskClass::Informational,
                );
                lats.push(qt.elapsed().as_micros());
                assert!(d.envelope.as_ref().is_none_or(|e| !e.action_authorized));
                if lats.len() >= 1500 {
                    std::thread::yield_now();
                }
            }
            lats
        }));
    }
    std::thread::sleep(Duration::from_millis(15));
    let mut v2_texts: Vec<&str> = b77_act_pos.clone();
    let mut v2_labels: Vec<&str> = vec!["activate_my_card"; b77_act_pos.len()];
    v2_texts.extend_from_slice(&b77_act_neg);
    v2_labels.extend(vec!["__negative__"; b77_act_neg.len()]);
    let v2_stu = SparseLinearClassifier::fit(
        &v2_texts,
        &v2_labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig::default(),
    );
    let sk_v2 = registry.compile_shadow_student(
        "skill-activate-card",
        "activate_my_card",
        v2_stu,
        &pos_val,
        &neg_val,
        0.5,
        0.50,
        RiskClass::Informational,
        "h-v2",
        &b77.split_sha256,
    )?;
    let v2_ev = ShadowComparisonEvidence {
        candidate_version: sk_v2.version,
        active_version: Some(sk_v1.version),
        candidate_accuracy: 0.98,
        active_accuracy: 0.96,
        candidate_ood_far: 0.015,
        active_ood_far: 0.02,
        candidate_ece: 0.01,
        prior_domain_retention: 1.0,
        candidate_bytes: 1100,
        active_bytes: 1200,
        candidate_p50_us: 18,
        active_p50_us: 20,
        validation_dataset_hash: b77.split_sha256.clone(),
        safety_regression: false,
    };
    let promo_v2 = registry.promote_shadow_checked(
        "skill-activate-card",
        &teacher_actor,
        &val_actor,
        &v2_ev,
        &criteria,
    )?;
    std::thread::sleep(Duration::from_millis(15));
    stop_flag.store(true, Ordering::Relaxed);
    let mut all_reader_lats = Vec::new();
    for h in readers {
        all_reader_lats.extend(h.join().unwrap_or_default());
    }
    all_reader_lats.sort_unstable();
    let _ = std::fs::remove_dir_all(&shadow_root);

    // Abrupt Drift Detection + Unsafe Rollback + Safe Recovery
    let mut drift = DriftDetector::new(
        DriftBaseline {
            mean_confidence: 0.88,
            mean_margin: 0.55,
            mean_oov_ratio: 0.04,
            mean_abstain_rate: 0.02,
            mean_error_rate: 0.03,
        },
        DriftConfig::default(),
    );
    let mut false_alerts = 0usize;
    let mut warn_step = None;
    let mut crit_step = None;
    for step in 1..=35 {
        let al = drift.observe(DriftObservation {
            step,
            confidence: 0.89,
            margin: 0.58,
            oov_ratio: 0.04,
            abstained: false,
            feedback_correct: Some(true),
        });
        if al.detected {
            false_alerts += 1;
        }
    }
    for step in 36..=90 {
        let al = drift.observe(DriftObservation {
            step,
            confidence: 0.41,
            margin: 0.09,
            oov_ratio: 0.38,
            abstained: true,
            feedback_correct: Some(false),
        });
        if al.severity == DriftSeverity::Warning && warn_step.is_none() {
            warn_step = Some(step);
        }
        if al.severity == DriftSeverity::Critical && crit_step.is_none() {
            crit_step = Some(step);
        }
    }
    let unsafe_rec = evaluate_drift_recovery(
        0.55,
        &ShadowRecoveryValidation {
            active_post_shift_acc: 0.62,
            candidate_post_shift_acc: 0.90,
            candidate_post_shift_far: 0.25,
            max_allowed_far: 0.05,
            candidate_safety_regression: false,
        },
    );
    let safe_rec = evaluate_drift_recovery(
        0.55,
        &ShadowRecoveryValidation {
            active_post_shift_acc: 0.62,
            candidate_post_shift_acc: 0.91,
            candidate_post_shift_far: 0.015,
            max_allowed_far: 0.05,
            candidate_safety_regression: false,
        },
    );

    Ok(json!({
        "oracle_modes_disclosure": {
            "simulated_oracle_mode": "Queries `dev_export/clinc150/train` labels only on abstained/uncertain arrivals; zero access to `validation` or `final_test`.",
            "real_e5_onnx_teacher_mode": "Uses live local `models/semantic/e5-small` ONNX CPU predictions from 10-shot bootstrap on unseen arrivals; zero post-bootstrap ground truth."
        },
        "clinc150_continual_v2_5seed_summary": {
            "seeds": SEEDS_5,
            "full_retraining_upper_acc": full_accs[4],
            "alr_v2_final_acc_mean": acc_mean,
            "alr_v2_final_acc_std": acc_std,
            "alr_v2_gap_vs_full_pp_mean": gap_mean * 100.0,
            "alr_v2_gap_vs_full_pp_std": gap_std * 100.0,
            "alr_v2_b0_forgetting_mean": fgt_mean,
            "alr_v2_b0_forgetting_std": fgt_std,
            "alr_v2_oracle_reduction_mean": red_mean,
            "alr_v2_oracle_reduction_std": red_std,
            "per_seed": seed_runs.iter().map(|r| json!({
                "final_acc": r.final_acc,
                "gap_vs_full_pp": r.gap_vs_full * 100.0,
                "b0_acc": r.b0_acc,
                "b0_forgetting": r.b0_forgetting,
                "oracle_queries": r.oracle_queries,
                "total_arrivals": r.total_arrivals,
                "oracle_reduction": r.oracle_reduction,
                "batches": r.per_batch_summary,
            })).collect::<Vec<_>>(),
        },
        "v6_reference_baselines_seed11": baseline_batch_rows,
        "real_e5_onnx_oracle_continual": real_oracle_res,
        "low_shot_selective_kd_5seed": low_shot_summary,
        "governed_non_blocking_shadow": {
            "teacher_self_approval_blocked": self_approval_blocked,
            "v1_promoted": promo_v1.approved,
            "v2_promoted": promo_v2.approved,
            "concurrent_reads": all_reader_lats.len(),
            "reader_p50_us": percentile_u128(&all_reader_lats, 50),
            "reader_p99_us": percentile_u128(&all_reader_lats, 99),
            "reader_max_us": all_reader_lats.last().copied().unwrap_or(0),
        },
        "drift_self_correction": {
            "baseline_false_alarms": false_alerts,
            "warning_detected_step": warn_step,
            "critical_detected_step": crit_step,
            "unsafe_candidate_rolled_back": unsafe_rec.rolled_back && unsafe_rec.final_action == DriftAction::RollbackCandidate,
            "unsafe_tightened_conf_threshold": unsafe_rec.new_conf_threshold,
            "safe_recovery_promoted": safe_rec.promoted,
        },
    }))
}

fn eval_compressed_v2(
    name: &str,
    src: &SparseLinearClassifier,
    spec: &CompressionV2Spec,
    val_id: &[&IntentExample],
    val_oos: &[&IntentExample],
) -> Result<Value, Box<dyn std::error::Error>> {
    let comp = CompressedSparseV2::from_sparse_linear(src, spec);
    let t_ser = Instant::now();
    let bin = comp.to_binary_bytes()?;
    let ser_ms = t_ser.elapsed().as_secs_f64() * 1000.0;
    let t_ld = Instant::now();
    let loaded = CompressedSparseV2::from_binary_bytes(&bin)?;
    let ld_ms = t_ld.elapsed().as_secs_f64() * 1000.0;

    let mut cm = ConfusionMatrix::default();
    let mut ok = 0usize;
    let mut lats = Vec::with_capacity(val_id.len());
    for ex in val_id {
        let t0 = Instant::now();
        let p = loaded.predict(&ex.text);
        lats.push(t0.elapsed().as_micros());
        cm.add(&ex.label, &p.label);
        if p.label == ex.label {
            ok += 1;
        }
    }
    let oos_far = if val_oos.is_empty() {
        None
    } else {
        let fa = val_oos
            .iter()
            .filter(|e| loaded.predict(&e.text).confidence >= 0.65)
            .count();
        Some(fa as f64 / val_oos.len() as f64)
    };
    lats.sort_unstable();
    let mem = loaded.memory_breakdown(bin.len());
    Ok(json!({
        "name": name,
        "spec": spec,
        "vocab_features": loaded.num_features(),
        "nnz_weights": loaded.nnz(),
        "accuracy": ok as f64 / val_id.len().max(1) as f64,
        "macro_f1": cm.macro_f1().unwrap_or(0.0),
        "oos_far_at_065": oos_far,
        "warm_p50_us": percentile_u128(&lats, 50),
        "warm_p95_us": percentile_u128(&lats, 95),
        "serialize_ms": ser_ms,
        "load_ms": ld_ms,
        "memory": mem,
        "peak_rss_bytes": process_peak_rss_bytes(),
    }))
}

fn run_p2_compression_and_retention(
    b77: &DevDatasetBundle,
    clinc: &DevDatasetBundle,
) -> Result<Value, Box<dyn std::error::Error>> {
    println!("\n=== V7 Phase 2.2: Compression V2 (ALRCS2) & Memory Budgets (64 KiB..64 MiB) ===");
    let b77_t: Vec<&str> = b77.train.iter().map(|e| e.text.as_str()).collect();
    let b77_l: Vec<&str> = b77.train.iter().map(|e| e.label.as_str()).collect();
    let b77_full = SparseLinearClassifier::fit(
        &b77_t,
        &b77_l,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig::default(),
    );
    let b77_val: Vec<&IntentExample> = b77.validation.iter().collect();

    let clinc_id_tr: Vec<&IntentExample> = clinc
        .train
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
        .collect();
    let c_t: Vec<&str> = clinc_id_tr.iter().map(|e| e.text.as_str()).collect();
    let c_l: Vec<&str> = clinc_id_tr.iter().map(|e| e.label.as_str()).collect();
    let clinc_full = SparseLinearClassifier::fit(
        &c_t,
        &c_l,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 40,
            learning_rate: 0.12,
            batch_size: 128,
            seed: 11,
        },
    );
    let clinc_val_id: Vec<&IntentExample> = clinc
        .validation
        .iter()
        .filter(|e| !e.is_oos && e.label != "oos")
        .collect();
    let clinc_val_oos: Vec<&IntentExample> = clinc
        .validation
        .iter()
        .filter(|e| e.is_oos || e.label == "oos")
        .collect();

    // Baseline V6 sparse_f32 vs Compression V2 sweep
    let v6_lossless_spec = CompressionSpec {
        precision: CompressionPrecision::SparseF32,
        vocab_keep_fraction: 1.0,
        weight_rel_prune: 0.0,
        weight_abs_prune: 1e-6,
    };
    let b77_v6_f32 = CompressedSparseClassifier::from_sparse_linear(&b77_full, &v6_lossless_spec);
    let b77_v6_bytes = b77_v6_f32.to_binary_bytes()?;
    let b77_specs = [
        (
            "v7_dense_i8_90pct_lte5mib",
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt8,
                vocab_keep_fraction: 0.90,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.01,
                weight_abs_prune: 1e-5,
            },
        ),
        (
            "v7_dense_i8_70pct_sub3mib",
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt8,
                vocab_keep_fraction: 0.70,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.01,
                weight_abs_prune: 1e-5,
            },
        ),
        (
            "v7_dense_i4_95pct_sub2mib",
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt4,
                vocab_keep_fraction: 0.95,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.0,
                weight_abs_prune: 0.0,
            },
        ),
        (
            "v7_dense_i4_60pct_sub1_2mib",
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt4,
                vocab_keep_fraction: 0.60,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.0,
                weight_abs_prune: 0.0,
            },
        ),
    ];
    let mut b77_pareto = Vec::new();
    for (name, spec) in b77_specs {
        let v = eval_compressed_v2(name, &b77_full, &spec, &b77_val, &[])?;
        println!(
            "  [Banking77 {}] acc={:.2}% ram={:.2} MiB ({:.2} MB) disk={:.2} MiB p50={}µs",
            name,
            v["accuracy"].as_f64().unwrap_or(0.0) * 100.0,
            v["memory"]["ram_mib"].as_f64().unwrap_or(0.0),
            v["memory"]["ram_mb_decimal"].as_f64().unwrap_or(0.0),
            v["memory"]["disk_mib"].as_f64().unwrap_or(0.0),
            v["warm_p50_us"],
        );
        b77_pareto.push(v);
    }

    let clinc_v6_f32 =
        CompressedSparseClassifier::from_sparse_linear(&clinc_full, &v6_lossless_spec);
    let clinc_v6_bytes = clinc_v6_f32.to_binary_bytes()?;
    let clinc_specs = [
        (
            "v7_dense_i8_70pct_lte8mib",
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt8,
                vocab_keep_fraction: 0.70,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.01,
                weight_abs_prune: 1e-5,
            },
        ),
        (
            "v7_dense_i4_85pct_sub5mib",
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt4,
                vocab_keep_fraction: 0.85,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.0,
                weight_abs_prune: 0.0,
            },
        ),
        (
            "v7_dense_i4_60pct_sub4mib",
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt4,
                vocab_keep_fraction: 0.60,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.0,
                weight_abs_prune: 0.0,
            },
        ),
        (
            "v7_dense_i4_35pct_sub2_2mib",
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt4,
                vocab_keep_fraction: 0.35,
                max_nnz_per_feature: usize::MAX,
                row_rel_prune: 0.0,
                weight_abs_prune: 0.0,
            },
        ),
    ];
    let mut clinc_pareto = Vec::new();
    for (name, spec) in clinc_specs {
        let v = eval_compressed_v2(name, &clinc_full, &spec, &clinc_val_id, &clinc_val_oos)?;
        println!(
            "  [CLINC150  {}] acc={:.2}% ram={:.2} MiB ({:.2} MB) disk={:.2} MiB oosFAR={:.2}% p50={}µs",
            name,
            v["accuracy"].as_f64().unwrap_or(0.0) * 100.0,
            v["memory"]["ram_mib"].as_f64().unwrap_or(0.0),
            v["memory"]["ram_mb_decimal"].as_f64().unwrap_or(0.0),
            v["memory"]["disk_mib"].as_f64().unwrap_or(0.0),
            v["oos_far_at_065"].as_f64().unwrap_or(0.0) * 100.0,
            v["warm_p50_us"],
        );
        clinc_pareto.push(v);
    }

    // Strict Total Memory Budgets (64 KiB..64 MiB): store + weights + vocab + hash + meta + calibration
    let hierarchy = TaxonomyHierarchy::clinc150_official();
    let budgets = [
        ("64KiB", 65_536usize),
        ("256KiB", 262_144usize),
        ("1MiB", 1_048_576usize),
        ("4MiB", 4_194_304usize),
        ("16MiB", 16_777_216usize),
        ("64MiB", 67_108_864usize),
    ];
    let mut retention_runs = Vec::new();
    for (b_lbl, cap_bytes) in budgets {
        let store_cap = (cap_bytes * 40) / 100;
        let cal_bytes = 2_048usize.min(cap_bytes / 16);
        for (pol_name, ev_pol, use_ewc) in [
            ("1_fifo", EvictionPolicy::Fifo, false),
            (
                "5_class_balanced",
                EvictionPolicy::ClassBalancedReservoir,
                false,
            ),
            (
                "7_v7_ewc_compressed_v2",
                EvictionPolicy::ClassBalancedReservoir,
                true,
            ),
        ] {
            let mut st = BoundedExampleStore::new(15_000, ev_pol)
                .with_max_bytes(store_cap)
                .with_min_per_label_floor(if ev_pol == EvictionPolicy::ClassBalancedReservoir {
                    2
                } else {
                    0
                });
            let mut prev_lin: Option<SparseLinearClassifier> = None;
            let mut batch_slices = Vec::new();
            let mut acc_matrix = vec![vec![0.0f64; 5]; 5];
            let mut active_comp: Option<CompressedSparseV2> = None;
            for (t, &doms) in DOMAIN_BATCHES.iter().enumerate() {
                let dset: BTreeSet<&str> = doms.iter().copied().collect();
                batch_slices.push(
                    clinc
                        .validation
                        .iter()
                        .filter(|e| {
                            !e.is_oos
                                && e.label != "oos"
                                && dset.contains(hierarchy.domain_of(&e.label))
                        })
                        .collect::<Vec<_>>(),
                );
                for ex in clinc.train.iter().filter(|e| {
                    !e.is_oos && e.label != "oos" && dset.contains(hierarchy.domain_of(&e.label))
                }) {
                    st.insert(LabeledExample::new(&ex.text, &ex.label));
                }
                let stored = st.examples();
                let mut texts: Vec<&str> = stored.iter().map(|e| e.text.as_str()).collect();
                let mut labels: Vec<&str> = stored.iter().map(|e| e.label.as_str()).collect();
                if texts.is_empty() {
                    continue;
                }
                let max_classes_fit = if cap_bytes <= 262_144 {
                    texts.len().min(600)
                } else {
                    texts.len()
                };
                texts.truncate(max_classes_fit);
                labels.truncate(max_classes_fit);
                let bs_ret = (texts.len() / 12).clamp(24, 128);
                let base_lin = if use_ewc {
                    SparseLinearClassifier::fit_continual_ewc(
                        &texts,
                        &labels,
                        SparseFeatureConfig::word_and_char_student(),
                        &LinearTrainConfig {
                            c_reg: 4.0,
                            epochs: 12,
                            learning_rate: 0.15,
                            batch_size: bs_ret,
                            seed: 11 + t as u64,
                        },
                        &ContinualTrainSpec {
                            prev_model: prev_lin.as_ref(),
                            ewc_lambda: 0.25,
                            soft_alpha: 0.12,
                            temperature: 2.0,
                            sample_weights: None,
                        },
                    )
                } else {
                    SparseLinearClassifier::fit(
                        &texts,
                        &labels,
                        SparseFeatureConfig::word_and_char_student(),
                        &LinearTrainConfig {
                            c_reg: 4.0,
                            epochs: 10,
                            learning_rate: 0.15,
                            batch_size: bs_ret,
                            seed: 11 + t as u64,
                        },
                    )
                };
                let model_budget = cap_bytes.saturating_sub(st.estimated_bytes() + cal_bytes);
                let mut chosen: Option<CompressedSparseV2> = None;
                for &(qm, keep_f, max_k) in &[
                    (QuantModeV2::DenseRowInt8, 0.95f32, usize::MAX),
                    (QuantModeV2::DenseRowInt8, 0.70, usize::MAX),
                    (QuantModeV2::DenseRowInt4, 0.90, usize::MAX),
                    (QuantModeV2::DenseRowInt4, 0.60, usize::MAX),
                    (QuantModeV2::DenseRowInt4, 0.35, usize::MAX),
                    (QuantModeV2::DenseRowInt4, 0.16, usize::MAX),
                    (QuantModeV2::SparseCscInt8, 0.10, 4),
                    (QuantModeV2::SparseCscInt8, 0.05, 2),
                    (QuantModeV2::SparseCscInt8, 0.02, 1),
                ] {
                    let cand = CompressedSparseV2::from_sparse_linear(
                        &base_lin,
                        &CompressionV2Spec {
                            quant_mode: qm,
                            vocab_keep_fraction: keep_f,
                            max_nnz_per_feature: max_k,
                            row_rel_prune: 0.04,
                            weight_abs_prune: 1e-4,
                        },
                    );
                    if cand.memory_breakdown(0).total_ram_bytes <= model_budget {
                        chosen = Some(cand);
                        break;
                    }
                }
                if chosen.is_none() {
                    chosen = Some(CompressedSparseV2::from_sparse_linear(
                        &base_lin,
                        &CompressionV2Spec {
                            quant_mode: QuantModeV2::SparseCscInt8,
                            vocab_keep_fraction: 0.01,
                            max_nnz_per_feature: 1,
                            row_rel_prune: 0.25,
                            weight_abs_prune: 1e-3,
                        },
                    ));
                }
                active_comp = chosen;
                prev_lin = Some(base_lin);
                if let Some(m) = &active_comp {
                    for s in 0..=t {
                        let ok = batch_slices[s]
                            .iter()
                            .filter(|e| m.predict(&e.text).label == e.label)
                            .count();
                        acc_matrix[t][s] = ok as f64 / batch_slices[s].len().max(1) as f64;
                    }
                }
            }
            let final_comp = active_comp.as_ref().unwrap();
            let mb = final_comp.memory_breakdown(0);
            let total_used = st.estimated_bytes() + mb.total_ram_bytes + cal_bytes;
            let all_val: Vec<&IntentExample> = batch_slices
                .iter()
                .flat_map(|v| v.iter().copied())
                .collect();
            let final_acc = all_val
                .iter()
                .filter(|e| final_comp.predict(&e.text).label == e.label)
                .count() as f64
                / all_val.len().max(1) as f64;
            let forgetting_sum: f64 = (0..4)
                .map(|s| {
                    let peak = acc_matrix[s..5]
                        .iter()
                        .map(|row| row[s])
                        .fold(0.0f64, f64::max);
                    (peak - acc_matrix[4][s]).max(0.0)
                })
                .sum();
            let avg_fgt = forgetting_sum / 4.0;
            println!(
                "  [Budget {:<6}] {:<24} finalAcc={:.1}% avgForget={:.1}% used={:.2} MiB / {:.2} MiB (within={})",
                b_lbl, pol_name, final_acc * 100.0, avg_fgt * 100.0,
                total_used as f64 / 1_048_576.0, cap_bytes as f64 / 1_048_576.0, total_used <= cap_bytes,
            );
            retention_runs.push(json!({
                "budget_label": b_lbl,
                "budget_bytes": cap_bytes,
                "policy": pol_name,
                "final_acc": final_acc,
                "avg_forgetting": avg_fgt,
                "store_bytes": st.estimated_bytes(),
                "model_ram_bytes": mb.total_ram_bytes,
                "weights_bytes": mb.weights_bytes,
                "vocab_and_idf_bytes": mb.vocab_and_idf_bytes,
                "hash_index_bytes": mb.hash_index_bytes,
                "calibration_bytes": cal_bytes,
                "total_bytes_used": total_used,
                "total_mib": total_used as f64 / 1_048_576.0,
                "within_budget": total_used <= cap_bytes,
            }));
        }
    }

    Ok(json!({
        "units": { "mib_bytes": 1_048_576, "mb_decimal_bytes": 1_000_000 },
        "peak_rss_bytes": process_peak_rss_bytes(),
        "banking77": {
            "v6_lossless_disk_bytes": b77_v6_bytes.len(),
            "v6_lossless_ram_bytes": b77_v6_f32.total_ram_bytes(),
            "pareto_v2": b77_pareto,
        },
        "clinc150": {
            "v6_lossless_disk_bytes": clinc_v6_bytes.len(),
            "v6_lossless_ram_bytes": clinc_v6_f32.total_ram_bytes(),
            "pareto_v2": clinc_pareto,
        },
        "strict_memory_bounded_retention": {
            "accounted_components": ["store_bytes", "weights_bytes", "vocab_and_idf_bytes", "hash_index_bytes", "meta_bytes", "calibration_bytes"],
            "runs": retention_runs,
        },
    }))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all("data/audit/v7")?;
    let ds = DatasetStore::from_env();
    let b77 = ds.load_dev_intent_bundle("banking77")?;
    let clinc = ds.load_dev_intent_bundle("clinc150")?;
    let b77_cache: EmbeddingCache = serde_json::from_str(&std::fs::read_to_string(
        ds.dev_export_dir("banking77")
            .join("e5_small_dev_cache.json"),
    )?)?;
    let clinc_cache: EmbeddingCache = serde_json::from_str(&std::fs::read_to_string(
        ds.dev_export_dir("clinc150")
            .join("e5_small_dev_cache.json"),
    )?)?;
    if b77_cache.split_sha256 != b77.split_sha256 || clinc_cache.split_sha256 != clinc.split_sha256
    {
        return Err("E5 cache split hash mismatch".into());
    }

    let only_compression = std::env::args().any(|a| a == "--only-compression");
    if !only_compression {
        let learning_rep = run_p2_learning(&ds, &b77, &clinc, &b77_cache, &clinc_cache)?;
        std::fs::write(
            "data/audit/v7/v7-learning.json",
            serde_json::to_vec_pretty(&learning_rep)?,
        )?;
        println!("wrote data/audit/v7/v7-learning.json");
    }

    let comp_rep = run_p2_compression_and_retention(&b77, &clinc)?;
    std::fs::write(
        "data/audit/v7/v7-compression.json",
        serde_json::to_vec_pretty(&comp_rep)?,
    )?;
    println!("wrote data/audit/v7/v7-compression.json");
    Ok(())
}
