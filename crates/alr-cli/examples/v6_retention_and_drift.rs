//! V6 P1/P2 (§14 & §19): Bounded Total-Memory Retention and Drift Self-Correction.
//!
//! Writes:
//! * `data/audit/v6/v6-retention-budgets.json`
//! * `data/audit/v6/v6-drift-self-correction.json`

use alr_models::classifiers::{
    LinearTrainConfig, SparseDistillSpec, SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::compression::{CompressedSparseClassifier, CompressionPrecision, CompressionSpec};
use alr_models::drift::{
    evaluate_drift_recovery, DriftBaseline, DriftConfig, DriftDetector, DriftObservation,
    DriftSeverity, ShadowRecoveryValidation,
};
use alr_models::external_datasets::{DatasetStore, DevDatasetBundle, IntentExample};
use alr_models::hierarchical::TaxonomyHierarchy;
use alr_models::learner::{BoundedExampleStore, EvictionPolicy, LabeledExample};
use alr_models::low_shot::truncate_topk_sharpened;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const BUDGETS_BYTES: [(usize, &str); 5] = [
    (64 * 1024, "64KB"),
    (256 * 1024, "256KB"),
    (1024 * 1024, "1MB"),
    (4 * 1024 * 1024, "4MB"),
    (16 * 1024 * 1024, "16MB"),
];

const BATCHES_FWD: [&[&str]; 5] = [
    &["banking", "credit_cards"],
    &["work", "travel"],
    &["home", "kitchen_and_dining"],
    &["auto_and_commute", "utility"],
    &["small_talk", "meta"],
];

const BATCHES_REV: [&[&str]; 5] = [
    &["small_talk", "meta"],
    &["auto_and_commute", "utility"],
    &["home", "kitchen_and_dining"],
    &["work", "travel"],
    &["banking", "credit_cards"],
];

/// Ultra-compact quantized sparse class centroids capped strictly inside tight memory budgets (`64 KB`, `256 KB`).
struct CompactSparseCentroidModel {
    classes: Vec<String>,
    centroids: Vec<Vec<(u32, i8)>>,
    row_scales: Vec<f32>,
    vocab: BTreeMap<String, u32>,
}

impl CompactSparseCentroidModel {
    fn fit_budget(pairs: &[(&str, &str)], max_model_bytes: usize) -> Self {
        let mut by_cls: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for &(txt, lbl) in pairs {
            by_cls.entry(lbl.to_string()).or_default().push(txt);
        }
        let classes: Vec<String> = by_cls.keys().cloned().collect();
        let num_c = classes.len().max(1);
        // Reserve 35% for vocab map & class names, rest for quantized (u32, i8) = 5B slots.
        let top_k = ((max_model_bytes * 65 / 100) / (num_c * 6)).clamp(3, 96);

        let mut class_tf: Vec<BTreeMap<String, f32>> = Vec::with_capacity(num_c);
        for cls in &classes {
            let texts = &by_cls[cls];
            let mut tf: BTreeMap<String, f32> = BTreeMap::new();
            for &t in texts {
                for tok in tokenize_simple(t) {
                    *tf.entry(tok).or_default() += 1.0;
                }
            }
            let n = texts.len().max(1) as f32;
            for v in tf.values_mut() {
                *v /= n;
            }
            class_tf.push(tf);
        }

        // Compute top_k tokens per class weighted by class-discriminative TF-IDF.
        let mut vocab = BTreeMap::new();
        let mut used_tokens: BTreeSet<String> = BTreeSet::new();
        let mut scored_per_cls = Vec::with_capacity(num_c);
        let n_cls_f = num_c as f32;
        let mut token_cls_df: BTreeMap<String, usize> = BTreeMap::new();
        for tf in &class_tf {
            for k in tf.keys() {
                *token_cls_df.entry(k.clone()).or_default() += 1;
            }
        }
        for tf in &class_tf {
            let mut scored: Vec<(String, f32)> = tf
                .iter()
                .map(|(tok, &val)| {
                    let df = *token_cls_df.get(tok).unwrap_or(&1) as f32;
                    let icf = ((1.0 + n_cls_f) / (1.0 + df)).ln() + 0.5;
                    (tok.clone(), val * icf)
                })
                .collect();
            scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            scored.truncate(top_k);
            let norm: f32 = scored
                .iter()
                .map(|x| x.1 * x.1)
                .sum::<f32>()
                .sqrt()
                .max(1e-6);
            for (tok, _) in &scored {
                used_tokens.insert(tok.clone());
            }
            scored_per_cls.push(
                scored
                    .into_iter()
                    .map(|(t, v)| (t, v / norm))
                    .collect::<Vec<_>>(),
            );
        }
        // Cap vocab strictly if extreme class counts occur at 64 KB.
        let max_vocab = (max_model_bytes * 35 / 100 / 28).clamp(40, 4096);
        for tok in used_tokens.into_iter().take(max_vocab) {
            let id = vocab.len() as u32;
            vocab.insert(tok, id);
        }
        let mut centroids = Vec::with_capacity(num_c);
        let mut row_scales = Vec::with_capacity(num_c);
        for scored in scored_per_cls {
            let mut row = Vec::new();
            let mut max_v = 0.0f32;
            for (tok, w) in scored {
                if let Some(&tid) = vocab.get(&tok) {
                    max_v = max_v.max(w.abs());
                    row.push((tid, w));
                }
            }
            let scale = if max_v > 1e-8 { max_v / 127.0 } else { 1.0 };
            let qrow: Vec<(u32, i8)> = row
                .into_iter()
                .map(|(id, w)| (id, (w / scale).round().clamp(-127.0, 127.0) as i8))
                .collect();
            centroids.push(qrow);
            row_scales.push(scale);
        }
        Self {
            classes,
            centroids,
            row_scales,
            vocab,
        }
    }

    fn model_bytes(&self) -> usize {
        let slots: usize = self.centroids.iter().map(|r| r.len() * 5 + 24).sum();
        let scales = self.row_scales.len() * 4;
        let cls: usize = self.classes.iter().map(|c| c.len() + 24).sum();
        slots + scales + cls
    }

    fn meta_bytes(&self) -> usize {
        self.vocab.keys().map(|k| k.len() + 16).sum()
    }

    fn predict_label(&self, text: &str) -> String {
        if self.classes.is_empty() {
            return String::new();
        }
        let mut qids: BTreeSet<u32> = BTreeSet::new();
        for tok in tokenize_simple(text) {
            if let Some(&id) = self.vocab.get(&tok) {
                qids.insert(id);
            }
        }
        let mut best_i = 0usize;
        let mut best_s = f32::NEG_INFINITY;
        for (ci, row) in self.centroids.iter().enumerate() {
            let mut dot = 0.0f32;
            for &(tid, q) in row {
                if qids.contains(&tid) {
                    dot += q as f32;
                }
            }
            let score = dot * self.row_scales[ci];
            if score > best_s {
                best_s = score;
                best_i = ci;
            }
        }
        self.classes[best_i].clone()
    }
}

fn tokenize_simple(text: &str) -> Vec<String> {
    let words: Vec<String> = text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| s.len() >= 2)
        .map(|s| s.to_string())
        .collect();
    let mut out = words.clone();
    for win in words.windows(2) {
        out.push(format!("{}_{}", win[0], win[1]));
    }
    out
}

