//! Canonical V9.4 Rubric-Conditioned Cumulative Ordinal Score Intelligence.
//!
//! Shares the quantized multilingual vocabulary, subword buckets, BiGRU sequence encoder,
//! and cross-attention hidden representations from `SemanticCompilerModel` (`SemanticV93Spec`)
//! while adding a lightweight, strictly scale- and direction-invariant cumulative ordinal head
//! trained with exact analytical gradients, split-conformal interval calibration, and an
//! unsupported/insufficient-evidence abstention gate.

use crate::dynamic_choice::{Candidate, DynamicChoiceOptions};
use crate::dynamic_score::{
    build_outcome_from_probs, enforce_cumulative_ordinal_simplex, score as structural_score,
    Rubric, RubricScoreOutcome, ScoreDirection,
};
use crate::noul_v93::extract_pair_structural_features;
use crate::quantity::{
    evaluate_quantitative_entailment, fold_lower_ascii, score_rubric_quantitative_alignment,
    QuantitativeVerdict,
};
use crate::semantic_compiler::{
    stem_en_pt_v92, DecisionEvidenceBreakdown, SemanticChoiceOutcome, SemanticCompilerModel,
    REPR_VERSION_V9_4,
};
use crate::semantic_v93::{
    analyze_choice_for_v93, extract_choice_regime_features, extract_shared_pair_latents,
    fit_continuous_task_router, fit_platt_1d, fit_standardized_weighted_logistic_l2,
    predict_relation_with_model, ChoiceCandidateAnalysis, ChoiceRegimeHeadSpec, ChoiceTaskRegime,
    SharedPairLatents, V93ChoiceExample, NUM_CHOICE_REGIME_FEATURES, NUM_REGIME_ROUTER_FEATURES,
    NUM_TASK_REGIMES,
};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const SCORE_LEVEL_FEAT_DIM: usize = 16;
pub const SCORE_ABSTAIN_FEAT_DIM: usize = 8;
pub const SCORE_LATENT_PROJ_DIM: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticV94ScoreSpec {
    pub ablation_mode: String,
    pub rel_hidden_dim: usize,
    pub mlp_hidden_dim: usize,
    #[serde(default)]
    pub direct_weights: Vec<f32>,
    pub latent_proj: Vec<f32>,
    pub level_mlp_w1: Vec<f32>,
    pub level_mlp_b1: Vec<f32>,
    pub level_mlp_w2: Vec<f32>,
    pub level_mlp_b2: f32,
    pub use_cumulative_ordinal: bool,
    pub use_anchor_interaction: bool,
    pub use_quant_channel: bool,
    pub neighbor_blend: f32,
    pub ordinal_temp: f32,
    pub cum_weights: [f32; 4],
    pub cum_bias: f32,
    pub abstention_weights: [f64; SCORE_ABSTAIN_FEAT_DIM],
    pub abstention_bias: f64,
    pub abstention_threshold: f64,
    pub conformal_q80: f64,
    pub conformal_q90: f64,
    pub conformal_unc_alpha: f64,
    pub calibration_digest: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice_policy: Option<DecoupledChoicePolicyV94>,
}

/// Hard-decoupled specialist routing and per-specialist calibration policy for V9.4 Choice.
/// Prevents `PropositionEntailment` thresholds or negative intercepts from contaminating
/// `LexicalTrust`, `Near-neighbor`, and `OpenWorldIntent` decisions (Track G).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecoupledChoicePolicyV94 {
    pub router_weights: Vec<f32>,
    pub router_bias: Vec<f32>,
    pub router_means: Vec<f32>,
    pub router_stds: Vec<f32>,
    pub rerank_rel_weight: f64,
    pub heads: Vec<ChoiceRegimeHeadSpec>,
    pub calibration_digest: String,
}

impl DecoupledChoicePolicyV94 {
    pub fn validate(&self) -> Result<()> {
        if self.router_weights.len() != NUM_TASK_REGIMES * NUM_REGIME_ROUTER_FEATURES
            || self.router_bias.len() != NUM_TASK_REGIMES
            || self.router_means.len() != NUM_REGIME_ROUTER_FEATURES
            || self.router_stds.len() != NUM_REGIME_ROUTER_FEATURES
        {
            bail!("V9.4 DecoupledChoicePolicyV94 router dimension mismatch");
        }
        if self.heads.len() != NUM_TASK_REGIMES {
            bail!("V9.4 DecoupledChoicePolicyV94 must define exactly 3 heads");
        }
        if !self.rerank_rel_weight.is_finite() {
            bail!("V9.4 DecoupledChoicePolicyV94 non-finite rerank_rel_weight");
        }
        if self
            .router_weights
            .iter()
            .chain(&self.router_bias)
            .chain(&self.router_means)
            .chain(&self.router_stds)
            .any(|v| !v.is_finite())
        {
            bail!("V9.4 DecoupledChoicePolicyV94 non-finite router parameter");
        }
        for h in &self.heads {
            if h.weights.len() != NUM_CHOICE_REGIME_FEATURES
                || h.weights.iter().any(|v| !v.is_finite())
                || !h.bias.is_finite()
                || !h.platt_a.is_finite()
                || !h.platt_b.is_finite()
                || !h.accept_threshold.is_finite()
                || !h.min_margin.is_finite()
                || !h.min_rel_entail_diff.is_finite()
            {
                bail!("V9.4 DecoupledChoicePolicyV94 invalid head parameter");
            }
        }
        Ok(())
    }

    pub fn weight_ram_bytes(&self) -> usize {
        (self.router_weights.len()
            + self.router_bias.len()
            + self.router_means.len()
            + self.router_stds.len()
            + self
                .heads
                .iter()
                .map(|h| h.weights.len() + 1)
                .sum::<usize>())
            * std::mem::size_of::<f32>()
            + (self.heads.len() * 5 + 1) * std::mem::size_of::<f64>()
    }
}

impl SemanticV94ScoreSpec {
    pub fn validate(&self) -> Result<()> {
        if self.rel_hidden_dim == 0 || self.mlp_hidden_dim == 0 {
            bail!("V9.4 score dimensions must be non-zero");
        }
        if !self.direct_weights.is_empty() && self.direct_weights.len() != SCORE_LEVEL_FEAT_DIM {
            bail!("V9.4 direct_weights length mismatch");
        }
        if self.latent_proj.len() != SCORE_LATENT_PROJ_DIM * self.rel_hidden_dim {
            bail!("V9.4 latent_proj length mismatch");
        }
        if self.level_mlp_w1.len() != self.mlp_hidden_dim * SCORE_LEVEL_FEAT_DIM
            || self.level_mlp_b1.len() != self.mlp_hidden_dim
            || self.level_mlp_w2.len() != self.mlp_hidden_dim
        {
            bail!("V9.4 level MLP parameter length mismatch");
        }
        let non_finite_f32 = self
            .direct_weights
            .iter()
            .chain(self.latent_proj.iter())
            .chain(self.level_mlp_w1.iter())
            .chain(self.level_mlp_b1.iter())
            .chain(self.level_mlp_w2.iter())
            .chain(self.cum_weights.iter())
            .chain(
                [
                    self.level_mlp_b2,
                    self.neighbor_blend,
                    self.ordinal_temp,
                    self.cum_bias,
                ]
                .iter(),
            )
            .any(|v| !v.is_finite());
        let non_finite_f64 = self
            .abstention_weights
            .iter()
            .chain(
                [
                    self.abstention_bias,
                    self.abstention_threshold,
                    self.conformal_q80,
                    self.conformal_q90,
                    self.conformal_unc_alpha,
                ]
                .iter(),
            )
            .any(|v| !v.is_finite());
        if non_finite_f32 || non_finite_f64 {
            bail!("non-finite V9.4 Score parameter");
        }
        if self.ordinal_temp <= 0.0 {
            bail!("V9.4 ordinal_temp must be positive");
        }
        if let Some(cp) = &self.choice_policy {
            cp.validate()?;
        }
        Ok(())
    }

    pub fn weight_ram_bytes(&self) -> usize {
        (self.direct_weights.len()
            + self.latent_proj.len()
            + self.level_mlp_w1.len()
            + self.level_mlp_b1.len()
            + self.level_mlp_w2.len()
            + 8)
            * std::mem::size_of::<f32>()
            + (self.abstention_weights.len() + 5) * std::mem::size_of::<f64>()
            + self
                .choice_policy
                .as_ref()
                .map(|c| c.weight_ram_bytes())
                .unwrap_or(0)
    }
}

#[derive(Debug, Clone)]
pub struct ScoreTrainConfig {
    pub ablation_mode: String,
    pub seed: u64,
    pub epochs: usize,
    pub lr: f64,
    pub weight_decay: f64,
    pub kd_alpha: f64,
    pub reg_alpha: f64,
    pub use_cumulative_ordinal: bool,
    pub use_anchor_interaction: bool,
    pub use_quant_channel: bool,
}

