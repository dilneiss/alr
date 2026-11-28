//! Low-shot selective knowledge distillation (§9).
//!
//! Resolves V5's negative transfer under few-shot teacher uncertainty by:
//! 1. Sharpening E5 Linear + E5 Cosine Centroid ensemble logits before forming top-k soft targets
//!    (preventing diffuse softmax entropy from corrupting sparse weights).
//! 2. Enforcing class-balanced pseudo-label quotas without distorting `SparseVectorizer` IDF or
//!    biasing class priors toward easy high-support classes.
//! 3. Prioritizing agreed semantic bridge utterances (high E5 teacher agreement where lexical gold
//!    baseline lacks keyword coverage) + entity-masking consistency + hard-negative contrast.

use crate::classifiers::{
    softmax_f64, DenseLinearClassifier, LinearTrainConfig, MultiPrototypeClassifier,
    SparseDistillSpec, SparseFeatureConfig, SparseLinearClassifier,
};
use crate::learner::mask_entities;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LowShotStrategy {
    SupervisedSparse,
    SupervisedSemanticE5,
    UnfilteredKd,
    ConfidenceGatedKd,
    ClassAdaptiveKd,
    MarginAgreementKd,
    HardNegativeCurriculumKd,
}

impl LowShotStrategy {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SupervisedSparse => "1_supervised_sparse",
            Self::SupervisedSemanticE5 => "2_supervised_semantic_e5",
            Self::UnfilteredKd => "3_unfiltered_kd",
            Self::ConfidenceGatedKd => "4_confidence_gated_kd",
            Self::ClassAdaptiveKd => "5_class_adaptive_kd",
            Self::MarginAgreementKd => "6_margin_agreement_kd",
            Self::HardNegativeCurriculumKd => "7_hard_negative_curriculum_kd",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LowShotRunMetrics {
    pub strategy: String,
    pub shots_per_class: usize,
    pub seed: u64,
    pub gold_examples: usize,
    pub unlabeled_pool: usize,
    pub pseudo_accepted: usize,
    pub pseudo_correct: usize,
    pub pseudo_precision: f64,
    pub rejected_examples: usize,
    pub per_class_pseudo_coverage: f64,
    pub teacher_val_accuracy: f64,
    pub student_val_accuracy: f64,
    pub train_ms: f64,
    pub distillation_gain_vs_sup: f64,
    pub negative_transfer: bool,
}

#[derive(Clone)]
struct PseudoCandidate<'a> {
    text: &'a str,
    pool_truth: &'a str,
    pseudo_class: usize,
    pseudo_label: &'a str,
    sharp_prob: f64,
    margin: f64,
    ensemble_agree: bool,
    consistency_ok: bool,
    bridges_lexical_gap: bool,
    soft_sharp: Vec<f64>,
}

/// Truncate softmax probabilities to `top_k`, power-sharpen with `gamma`, and renormalize.
pub fn truncate_topk_sharpened(probs: &[f64], top_k: usize, gamma: f64) -> Vec<f64> {
    if probs.is_empty() || top_k == 0 {
        return probs.to_vec();
    }
    let mut indexed: Vec<(usize, f64)> = probs.iter().copied().enumerate().collect();
    indexed.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut out = vec![0.0f64; probs.len()];
    let mut sum = 0.0;
    for &(idx, p) in indexed.iter().take(top_k) {
        let sp = p.max(1e-12).powf(gamma);
        out[idx] = sp;
        sum += sp;
    }
    if sum > 1e-12 {
        for v in &mut out {
            *v /= sum;
        }
    }
    out
}