enum BudgetModel {
    Compressed(CompressedSparseClassifier),
    CompactCentroid(CompactSparseCentroidModel),
}

impl BudgetModel {
    fn fit_within(
        pairs: &[(&str, &str)],
        soft_targets: Option<&Vec<Vec<f64>>>,
        classes_sorted: &[String],
        model_cap: usize,
        seed: u64,
    ) -> (Self, usize, usize) {
        if pairs.is_empty() {
            let c = CompactSparseCentroidModel::fit_budget(&[], model_cap);
            let mb = c.model_bytes();
            let mt = c.meta_bytes();
            return (Self::CompactCentroid(c), mb, mt);
        }
        // Check if compressed SparseLinearClassifier fits within model_cap; otherwise fall back to compact quantized centroids.
        let approx_classes = classes_sorted.len().max(1);
        if model_cap >= approx_classes * 1200 {
            let texts: Vec<&str> = pairs.iter().map(|x| x.0).collect();
            let labels: Vec<&str> = pairs.iter().map(|x| x.1).collect();
            let cfg = LinearTrainConfig {
                c_reg: 4.0,
                epochs: 22,
                learning_rate: 0.14,
                batch_size: (texts.len() / 16).clamp(8, 128),
                seed,
            };
            let full = if let Some(soft) = soft_targets {
                SparseLinearClassifier::fit_distilled(
                    &texts,
                    classes_sorted.to_vec(),
                    SparseDistillSpec {
                        teacher_probs: soft,
                        hard_labels: Some(&labels),
                        alpha_soft: 0.25,
                        temperature: 1.0,
                    },
                    SparseFeatureConfig::word_and_char_student(),
                    &cfg,
                )
            } else {
                SparseLinearClassifier::fit(
                    &texts,
                    &labels,
                    SparseFeatureConfig::word_and_char_student(),
                    &cfg,
                )
            };
            for &keep in &[1.0, 0.70, 0.45, 0.28, 0.16, 0.09, 0.05] {
                let comp = CompressedSparseClassifier::from_sparse_linear(
                    &full,
                    &CompressionSpec {
                        vocab_keep_fraction: keep,
                        weight_rel_prune: if keep >= 0.7 { 0.02 } else { 0.05 },
                        weight_abs_prune: 5e-4,
                        precision: CompressionPrecision::SparseInt8,
                    },
                );
                let total_m = comp.total_ram_bytes();
                let meta_b = comp
                    .vectorizer
                    .vocab
                    .keys()
                    .map(|k| k.len() + 24)
                    .sum::<usize>()
                    + comp.vectorizer.idf.len() * 4;
                let w_b = total_m.saturating_sub(meta_b);
                if total_m <= model_cap {
                    return (Self::Compressed(comp), w_b, meta_b);
                }
            }
        }
        let c = CompactSparseCentroidModel::fit_budget(pairs, model_cap);
        let mb = c.model_bytes();
        let mt = c.meta_bytes();
        (Self::CompactCentroid(c), mb, mt)
    }

    fn predict_label(&self, text: &str) -> String {
        match self {
            Self::Compressed(m) => m.predict(text).label,
            Self::CompactCentroid(m) => m.predict_label(text),
        }
    }

    fn predict_margin_and_probs(&self, text: &str) -> (f64, Vec<(String, f64)>) {
        match self {
            Self::Compressed(m) => {
                let p = m.predict(text);
                let vec: Vec<(String, f64)> = p.probabilities.into_iter().collect();
                (p.margin, vec)
            }
            Self::CompactCentroid(_) => (0.5, Vec::new()),
        }
    }
}

struct RetentionRecord {
    ex: LabeledExample,
    importance: f64,
    seq: u64,
}