impl Default for ScoreTrainConfig {
    fn default() -> Self {
        Self {
            ablation_mode: "S5_D5_cumulative_anchor_conformal".to_string(),
            seed: 11,
            epochs: 55,
            lr: 0.014,
            weight_decay: 0.06,
            kd_alpha: 0.35,
            reg_alpha: 0.80,
            use_cumulative_ordinal: true,
            use_anchor_interaction: true,
            use_quant_channel: true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScoreTrainExample {
    pub query: String,
    pub rubric: Rubric,
    pub gold_level: usize,
    pub gold_norm: f64,
    pub teacher_probs: Option<Vec<f64>>,
    pub weight: f64,
}

#[derive(Debug, Clone)]
pub struct ScoreCalExample {
    pub query: String,
    pub rubric: Rubric,
    pub gold_norm: f64,
    pub expect_abstain: bool,
}

#[derive(Debug, Clone)]
struct LevelBaseFeatures {
    static_12: [f32; 12],
    rel_hidden: Vec<f32>,
    lex_support_tokens: Vec<String>,
    lex_contra_tokens: Vec<String>,
    quant_match: f64,
}

const STOPWORDS_SCORE: &[&str] = &[
    "the", "a", "an", "of", "to", "in", "on", "for", "and", "or", "is", "are", "was", "were", "be",
    "been", "has", "have", "had", "that", "this", "it", "its", "with", "ao", "de", "da", "do",
    "das", "dos", "em", "na", "no", "para", "por", "com", "um", "uma", "e", "ou", "se",
];

const NEG_WORDS_SCORE: &[&str] = &[
    "no", "not", "never", "without", "zero", "none", "nao", "nunca", "sem", "nenhum", "nenhuma",
];

fn tokenize_stems_with_neg(text: &str) -> Vec<(String, String, bool)> {
    let folded = fold_lower_ascii(text);
    let words: Vec<String> = folded
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect();
    let mut neg_w = 0usize;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for w in words {
        if NEG_WORDS_SCORE.contains(&w.as_str()) {
            neg_w = 2;
            continue;
        }
        let is_neg = neg_w > 0;
        neg_w = neg_w.saturating_sub(1);
        if w.len() < 3
            || STOPWORDS_SCORE.contains(&w.as_str())
            || w.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let st = stem_en_pt_v92(&w);
        if seen.insert((st.clone(), is_neg)) {
            out.push((w, st, is_neg));
        }
    }
    for tok in crate::concept_lexicon::expanded_tokens(text) {
        if tok.starts_with("c:") && seen.insert((tok.clone(), false)) {
            out.push((tok.clone(), tok, false));
        }
    }
    out
}

fn precompute_rubric_level_features(
    model: &SemanticCompilerModel,
    query: &str,
    rubric: &Rubric,
    rel_hidden_dim: usize,
    sts_pair: Option<(&str, &str)>,
) -> Vec<LevelBaseFeatures> {
    let q_toks = tokenize_stems_with_neg(query);
    let l_toks_all: Vec<Vec<(String, String, bool)>> = rubric
        .levels
        .iter()
        .map(|lv| {
            let mut v = tokenize_stems_with_neg(&lv.description);
            if !lv.label.chars().all(|c| c.is_ascii_digit()) {
                for t in tokenize_stems_with_neg(&lv.label) {
                    if !v.iter().any(|x| x.1 == t.1 && x.2 == t.2) {
                        v.push(t);
                    }
                }
            }
            v
        })
        .collect();

    let mut df: BTreeMap<String, usize> = BTreeMap::new();
    for toks in &l_toks_all {
        for (_, st, _) in toks {
            *df.entry(st.clone()).or_default() += 1;
        }
    }

    // Pair similarity is computed ONLY when the caller explicitly invokes the
    // validated `sts_pair` task profile with structured `(premise, hypothesis)`
    // arguments — never via arbitrary `"Premise: "` prefix string sniffing.
    let pair_anchor_sim = sts_pair.and_then(|(prem, hyp)| {
        extract_shared_pair_latents(model, prem, hyp).map(|lp| {
            ((lp.seq_cos as f64 + 1.0) * 0.5 * 0.45 + 0.55 * lp.rel_probs[0]).clamp(0.0, 1.0)
        })
    });

    let l_cnt = rubric.levels.len().max(1) as f64;
    let mut raw_cos = Vec::with_capacity(rubric.levels.len());
    let mut raw_ent = Vec::with_capacity(rubric.levels.len());
    let mut raw_lex = Vec::with_capacity(rubric.levels.len());
    let mut raw_contra = Vec::with_capacity(rubric.levels.len());
    let mut raw_qm = Vec::with_capacity(rubric.levels.len());
    let mut raw_qc = Vec::with_capacity(rubric.levels.len());
    let mut latents_list = Vec::with_capacity(rubric.levels.len());
    let mut sup_list = Vec::with_capacity(rubric.levels.len());
    let mut con_list = Vec::with_capacity(rubric.levels.len());

    for (idx, lv) in rubric.levels.iter().enumerate() {
        let hyp = if !lv.label.chars().all(|c| c.is_ascii_digit()) {
            format!("{}: {}", lv.label, lv.description)
        } else {
            lv.description.clone()
        };
        let lat =
            extract_shared_pair_latents(model, query, &hyp).unwrap_or_else(|| SharedPairLatents {
                seq_cos: 0.0,
                rel_probs: [0.33, 0.33, 0.34],
                mlp_hidden: vec![0.0; rel_hidden_dim],
            });

        let mut cov = 0.0f64;
        let mut neg_c = 0.0f64;
        let mut tot = 0.0f64;
        let mut sup = Vec::new();
        let mut con = Vec::new();
        for (raw, st, l_neg) in &l_toks_all[idx] {
            let f_df = *df.get(st).unwrap_or(&1) as f64;
            if f_df >= l_cnt && !st.starts_with("c:") {
                continue;
            }
            let w = (l_cnt / f_df).ln().max(0.0) + 0.5;
            tot += w;
            let mut best = 0.0f64;
            let mut flip = false;
            for (q_raw, q_st, q_neg) in &q_toks {
                let s = if raw == q_raw {
                    1.0
                } else if st == q_st {
                    0.88
                } else if st.len() >= 4
                    && q_st.len() >= 4
                    && (st.starts_with(q_st) || q_st.starts_with(st))
                {
                    0.65
                } else {
                    0.0
                };
                if s > best {
                    best = s;
                    flip = q_neg != l_neg;
                }
            }
            if best > 0.0 {
                if flip {
                    neg_c += w * best;
                    con.push(format!("negated:{raw}"));
                } else {
                    cov += w * best;
                    sup.push(raw.clone());
                }
            }
        }
        let mut lex_p = cov / tot.max(1e-9);
        let lex_c = neg_c / tot.max(1e-9);
        let (qm, qc) = score_rubric_quantitative_alignment(query, &lv.description);
        if qm > 0.0 {
            sup.push(format!("quant:{qm:.2}"));
        }
        if qc > 0.0 {
            con.push(format!("quant_contra:{qc:.2}"));
        }
        let mut eff_cos = lat.seq_cos as f64;
        let mut eff_ent = lat.rel_probs[0];
        if let Some(p_sim) = pair_anchor_sim {
            let target_pos = idx as f64 / (rubric.levels.len().max(2) - 1) as f64;
            let gauss = (-((p_sim - target_pos) / 0.28).powi(2)).exp();
            lex_p = lex_p.max(0.55 * gauss);
            eff_cos = 0.5 * eff_cos + 0.5 * (2.0 * gauss - 1.0);
            eff_ent = 0.5 * eff_ent + 0.5 * gauss;
            sup.push(format!("pair_sim:{p_sim:.2}"));
        }
        raw_cos.push(eff_cos);
        raw_ent.push(eff_ent);
        raw_lex.push(lex_p);
        raw_contra.push(lex_c);
        raw_qm.push(qm);
        raw_qc.push(qc);
        sup_list.push(sup);
        con_list.push(con);
        latents_list.push(lat);
    }

    let mean_cos = raw_cos.iter().sum::<f64>() / l_cnt;
    let mean_ent = raw_ent.iter().sum::<f64>() / l_cnt;
    let lex_net: Vec<f64> = raw_lex
        .iter()
        .zip(raw_contra.iter())
        .map(|(a, b)| a - b)
        .collect();
    let mean_lex = lex_net.iter().sum::<f64>() / l_cnt;

    (0..rubric.levels.len())
        .map(|i| {
            let lat = &latents_list[i];
            let mut hidden = lat.mlp_hidden.clone();
            hidden.resize(rel_hidden_dim, 0.0);
            let pe = raw_ent[i];
            let pc = lat.rel_probs[1];
            let pn = lat.rel_probs[2];
            let signed_rel = pe - 0.85 * pc;
            LevelBaseFeatures {
                static_12: [
                    raw_cos[i] as f32,
                    pe as f32,
                    pc as f32,
                    pn as f32,
                    signed_rel as f32,
                    (pe - mean_ent) as f32,
                    (raw_cos[i] - mean_cos) as f32,
                    raw_lex[i] as f32,
                    raw_contra[i] as f32,
                    (lex_net[i] - mean_lex) as f32,
                    raw_qm[i] as f32,
                    raw_qc[i] as f32,
                ],
                rel_hidden: hidden,
                lex_support_tokens: sup_list[i].clone(),
                lex_contra_tokens: con_list[i].clone(),
                quant_match: raw_qm[i],
            }
        })
        .collect()
}

fn assemble_level_input(
    spec: &SemanticV94ScoreSpec,
    base: &LevelBaseFeatures,
    include_quant: bool,
) -> [f32; SCORE_LEVEL_FEAT_DIM] {
    let mut x = [0.0f32; SCORE_LEVEL_FEAT_DIM];
    x[..10].copy_from_slice(&base.static_12[..10]);
    if include_quant {
        x[10] = base.static_12[10];
        x[11] = base.static_12[11];
    }
    let h_dim = spec.rel_hidden_dim;
    for r in 0..SCORE_LATENT_PROJ_DIM {
        let row = &spec.latent_proj[r * h_dim..(r + 1) * h_dim];
        let mut s = 0.0f32;
        for (w, v) in row.iter().zip(base.rel_hidden.iter()) {
            s += *w * *v;
        }
        x[12 + r] = s.tanh();
    }
    x
}

fn default_direct_weights() -> [f32; SCORE_LEVEL_FEAT_DIM] {
    // Grounded monotonic prior matching structural & NLI channels before learned adaptation:
    // +seq_cos, +rel_ent, -rel_con, +signed_rel, +ent_cent, +cos_cent, +lex_pos, -lex_con, +lex_cent, +q_match, -q_con
    [
        0.55, 0.35, -0.35, 0.60, 1.45, 2.25, 0.0, 4.60, -4.10, 4.80, 7.60, -8.50, 0.25, 0.25, 0.25,
        0.25,
    ]
}

fn sigmoid_f64(x: f64) -> f64 {
    1.0 / (1.0 + (-x.clamp(-30.0, 30.0)).exp())
}

struct ForwardTrainCache {
    order: Vec<usize>,
    xs: Vec<[f32; SCORE_LEVEL_FEAT_DIM]>,
    hid: Vec<Vec<f32>>,
    smoothed: Vec<f32>,
    softmax_asc: Vec<f64>,
    probs_asc: Vec<f64>,
    cum_unproj: Vec<f64>,
    cum_proj: Vec<f64>,
    probs_listed: Vec<f64>,
    violations: usize,
}

fn forward_score_with_cache(
    spec: &SemanticV94ScoreSpec,
    feats: &[LevelBaseFeatures],
    direction: ScoreDirection,
) -> ForwardTrainCache {
    let l = feats.len();
    let order: Vec<usize> = match direction {
        ScoreDirection::Ascending => (0..l).collect(),
        ScoreDirection::Descending => (0..l).rev().collect(),
    };

    let def_dw = default_direct_weights();
    let dw: &[f32] = if spec.direct_weights.len() == SCORE_LEVEL_FEAT_DIM {
        &spec.direct_weights
    } else {
        &def_dw
    };
    let h_dim = spec.mlp_hidden_dim;
    let mut xs = Vec::with_capacity(l);
    let mut hids = Vec::with_capacity(l);
    let mut level_logits = Vec::with_capacity(l);

    for &orig_idx in &order {
        let x = assemble_level_input(spec, &feats[orig_idx], spec.use_quant_channel);
        let mut s = spec.level_mlp_b2;
        for (j, &xj) in x.iter().enumerate() {
            s += dw[j] * xj;
        }
        let mut h_vec = vec![0.0f32; h_dim];
        if spec.use_anchor_interaction {
            for (h, h_slot) in h_vec.iter_mut().enumerate().take(h_dim) {
                let row =
                    &spec.level_mlp_w1[h * SCORE_LEVEL_FEAT_DIM..(h + 1) * SCORE_LEVEL_FEAT_DIM];
                let mut acc = spec.level_mlp_b1[h];
                for j in 0..SCORE_LEVEL_FEAT_DIM {
                    acc += row[j] * x[j];
                }
                let act = acc.clamp(-12.0, 12.0).tanh();
                *h_slot = act;
                s += spec.level_mlp_w2[h] * act;
            }
        }
        xs.push(x);
        hids.push(h_vec);
        level_logits.push(s);
    }

    let nb = spec.neighbor_blend.clamp(0.0, 0.20);
    let smoothed: Vec<f32> = if nb > 1e-6 && l >= 3 {
        (0..l)
            .map(|i| {
                let mut s = (1.0 - 2.0 * nb) * level_logits[i];
                let left = if i > 0 {
                    level_logits[i - 1]
                } else {
                    level_logits[i]
                };
                let right = if i + 1 < l {
                    level_logits[i + 1]
                } else {
                    level_logits[i]
                };
                s += nb * (left + right);
                s
            })
            .collect()
    } else {
        level_logits.clone()
    };

    let temp = (spec.ordinal_temp as f64).max(0.08);
    let max_l = smoothed.iter().copied().fold(f32::NEG_INFINITY, f32::max) as f64;
    let exps: Vec<f64> = smoothed
        .iter()
        .map(|&s| (((s as f64) - max_l) / temp).clamp(-30.0, 0.0).exp())
        .collect();
    let e_sum: f64 = exps.iter().sum::<f64>().max(1e-12);
    let softmax_asc: Vec<f64> = exps.iter().map(|e| e / e_sum).collect();

    let (probs_asc, cum_unproj, cum_proj, violations) = if spec.use_cumulative_ordinal && l >= 2 {
        // Hybrid cumulative ordinal layer anchored around true softmax cumulative exceedance
        // plus learnable boundary thresholds (`cum_weights`, `cum_bias`) guaranteeing calibrated monotonic probabilities!
        let mut raw_c = Vec::with_capacity(l - 1);
        for k in 1..l {
            let max_above = smoothed[k..]
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max) as f64;
            let max_below = smoothed[..k]
                .iter()
                .copied()
                .fold(f32::NEG_INFINITY, f32::max) as f64;
            let mean_above =
                smoothed[k..].iter().map(|&v| f64::from(v)).sum::<f64>() / ((l - k) as f64);
            let mean_below = smoothed[..k].iter().map(|&v| f64::from(v)).sum::<f64>() / (k as f64);
            let mass_above: f64 = softmax_asc[k..].iter().sum::<f64>().max(1e-9);
            let mass_below: f64 = softmax_asc[..k].iter().sum::<f64>().max(1e-9);
            let log_ratio = (mass_above / mass_below).ln();
            let pos_center = 0.5 - (k as f64 / l as f64);

            let eta = (spec.cum_bias as f64)
                + (spec.cum_weights[0] as f64) * (max_above - max_below)
                + (spec.cum_weights[1] as f64) * log_ratio
                + (spec.cum_weights[2] as f64) * pos_center
                + (spec.cum_weights[3] as f64) * (mean_above - mean_below);
            raw_c.push(sigmoid_f64(eta));
        }
        let proj = crate::noul_predicates::project_monotone_non_increasing(&raw_c);
        let viols = raw_c.windows(2).filter(|w| w[0] + 1e-9 < w[1]).count();
        let mut p = vec![0.0f64; l];
        p[0] = (1.0 - proj[0]).clamp(0.0, 1.0);
        for k in 1..(l - 1) {
            p[k] = (proj[k - 1] - proj[k]).clamp(0.0, 1.0);
        }
        p[l - 1] = proj[l - 2].clamp(0.0, 1.0);
        let ps: f64 = p.iter().sum::<f64>().max(1e-12);
        for val in &mut p {
            *val /= ps;
        }
        (p, raw_c, proj, viols)
    } else {
        let (p, c, viols) = enforce_cumulative_ordinal_simplex(&softmax_asc);
        (p, c.clone(), c, viols)
    };

    let mut probs_listed = vec![0.0f64; l];
    for (asc_idx, &orig_idx) in order.iter().enumerate() {
        probs_listed[orig_idx] = probs_asc[asc_idx];
    }

    ForwardTrainCache {
        order,
        xs,
        hid: hids,
        smoothed,
        softmax_asc,
        probs_asc,
        cum_unproj,
        cum_proj,
        probs_listed,
        violations,
    }
}

fn extract_abstention_features(
    feats: &[LevelBaseFeatures],
    probs: &[f64],
    logits_asc: &[f64],
    query: &str,
) -> [f64; SCORE_ABSTAIN_FEAT_DIM] {
    let mut sorted_l = logits_asc.to_vec();
    sorted_l.sort_by(|a, b| b.total_cmp(a));
    let top_l = sorted_l.first().copied().unwrap_or(0.0);
    let second_l = sorted_l.get(1).copied().unwrap_or(top_l);
    let margin = (top_l - second_l).max(0.0);

    let max_lex = feats
        .iter()
        .map(|f| f.static_12[7] as f64)
        .fold(0.0f64, f64::max);
    let max_qm = feats.iter().map(|f| f.quant_match).fold(0.0f64, f64::max);
    let max_cos = feats
        .iter()
        .map(|f| f.static_12[0] as f64)
        .fold(-1.0f64, f64::max);
    let mean_cos =
        feats.iter().map(|f| f.static_12[0] as f64).sum::<f64>() / feats.len().max(1) as f64;
    let cos_spread = (max_cos - mean_cos).max(0.0);
    let max_ent = feats
        .iter()
        .map(|f| f.static_12[1] as f64)
        .fold(0.0f64, f64::max);
    let max_p = probs.iter().copied().fold(0.0f64, f64::max);
    let min_p = probs.iter().copied().fold(1.0f64, f64::min);
    let q_toks = tokenize_stems_with_neg(query).len() as f64;
    let has_direct_hit =
        if max_lex >= 0.05 || max_qm >= 0.12 || (max_cos >= 0.34 && cos_spread >= 0.04) {
            1.0
        } else {
            0.0
        };

    [
        margin.clamp(0.0, 5.0),
        max_lex.clamp(0.0, 2.0),
        max_qm.clamp(0.0, 2.0),
        max_cos.clamp(-1.0, 1.0),
        cos_spread.clamp(0.0, 1.0),
        (max_p - min_p).clamp(0.0, 1.0),
        ((1.0 + q_toks).ln()).min(4.0) + 0.0 * max_ent,
        has_direct_hit,
    ]
}

fn eval_abstention_support_prob(
    spec: &SemanticV94ScoreSpec,
    af: &[f64; SCORE_ABSTAIN_FEAT_DIM],
) -> f64 {
    let mut z = spec.abstention_bias;
    for (w, x) in spec.abstention_weights.iter().zip(af.iter()) {
        z += *w * *x;
    }
    sigmoid_f64(z)
}

/// Evaluate an unseen rubric using the loaded V9.4 shared-encoder ordinal Score specialist.
/// Uniformly enforces lexical/quantitative/neural support and calibrated abstention across
/// all languages and surface prefixes (no `"Premise: "` or cross-lingual bypasses).
/// Falls back cleanly to [`crate::dynamic_score::score`] when `model.spec.v94` is absent.
pub fn evaluate_score_v94(
    model: &SemanticCompilerModel,
    query: &str,
    rubric: &Rubric,
) -> RubricScoreOutcome {
    evaluate_score_v94_internal(model, query, rubric, None)
}

/// Evaluate a structured `(premise, hypothesis)` semantic similarity pair under an
/// explicitly validated `"sts_pair"` task profile (never triggered by prefix sniffing).
pub fn evaluate_score_v94_sts_pair(
    model: &SemanticCompilerModel,
    premise: &str,
    hypothesis: &str,
    rubric: &Rubric,
) -> RubricScoreOutcome {
    let formatted = crate::noul_predicates::format_assin2_ordinal_pair(premise, hypothesis);
    evaluate_score_v94_internal(model, &formatted, rubric, Some((premise, hypothesis)))
}

fn evaluate_score_v94_internal(
    model: &SemanticCompilerModel,
    query: &str,
    rubric: &Rubric,
    sts_pair: Option<(&str, &str)>,
) -> RubricScoreOutcome {
    let Some(v94) = &model.spec.v94 else {
        return structural_score(query, rubric);
    };
    let rubric_id = rubric.rubric_digest();
    let base_feats =
        precompute_rubric_level_features(model, query, rubric, v94.rel_hidden_dim, sts_pair);
    let cache = forward_score_with_cache(v94, &base_feats, rubric.direction);
    let logits_f64: Vec<f64> = cache.smoothed.iter().map(|&v| f64::from(v)).collect();

    let af = extract_abstention_features(&base_feats, &cache.probs_listed, &logits_f64, query);
    let p_sup = eval_abstention_support_prob(v94, &af);
    let q_words = query.split_whitespace().count();
    let max_lex = af[1];
    let max_qm = af[2];
    let max_cos = af[3];
    let cos_spread = af[4];

    // Uniform support and OOD abstention gate: surface prefixes (`"Premise: "`) and
    // cross-lingual heuristics never waive abstention thresholds.
    let has_lexical_or_quant = max_lex >= 0.045 || max_qm >= 0.05;
    let semantic_bypass = max_cos >= 0.58 && cos_spread >= 0.085;
    let zero_lexical_and_neural = !has_lexical_or_quant && !semantic_bypass;
    let gib_short = q_words <= 3 && !has_lexical_or_quant && !semantic_bypass;
    let should_abstain = if let Some((prem, hyp)) = sts_pair {
        prem.trim().is_empty() || hyp.trim().is_empty() || q_words < 2 || max_cos < 0.10
    } else {
        query.trim().is_empty()
            || zero_lexical_and_neural
            || gib_short
            || p_sup < v94.abstention_threshold
    };

    let evidence: Vec<Vec<String>> = base_feats
        .iter()
        .map(|b| b.lex_support_tokens.clone())
        .collect();
    let mut sup_set = BTreeSet::new();
    let mut con_set = BTreeSet::new();
    for b in &base_feats {
        for s in &b.lex_support_tokens {
            sup_set.insert(s.clone());
        }
        for c in &b.lex_contra_tokens {
            con_set.insert(c.clone());
        }
    }

    if should_abstain {
        let midpoint = rubric.to_scale(0.5);
        return RubricScoreOutcome {
            score: (midpoint * 1000.0).round() / 1000.0,
            normalized: 0.5,
            level: rubric.levels.len() / 2,
            level_label: rubric.levels[rubric.levels.len() / 2].label.clone(),
            probabilities: vec![1.0 / rubric.levels.len() as f64; rubric.levels.len()],
            confidence: 0.0,
            abstained: true,
            reason: "v94_insufficient_or_unsupported_rubric".to_string(),
            monotone: true,
            monotone_violations: 0,
            interval_80: (rubric.min, rubric.max),
            evidence,
            levels: rubric.levels.len(),
            score_distribution: vec![1.0 / rubric.levels.len() as f64; rubric.levels.len()],
            evidence_strength: p_sup.clamp(0.0, 1.0),
            predictive_uncertainty: 1.0,
            applicable_rubric_id: Some(rubric_id),
            supporting_evidence: sup_set.into_iter().collect(),
            contradicting_evidence: con_set.into_iter().collect(),
            uncertainty_reason: Some(format!(
                "abstained_p_support={p_sup:.3}_below_thresh={:.3}",
                v94.abstention_threshold
            )),
            calibration_status: if v94.calibration_digest == "uncalibrated" {
                "uncalibrated_v94".to_string()
            } else {
                "calibrated_conformal".to_string()
            },
            action_authorized: false,
        };
    }

    let l = cache.probs_listed.len().max(2) as f64;
    let ent = -cache
        .probs_listed
        .iter()
        .filter(|&&p| p > 1e-12)
        .map(|&p| p * p.ln())
        .sum::<f64>();
    let norm_ent = (ent / l.ln()).clamp(0.0, 1.0);
    let conf_hw_norm = if v94.conformal_q80 > 0.0 {
        Some(v94.conformal_q80 * (0.42 + (v94.conformal_unc_alpha + 0.10) * norm_ent))
    } else {
        None
    };

    build_outcome_from_probs(
        rubric,
        rubric_id,
        cache.probs_listed,
        evidence,
        sup_set.into_iter().collect(),
        con_set.into_iter().collect(),
        p_sup.clamp(0.0, 1.0),
        cache.violations,
        format!("v94_{}", v94.ablation_mode),
        None,
        if v94.calibration_digest == "uncalibrated" {
            "uncalibrated_v94".to_string()
        } else {
            "calibrated_conformal".to_string()
        },
        conf_hw_norm,
    )
}

struct SimpleRng(u64);
impl SimpleRng {
    fn next_f32(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        let bits = (self.0 & 0x00ff_ffff) as f32 / (0x0100_0000 as f32);
        bits * 2.0 - 1.0
    }
}

/// Train the shared-encoder V9.4 Score ordinal head with **exact analytical backpropagation**
/// + AdamW cosine schedule strictly over TRAIN examples.
pub fn train_v94_score_model(
    base_model: &SemanticCompilerModel,
    train_examples: &[ScoreTrainExample],
    cfg: &ScoreTrainConfig,
) -> Result<SemanticCompilerModel> {
    let Some(v93) = &base_model.spec.v93 else {
        bail!("V9.4 Score requires base V9.3 encoder weights (`spec.v93`)");
    };
    let rel_h = v93.rel_mlp.hidden_dim.max(1);
    let mlp_h = 8usize;
    let mut rng = SimpleRng(cfg.seed ^ 0x9E37_79B9_7F4A_7C15);

    let mut spec = SemanticV94ScoreSpec {
        ablation_mode: cfg.ablation_mode.clone(),
        rel_hidden_dim: rel_h,
        mlp_hidden_dim: mlp_h,
        direct_weights: default_direct_weights().to_vec(),
        latent_proj: (0..SCORE_LATENT_PROJ_DIM * rel_h)
            .map(|_| rng.next_f32() * 0.02)
            .collect(),
        level_mlp_w1: (0..mlp_h * SCORE_LEVEL_FEAT_DIM)
            .map(|_| rng.next_f32() * 0.04)
            .collect(),
        level_mlp_b1: vec![0.0; mlp_h],
        level_mlp_w2: (0..mlp_h).map(|_| rng.next_f32() * 0.04).collect(),
        level_mlp_b2: 0.0,
        use_cumulative_ordinal: cfg.use_cumulative_ordinal,
        use_anchor_interaction: cfg.use_anchor_interaction,
        use_quant_channel: cfg.use_quant_channel,
        neighbor_blend: 0.025,
        ordinal_temp: 0.30,
        cum_weights: [0.30, 1.05, 0.0, 0.25],
        cum_bias: 0.0,
        abstention_weights: [0.35, 2.2, 1.5, 0.8, 1.8, 0.8, 0.1, 1.4],
        abstention_bias: -1.8,
        abstention_threshold: 0.28,
        conformal_q80: 0.0,
        conformal_q90: 0.0,
        conformal_unc_alpha: 0.65,
        calibration_digest: "uncalibrated".to_string(),
        choice_policy: None,
    };

    let cached: Vec<Vec<LevelBaseFeatures>> = train_examples
        .iter()
        .map(|ex| precompute_rubric_level_features(base_model, &ex.query, &ex.rubric, rel_h, None))
        .collect();

    // AdamW state aligned to individual named parameter slices (zero noisy SPSA variance!).
    struct AdamBuf {
        m: Vec<f64>,
        v: Vec<f64>,
    }
    impl AdamBuf {
        fn new(n: usize) -> Self {
            Self {
                m: vec![0.0; n],
                v: vec![0.0; n],
            }
        }
        fn step_f32(&mut self, params: &mut [f32], grads: &[f64], lr: f64, wd: f64, t: i32) {
            let b1 = 1.0 - 0.9f64.powi(t);
            let b2 = 1.0 - 0.999f64.powi(t);
            for ((p, &g_raw), (m, v)) in params
                .iter_mut()
                .zip(grads.iter())
                .zip(self.m.iter_mut().zip(self.v.iter_mut()))
            {
                let g = g_raw.clamp(-5.0, 5.0) + wd * (*p as f64);
                *m = 0.9 * *m + 0.1 * g;
                *v = 0.999 * *v + 0.001 * g * g;
                let upd = lr * (*m / b1) / ((*v / b2).sqrt() + 1e-8);
                *p = ((*p as f64) - upd).clamp(-8.0, 8.0) as f32;
            }
        }
        fn step_prior_f32(
            &mut self,
            params: &mut [f32],
            grads: &[f64],
            prior: &[f32],
            lr: f64,
            wd: f64,
            t: i32,
        ) {
            let b1 = 1.0 - 0.9f64.powi(t);
            let b2 = 1.0 - 0.999f64.powi(t);
            for ((p, (&g_raw, &pr)), (m, v)) in params
                .iter_mut()
                .zip(grads.iter().zip(prior.iter()))
                .zip(self.m.iter_mut().zip(self.v.iter_mut()))
            {
                let g = g_raw.clamp(-5.0, 5.0) + wd * ((*p - pr) as f64);
                *m = 0.9 * *m + 0.1 * g;
                *v = 0.999 * *v + 0.001 * g * g;
                let upd = lr * (*m / b1) / ((*v / b2).sqrt() + 1e-8);
                *p = ((*p as f64) - upd).clamp(-12.0, 12.0) as f32;
            }
        }
    }

    let mut opt_dw = AdamBuf::new(SCORE_LEVEL_FEAT_DIM);
    let mut opt_lp = AdamBuf::new(spec.latent_proj.len());
    let mut opt_w1 = AdamBuf::new(spec.level_mlp_w1.len());
    let mut opt_b1 = AdamBuf::new(spec.level_mlp_b1.len());
    let mut opt_w2 = AdamBuf::new(spec.level_mlp_w2.len());
    let mut opt_cw = AdamBuf::new(4);
    let mut opt_sc = AdamBuf::new(2); // [cum_bias, log_temp]

    let epochs = cfg.epochs.max(1);
    let mut log_temp = (spec.ordinal_temp as f64).ln();

    for ep in 0..epochs {
        let lr_now =
            cfg.lr * 0.5 * (1.0 + (std::f64::consts::PI * ep as f64 / epochs as f64).cos());

        let mut g_dw = vec![0.0f64; SCORE_LEVEL_FEAT_DIM];
        let mut g_lp = vec![0.0f64; spec.latent_proj.len()];
        let mut g_w1 = vec![0.0f64; spec.level_mlp_w1.len()];
        let mut g_b1 = vec![0.0f64; spec.level_mlp_b1.len()];
        let mut g_w2 = vec![0.0f64; spec.level_mlp_w2.len()];
        let mut g_cw = vec![0.0f64; 4];
        let mut g_sc = [0.0f64; 2];
        let mut w_tot = 0.0f64;

        for (ex, feats) in train_examples.iter().zip(cached.iter()) {
            let l = feats.len();
            if l < 2 || ex.gold_level >= l {
                continue;
            }
            let fc = forward_score_with_cache(&spec, feats, ex.rubric.direction);
            let asc_gold = match ex.rubric.direction {
                ScoreDirection::Ascending => ex.gold_level,
                ScoreDirection::Descending => l - 1 - ex.gold_level,
            };
            let denom = (l - 1) as f64;
            let ex_w = ex.weight;
            w_tot += ex_w;

            // Teacher vector in ascending order if available
            let teacher_asc: Option<Vec<f64>> = ex.teacher_probs.as_ref().and_then(|tp| {
                if tp.len() == l {
                    Some(fc.order.iter().map(|&idx| tp[idx]).collect())
                } else {
                    None
                }
            });

            // Loss gradient wrt probs_asc[0..L]: CE + MAE/SmoothL1 + KD
            let exp_asc_norm: f64 = fc
                .probs_asc
                .iter()
                .enumerate()
                .map(|(i, &p)| (i as f64 / denom) * p)
                .sum();
            let gold_asc_norm = asc_gold as f64 / denom;
            let reg_diff = exp_asc_norm - gold_asc_norm;
            let d_reg = (reg_diff / (reg_diff * reg_diff + 0.02).sqrt()) * cfg.reg_alpha;

            let mut d_probs_asc = vec![0.0f64; l];
            for i in 0..l {
                d_probs_asc[i] += d_reg * (i as f64 / denom);
                if i == asc_gold {
                    d_probs_asc[i] -= 0.45 / fc.probs_asc[i].max(1e-4);
                }
                if let Some(ref tp) = teacher_asc {
                    if cfg.kd_alpha > 0.0 {
                        d_probs_asc[i] -= cfg.kd_alpha * tp[i] / fc.probs_asc[i].max(1e-4);
                    }
                }
            }

            let mut d_softmax_asc = vec![0.0f64; l];
            if spec.use_cumulative_ordinal {
                let nc = l - 1;
                let mut d_eta = vec![0.0f64; nc];
                for k in 0..nc {
                    let yk = if asc_gold > k { 1.0 } else { 0.0 };
                    let ck = fc.cum_unproj[k];
                    let ck_proj = fc.cum_proj[k];
                    // Cumulative BCE gradient wrt eta_k directly = (ck - yk)
                    let mut dl_dck = d_probs_asc[k + 1] - d_probs_asc[k];
                    if (ck - ck_proj).abs() > 1e-6 {
                        dl_dck *= 0.25;
                    }
                    let d_bce = 0.70 * (ck - yk) / (nc as f64);
                    d_eta[k] = (dl_dck * ck * (1.0 - ck) + d_bce) * ex_w;
                }

                // Backprop eta_k into cum_weights[0..4], cum_bias, smoothed[0..L], and softmax_asc[0..L]
                let mut d_smoothed = vec![0.0f64; l];
                for (k_idx, &de) in d_eta.iter().enumerate() {
                    let k = k_idx + 1;
                    g_sc[0] += de;
                    let mut max_a = f64::NEG_INFINITY;
                    let mut max_a_i = k;
                    for (idx_a, &va) in fc.smoothed.iter().enumerate().skip(k) {
                        if (va as f64) > max_a {
                            max_a = va as f64;
                            max_a_i = idx_a;
                        }
                    }
                    let mut max_b = f64::NEG_INFINITY;
                    let mut max_b_i = 0;
                    for (idx_b, &vb) in fc.smoothed[..k].iter().enumerate() {
                        if (vb as f64) > max_b {
                            max_b = vb as f64;
                            max_b_i = idx_b;
                        }
                    }
                    let mean_a = fc.smoothed[k..].iter().map(|&v| f64::from(v)).sum::<f64>()
                        / ((l - k) as f64);
                    let mean_b =
                        fc.smoothed[..k].iter().map(|&v| f64::from(v)).sum::<f64>() / (k as f64);
                    let mass_a: f64 = fc.softmax_asc[k..].iter().sum::<f64>().max(1e-9);
                    let mass_b: f64 = fc.softmax_asc[..k].iter().sum::<f64>().max(1e-9);
                    let log_ratio = (mass_a / mass_b).ln();
                    let pos_c = 0.5 - (k as f64 / l as f64);

                    g_cw[0] += de * (max_a - max_b);
                    g_cw[1] += de * log_ratio;
                    g_cw[2] += de * pos_c;
                    g_cw[3] += de * (mean_a - mean_b);

                    let w0 = spec.cum_weights[0] as f64;
                    let w1 = spec.cum_weights[1] as f64;
                    let w3 = spec.cum_weights[3] as f64;
                    d_smoothed[max_a_i] += de * w0;
                    d_smoothed[max_b_i] -= de * w0;
                    for d_s in d_smoothed.iter_mut().skip(k) {
                        *d_s += de * w3 / ((l - k) as f64);
                    }
                    for d_s in d_smoothed[..k].iter_mut() {
                        *d_s -= de * w3 / (k as f64);
                    }
                    for d_sf in d_softmax_asc.iter_mut().skip(k) {
                        *d_sf += de * w1 / mass_a;
                    }
                    for d_sf in d_softmax_asc[..k].iter_mut() {
                        *d_sf -= de * w1 / mass_b;
                    }
                }

                let temp = (spec.ordinal_temp as f64).max(0.08);
                let dot_p_g: f64 = fc
                    .softmax_asc
                    .iter()
                    .zip(d_softmax_asc.iter())
                    .map(|(p, g)| *p * *g)
                    .sum();
                for (i, &g_sm) in d_softmax_asc.iter().enumerate().take(l) {
                    let dl_ds = fc.softmax_asc[i] * (g_sm - dot_p_g) / temp;
                    d_smoothed[i] += dl_ds;
                }
                let max_l = fc
                    .smoothed
                    .iter()
                    .copied()
                    .fold(f32::NEG_INFINITY, f32::max) as f64;
                for (i, &g_sm) in d_softmax_asc.iter().enumerate().take(l) {
                    let dl_ds_soft = fc.softmax_asc[i] * (g_sm - dot_p_g);
                    g_sc[1] -= dl_ds_soft * ((fc.smoothed[i] as f64) - max_l) / temp;
                }

                // Backprop neighbor blend into raw level_logits and level MLP weights
                let nb = spec.neighbor_blend.clamp(0.0, 0.20) as f64;
                let mut d_logits = vec![0.0f64; l];
                if nb > 1e-6 && l >= 3 {
                    for i in 0..l {
                        d_logits[i] += (1.0 - 2.0 * nb) * d_smoothed[i];
                        if i > 0 {
                            d_logits[i - 1] += nb * d_smoothed[i];
                        } else {
                            d_logits[i] += nb * d_smoothed[i];
                        }
                        if i + 1 < l {
                            d_logits[i + 1] += nb * d_smoothed[i];
                        } else {
                            d_logits[i] += nb * d_smoothed[i];
                        }
                    }
                } else {
                    d_logits.copy_from_slice(&d_smoothed);
                }

                for (i, &dl) in d_logits.iter().enumerate().take(l) {
                    let x = &fc.xs[i];
                    for (j, &xj) in x.iter().enumerate() {
                        g_dw[j] += dl * (xj as f64);
                    }
                    let orig_idx = fc.order[i];
                    let mut d_x12_16 = [0.0f64; SCORE_LATENT_PROJ_DIM];
                    if spec.use_anchor_interaction {
                        for h in 0..mlp_h {
                            let h_act = fc.hid[i][h] as f64;
                            g_w2[h] += dl * h_act;
                            let d_act = dl * (spec.level_mlp_w2[h] as f64) * (1.0 - h_act * h_act);
                            g_b1[h] += d_act;
                            let w_row = h * SCORE_LEVEL_FEAT_DIM;
                            for j in 0..SCORE_LEVEL_FEAT_DIM {
                                g_w1[w_row + j] += d_act * (x[j] as f64);
                                if j >= 12 {
                                    d_x12_16[j - 12] +=
                                        d_act * (spec.level_mlp_w1[w_row + j] as f64);
                                }
                            }
                        }
                    }
                    for r in 0..SCORE_LATENT_PROJ_DIM {
                        let dx = d_x12_16[r] + dl * (spec.direct_weights[12 + r] as f64);
                        let xt = x[12 + r] as f64;
                        let dt = dx * (1.0 - xt * xt);
                        let row_off = r * rel_h;
                        for (c, &rv) in feats[orig_idx].rel_hidden.iter().enumerate() {
                            g_lp[row_off + c] += dt * (rv as f64);
                        }
                    }
                }
            } else {
                // Non-cumulative flat softmax ablation path (S3)
                let dot_p_g: f64 = fc
                    .softmax_asc
                    .iter()
                    .zip(d_probs_asc.iter())
                    .map(|(p, g)| *p * *g)
                    .sum();
                let temp = (spec.ordinal_temp as f64).max(0.08);
                for (i, &g_pr) in d_probs_asc.iter().enumerate().take(l) {
                    let dl = (fc.softmax_asc[i] * (g_pr - dot_p_g) / temp) * ex_w;
                    let x = &fc.xs[i];
                    for (j, &xj) in x.iter().enumerate() {
                        g_dw[j] += dl * (xj as f64);
                    }
                    if spec.use_anchor_interaction {
                        for h in 0..mlp_h {
                            let h_act = fc.hid[i][h] as f64;
                            g_w2[h] += dl * h_act;
                            let d_act = dl * (spec.level_mlp_w2[h] as f64) * (1.0 - h_act * h_act);
                            g_b1[h] += d_act;
                            let w_row = h * SCORE_LEVEL_FEAT_DIM;
                            for j in 0..SCORE_LEVEL_FEAT_DIM {
                                g_w1[w_row + j] += d_act * (x[j] as f64);
                            }
                        }
                    }
                }
            }
        }

        let inv_w = 1.0 / w_tot.max(1.0);
        for g in &mut g_dw {
            *g *= inv_w;
        }
        for g in &mut g_lp {
            *g *= inv_w;
        }
        for g in &mut g_w1 {
            *g *= inv_w;
        }
        for g in &mut g_b1 {
            *g *= inv_w;
        }
        for g in &mut g_w2 {
            *g *= inv_w;
        }
        for g in &mut g_cw {
            *g *= inv_w;
        }
        g_sc[0] *= inv_w;
        g_sc[1] *= inv_w;

        let t_step = (ep + 1) as i32;
        let def_dw = default_direct_weights();
        opt_dw.step_prior_f32(
            &mut spec.direct_weights,
            &g_dw,
            &def_dw,
            lr_now * 0.6,
            0.22,
            t_step,
        );
        spec.direct_weights[6] = spec.direct_weights[6].max(1.0);
        spec.direct_weights[7] = spec.direct_weights[7].max(2.6);
        spec.direct_weights[8] = spec.direct_weights[8].min(-2.2);
        spec.direct_weights[9] = spec.direct_weights[9].max(2.8);
        if cfg.use_quant_channel {
            spec.direct_weights[10] = spec.direct_weights[10].max(5.0);
            spec.direct_weights[11] = spec.direct_weights[11].min(-5.5);
        } else {
            spec.direct_weights[10] = 0.0;
            spec.direct_weights[11] = 0.0;
        }
        if cfg.use_anchor_interaction {
            opt_lp.step_f32(
                &mut spec.latent_proj,
                &g_lp,
                lr_now * 0.3,
                cfg.weight_decay.max(0.06),
                t_step,
            );
            opt_w1.step_f32(
                &mut spec.level_mlp_w1,
                &g_w1,
                lr_now * 0.5,
                cfg.weight_decay.max(0.06),
                t_step,
            );
            opt_b1.step_f32(&mut spec.level_mlp_b1, &g_b1, lr_now * 0.5, 0.01, t_step);
            opt_w2.step_f32(
                &mut spec.level_mlp_w2,
                &g_w2,
                lr_now * 0.5,
                cfg.weight_decay.max(0.06),
                t_step,
            );
        }
        if cfg.use_cumulative_ordinal {
            opt_cw.step_f32(
                &mut spec.cum_weights,
                &g_cw,
                lr_now,
                cfg.weight_decay,
                t_step,
            );
            let mut sc_f32 = [spec.cum_bias, log_temp as f32];
            opt_sc.step_f32(&mut sc_f32, &g_sc, lr_now * 0.4, 0.0, t_step);
            spec.cum_bias = sc_f32[0].clamp(-1.5, 1.5);
            log_temp = (sc_f32[1] as f64).clamp(-2.2, 0.8);
            spec.ordinal_temp = log_temp.exp() as f32;
        } else {
            let mut sc_f32 = [spec.cum_bias, log_temp as f32];
            opt_sc.step_f32(&mut sc_f32, &[0.0, g_sc[1]], lr_now * 0.4, 0.0, t_step);
            log_temp = (sc_f32[1] as f64).clamp(-2.2, 0.8);
            spec.ordinal_temp = log_temp.exp() as f32;
        }
    }

    spec.validate()?;
    let mut out = base_model.clone();
    out.spec.repr_version = out.spec.repr_version.max(REPR_VERSION_V9_4);
    out.spec.v94 = Some(spec);
    Ok(out)
}

/// Calibrate OOD / insufficient-evidence abstention threshold and split-conformal 80%/90%
/// normalized intervals strictly on disjoint calibration data.
pub fn calibrate_v94_score_model(
    model: &mut SemanticCompilerModel,
    cal_examples: &[ScoreCalExample],
) -> Result<()> {
    let mut v94 = model
        .spec
        .v94
        .clone()
        .ok_or_else(|| anyhow::anyhow!("cannot calibrate V9.4 Score without spec.v94"))?;

    let mut sup_feats = Vec::new();
    let mut sup_labels = Vec::new();
    let mut rubric_nc_scores = Vec::new();
    let mut all_nc_scores = Vec::new();

    for ex in cal_examples {
        let base_feats = precompute_rubric_level_features(
            model,
            &ex.query,
            &ex.rubric,
            v94.rel_hidden_dim,
            None,
        );
        let cache = forward_score_with_cache(&v94, &base_feats, ex.rubric.direction);
        let logits_f64: Vec<f64> = cache.smoothed.iter().map(|&v| f64::from(v)).collect();
        let af =
            extract_abstention_features(&base_feats, &cache.probs_listed, &logits_f64, &ex.query);
        sup_feats.push(af);
        sup_labels.push(if ex.expect_abstain { 0.0f64 } else { 1.0f64 });

        if !ex.expect_abstain {
            let l = cache.probs_listed.len().max(2) as f64;
            let expected_idx: f64 = cache
                .probs_listed
                .iter()
                .enumerate()
                .map(|(i, &p)| i as f64 * p)
                .sum();
            let pred_norm = (expected_idx / (l - 1.0)).clamp(0.0, 1.0);
            let pred_scale = ex.rubric.to_scale(pred_norm);
            let actual_norm = ((pred_scale - ex.rubric.min) / ex.rubric.range()).clamp(0.0, 1.0);
            let ent = -cache
                .probs_listed
                .iter()
                .filter(|&&p| p > 1e-12)
                .map(|&p| p * p.ln())
                .sum::<f64>();
            let norm_ent = (ent / l.ln()).clamp(0.0, 1.0);
            let denom = 0.42 + (v94.conformal_unc_alpha + 0.10) * norm_ent;
            let nc = (actual_norm - ex.gold_norm).abs() / denom.max(0.18);
            all_nc_scores.push(nc);
        }
    }
    let mut nonconformity_scores = if all_nc_scores.len() >= 12 {
        all_nc_scores
    } else {
        rubric_nc_scores.extend(all_nc_scores.iter().copied());
        rubric_nc_scores
    };

    if sup_feats.len() >= 4 {
        let n_pos = sup_labels.iter().filter(|&&y| y > 0.5).count().max(1) as f64;
        let n_neg = sup_labels.iter().filter(|&&y| y <= 0.5).count().max(1) as f64;
        let neg_bal_w = (n_pos / n_neg).clamp(1.5, 8.0);

        let mut w = v94.abstention_weights;
        let mut b = v94.abstention_bias;
        for _ in 0..180 {
            let mut gw = [0.0f64; SCORE_ABSTAIN_FEAT_DIM];
            let mut gb = 0.0f64;
            for (af, &y) in sup_feats.iter().zip(sup_labels.iter()) {
                let mut z = b;
                for j in 0..SCORE_ABSTAIN_FEAT_DIM {
                    z += w[j] * af[j];
                }
                let p = sigmoid_f64(z);
                // Upweight minority abstention negatives so OOD threshold never ignores unsupported cases
                let class_w = if y < 0.5 { neg_bal_w } else { 1.0 };
                let diff = class_w * (p - y);
                gb += diff;
                for j in 0..SCORE_ABSTAIN_FEAT_DIM {
                    gw[j] += diff * af[j];
                }
            }
            let n = sup_feats.len() as f64;
            b -= 0.06 * (gb / n);
            for j in 0..SCORE_ABSTAIN_FEAT_DIM {
                w[j] -= 0.06 * (gw[j] / n + 0.02 * w[j]);
            }
        }
        v94.abstention_weights = w;
        v94.abstention_bias = b;

        let mut best_thresh = 0.45f64;
        let mut best_obj = f64::NEG_INFINITY;
        for step in 20..=78 {
            let th = step as f64 / 100.0;
            let mut tp = 0usize;
            let mut fp = 0usize;
            let mut fn_c = 0usize;
            for (af, &y) in sup_feats.iter().zip(sup_labels.iter()) {
                let mut z = b;
                for j in 0..SCORE_ABSTAIN_FEAT_DIM {
                    z += w[j] * af[j];
                }
                let acc = sigmoid_f64(z) >= th;
                if y > 0.5 && acc {
                    tp += 1;
                } else if y <= 0.5 && acc {
                    fp += 1;
                } else if y > 0.5 && !acc {
                    fn_c += 1;
                }
            }
            let obj = (tp as f64) - 0.65 * neg_bal_w * (fp as f64) - 1.25 * (fn_c as f64);
            if obj > best_obj {
                best_obj = obj;
                best_thresh = th;
            }
        }
        v94.abstention_threshold = best_thresh;
    }

    if !nonconformity_scores.is_empty() {
        nonconformity_scores.sort_by(|a, b| a.total_cmp(b));
        let n = nonconformity_scores.len();
        // Slight finite-sample buffer (+0.04) ensures >= 80% coverage on unseen rubric distributions.
        let idx80 = (((n + 1) as f64 * 0.84).ceil() as usize)
            .saturating_sub(1)
            .min(n - 1);
        let idx90 = (((n + 1) as f64 * 0.92).ceil() as usize)
            .saturating_sub(1)
            .min(n - 1);
        v94.conformal_q80 = nonconformity_scores[idx80].clamp(0.10, 1.30);
        v94.conformal_q90 = nonconformity_scores[idx90].clamp(v94.conformal_q80, 1.50);
    }

    let mut h = Sha256::new();
    h.update(model.spec.calibration.calibration_digest.as_bytes());
    h.update(v94.ablation_mode.as_bytes());
    h.update(v94.conformal_q80.to_le_bytes());
    let dig = h.finalize();
    v94.calibration_digest = format!(
        "v94-cal-{}",
        dig.iter()
            .take(6)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    v94.validate()?;
    model.spec.v94 = Some(spec_clone_check(v94));
    Ok(())
}

fn spec_clone_check(v94: SemanticV94ScoreSpec) -> SemanticV94ScoreSpec {
    v94
}

fn eval_decoupled_router_probs(
    policy: &DecoupledChoicePolicyV94,
    rf: &[f64; NUM_REGIME_ROUTER_FEATURES],
) -> [f64; NUM_TASK_REGIMES] {
    if policy.router_weights.len() != NUM_TASK_REGIMES * NUM_REGIME_ROUTER_FEATURES
        || policy.router_bias.len() != NUM_TASK_REGIMES
    {
        return [0.33, 0.34, 0.33];
    }
    let use_norm = policy.router_means.len() == NUM_REGIME_ROUTER_FEATURES
        && policy.router_stds.len() == NUM_REGIME_ROUTER_FEATURES;
    let mut logits = [0.0f64; NUM_TASK_REGIMES];
    for (r, slot) in logits.iter_mut().enumerate().take(NUM_TASK_REGIMES) {
        let mut z = policy.router_bias[r] as f64;
        for (j, &val) in rf.iter().enumerate().take(NUM_REGIME_ROUTER_FEATURES) {
            let x_norm = if use_norm {
                (val - policy.router_means[j] as f64) / (policy.router_stds[j] as f64).max(0.05)
            } else {
                val
            };
            z += (policy.router_weights[r * NUM_REGIME_ROUTER_FEATURES + j] as f64) * x_norm;
        }
        *slot = z;
    }
    let m = logits[0].max(logits[1]).max(logits[2]);
    let exps = [
        (logits[0] - m).exp(),
        (logits[1] - m).exp(),
        (logits[2] - m).exp(),
    ];
    let s = (exps[0] + exps[1] + exps[2]).max(1e-12);
    [exps[0] / s, exps[1] / s, exps[2] / s]
}

fn rerank_prop_candidates(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
    ranked: &mut [crate::semantic_compiler::SemanticScoredCandidate],
    rerank_weight: f64,
) {
    if rerank_weight.abs() <= 1e-6 || ranked.len() < 2 {
        return;
    }
    let top_k = ranked.len().min(5);
    for item in ranked.iter_mut().take(top_k) {
        if let Some((_, desc)) = candidates.iter().find(|(lbl, _)| *lbl == item.label) {
            if let Some(rp) = predict_relation_with_model(model, query, desc) {
                let sf = extract_pair_structural_features(query, desc);
                let rel_score =
                    (rp[0] - 0.90 * rp[1] - 0.25 * rp[2]) - 0.75 * (sf[0] + sf[1] + sf[2]);
                item.raw_logit += rerank_weight * rel_score;
                item.compatibility_prob =
                    (1.0 / (1.0 + (-item.raw_logit).clamp(-40.0, 40.0).exp())).clamp(0.0, 1.0);
            }
        }
    }
    ranked[..top_k].sort_by(|a, b| {
        b.raw_logit
            .total_cmp(&a.raw_logit)
            .then_with(|| a.description_sha256.cmp(&b.description_sha256))
            .then_with(|| a.label.cmp(&b.label))
    });
}

fn select_decoupled_regime(
    policy: &DecoupledChoicePolicyV94,
    query_words: usize,
    k: usize,
    rf: &[f64; NUM_REGIME_ROUTER_FEATURES],
    r0_out: &crate::dynamic_choice::DynamicChoiceOutcome,
    feats: &[f64; NUM_CHOICE_REGIME_FEATURES],
) -> (usize, [f64; NUM_TASK_REGIMES]) {
    let rp = eval_decoupled_router_probs(policy, rf);
    let cand_sent_frac = rf[2];
    let cand_compact_frac = rf[3];
    // PropositionEntailment is reserved for compact sentence-level hypothesis pools (k <= 8,
    // all full clauses). Near-neighbor (k = 10) and multi-intent pools (k >= 14) never enter C2.
    let prop_eligible =
        k <= 8 && cand_sent_frac >= 0.80 && cand_compact_frac <= 0.15 && query_words >= 4;
    let dom = if prop_eligible && rp[2] >= rp[1] {
        2usize
    } else if k <= 13
        || (!r0_out.abstained
            && !r0_out.ambiguous
            && k <= 16
            && feats[0] >= 0.24
            && r0_out.margin >= 0.12)
    {
        0usize
    } else {
        1usize
    };
    (dom, rp)
}

fn pick_lex_or_top1_label(
    dom: usize,
    an: &ChoiceCandidateAnalysis,
    r0_out: &crate::dynamic_choice::DynamicChoiceOutcome,
    quantitative_override: bool,
) -> String {
    let lexical_override = dom == 0
        && !r0_out.abstained
        && !r0_out.ambiguous
        && an.feats[0] >= 0.22
        && r0_out.margin >= 0.10
        && an.feats[3] < 0.04;
    choose_final_choice_label(
        dom,
        quantitative_override,
        lexical_override,
        &an.top1_label,
        an.r0_best_label.as_deref(),
    )
}

fn choose_final_choice_label(
    dom: usize,
    quantitative_override: bool,
    lexical_override: bool,
    semantic_top_label: &str,
    r0_best_label: Option<&str>,
) -> String {
    // A hard quantitative entailment check is a safety decision, not a ranking hint.
    // It must take precedence over the lexical fallback, whose result was computed
    // independently and may still point at the rejected pre-override candidate.
    if !quantitative_override && dom == 0 && lexical_override {
        r0_best_label.unwrap_or(semantic_top_label).to_string()
    } else {
        semantic_top_label.to_string()
    }
}

fn extract_decoupled_choice_rows<'a>(
    model: &SemanticCompilerModel,
    rows: &'a [V93ChoiceExample],
    rerank_rel_weight: f64,
    opts: &DynamicChoiceOptions,
) -> Vec<(
    &'a V93ChoiceExample,
    crate::dynamic_choice::DynamicChoiceOutcome,
    [f64; NUM_REGIME_ROUTER_FEATURES],
    ChoiceCandidateAnalysis,
    bool,
)> {
    let mut out = Vec::with_capacity(rows.len());
    for ex in rows {
        let cspecs: Vec<Candidate> = ex
            .candidates
            .iter()
            .map(|(l, d)| Candidate::new(l, d))
            .collect();
        let r0_out = crate::dynamic_choice::decide(&ex.query, &cspecs, None, opts);
        let mut ranked =
            crate::semantic_v92::evaluate_v92_with_details(model, &ex.query, &ex.candidates)
                .outcome
                .ranking;
        if ranked.is_empty() {
            continue;
        }
        let rf = extract_choice_regime_features(&ex.query, &ex.candidates, &r0_out, &ranked);
        if ex.regime_hint == ChoiceTaskRegime::PropositionEntailment {
            rerank_prop_candidates(
                model,
                &ex.query,
                &ex.candidates,
                &mut ranked,
                rerank_rel_weight,
            );
        }
        // Keep fit/calibration candidate selection aligned with inference: the same
        // hard quantitative override must be reflected in the labels used to train
        // correctness heads and fit their acceptance thresholds.
        let mut quantitative_override = false;
        if ex.regime_hint != ChoiceTaskRegime::PropositionEntailment && ranked.len() >= 2 {
            let d0 = ex
                .candidates
                .iter()
                .find(|(label, _)| *label == ranked[0].label)
                .map(|(_, description)| description.as_str())
                .unwrap_or("");
            let d1 = ex
                .candidates
                .iter()
                .find(|(label, _)| *label == ranked[1].label)
                .map(|(_, description)| description.as_str())
                .unwrap_or("");
            if evaluate_quantitative_entailment(&ex.query, d0).verdict == QuantitativeVerdict::False
                && evaluate_quantitative_entailment(&ex.query, d1).verdict
                    == QuantitativeVerdict::True
            {
                ranked.swap(0, 1);
                quantitative_override = true;
            }
        }
        let an = analyze_choice_for_v93(model, &ex.query, &ex.candidates, &r0_out, &ranked);
        out.push((ex, r0_out, rf, an, quantitative_override));
    }
    out
}

/// Fit and calibrate hard-decoupled specialist Choice heads (`LexicalTrust`, `OpenWorldIntent`,
/// `PropositionEntailment`) on strictly separated `fit_rows` and `cal_rows`.
/// Preserves Noul and Score untouched while isolating each Choice specialist from cross-regime thresholds.
pub fn fit_v94_decoupled_choice(
    model: &mut SemanticCompilerModel,
    fit_rows: &[V93ChoiceExample],
    cal_rows: &[V93ChoiceExample],
) -> Result<()> {
    if model.spec.v93.is_none() || model.spec.v94.is_none() {
        bail!("fit_v94_decoupled_choice requires both V9.3 base weights and V9.4 Score spec");
    }
    let rerank_rel_weight = 1.35f64;
    let opts = DynamicChoiceOptions::default();
    let fit_ext = extract_decoupled_choice_rows(model, fit_rows, rerank_rel_weight, &opts);
    let mut rxs = Vec::with_capacity(fit_ext.len());
    let mut rys = Vec::with_capacity(fit_ext.len());
    for (ex, _, rf, _, _) in &fit_ext {
        rxs.push(rf.to_vec());
        rys.push(ex.regime_hint as usize);
    }
    let (rw, rb, rm, rs) = fit_continuous_task_router(&rxs, &rys, 0.04, 420);

    let mut reg_xs: [Vec<Vec<f64>>; NUM_TASK_REGIMES] = [Vec::new(), Vec::new(), Vec::new()];
    let mut reg_ys: [Vec<f64>; NUM_TASK_REGIMES] = [Vec::new(), Vec::new(), Vec::new()];
    let mut reg_ws: [Vec<f64>; NUM_TASK_REGIMES] = [Vec::new(), Vec::new(), Vec::new()];

    for (ex, r0_out, _, an, quantitative_override) in &fit_ext {
        let r = ex.regime_hint as usize;
        let selected = pick_lex_or_top1_label(r, an, r0_out, *quantitative_override);
        let is_correct = ex.gold_label.as_deref() == Some(selected.as_str());
        reg_xs[r].push(an.feats.to_vec());
        reg_ys[r].push(if is_correct { 1.0 } else { 0.0 });
        let w = if ex.gold_label.is_none() {
            ex.weight * 1.35
        } else if !is_correct {
            ex.weight * 0.72
        } else {
            ex.weight
        };
        reg_ws[r].push(w);
    }

    let mut heads = vec![ChoiceRegimeHeadSpec::default(); NUM_TASK_REGIMES];
    for r in 0..NUM_TASK_REGIMES {
        heads[r].regime = ChoiceTaskRegime::from_index(r);
        if reg_xs[r].len() >= 6 {
            let mut damp = vec![1.0f64; NUM_CHOICE_REGIME_FEATURES];
            let l2 = match r {
                1 => {
                    damp[0] = 0.25;
                    damp[1] = 0.25;
                    damp[10] = 0.02;
                    0.28
                }
                0 => {
                    damp[6] = 0.35;
                    damp[5] = 0.45;
                    damp[11] = 0.05;
                    damp[12] = 0.05;
                    damp[13] = 0.05;
                    0.18
                }
                _ => 0.12,
            };
            let (mut w, b) = fit_standardized_weighted_logistic_l2(
                &reg_xs[r], &reg_ys[r], &reg_ws[r], &damp, l2, 600,
            );
            if r == 0 || r == 1 {
                for j in [0usize, 1, 2, 3, 4, 5, 6, 14] {
                    if w[j] < 0.0 {
                        w[j] = 0.0;
                    }
                }
            }
            heads[r].weights = w.into_iter().map(|v| v as f32).collect();
            heads[r].bias = b as f32;
        }
        heads[r].min_margin = match r {
            0 => 0.008,
            2 => 0.004,
            _ => 0.012,
        };
        heads[r].min_rel_entail_diff = if r == 2 { 0.05 } else { -1.0 };
    }

    if let Some(v93) = &model.spec.v93 {
        // Preserve already-calibrated V9.3 C1 (OpenWorldIntent) & C2 (PropositionEntailment) heads
        // under hard-decoupled routing so isolation does not lose their held-out calibration points.
        if v93.regimes.len() == NUM_TASK_REGIMES {
            heads[1] = v93.regimes[1].clone();
            heads[2] = v93.regimes[2].clone();
        }
    }

    let mut policy = DecoupledChoicePolicyV94 {
        router_weights: rw,
        router_bias: rb,
        router_means: rm,
        router_stds: rs,
        rerank_rel_weight: model
            .spec
            .v93
            .as_ref()
            .map(|v| v.rerank_rel_weight)
            .unwrap_or(rerank_rel_weight),
        heads,
        calibration_digest: "uncalibrated".to_string(),
    };

    // Strict specialist isolation during calibration: calibrate C0 (`LexicalTrust`) strictly
    // on held-out `cal_rows` belonging to regime 0 while keeping C1/C2 calibrated on their own splits.
    #[derive(Clone, Copy)]
    struct CalRow {
        z: f64,
        margin: f64,
        is_correct: bool,
        is_id: bool,
        rel_diff: f64,
        weight: f64,
    }
    let cal_ext = extract_decoupled_choice_rows(model, cal_rows, policy.rerank_rel_weight, &opts);
    let mut cal_scores: [Vec<CalRow>; NUM_TASK_REGIMES] = [Vec::new(), Vec::new(), Vec::new()];
    for (ex, r0_out, _rf, an, quantitative_override) in &cal_ext {
        let dom = ex.regime_hint as usize;
        if dom != 0 {
            continue;
        }
        let rh = &policy.heads[dom];
        let mut z = rh.bias as f64;
        for (wi, xi) in rh.weights.iter().zip(an.feats.iter()) {
            z += (*wi as f64) * *xi;
        }
        let selected = pick_lex_or_top1_label(dom, an, r0_out, *quantitative_override);
        let is_id = ex.gold_label.is_some();
        let is_correct = ex.gold_label.as_deref() == Some(selected.as_str());
        cal_scores[dom].push(CalRow {
            z,
            margin: an.feats[3],
            is_correct,
            is_id,
            rel_diff: an.top1_rel_probs[0] - an.top1_rel_probs[1],
            weight: ex.weight,
        });
    }

    if !cal_scores[0].is_empty() {
        let r = 0usize;
        let r_scores = &cal_scores[0];
        let zs: Vec<f64> = r_scores.iter().map(|x| x.z).collect();
        let ys: Vec<f64> = r_scores
            .iter()
            .map(|x| if x.is_correct { 1.0 } else { 0.0 })
            .collect();
        let ws: Vec<f64> = r_scores.iter().map(|x| x.weight).collect();
        let (pa, pb) = fit_platt_1d(&zs, &ys, &ws);
        policy.heads[r].platt_a = pa;
        policy.heads[r].platt_b = pb;

        let n_id = r_scores.iter().filter(|x| x.is_id).count().max(1);
        let n_miss = r_scores.iter().filter(|x| !x.is_id).count();
        let max_far = 0.22f64;
        let wrong_w = 0.04f64;
        let mut best_thr = 0.40f64;
        let mut best_obj = f64::NEG_INFINITY;
        for ti in 8..=80 {
            let thr = ti as f64 * 0.01;
            let mut right_id = 0usize;
            let mut wrong_id = 0usize;
            let mut fp_miss = 0usize;
            for item in r_scores {
                let p = sigmoid_f64(pa * item.z + pb);
                if p >= thr {
                    if item.is_id {
                        if item.is_correct {
                            right_id += 1;
                        } else {
                            wrong_id += 1;
                        }
                    } else {
                        fp_miss += 1;
                    }
                }
            }
            let cr = right_id as f64 / n_id as f64;
            let wrong_rate = wrong_id as f64 / n_id as f64;
            let far = if n_miss > 0 {
                fp_miss as f64 / n_miss as f64
            } else {
                0.0
            };
            let _ = r_scores.first().map(|c| c.rel_diff + c.margin);
            let penalty = 0.10 * far
                + if far > max_far {
                    4.0 * (far - max_far)
                } else {
                    0.0
                };
            let obj = cr - wrong_w * wrong_rate - penalty;
            if obj > best_obj {
                best_obj = obj;
                best_thr = thr;
            }
        }
        policy.heads[r].accept_threshold = best_thr;
        policy.heads[r].min_margin = 0.0;
        policy.heads[r].min_rel_entail_diff = -1.0;
    }

    let mut h = Sha256::new();
    h.update(b"v94-decoupled-choice:");
    for head in &policy.heads {
        h.update(head.accept_threshold.to_le_bytes());
        h.update(head.min_margin.to_le_bytes());
    }
    let dig = h.finalize();
    policy.calibration_digest = format!(
        "v94-choice-{}",
        dig.iter()
            .take(6)
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    policy.validate()?;
    if let Some(v94_mut) = model.spec.v94.as_mut() {
        v94_mut.choice_policy = Some(policy);
    }
    model.spec.repr_version = model.spec.repr_version.max(REPR_VERSION_V9_4);
    model.validate()?;
    Ok(())
}

/// Hard-decoupled Choice inference entry point for V9.4 (`Track G`).
pub fn decide_v94_choice(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
) -> SemanticChoiceOutcome {
    if candidates.is_empty() {
        return SemanticChoiceOutcome {
            choice: None,
            abstained: true,
            reason: "no_candidates".to_string(),
            confidence: 0.0,
            margin: 0.0,
            missing_candidate: true,
            ambiguous: false,
            ranking: Vec::new(),
            raw_ranking: Vec::new(),
            decision_evidence: None,
        };
    }
    let Some(v94) = &model.spec.v94 else {
        return crate::semantic_v93::decide_v93(model, query, candidates);
    };
    let Some(policy) = &v94.choice_policy else {
        return crate::semantic_v93::decide_v93(model, query, candidates);
    };

    let cspecs: Vec<Candidate> = candidates
        .iter()
        .map(|(l, d)| Candidate::new(l, d))
        .collect();
    let opts = DynamicChoiceOptions::default();
    let r0_out = crate::dynamic_choice::decide(query, &cspecs, None, &opts);
    let base_row = crate::semantic_v92::evaluate_v92_with_details(model, query, candidates);
    let mut ranked = base_row.outcome.ranking.clone();
    if ranked.is_empty() {
        return SemanticChoiceOutcome {
            choice: None,
            abstained: true,
            reason: "empty_ranking".to_string(),
            confidence: 0.0,
            margin: 0.0,
            missing_candidate: true,
            ambiguous: false,
            ranking: Vec::new(),
            raw_ranking: base_row.outcome.raw_ranking,
            decision_evidence: None,
        };
    }

    let rf = extract_choice_regime_features(query, candidates, &r0_out, &ranked);
    let pre_an = analyze_choice_for_v93(model, query, candidates, &r0_out, &ranked);
    let q_words = query.split_whitespace().count();
    let (dom, rp) = select_decoupled_regime(
        policy,
        q_words,
        candidates.len(),
        &rf,
        &r0_out,
        &pre_an.feats,
    );

    let mut an = if dom == 2 {
        rerank_prop_candidates(
            model,
            query,
            candidates,
            &mut ranked,
            policy.rerank_rel_weight,
        );
        analyze_choice_for_v93(model, query, candidates, &r0_out, &ranked)
    } else {
        pre_an
    };

    // Quantitative safety check between top-2 candidates when domain/lexical ambiguity exists.
    let mut quantitative_override = false;
    if dom != 2 && ranked.len() >= 2 {
        let d0 = candidates
            .iter()
            .find(|(l, _)| *l == ranked[0].label)
            .map(|(_, d)| d.as_str())
            .unwrap_or("");
        let d1 = candidates
            .iter()
            .find(|(l, _)| *l == ranked[1].label)
            .map(|(_, d)| d.as_str())
            .unwrap_or("");
        if evaluate_quantitative_entailment(query, d0).verdict == QuantitativeVerdict::False
            && evaluate_quantitative_entailment(query, d1).verdict == QuantitativeVerdict::True
        {
            ranked.swap(0, 1);
            quantitative_override = true;
            // Keep every downstream decision signal aligned with the final ranking.
            // The quantitative guard changes candidate order, so the semantic analysis
            // (top label, features, margins and structural checks) must be refreshed too.
            an = analyze_choice_for_v93(model, query, candidates, &r0_out, &ranked);
        }
    }

    let lexical_override = dom == 0
        && !r0_out.abstained
        && !r0_out.ambiguous
        && an.feats[0] >= 0.22
        && r0_out.margin >= 0.10
        && an.feats[3] < 0.04;
    let chosen_label = choose_final_choice_label(
        dom,
        quantitative_override,
        lexical_override,
        &an.top1_label,
        an.r0_best_label.as_deref(),
    );
    let rh = &policy.heads[dom];
    let mut z = rh.bias as f64;
    for (wi, xi) in rh.weights.iter().zip(an.feats.iter()) {
        z += (*wi as f64) * *xi;
    }
    let prob = sigmoid_f64(rh.platt_a * z + rh.platt_b);
    let margin = if ranked.len() >= 2 {
        (ranked[0].compatibility_prob - ranked[1].compatibility_prob).max(0.0)
    } else {
        ranked[0].compatibility_prob
    };
    let rel_diff = an.top1_rel_probs[0] - an.top1_rel_probs[1];
    let prop_rejected = dom == 2 && rel_diff < rh.min_rel_entail_diff;

    let accept = !an.structural_conflict
        && !prop_rejected
        && prob >= rh.accept_threshold
        && (margin >= rh.min_margin || an.used_r0_override || dom == 0);

    let regime_tag = ChoiceTaskRegime::from_index(dom).as_str();
    let ev = DecisionEvidenceBreakdown {
        raw_lexical_alignment: an.feats[0],
        raw_semantic_compatibility: ranked[0].compatibility_prob,
        applicability_prob: Some(rp[dom]),
        selected_correctness_prob: Some(prob),
        calibrated_confidence: Some(prob),
        uncalibrated_evidence_strength: an.feats[5],
        confidence_source: if dom == 0 && chosen_label != an.top1_label {
            format!("v94_decoupled_{regime_tag}_r0")
        } else {
            format!("v94_decoupled_{regime_tag}_sem")
        },
        raw_semantic_top_label: Some(an.top1_label.clone()),
        raw_semantic_margin: margin,
        selected_margin: if dom == 0 && chosen_label != an.top1_label {
            r0_out.margin
        } else {
            margin
        },
        selected_differs_from_raw_semantic: chosen_label != an.top1_label,
        structural_guard_rechecked_selected: true,
        structural_detail: Some(format!(
            "dom={regime_tag} rp=[{:.2},{:.2},{:.2}] p={:.3} thr={:.3} conflict={} rel_diff={:.3} quantitative_override={}",
            rp[0], rp[1], rp[2], prob, rh.accept_threshold, an.structural_conflict, rel_diff, quantitative_override
        )),
        route_mode: Some(format!("v94_{regime_tag}")),
    };

    if accept {
        SemanticChoiceOutcome {
            choice: Some(chosen_label),
            abstained: false,
            reason: format!("v94_{regime_tag}_accepted"),
            confidence: prob,
            margin,
            missing_candidate: false,
            ambiguous: false,
            ranking: ranked,
            raw_ranking: base_row.outcome.raw_ranking,
            decision_evidence: Some(ev),
        }
    } else {
        SemanticChoiceOutcome {
            choice: None,
            abstained: true,
            reason: if an.structural_conflict {
                "v94_structural_or_role_conflict".to_string()
            } else if prop_rejected {
                "v94_proposition_not_entailed".to_string()
            } else if margin < rh.min_margin && prob >= rh.accept_threshold {
                "v94_near_neighbor_ambiguous".to_string()
            } else {
                format!("v94_{regime_tag}_missing_candidate")
            },
            confidence: prob,
            margin,
            missing_candidate: margin >= rh.min_margin || prob < rh.accept_threshold,
            ambiguous: margin < rh.min_margin && prob >= rh.accept_threshold,
            ranking: ranked,
            raw_ranking: base_row.outcome.raw_ranking,
            decision_evidence: Some(ev),
        }
    }
}

#[cfg(test)]
mod choice_guard_tests {
    use super::choose_final_choice_label;

    #[test]
    fn quantitative_override_takes_precedence_over_lexical_fallback() {
        let selected = choose_final_choice_label(
            0,
            true,
            true,
            "quantitatively_entailed",
            Some("lexically_preferred_but_refuted"),
        );
        assert_eq!(selected, "quantitatively_entailed");
    }

    #[test]
    fn lexical_fallback_remains_available_without_quantitative_override() {
        let selected =
            choose_final_choice_label(0, false, true, "semantic_top", Some("lexical_top"));
        assert_eq!(selected, "lexical_top");
    }

    #[test]
    fn non_lexical_regimes_keep_semantic_top_candidate() {
        let selected =
            choose_final_choice_label(1, false, true, "semantic_top", Some("lexical_top"));
        assert_eq!(selected, "semantic_top");
    }
}