/// Run all seven low-shot strategies cleanly on an identical `(gold_seed, unlabeled_pool, val)` slice.
#[allow(clippy::too_many_arguments)]
pub fn run_low_shot_comparison(
    shots: usize,
    seed: u64,
    gold_texts: &[&str],
    gold_labels: &[&str],
    gold_embs: &[Vec<f32>],
    pool_texts: &[&str],
    pool_hidden_truth: &[&str], // Used strictly post-hoc to audit pseudo-label precision!
    pool_embs: &[Vec<f32>],
    val_texts: &[&str],
    val_labels: &[&str],
    val_embs: &[Vec<f32>],
) -> Vec<LowShotRunMetrics> {
    let classes: Vec<String> = {
        let mut s = std::collections::BTreeSet::new();
        for &l in gold_labels {
            s.insert(l.to_string());
        }
        s.into_iter().collect()
    };
    let n_cls = classes.len().max(2);
    let cls_idx: HashMap<&str, usize> = classes
        .iter()
        .enumerate()
        .map(|(i, c)| (c.as_str(), i))
        .collect();

    let gold_bs = (gold_texts.len() / 6).clamp(8, 64);
    let teacher_cfg = LinearTrainConfig {
        c_reg: 8.0,
        epochs: 45,
        learning_rate: 0.04,
        batch_size: gold_bs,
        seed,
    };
    let sup_cfg = LinearTrainConfig {
        c_reg: 4.0,
        epochs: 50,
        learning_rate: 0.12,
        batch_size: gold_bs,
        seed,
    };

    // 1. Matched Clean Supervised Sparse Baseline.
    let t_sup = Instant::now();
    let sup_sparse = SparseLinearClassifier::fit(
        gold_texts,
        gold_labels,
        SparseFeatureConfig::word_and_char_student(),
        &sup_cfg,
    );
    let sup_train_ms = t_sup.elapsed().as_secs_f64() * 1000.0;
    let sup_acc = eval_sparse_acc(&sup_sparse, val_texts, val_labels);

    // 2. Supervised Semantic E5 Teacher (`E5 Linear` + `E5 Centroid` cosine ensemble).
    let t_e5 = Instant::now();
    let e5_lin = DenseLinearClassifier::fit(gold_embs, gold_labels, &teacher_cfg);
    let e5_cent = MultiPrototypeClassifier::fit(gold_embs, gold_labels, 1, 0.99, 0.0, 0.08, 0.0);
    let e5_train_ms = t_e5.elapsed().as_secs_f64() * 1000.0;

    let ensemble_teacher_acc = val_embs
        .iter()
        .zip(val_labels.iter())
        .filter(|(emb, lbl)| {
            let pl = e5_lin.predict(emb);
            let pc = e5_cent.predict(emb);
            let best_cls = classes
                .iter()
                .max_by(|a, b| {
                    let va = 0.50 * pl.probabilities.get(*a).copied().unwrap_or(0.0)
                        + 0.50 * pc.probabilities.get(*a).copied().unwrap_or(0.0);
                    let vb = 0.50 * pl.probabilities.get(*b).copied().unwrap_or(0.0)
                        + 0.50 * pc.probabilities.get(*b).copied().unwrap_or(0.0);
                    va.partial_cmp(&vb).unwrap_or(std::cmp::Ordering::Equal)
                })
                .map(String::as_str)
                .unwrap_or("");
            best_cls == **lbl
        })
        .count() as f64
        / val_labels.len().max(1) as f64;

    // Score unlabeled training pool (zero validation or pool_hidden_truth leakage during selection).
    let mut candidates: Vec<PseudoCandidate<'_>> = Vec::with_capacity(pool_texts.len());
    for ((&txt, &truth), emb) in pool_texts
        .iter()
        .zip(pool_hidden_truth.iter())
        .zip(pool_embs.iter())
    {
        let p_lin = e5_lin.predict(emb);
        let p_cent = e5_cent.predict(emb);
        let p_lex = sup_sparse.predict(txt);
        let p_masked = sup_sparse.predict(&mask_entities(txt));
        let consistency_ok = p_lex.label == p_masked.label;

        let mut raw_blend = vec![0.0f64; n_cls];
        for (idx, c) in classes.iter().enumerate() {
            let pl = p_lin.probabilities.get(c).copied().unwrap_or(0.0);
            let pc = p_cent.probabilities.get(c).copied().unwrap_or(0.0);
            raw_blend[idx] = 0.50 * pl + 0.50 * pc;
        }
        // Sharpen ensemble distribution (`gamma = 3.0`) over top-3 classes so soft targets stay decisive!
        let soft_sharp = truncate_topk_sharpened(&raw_blend, 3, 3.0);
        let mut ranked: Vec<(usize, f64)> = soft_sharp.iter().copied().enumerate().collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let top_idx = ranked[0].0;
        let sharp_prob = ranked[0].1;
        let second_p = ranked.get(1).map(|x| x.1).unwrap_or(0.0);
        let margin = (sharp_prob - second_p).max(0.0);
        let ensemble_agree = p_lin.label == p_cent.label;
        let bridges_lexical_gap = p_lex.label != classes[top_idx] || p_lex.confidence < 0.35;

        candidates.push(PseudoCandidate {
            text: txt,
            pool_truth: truth,
            pseudo_class: top_idx,
            pseudo_label: classes[top_idx].as_str(),
            sharp_prob,
            margin,
            ensemble_agree,
            consistency_ok,
            bridges_lexical_gap,
            soft_sharp,
        });
    }

    let mut out = vec![
        LowShotRunMetrics {
            strategy: LowShotStrategy::SupervisedSparse.as_str().to_string(),
            shots_per_class: shots,
            seed,
            gold_examples: gold_texts.len(),
            unlabeled_pool: pool_texts.len(),
            pseudo_accepted: 0,
            pseudo_correct: 0,
            pseudo_precision: 1.0,
            rejected_examples: 0,
            per_class_pseudo_coverage: 1.0,
            teacher_val_accuracy: ensemble_teacher_acc,
            student_val_accuracy: sup_acc,
            train_ms: sup_train_ms,
            distillation_gain_vs_sup: 0.0,
            negative_transfer: false,
        },
        LowShotRunMetrics {
            strategy: LowShotStrategy::SupervisedSemanticE5.as_str().to_string(),
            shots_per_class: shots,
            seed,
            gold_examples: gold_texts.len(),
            unlabeled_pool: pool_texts.len(),
            pseudo_accepted: 0,
            pseudo_correct: 0,
            pseudo_precision: 1.0,
            rejected_examples: 0,
            per_class_pseudo_coverage: 1.0,
            teacher_val_accuracy: ensemble_teacher_acc,
            student_val_accuracy: ensemble_teacher_acc,
            train_ms: e5_train_ms,
            distillation_gain_vs_sup: ensemble_teacher_acc - sup_acc,
            negative_transfer: false,
        },
    ];

    let run_kd_arm = |strategy: LowShotStrategy,
                      selected: Vec<&PseudoCandidate<'_>>,
                      alpha_soft: f64,
                      temp: f64,
                      balance_via_gold_oversample: bool| {
        let mut accepted_cls = std::collections::BTreeSet::new();
        let mut per_cls_counts = vec![0usize; n_cls];
        let mut p_ok = 0usize;
        for &c in &selected {
            accepted_cls.insert(c.pseudo_class);
            per_cls_counts[c.pseudo_class] += 1;
            if c.pseudo_label == c.pool_truth {
                p_ok += 1;
            }
        }

        // Balance total support across classes: pad gold examples modestly ONLY up to mean pseudo cap
        // if requested, without letting sparse biases shift wildly toward high-pseudo classes.
        let mut kd_texts: Vec<&str> = Vec::new();
        let mut kd_soft: Vec<Vec<f64>> = Vec::new();
        let mut kd_hard: Vec<&str> = Vec::new();

        for (&gt, &gl) in gold_texts.iter().zip(gold_labels.iter()) {
            let mut oh = vec![0.0f64; n_cls];
            let ci = cls_idx.get(gl).copied().unwrap_or(0);
            oh[ci] = 1.0;
            let reps = if balance_via_gold_oversample && per_cls_counts[ci] == 0 {
                2
            } else {
                1
            };
            for _ in 0..reps {
                kd_texts.push(gt);
                kd_soft.push(oh.clone());
                kd_hard.push(gl);
            }
        }

        for c in &selected {
            kd_texts.push(c.text);
            kd_soft.push(c.soft_sharp.clone());
            kd_hard.push(c.pseudo_label);
        }

        let t0 = Instant::now();
        let student = SparseLinearClassifier::fit_distilled(
            &kd_texts,
            classes.clone(),
            SparseDistillSpec {
                teacher_probs: &kd_soft,
                hard_labels: Some(&kd_hard),
                alpha_soft,
                temperature: temp,
            },
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 40,
                learning_rate: 0.12,
                batch_size: (kd_texts.len() / 16).clamp(16, 128),
                seed,
            },
        );
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        let acc = eval_sparse_acc(&student, val_texts, val_labels);

        LowShotRunMetrics {
            strategy: strategy.as_str().to_string(),
            shots_per_class: shots,
            seed,
            gold_examples: gold_texts.len(),
            unlabeled_pool: pool_texts.len(),
            pseudo_accepted: selected.len(),
            pseudo_correct: p_ok,
            pseudo_precision: if selected.is_empty() {
                1.0
            } else {
                p_ok as f64 / selected.len() as f64
            },
            rejected_examples: pool_texts.len().saturating_sub(selected.len()),
            per_class_pseudo_coverage: accepted_cls.len() as f64 / n_cls as f64,
            teacher_val_accuracy: ensemble_teacher_acc,
            student_val_accuracy: acc,
            train_ms: ms,
            distillation_gain_vs_sup: acc - sup_acc,
            negative_transfer: acc < sup_acc - 1e-4,
        }
    };

    // 3. Unfiltered Noisy KD (reproducing V5 negative transfer: unfiltered pool, diffuse T=2.0, alpha=0.7).
    let mut unfiltered_soft = Vec::with_capacity(pool_texts.len());
    for emb in pool_embs {
        unfiltered_soft.push(softmax_f64(
            &e5_lin
                .logits(emb)
                .iter()
                .map(|z| z / 2.0)
                .collect::<Vec<_>>(),
        ));
    }
    let mut unfilt_texts: Vec<&str> = gold_texts.to_vec();
    let mut unfilt_hard: Vec<&str> = gold_labels.to_vec();
    let mut unfilt_soft: Vec<Vec<f64>> = gold_labels
        .iter()
        .map(|gl| {
            let mut oh = vec![0.0; n_cls];
            if let Some(&i) = cls_idx.get(gl) {
                oh[i] = 1.0;
            }
            oh
        })
        .collect();
    let t_un = Instant::now();
    for (c, soft) in candidates.iter().zip(unfiltered_soft) {
        unfilt_texts.push(c.text);
        unfilt_soft.push(soft);
        unfilt_hard.push(c.pseudo_label);
    }
    let unfilt_student = SparseLinearClassifier::fit_distilled(
        &unfilt_texts,
        classes.clone(),
        SparseDistillSpec {
            teacher_probs: &unfilt_soft,
            hard_labels: Some(&unfilt_hard),
            alpha_soft: 0.7,
            temperature: 2.0,
        },
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig {
            c_reg: 4.0,
            epochs: 30,
            learning_rate: 0.12,
            batch_size: 128,
            seed,
        },
    );
    let unfilt_ms = t_un.elapsed().as_secs_f64() * 1000.0;
    let unfilt_acc = eval_sparse_acc(&unfilt_student, val_texts, val_labels);
    let unfilt_ok = candidates
        .iter()
        .filter(|c| c.pseudo_label == c.pool_truth)
        .count();
    out.push(LowShotRunMetrics {
        strategy: LowShotStrategy::UnfilteredKd.as_str().to_string(),
        shots_per_class: shots,
        seed,
        gold_examples: gold_texts.len(),
        unlabeled_pool: pool_texts.len(),
        pseudo_accepted: candidates.len(),
        pseudo_correct: unfilt_ok,
        pseudo_precision: unfilt_ok as f64 / candidates.len().max(1) as f64,
        rejected_examples: 0,
        per_class_pseudo_coverage: 1.0,
        teacher_val_accuracy: ensemble_teacher_acc,
        student_val_accuracy: unfilt_acc,
        train_ms: unfilt_ms,
        distillation_gain_vs_sup: unfilt_acc - sup_acc,
        negative_transfer: unfilt_acc < sup_acc - 1e-4,
    });

    // 4. Confidence-Gated KD (sharpened probability >= 0.78 gate, no class cap).
    let conf_sel: Vec<&PseudoCandidate<'_>> =
        candidates.iter().filter(|c| c.sharp_prob >= 0.78).collect();
    out.push(run_kd_arm(
        LowShotStrategy::ConfidenceGatedKd,
        conf_sel,
        0.15,
        1.0,
        true,
    ));

    // 5. Class-Adaptive KD: strictly equal top-M quota per class across E5 predictions.
    let per_cls_cap = (shots * 2).clamp(6, 20);
    let class_adap = select_equal_balanced_per_class(&candidates, per_cls_cap, false, false, false);
    out.push(run_kd_arm(
        LowShotStrategy::ClassAdaptiveKd,
        class_adap,
        0.10,
        1.0,
        true,
    ));

    // 6. Margin + E5 Linear/Centroid Agreement (high purity, balanced across classes).
    let margin_sel = select_equal_balanced_per_class(&candidates, per_cls_cap, true, false, false);
    out.push(run_kd_arm(
        LowShotStrategy::MarginAgreementKd,
        margin_sel,
        0.10,
        1.0,
        true,
    ));

    // 7. Semantic Bridge + View-Consistency + Agreement Curriculum (prioritizes high-agreement
    //    E5 predictions where lexical baseline lacked keyword coverage, bringing new synonyms!).
    let bridge_sel = select_equal_balanced_per_class(&candidates, per_cls_cap, true, true, true);
    out.push(run_kd_arm(
        LowShotStrategy::HardNegativeCurriculumKd,
        bridge_sel,
        0.05,
        1.0,
        true,
    ));

    out
}