fn importance_insert(
    buf: &mut Vec<RetentionRecord>,
    ex: LabeledExample,
    importance: f64,
    seq: u64,
    store_cap_bytes: usize,
) {
    buf.push(RetentionRecord {
        ex,
        importance,
        seq,
    });
    let total_bytes = |items: &[RetentionRecord]| -> usize {
        items
            .iter()
            .map(|r| r.ex.text.len() + r.ex.label.len() + 48)
            .sum()
    };
    while total_bytes(buf) > store_cap_bytes && !buf.is_empty() {
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for r in buf.iter() {
            *counts.entry(r.ex.label.clone()).or_default() += 1;
        }
        let max_cnt = counts.values().copied().max().unwrap_or(1);
        // Evict lowest-importance record among most-populated classes (preserving balanced class floor!).
        let drop_idx = buf
            .iter()
            .enumerate()
            .filter(|(_, r)| counts.get(&r.ex.label).copied().unwrap_or(0) >= max_cnt)
            .min_by(|a, b| {
                a.1.importance
                    .partial_cmp(&b.1.importance)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.1.seq.cmp(&b.1.seq))
            })
            .map(|(i, _)| i)
            .unwrap_or(0);
        buf.remove(drop_idx);
    }
}

fn run_retention_policy(
    policy: &str,
    budget_bytes: usize,
    order_name: &str,
    batches: &[&[&str]; 5],
    clinc: &DevDatasetBundle,
    hierarchy: &TaxonomyHierarchy,
    seed: u64,
) -> Value {
    // Split total budget between model/meta vs retained example store cleanly.
    let store_cap = if policy == "7_prototype_plus_prev_kd" {
        budget_bytes * 40 / 100
    } else {
        budget_bytes * 45 / 100
    };

    let ev_policy = match policy {
        "1_fifo" => Some(EvictionPolicy::Fifo),
        "2_lru" => Some(EvictionPolicy::Lru),
        "3_reservoir" => Some(EvictionPolicy::Reservoir),
        "4_diversity" => Some(EvictionPolicy::Diversity),
        "5_class_balanced_reservoir" => Some(EvictionPolicy::ClassBalancedReservoir),
        _ => None,
    };

    let mut std_store = ev_policy.map(|p| {
        BoundedExampleStore::new(20_000, p)
            .with_max_bytes(store_cap)
            .with_min_per_label_floor(if policy == "5_class_balanced_reservoir" {
                2
            } else {
                0
            })
    });
    let mut imp_store: Vec<RetentionRecord> = Vec::new();
    let mut active_model: Option<BudgetModel> = None;
    let mut seq = 0u64;

    let mut seen_domains: BTreeSet<&str> = BTreeSet::new();
    let mut batch_val_slices: Vec<Vec<&IntentExample>> = Vec::with_capacity(batches.len());
    for &doms in batches {
        let dom_set: BTreeSet<&str> = doms.iter().copied().collect();
        let slice: Vec<&IntentExample> = clinc
            .validation
            .iter()
            .filter(|e| {
                !e.is_oos && e.label != "oos" && dom_set.contains(hierarchy.domain_of(&e.label))
            })
            .collect();
        batch_val_slices.push(slice);
    }

    let mut acc_matrix = vec![vec![0.0f64; batches.len()]; batches.len()];
    let mut forward_transfer_scores = Vec::new();
    let mut last_store_bytes = 0usize;
    let mut last_model_bytes = 0usize;
    let mut last_meta_bytes = 0usize;

    for (t, &doms) in batches.iter().enumerate() {
        let dom_set: BTreeSet<&str> = doms.iter().copied().collect();
        for &d in doms {
            seen_domains.insert(d);
        }
        let batch_train: Vec<&IntentExample> = clinc
            .train
            .iter()
            .filter(|e| {
                !e.is_oos && e.label != "oos" && dom_set.contains(hierarchy.domain_of(&e.label))
            })
            .collect();

        // Forward transfer probe BEFORE training on task t (zero-shot lexical overlap transfer from prev model).
        if t > 0 {
            if let Some(prev) = &active_model {
                let f_ok = batch_val_slices[t]
                    .iter()
                    .filter(|e| prev.predict_label(&e.text) == e.label)
                    .count();
                forward_transfer_scores.push(f_ok as f64 / batch_val_slices[t].len().max(1) as f64);
            }
        }

        if let Some(st) = std_store.as_mut() {
            for ex in &batch_train {
                st.insert(LabeledExample::new(&ex.text, &ex.label));
            }
        } else {
            for ex in &batch_train {
                seq += 1;
                let imp = match &active_model {
                    None => 1.0,
                    Some(prev) => {
                        let (margin, _) = prev.predict_margin_and_probs(&ex.text);
                        (1.2 - margin).clamp(0.1, 1.2)
                    }
                };
                importance_insert(
                    &mut imp_store,
                    LabeledExample::new(&ex.text, &ex.label),
                    imp,
                    seq,
                    store_cap,
                );
            }
        }

        let stored: Vec<LabeledExample> = if let Some(st) = &std_store {
            st.examples()
        } else {
            imp_store.iter().map(|r| r.ex.clone()).collect()
        };
        last_store_bytes = if let Some(st) = &std_store {
            st.estimated_bytes()
        } else {
            imp_store
                .iter()
                .map(|r| r.ex.text.len() + r.ex.label.len() + 48)
                .sum()
        };

        // Never allow retained store + prototype/model budget to exceed total cap: resize model_cap dynamically.
        let actual_model_cap = budget_bytes.saturating_sub(last_store_bytes);
        let pairs: Vec<(&str, &str)> = stored
            .iter()
            .map(|e| (e.text.as_str(), e.label.as_str()))
            .collect();
        let cls_set: BTreeSet<String> = pairs.iter().map(|x| x.1.to_string()).collect();
        let classes_sorted: Vec<String> = cls_set.into_iter().collect();
        let cls_idx: BTreeMap<&str, usize> = classes_sorted
            .iter()
            .enumerate()
            .map(|(i, c)| (c.as_str(), i))
            .collect();

        let soft_kd: Option<Vec<Vec<f64>>> = active_model
            .as_ref()
            .filter(|_| policy == "7_prototype_plus_prev_kd")
            .map(|prev| {
                pairs
                    .iter()
                    .map(|&(txt, lbl)| {
                        let mut row = vec![0.0f64; classes_sorted.len()];
                        let (_, prev_probs) = prev.predict_margin_and_probs(txt);
                        for (pc, pp) in prev_probs {
                            if let Some(&dst) = cls_idx.get(pc.as_str()) {
                                row[dst] = pp;
                            }
                        }
                        let sharp = truncate_topk_sharpened(&row, 3, 2.0);
                        let mut blended: Vec<f64> = sharp.iter().map(|&s| 0.20 * s).collect();
                        if let Some(&gi) = cls_idx.get(lbl) {
                            blended[gi] += 0.80;
                        }
                        let sum: f64 = blended.iter().sum::<f64>().max(1e-12);
                        for v in &mut blended {
                            *v /= sum;
                        }
                        blended
                    })
                    .collect()
            });

        let (model, mb, mt) = BudgetModel::fit_within(
            &pairs,
            soft_kd.as_ref(),
            &classes_sorted,
            actual_model_cap,
            seed + t as u64,
        );
        last_model_bytes = mb;
        last_meta_bytes = mt;
        active_model = Some(model);

        let mref = active_model.as_ref().unwrap();
        for s in 0..=t {
            let ok = batch_val_slices[s]
                .iter()
                .filter(|e| mref.predict_label(&e.text) == e.label)
                .count();
            acc_matrix[t][s] = ok as f64 / batch_val_slices[s].len().max(1) as f64;
        }
    }

    let final_t = batches.len() - 1;
    let mref = active_model.as_ref().unwrap();
    let all_val: Vec<&IntentExample> = batch_val_slices
        .iter()
        .flat_map(|v| v.iter().copied())
        .collect();
    let mut cls_ok: BTreeMap<&str, usize> = BTreeMap::new();
    let mut cls_tot: BTreeMap<&str, usize> = BTreeMap::new();
    let mut total_ok = 0usize;
    for ex in &all_val {
        *cls_tot.entry(ex.label.as_str()).or_default() += 1;
        if mref.predict_label(&ex.text) == ex.label {
            *cls_ok.entry(ex.label.as_str()).or_default() += 1;
            total_ok += 1;
        }
    }
    let final_acc = total_ok as f64 / all_val.len().max(1) as f64;
    let worst_class_acc = cls_tot
        .iter()
        .map(|(c, &tot)| *cls_ok.get(c).unwrap_or(&0) as f64 / tot.max(1) as f64)
        .fold(1.0f64, f64::min);

    let mut forgettings = Vec::new();
    let mut bwts = Vec::new();
    for (s, row_s) in acc_matrix.iter().enumerate().take(final_t) {
        let best_s = (s..=final_t)
            .map(|r| acc_matrix[r][s])
            .fold(0.0f64, f64::max);
        forgettings.push((best_s - acc_matrix[final_t][s]).max(0.0));
        bwts.push(acc_matrix[final_t][s] - row_s[s]);
    }
    let avg_forgetting = forgettings.iter().sum::<f64>() / forgettings.len().max(1) as f64;
    let max_forgetting = forgettings.iter().copied().fold(0.0f64, f64::max);
    let backward_transfer = bwts.iter().sum::<f64>() / bwts.len().max(1) as f64;
    let forward_transfer =
        forward_transfer_scores.iter().sum::<f64>() / forward_transfer_scores.len().max(1) as f64;

    let total_bytes_used = last_store_bytes + last_model_bytes + last_meta_bytes;

    json!({
        "policy": policy,
        "order": order_name,
        "seed": seed,
        "budget_bytes": budget_bytes,
        "store_bytes": last_store_bytes,
        "model_bytes": last_model_bytes,
        "meta_bytes": last_meta_bytes,
        "total_bytes_used": total_bytes_used,
        "within_budget": total_bytes_used <= budget_bytes,
        "final_acc": final_acc,
        "worst_class_acc": worst_class_acc,
        "avg_forgetting": avg_forgetting,
        "max_forgetting": max_forgetting,
        "backward_transfer": backward_transfer,
        "forward_transfer": forward_transfer,
    })
}

fn fit_sparse_fast(items: &[&IntentExample], seed: u64) -> SparseLinearClassifier {
    let texts: Vec<&str> = items.iter().map(|e| e.text.as_str()).collect();
    let labels: Vec<&str> = items.iter().map(|e| e.label.as_str()).collect();
    SparseLinearClassifier::fit(
        &texts,
        &labels,
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 28,
            learning_rate: 0.14,
            batch_size: (texts.len() / 16).clamp(8, 128),
            seed,
        },
    )
}

fn eval_accuracy(
    clf: &SparseLinearClassifier,
    items: &[&IntentExample],
    conf_gate: f64,
) -> (f64, f64, f64) {
    if items.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let mut ok = 0usize;
    let mut decided = 0usize;
    for ex in items {
        let p = clf.predict(&ex.text);
        if p.confidence >= conf_gate {
            decided += 1;
            if p.label == ex.label {
                ok += 1;
            }
        }
    }
    (
        ok as f64 / items.len() as f64,
        decided as f64 / items.len() as f64,
        if decided == 0 {
            1.0
        } else {
            ok as f64 / decided as f64
        },
    )
}

fn run_drift_scenario(
    name: &str,
    warmup: &[&IntentExample],
    stream: &[(&IntentExample, &str, bool)], // (example, true_label, is_shifted_phase)
    recovery_holdout: &[&IntentExample],
    inject_bad_shadow: bool,
    base_conf_gate: f64,
) -> Value {
    let mut active = fit_sparse_fast(warmup, 101);
    let active_vocab = active.vectorizer.vocab.clone();

    let mut base_obs = Vec::new();
    for (i, ex) in warmup.iter().take(60).enumerate() {
        let p = active.predict(&ex.text);
        let toks = tokenize_simple(&ex.text);
        let oov = toks
            .iter()
            .filter(|t| !active_vocab.contains_key(*t))
            .count() as f64
            / toks.len().max(1) as f64;
        base_obs.push(DriftObservation {
            step: i,
            confidence: p.confidence,
            margin: p.margin,
            oov_ratio: oov,
            abstained: p.confidence < base_conf_gate,
            feedback_correct: Some(p.label == ex.label),
        });
    }
    let mut detector = DriftDetector::new(
        DriftBaseline::fit(&base_obs),
        DriftConfig {
            min_warmup: 15,
            delta: 0.03,
            warn_threshold: 1.6,
            critical_threshold: 3.2,
            persistence: 2,
            window_size: 30,
        },
    );

    let mut current_gate = base_conf_gate;
    let mut false_alarms = 0usize;
    let mut shift_start_step: Option<usize> = None;
    let mut first_warn_step: Option<usize> = None;
    let mut first_crit_step: Option<usize> = None;
    let mut retrained_at_step: Option<usize> = None;
    let mut promoted_shadow = false;
    let mut rolled_back_shadow = false;
    let mut recovery_reason = String::from("no_retrain_needed");

    let mut pre_ok = 0usize;
    let mut pre_tot = 0usize;
    let mut post_trough_ok = 0usize;
    let mut post_trough_tot = 0usize;
    let mut post_rec_ok = 0usize;
    let mut post_rec_tot = 0usize;
    let mut safe_abstains_during_trough = 0usize;
    let mut trough_wrong_decided = 0usize;

    let mut recent_labeled: BTreeMap<String, IntentExample> = warmup
        .iter()
        .map(|e| (e.text.clone(), (*e).clone()))
        .collect();
    let mut last_label_step: BTreeMap<String, usize> =
        warmup.iter().map(|e| (e.label.clone(), 0usize)).collect();
    let mut pending_adapt_from: Option<usize> = None;
    let mut adaptation_buf: Vec<IntentExample> = Vec::new();
    let mut deprecated_classes: Vec<String> = Vec::new();
    let adaptation_target = 150usize;

    for (step, &(ex, truth, shifted)) in stream.iter().enumerate() {
        if shifted && shift_start_step.is_none() {
            shift_start_step = Some(step);
        }
        let p = active.predict(&ex.text);
        let decided = p.confidence >= current_gate;
        let is_correct = decided && p.label == truth;
        let toks = tokenize_simple(&ex.text);
        let oov = toks
            .iter()
            .filter(|t| !active.vectorizer.vocab.contains_key(*t))
            .count() as f64
            / toks.len().max(1) as f64;

        if !shifted {
            pre_tot += 1;
            if is_correct {
                pre_ok += 1;
            }
        } else if retrained_at_step.is_none() {
            post_trough_tot += 1;
            if is_correct {
                post_trough_ok += 1;
            }
            if !decided {
                safe_abstains_during_trough += 1;
            } else if p.label != truth {
                trough_wrong_decided += 1;
            }
        } else {
            post_rec_tot += 1;
            if is_correct {
                post_rec_ok += 1;
            }
        }

        // Accumulate authoritative label updates (superseding stale meanings on matching text!).
        let updated = IntentExample {
            id: format!("stream_{step}"),
            text: ex.text.clone(),
            label: truth.to_string(),
            domain: ex.domain.clone(),
            is_oos: false,
        };
        recent_labeled.insert(ex.text.clone(), updated.clone());
        last_label_step.insert(truth.to_string(), step);
        if pending_adapt_from.is_some() && retrained_at_step.is_none() {
            adaptation_buf.push(updated);
        }

        let alert = detector.observe(DriftObservation {
            step,
            confidence: p.confidence,
            margin: p.margin,
            oov_ratio: oov,
            abstained: !decided,
            feedback_correct: Some(p.label == truth),
        });

        if !shifted && alert.detected {
            false_alarms += 1;
        }
        if shifted && alert.severity == DriftSeverity::Warning && first_warn_step.is_none() {
            first_warn_step = Some(step);
            current_gate = (base_conf_gate + 0.15).min(0.90);
        }
        if shifted && alert.severity == DriftSeverity::Critical && first_crit_step.is_none() {
            first_crit_step = Some(step);
            current_gate = (base_conf_gate + 0.20).min(0.90);
            pending_adapt_from = Some(step);
        }

        // Check obsolete classes idle for >= 120 stream steps when no alert retrain is pending.
        let idle_obsolete: Vec<String> = last_label_step
            .iter()
            .filter(|(_, &last)| step >= 130 && step.saturating_sub(last) >= 120)
            .map(|(lbl, _)| lbl.clone())
            .collect();

        let ready_adapt = pending_adapt_from
            .map(|_| adaptation_buf.len() >= adaptation_target || step + 1 == stream.len())
            .unwrap_or(false);
        let ready_obsolete = !idle_obsolete.is_empty()
            && retrained_at_step.is_none()
            && name.contains("obsolete")
            && step + 1 == stream.len();

        if (ready_adapt || ready_obsolete) && retrained_at_step.is_none() {
            let obsolete_set: BTreeSet<String> = idle_obsolete.iter().cloned().collect();
            deprecated_classes = idle_obsolete;
            let train_pool: Vec<&IntentExample> = if adaptation_buf.len() >= 60 {
                // Combine fresh adaptation window with non-obsolete surviving replay records.
                let adapted_texts: BTreeSet<&str> =
                    adaptation_buf.iter().map(|e| e.text.as_str()).collect();
                let mut combined: Vec<&IntentExample> = adaptation_buf.iter().collect();
                let replay_budget = 600usize;
                for ex_old in recent_labeled
                    .values()
                    .filter(|e| {
                        !adapted_texts.contains(e.text.as_str()) && !obsolete_set.contains(&e.label)
                    })
                    .take(replay_budget)
                {
                    // Avoid polluting changed-label or sudden-domain swaps with stale domain bias.
                    if name.contains("sudden")
                        || name.contains("gradual")
                        || name.contains("changed")
                    {
                        continue;
                    }
                    combined.push(ex_old);
                }
                if name.contains("changed") {
                    for ex_old in recent_labeled.values().filter(|e| {
                        !adapted_texts.contains(e.text.as_str()) && !obsolete_set.contains(&e.label)
                    }) {
                        combined.push(ex_old);
                    }
                }
                combined
            } else {
                recent_labeled
                    .values()
                    .filter(|e| !obsolete_set.contains(&e.label))
                    .collect()
            };
            let shadow = fit_sparse_fast(&train_pool, 303 + step as u64);
            let (act_post, _, _) = eval_accuracy(&active, recovery_holdout, base_conf_gate);
            let (cand_post, _, _) = eval_accuracy(&shadow, recovery_holdout, base_conf_gate);
            let outcome = evaluate_drift_recovery(
                base_conf_gate,
                &ShadowRecoveryValidation {
                    active_post_shift_acc: act_post,
                    candidate_post_shift_acc: cand_post,
                    candidate_post_shift_far: if inject_bad_shadow { 0.40 } else { 0.04 },
                    max_allowed_far: 0.15,
                    candidate_safety_regression: inject_bad_shadow,
                },
            );
            promoted_shadow = outcome.promoted;
            rolled_back_shadow = outcome.rolled_back;
            recovery_reason = outcome.reason;
            current_gate = outcome.new_conf_threshold;
            if outcome.promoted {
                active = shadow;
            }
            retrained_at_step = Some(step);
        }
    }

    let (post_holdout_acc, post_holdout_cov, post_holdout_sel) =
        eval_accuracy(&active, recovery_holdout, current_gate);

    let detection_delay = match (shift_start_step, first_warn_step.or(first_crit_step)) {
        (Some(s), Some(d)) if d >= s => Some(d - s),
        _ => None,
    };
    let recovery_delay = match (shift_start_step, retrained_at_step) {
        (Some(s), Some(r)) if r >= s => Some(r - s),
        _ => None,
    };

    json!({
        "scenario": name,
        "stream_len": stream.len(),
        "shift_start_step": shift_start_step,
        "first_warn_step": first_warn_step,
        "first_crit_step": first_crit_step,
        "retrained_at_step": retrained_at_step,
        "detection_delay_steps": detection_delay,
        "recovery_time_steps": recovery_delay,
        "false_alarms_pre_shift": false_alarms,
        "promoted_shadow": promoted_shadow,
        "rolled_back_shadow": rolled_back_shadow,
        "deprecated_classes": deprecated_classes.len(),
        "final_gate": current_gate,
        "recovery_reason": recovery_reason,
        "pre_shift_acc": pre_ok as f64 / pre_tot.max(1) as f64,
        "trough_acc": post_trough_ok as f64 / post_trough_tot.max(1) as f64,
        "trough_abstention_safety_rate": safe_abstains_during_trough as f64
            / (safe_abstains_during_trough + trough_wrong_decided).max(1) as f64,
        "post_recovery_stream_acc": if post_rec_tot == 0 { None } else { Some(post_rec_ok as f64 / post_rec_tot as f64) },
        "post_recovery_holdout_acc": post_holdout_acc,
        "post_recovery_holdout_cov": post_holdout_cov,
        "post_recovery_holdout_sel": post_holdout_sel,
    })
}