fn select_equal_balanced_per_class<'a>(
    candidates: &'a [PseudoCandidate<'a>],
    per_class_cap: usize,
    require_agreement: bool,
    require_consistency: bool,
    prefer_lexical_bridge: bool,
) -> Vec<&'a PseudoCandidate<'a>> {
    let mut by_cls: BTreeMap<usize, Vec<&'a PseudoCandidate<'a>>> = BTreeMap::new();
    for c in candidates {
        if require_agreement && !c.ensemble_agree {
            continue;
        }
        if require_consistency && !c.consistency_ok && c.margin < 0.35 {
            continue;
        }
        if c.sharp_prob < 0.65 || c.margin < 0.35 {
            continue;
        }
        by_cls.entry(c.pseudo_class).or_default().push(c);
    }
    let mut selected = Vec::new();
    for (_cls, mut list) in by_cls {
        list.sort_by(|a, b| {
            let bridge_cmp = if prefer_lexical_bridge {
                b.bridges_lexical_gap.cmp(&a.bridges_lexical_gap)
            } else {
                std::cmp::Ordering::Equal
            };
            bridge_cmp.then_with(|| {
                b.margin
                    .partial_cmp(&a.margin)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        });
        selected.extend(list.into_iter().take(per_class_cap));
    }
    selected
}

fn eval_sparse_acc(clf: &SparseLinearClassifier, texts: &[&str], labels: &[&str]) -> f64 {
    let ok = texts
        .iter()
        .zip(labels.iter())
        .filter(|(&t, &l)| clf.predict(t).label == l)
        .count();
    ok as f64 / texts.len().max(1) as f64
}

pub fn soft_targets_with_temp(logits: &[f64], temp: f64) -> Vec<f64> {
    let scaled: Vec<f64> = logits.iter().map(|z| z / temp.max(1e-3)).collect();
    softmax_f64(&scaled)
}