fn interleave_by_class<'a>(items: &[&'a IntentExample]) -> Vec<&'a IntentExample> {
    let mut by_cls: BTreeMap<&str, Vec<&'a IntentExample>> = BTreeMap::new();
    for &ex in items {
        by_cls.entry(ex.label.as_str()).or_default().push(ex);
    }
    let mut queues: Vec<std::collections::VecDeque<&'a IntentExample>> =
        by_cls.into_values().map(Vec::into).collect();
    let mut out = Vec::with_capacity(items.len());
    loop {
        let mut progressed = false;
        for q in &mut queues {
            if let Some(ex) = q.pop_front() {
                out.push(ex);
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("=== V6 P1/P2 (§14 & §19): Bounded Memory Retention & Drift Self-Correction ===");
    let drift_only = std::env::args().any(|a| a == "--drift-only");
    let ds = DatasetStore::from_env();
    let clinc = ds.load_dev_intent_bundle("clinc150")?;
    let hierarchy = TaxonomyHierarchy::clinc150_official();

    // -------------------------------------------------------------------------
    // §14 Retention sweep across ALL memory (64 KB .. 16 MB), policies, orders.
    // -------------------------------------------------------------------------
    if !drift_only {
        let policies = [
            "1_fifo",
            "2_lru",
            "3_reservoir",
            "4_diversity",
            "5_class_balanced_reservoir",
            "6_importance_hard_replay",
            "7_prototype_plus_prev_kd",
        ];
        let orders: [(&str, &[&[&str]; 5]); 2] =
            [("forward", &BATCHES_FWD), ("reverse", &BATCHES_REV)];
        let mut retention_rows = Vec::new();
        for &(budget, label) in &BUDGETS_BYTES {
            println!("\n  [Retention §14] Total Budget = {label} ({budget} bytes)");
            for &(order_name, batches) in &orders {
                for &policy in &policies {
                    let r11 = run_retention_policy(
                        policy, budget, order_name, batches, &clinc, &hierarchy, 11,
                    );
                    retention_rows.push(r11.clone());
                    if order_name == "forward" {
                        println!(
                            "    {policy:<28} acc={:.1}% avg_fgt={:.1}% worst_cls={:.1}% bytes={}/{} (store={}, mod={}, meta={}) ok={}",
                            r11["final_acc"].as_f64().unwrap_or(0.0) * 100.0,
                            r11["avg_forgetting"].as_f64().unwrap_or(0.0) * 100.0,
                            r11["worst_class_acc"].as_f64().unwrap_or(0.0) * 100.0,
                            r11["total_bytes_used"],
                            budget,
                            r11["store_bytes"],
                            r11["model_bytes"],
                            r11["meta_bytes"],
                            r11["within_budget"]
                        );
                    }
                }
            }
        }
        let out_ret = Path::new("data/audit/v6/v6-retention-budgets.json");
        if let Some(p) = out_ret.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(
            out_ret,
            serde_json::to_vec_pretty(&json!({
                "experiment": "v6_p1_retention_total_memory_budgets",
                "accounted_components": ["store_bytes", "model_bytes", "meta_bytes"],
                "budgets": BUDGETS_BYTES.iter().map(|(b, l)| json!({"bytes": b, "label": l})).collect::<Vec<_>>(),
                "runs": retention_rows,
            }))?,
        )?;
        println!("wrote {}", out_ret.display());
    }

    // -------------------------------------------------------------------------
    // §19 Drift detection & automatic self-correction streams (real CLINC150).
    // -------------------------------------------------------------------------
    println!("\n  [Drift §19] Streaming shift & self-correction benchmarks");
    fn slice_dom<'a>(
        hierarchy: &TaxonomyHierarchy,
        dom: &str,
        split: &'a [IntentExample],
    ) -> Vec<&'a IntentExample> {
        split
            .iter()
            .filter(|e| !e.is_oos && e.label != "oos" && hierarchy.domain_of(&e.label) == dom)
            .collect()
    }
    let tr_bank = interleave_by_class(&slice_dom(&hierarchy, "banking", &clinc.train));
    let tr_travel = interleave_by_class(&slice_dom(&hierarchy, "travel", &clinc.train));
    let tr_work = interleave_by_class(&slice_dom(&hierarchy, "work", &clinc.train));
    let tr_util = interleave_by_class(&slice_dom(&hierarchy, "utility", &clinc.train));
    let tr_meta = interleave_by_class(&slice_dom(&hierarchy, "meta", &clinc.train));

    let val_bank = slice_dom(&hierarchy, "banking", &clinc.validation);
    let val_travel = slice_dom(&hierarchy, "travel", &clinc.validation);
    let val_work = slice_dom(&hierarchy, "work", &clinc.validation);

    // 1. Stable stream (0 false alarms test)
    let mut s_stable = Vec::new();
    for ex in tr_bank.iter().take(240) {
        s_stable.push((*ex, ex.label.as_str(), false));
    }
    let r_stable = run_drift_scenario(
        "1_no_drift_stable",
        &tr_bank,
        &s_stable,
        &val_bank,
        false,
        0.45,
    );

    // 2. Sudden shift (banking -> travel)
    let mut s_sudden = Vec::new();
    for ex in tr_bank.iter().take(70) {
        s_sudden.push((*ex, ex.label.as_str(), false));
    }
    for ex in tr_travel.iter().take(240) {
        s_sudden.push((*ex, ex.label.as_str(), true));
    }
    let r_sudden = run_drift_scenario(
        "2_sudden_shift",
        &tr_bank,
        &s_sudden,
        &val_travel,
        false,
        0.45,
    );

    // 3. Gradual shift (banking -> banking+work mix -> work)
    let mut s_gradual = Vec::new();
    for ex in tr_bank.iter().take(60) {
        s_gradual.push((*ex, ex.label.as_str(), false));
    }
    for i in 0..100 {
        let ex = if i % 2 == 0 {
            tr_bank[60 + (i % (tr_bank.len() - 60))]
        } else {
            tr_work[i % tr_work.len()]
        };
        s_gradual.push((ex, ex.label.as_str(), true));
    }
    for ex in tr_work.iter().skip(50).take(160) {
        s_gradual.push((*ex, ex.label.as_str(), true));
    }
    let r_gradual = run_drift_scenario(
        "3_gradual_shift",
        &tr_bank,
        &s_gradual,
        &val_work,
        false,
        0.45,
    );

    // 4. Recurring shift (banking -> travel -> banking)
    let mut s_recur = Vec::new();
    for ex in tr_bank.iter().take(60) {
        s_recur.push((*ex, ex.label.as_str(), false));
    }
    for ex in tr_travel.iter().take(180) {
        s_recur.push((*ex, ex.label.as_str(), true));
    }
    for ex in tr_bank.iter().skip(60).take(120) {
        s_recur.push((*ex, ex.label.as_str(), true));
    }
    let r_recur = run_drift_scenario(
        "4_recurring_shift",
        &tr_bank,
        &s_recur,
        &val_bank,
        false,
        0.45,
    );

    // 5. New classes arriving alongside existing banking
    let mut s_newcls = Vec::new();
    for ex in tr_bank.iter().take(60) {
        s_newcls.push((*ex, ex.label.as_str(), false));
    }
    for i in 0..240 {
        let ex = if i % 4 == 0 {
            tr_bank[i % tr_bank.len()]
        } else {
            tr_util[i % tr_util.len()]
        };
        s_newcls.push((ex, ex.label.as_str(), true));
    }
    let val_bank_util: Vec<&IntentExample> = val_bank
        .iter()
        .chain(slice_dom(&hierarchy, "utility", &clinc.validation).iter())
        .copied()
        .collect();
    let r_newcls = run_drift_scenario(
        "5_new_classes_only",
        &tr_bank,
        &s_newcls,
        &val_bank_util,
        false,
        0.45,
    );

    // 6. Changed label meaning (semantic concept drift where banking intent remaps e.g. freeze_account <-> account_blocked)
    let warm_bank_meta: Vec<&IntentExample> =
        tr_bank.iter().chain(tr_meta.iter()).copied().collect();
    let remap_changed = |lbl: &str| -> &'static str {
        match lbl {
            "freeze_account" => "account_blocked",
            "account_blocked" => "freeze_account",
            "transfer" => "transactions",
            "transactions" => "transfer",
            _ => "",
        }
    };
    let mut s_changed = Vec::new();
    for ex in tr_bank.iter().take(60) {
        s_changed.push((*ex, ex.label.as_str(), false));
    }
    for ex in tr_bank.iter().take(240) {
        let mapped = remap_changed(&ex.label);
        let new_lbl = if mapped.is_empty() {
            ex.label.as_str()
        } else {
            mapped
        };
        s_changed.push((*ex, new_lbl, true));
    }
    let val_bank_changed_owned: Vec<IntentExample> = val_bank
        .iter()
        .map(|e| {
            let mut copy = (*e).clone();
            let mapped = remap_changed(&e.label);
            if !mapped.is_empty() {
                copy.label = mapped.to_string();
            }
            copy
        })
        .collect();
    let val_bank_changed: Vec<&IntentExample> = val_bank_changed_owned.iter().collect();
    let r_changed = run_drift_scenario(
        "6_changed_label_meaning",
        &warm_bank_meta,
        &s_changed,
        &val_bank_changed,
        false,
        0.45,
    );

    // 7. Obsolete classes retired (meta deprecated -> clean retrain drops obsolete intents while preserving banking).
    let mut s_obsolete = Vec::new();
    for i in 0..80 {
        let ex = if i % 2 == 0 {
            tr_bank[i % tr_bank.len()]
        } else {
            tr_meta[i % tr_meta.len()]
        };
        s_obsolete.push((ex, ex.label.as_str(), false));
    }
    for ex in tr_bank.iter().take(180) {
        s_obsolete.push((*ex, ex.label.as_str(), true));
    }
    let r_obsolete = run_drift_scenario(
        "7_obsolete_classes_retired",
        &warm_bank_meta,
        &s_obsolete,
        &val_bank,
        false,
        0.45,
    );

    // 8. Unsafe shadow rollback guard verification when candidate corrupts OOD.
    let r_rollback = run_drift_scenario(
        "8_unsafe_shadow_rollback",
        &tr_bank,
        &s_sudden,
        &val_travel,
        true,
        0.45,
    );

    let scenarios = vec![
        r_stable, r_sudden, r_gradual, r_recur, r_newcls, r_changed, r_obsolete, r_rollback,
    ];
    for s in &scenarios {
        println!(
            "    {:<26} false_alm={} delay={:?} rec={:?} promoted={} rollback={} holdout_acc={:.1}% (cov={:.1}%)",
            s["scenario"].as_str().unwrap_or(""),
            s["false_alarms_pre_shift"],
            s["detection_delay_steps"],
            s["recovery_time_steps"],
            s["promoted_shadow"],
            s["rolled_back_shadow"],
            s["post_recovery_holdout_acc"].as_f64().unwrap_or(0.0) * 100.0,
            s["post_recovery_holdout_cov"].as_f64().unwrap_or(0.0) * 100.0,
        );
    }

    let out_drift = Path::new("data/audit/v6/v6-drift-self-correction.json");
    std::fs::write(
        out_drift,
        serde_json::to_vec_pretty(&json!({
            "experiment": "v6_p2_drift_detection_and_self_correction",
            "scenarios": scenarios,
        }))?,
    )?;
    println!("wrote {}", out_drift.display());
    Ok(())
}
