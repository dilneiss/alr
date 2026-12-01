//! V9.1 contextual multilingual semantic inference, distillation trainer, and calibration.
//!
//! Extends `ALRSR1` cleanly under `repr_version >= 2` while preserving full backwards
//! compatibility for V9.0 `repr_version == 0` artifacts.

use crate::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use crate::intent_representation::extract_intent_representation;
use crate::semantic_compiler::{
    apply_linear_norm, dot_slice, encode_sparse_role_features, extract_text_features,
    extract_text_features_v92, extract_token_subword_buckets, greedy_subword_piece_ids,
    l2_normalize_slice, quantize_rows, sigmoid, text_digest, AdaptiveFusionSpec, CalIdExample,
    CalOosExample, ContrastiveGroup, DecisionEvidenceBreakdown, DenseTeacherTarget, ExtractedText,
    MissingCandidateSpec, Rng64, SemanticCalibration, SemanticChoiceOutcome, SemanticCompilerModel,
    SemanticModelSpec, SemanticProvenance, SemanticScoredCandidate, SemanticTrainConfig,
    SemanticUnit, KEEP_MARKERS, MAX_SEMANTIC_DIM, MAX_SUBWORD_BUCKETS, MISSING_NEGATIVE_MARKERS,
    NUM_EXTRA_PAIRWISE_FEATURES, NUM_MISSING_CANDIDATE_FEATURES, NUM_PAIRWISE_FEATURES,
    REPR_VERSION_V9_1, REPR_VERSION_V9_2,
};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone)]
pub(crate) struct V91Tok {
    pub(crate) vec: Vec<f32>,
    pub(crate) idf_w: f32,
    pub(crate) negated: bool,
    pub(crate) token: String,
    pub(crate) stem: String,
}

#[derive(Clone)]
pub(crate) struct EncodedV91 {
    pub(crate) pooled: Vec<f32>,
    pub(crate) asym: Vec<f32>,
    pub(crate) toks: Vec<V91Tok>,
    pub(crate) phrase_pooled: Vec<f32>,
    pub(crate) phrase_vecs: Vec<(Vec<f32>, f32)>,
}

fn mat_vec_mul(mat: &[f32], input: &[f32], dim: usize, out: &mut [f32]) {
    if mat.len() != dim * dim || input.len() != dim || out.len() != dim {
        out.copy_from_slice(input);
        return;
    }
    for (row, dst) in out.iter_mut().enumerate() {
        let off = row * dim;
        *dst = dot_slice(&mat[off..off + dim], input);
    }
}

fn compose_adjacent_phrases(
    tok_vecs: &[Vec<f32>],
    tok_weights: &[f32],
    left_mat: &[f32],
    right_mat: &[f32],
    gate_vec: &[f32],
    dim: usize,
) -> (Vec<f32>, Vec<(Vec<f32>, f32)>) {
    if dim == 0 || tok_vecs.len() < 2 {
        return (vec![0.0f32; dim], Vec::new());
    }
    let diag_mode = left_mat.len() == dim && right_mat.len() == dim;
    let mat_mode = left_mat.len() == dim * dim && right_mat.len() == dim * dim;
    if !diag_mode && !mat_mode {
        return (vec![0.0f32; dim], Vec::new());
    }
    let n = tok_vecs.len();
    let mut phrase_pool = vec![0.0f32; dim];
    let mut phrase_vecs = Vec::with_capacity(n - 1);
    if diag_mode {
        let use_asym_cross = gate_vec.len() == dim;
        for i in 0..(n - 1) {
            let mut p = vec![0.0f32; dim];
            let v0 = &tok_vecs[i];
            let v1 = &tok_vecs[i + 1];
            for d in 0..dim {
                let v = if use_asym_cross {
                    let d1 = (d + 1) % dim;
                    let asym = v0[d] * v1[d1] - v1[d] * v0[d1];
                    left_mat[d] * v0[d] + right_mat[d] * v1[d] + gate_vec[d] * asym
                } else {
                    left_mat[d] * v0[d] + right_mat[d] * v1[d]
                };
                p[d] = if v >= 0.0 { v } else { 0.08 * v };
            }
            l2_normalize_slice(&mut p);
            let wp = 0.5 * (tok_weights[i] + tok_weights[i + 1]);
            for d in 0..dim {
                phrase_pool[d] += p[d] * wp;
            }
            phrase_vecs.push((p, wp));
        }
    } else {
        let mut left_proj = vec![vec![0.0f32; dim]; n];
        let mut right_proj = vec![vec![0.0f32; dim]; n];
        for i in 0..n {
            mat_vec_mul(left_mat, &tok_vecs[i], dim, &mut left_proj[i]);
            mat_vec_mul(right_mat, &tok_vecs[i], dim, &mut right_proj[i]);
        }
        for i in 0..(n - 1) {
            let mut p = vec![0.0f32; dim];
            for d in 0..dim {
                let v = left_proj[i][d] + right_proj[i + 1][d];
                // LeakyReLU preserves gradients on both positive and negative orthants.
                p[d] = if v >= 0.0 { v } else { 0.08 * v };
            }
            l2_normalize_slice(&mut p);
            let wp = 0.5 * (tok_weights[i] + tok_weights[i + 1]);
            for d in 0..dim {
                phrase_pool[d] += p[d] * wp;
            }
            phrase_vecs.push((p, wp));
        }
    }
    l2_normalize_slice(&mut phrase_pool);
    (phrase_pool, phrase_vecs)
}

pub(crate) fn encode_extracted_v91(
    model: &SemanticCompilerModel,
    ext: &ExtractedText,
    is_query: bool,
) -> EncodedV91 {
    let dim = model.spec.dim;
    if dim == 0 {
        return EncodedV91 {
            pooled: Vec::new(),
            asym: Vec::new(),
            toks: Vec::new(),
            phrase_pooled: Vec::new(),
            phrase_vecs: Vec::new(),
        };
    }
    let units = if is_query && !ext.masked_units.is_empty() {
        &ext.masked_units
    } else {
        &ext.raw_units
    };

    let mut pooled = vec![0.0f32; dim];
    let mut toks = Vec::with_capacity(units.len() + 4);
    let mut raw_unit_vecs = Vec::with_capacity(units.len());
    let mut raw_unit_weights = Vec::with_capacity(units.len());
    let mut tmp = vec![0.0f32; dim];
    let mut neg_tmp = vec![0.0f32; dim];
    let has_neg_diag = model.spec.ctx_neg_proj.len() == dim;
    let has_neg_mat = model.spec.ctx_neg_proj.len() == dim * dim;

    for u in units {
        let w = model.lookup_unit_vec(u, &mut tmp);
        let mut effective = tmp.clone();
        if u.negated && !ext.is_outcome_neg && (has_neg_diag || has_neg_mat) {
            if has_neg_diag {
                for (dst, (&orig, &ng)) in effective
                    .iter_mut()
                    .zip(tmp.iter().zip(model.spec.ctx_neg_proj.iter()))
                {
                    *dst += ng * orig;
                }
            } else {
                mat_vec_mul(&model.spec.ctx_neg_proj, &tmp, dim, &mut neg_tmp);
                for (dst, &delta) in effective.iter_mut().zip(neg_tmp.iter()) {
                    *dst += delta;
                }
            }
            l2_normalize_slice(&mut effective);
        }
        let sign_w = if u.negated && !ext.is_outcome_neg {
            -0.50 * w
        } else {
            w
        };
        for (dst, &v) in pooled.iter_mut().zip(effective.iter()) {
            *dst += v * sign_w;
        }
        raw_unit_vecs.push(effective.clone());
        raw_unit_weights.push(w);
        toks.push(V91Tok {
            vec: effective,
            idf_w: w,
            negated: u.negated,
            token: u.token.clone(),
            stem: u.stem.clone(),
        });
    }

    // Lookup explicit distilled bilingual bigrams (`bi:stem1_stem2`) when present in lexicon.
    for pair in units.windows(2) {
        let bkey = format!("bi:{}_{}", pair[0].stem, pair[1].stem);
        if let Some(&bid) = model.vocab_lookup.get(&bkey) {
            let scale = model.spec.vocab_scales[bid];
            if scale > 0.0 {
                let mut bvec = vec![0.0f32; dim];
                let base = bid * dim;
                for (d, dst) in bvec.iter_mut().enumerate() {
                    *dst = (model.vocab_q[base + d] as f32) * scale;
                }
                l2_normalize_slice(&mut bvec);
                let bw = (model.spec.vocab_idf[bid] * 0.70 * pair[0].weight.min(pair[1].weight))
                    .max(0.25);
                for (dst, &v) in pooled.iter_mut().zip(bvec.iter()) {
                    *dst += v * bw;
                }
                toks.push(V91Tok {
                    vec: bvec,
                    idf_w: bw,
                    negated: pair[0].negated || pair[1].negated,
                    token: bkey,
                    stem: String::new(),
                });
            }
        }
    }

    if model.spec.mean_center.len() == dim {
        l2_normalize_slice(&mut pooled);
        for (dst, &mu) in pooled.iter_mut().zip(model.spec.mean_center.iter()) {
            *dst -= mu;
        }
    }
    l2_normalize_slice(&mut pooled);

    let asym = if is_query {
        apply_linear_norm(&model.spec.proj_q, &model.spec.proj_q_bias, &pooled, dim)
    } else {
        apply_linear_norm(&model.spec.proj_c, &model.spec.proj_c_bias, &pooled, dim)
    };

    let (phrase_pooled, phrase_vecs) = compose_adjacent_phrases(
        &raw_unit_vecs,
        &raw_unit_weights,
        &model.spec.ctx_proj_left,
        &model.spec.ctx_proj_right,
        &model.spec.ctx_gate_weights,
        dim,
    );

    EncodedV91 {
        pooled,
        asym,
        toks,
        phrase_pooled,
        phrase_vecs,
    }
}

fn maxsim_direction(src: &[V91Tok], dst: &[V91Tok]) -> f64 {
    if src.is_empty() || dst.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut wsum = 0.0f64;
    for s in src {
        let mut best = -1.0f32;
        for t in dst {
            let raw_d = dot_slice(&s.vec, &t.vec);
            let eff = if s.negated != t.negated {
                -0.55 * raw_d
            } else {
                raw_d
            };
            if eff > best {
                best = eff;
            }
        }
        sum += (s.idf_w as f64) * (best.max(-1.0) as f64);
        wsum += s.idf_w as f64;
    }
    sum / wsum.max(1e-6)
}

fn phrase_maxsim(src: &[(Vec<f32>, f32)], dst: &[(Vec<f32>, f32)]) -> f64 {
    if src.is_empty() || dst.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut wsum = 0.0f64;
    for (sv, sw) in src {
        let best = dst
            .iter()
            .map(|(dv, _)| dot_slice(sv, dv))
            .fold(-1.0f32, f32::max);
        sum += (*sw as f64) * (best.max(-1.0) as f64);
        wsum += *sw as f64;
    }
    sum / wsum.max(1e-6)
}

fn unexplained_idf_metrics(src: &[V91Tok], dst: &[V91Tok], threshold: f64) -> (f64, f64) {
    if src.is_empty() {
        return (1.0, 0.0);
    }
    let mut unexplained_w = 0.0f64;
    let mut total_w = 0.0f64;
    let mut expl_scores = Vec::with_capacity(src.len());
    for u in src {
        if u.token.starts_with("bi:") {
            continue;
        }
        let exact = dst.iter().any(|t| {
            t.token == u.token || (!u.stem.is_empty() && !t.stem.is_empty() && t.stem == u.stem)
        });
        let sem = if exact || dst.is_empty() {
            if exact {
                1.0f64
            } else {
                0.0f64
            }
        } else {
            dst.iter()
                .map(|t| dot_slice(&u.vec, &t.vec) as f64)
                .fold(-1.0f64, f64::max)
                .clamp(0.0, 1.0)
        };
        let w = u.idf_w.max(0.1) as f64;
        total_w += w;
        if sem < threshold {
            unexplained_w += w;
        }
        expl_scores.push(sem);
    }
    if expl_scores.is_empty() {
        return (0.0, 1.0);
    }
    expl_scores.sort_by(|a, b| a.total_cmp(b));
    let q25_n = (expl_scores.len() / 4).max(1);
    let q25 = expl_scores[..q25_n].iter().sum::<f64>() / (q25_n as f64);
    (unexplained_w / total_w.max(1e-6), q25)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_pair_v91(
    model: &SemanticCompilerModel,
    q_ext: &ExtractedText,
    q_enc: &EncodedV91,
    q_active_asym: Option<&[f32]>,
    c_ext: &ExtractedText,
    c_enc: &EncodedV91,
    cand_df: &HashMap<&str, f32>,
    doc_count: f32,
    r0_align: f64,
) -> (
    [f64; NUM_PAIRWISE_FEATURES],
    [f64; NUM_EXTRA_PAIRWISE_FEATURES],
    f64,
) {
    let mut phi = [0.0f64; NUM_PAIRWISE_FEATURES];
    let mut extra = [0.0f64; NUM_EXTRA_PAIRWISE_FEATURES];
    let dim = model.spec.dim;
    let (mut dense_cos, mut asym_cos, mut active_asym_cos, mut hadamard_term) =
        (0.0, 0.0, 0.0, 0.0);
    if dim > 0 {
        dense_cos = dot_slice(&q_enc.pooled, &c_enc.pooled) as f64;
        asym_cos = dot_slice(&q_enc.asym, &c_enc.asym) as f64;
        active_asym_cos = q_active_asym
            .map(|qa| dot_slice(qa, &c_enc.asym) as f64)
            .unwrap_or(asym_cos);
        if model.spec.hadamard_weights.len() == dim {
            for d in 0..dim {
                hadamard_term +=
                    (model.spec.hadamard_weights[d] * q_enc.asym[d] * c_enc.asym[d]) as f64;
            }
        }
    }
    let cand_maxsim = maxsim_direction(&c_enc.toks, &q_enc.toks);
    let query_maxsim = maxsim_direction(&q_enc.toks, &c_enc.toks);
    let maxsim_f1 = if cand_maxsim > 0.0 && query_maxsim > 0.0 {
        2.0 * cand_maxsim * query_maxsim / (cand_maxsim + query_maxsim)
    } else {
        cand_maxsim.min(query_maxsim)
    };
    let (sp_rec, sp_prec, sp_f1, char4_dice, bigram_j, concept_j) =
        encode_sparse_role_features(q_ext, c_ext, cand_df, doc_count);

    let c_is_keep = c_ext
        .raw_units
        .iter()
        .any(|u| KEEP_MARKERS.contains(&u.token.as_str()));
    let c_is_neg_state = c_ext
        .raw_units
        .iter()
        .any(|u| MISSING_NEGATIVE_MARKERS.contains(&u.token.as_str()));
    let cmd_neg_conflict = if q_ext.is_cmd_negated && !c_is_keep && !c_ext.has_clause_negation {
        1.0
    } else {
        0.0
    };
    let clause_neg_mismatch = if !q_ext.is_outcome_neg
        && (q_ext.has_clause_negation != c_ext.has_clause_negation)
        && !c_is_keep
    {
        1.0
    } else {
        0.0
    };
    let outcome_neg_match = if q_ext.is_outcome_neg && c_is_neg_state {
        1.0
    } else {
        0.0
    };
    let (action_match, action_conflict) = match (q_ext.action, c_ext.action) {
        (Some(qa), Some(ca)) => {
            if qa == ca {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            }
        }
        _ => (0.0, 0.0),
    };
    let (target_match, target_conflict) = match (q_ext.target, c_ext.target) {
        (Some(qt), Some(ct)) => {
            if qt == ct {
                (1.0, 0.0)
            } else {
                (0.0, 1.0)
            }
        }
        _ => (0.0, 0.0),
    };
    let scope_conflict = match (q_ext.scope, c_ext.scope) {
        (Some(qs), Some(cs)) if qs != cs => 1.0,
        _ => 0.0,
    };
    let quoted_flag = if q_ext.is_quoted_or_hypothetical {
        1.0
    } else {
        0.0
    };
    let len_ratio =
        ((q_ext.raw_units.len() as f64 + 1.0) / (c_ext.raw_units.len() as f64 + 1.0)).ln();

    phi[0] = dense_cos;
    phi[1] = asym_cos;
    phi[2] = cand_maxsim;
    phi[3] = query_maxsim;
    phi[4] = maxsim_f1;
    phi[5] = cand_maxsim.max(sp_rec);
    phi[6] = sp_rec;
    phi[7] = sp_prec;
    phi[8] = sp_f1;
    phi[9] = char4_dice;
    phi[10] = bigram_j;
    phi[11] = concept_j;
    phi[12] = cmd_neg_conflict;
    phi[13] = clause_neg_mismatch;
    phi[14] = outcome_neg_match;
    phi[15] = action_match;
    phi[16] = action_conflict;
    phi[17] = target_match;
    phi[18] = target_conflict;
    phi[19] = scope_conflict;
    phi[20] = quoted_flag;
    phi[21] = active_asym_cos;
    phi[22] = asym_cos.max(cand_maxsim);
    phi[23] = len_ratio.clamp(-2.5, 2.5);

    let ph_c = phrase_maxsim(&c_enc.phrase_vecs, &q_enc.phrase_vecs);
    let ph_q = phrase_maxsim(&q_enc.phrase_vecs, &c_enc.phrase_vecs);
    let ph_cos = if !q_enc.phrase_pooled.is_empty() && !c_enc.phrase_pooled.is_empty() {
        dot_slice(&q_enc.phrase_pooled, &c_enc.phrase_pooled) as f64
    } else {
        0.0
    };
    let (q_unexpl, q_q25) = unexplained_idf_metrics(&q_enc.toks, &c_enc.toks, 0.36);
    let (c_unexpl, _) = unexplained_idf_metrics(&c_enc.toks, &q_enc.toks, 0.36);
    let c_hits = q_ext.concepts.intersection(&c_ext.concepts).count() as f64;
    let concept_ratio = if q_ext.concepts.is_empty() {
        0.0
    } else {
        (c_hits / (q_ext.concepts.len() as f64)).clamp(0.0, 1.0)
    };
    let neg_scope_compat =
        if (q_ext.is_outcome_neg && c_is_neg_state) || (q_ext.is_cmd_negated && c_is_keep) {
            1.0
        } else if q_ext.is_cmd_negated && !c_is_keep {
            -1.0
        } else {
            0.0
        };

    extra[0] = ph_c;
    extra[1] = ph_q;
    extra[2] = ph_cos;
    extra[3] = q_unexpl;
    extra[4] = q_q25;
    extra[5] = c_unexpl;
    extra[6] = r0_align;
    extra[7] = r0_align * asym_cos.max(cand_maxsim).max(0.0);
    extra[8] = concept_ratio;
    extra[9] = neg_scope_compat;
    extra[10] = sp_rec;
    extra[11] = sp_prec;

    (phi, extra, hadamard_term)
}

pub(crate) fn score_logit_v91(
    model: &SemanticCompilerModel,
    phi: &[f64; NUM_PAIRWISE_FEATURES],
    extra: &[f64; NUM_EXTRA_PAIRWISE_FEATURES],
    hadamard: f64,
) -> f64 {
    let mut z = model.spec.head_bias as f64 + hadamard;
    for (w, x) in model.spec.head_weights.iter().zip(phi.iter()) {
        z += (*w as f64) * *x;
    }
    for (w, x) in model.spec.extra_head_weights.iter().zip(extra.iter()) {
        z += (*w as f64) * *x;
    }
    z / (model.spec.logit_temp as f64).max(0.05)
}

/// Compute 14 candidate-set-level applicability features centered on `target_idx` in `ranked`.
pub fn compute_missing_candidate_features_for(
    ranked: &[SemanticScoredCandidate],
    target_idx: usize,
    target_extra: &[f64; NUM_EXTRA_PAIRWISE_FEATURES],
    r0_align_of_target: f64,
    r0_top_desc_sha: &str,
    r0_margin: f64,
) -> [f64; NUM_MISSING_CANDIDATE_FEATURES] {
    let mut psi = [0.0f64; NUM_MISSING_CANDIDATE_FEATURES];
    if ranked.is_empty() || target_idx >= ranked.len() {
        return psi;
    }
    let best = &ranked[target_idx];
    let k = ranked.len();
    let mut competitors: Vec<f64> = ranked
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != target_idx)
        .map(|(_, c)| c.raw_logit)
        .collect();
    competitors.sort_by(|a, b| b.total_cmp(a));
    let margin_1_2 = competitors
        .first()
        .map(|s| (best.raw_logit - *s).clamp(-1.0, 5.0))
        .unwrap_or(2.0);
    let top3_mean = if !competitors.is_empty() {
        let slice = &competitors[..competitors.len().min(3)];
        slice.iter().sum::<f64>() / (slice.len() as f64)
    } else {
        best.raw_logit - 1.5
    };
    let margin_top3 = (best.raw_logit - top3_mean).clamp(-1.0, 5.0);

    let (mean_all, std_all) = if k >= 3 {
        let m = ranked.iter().map(|c| c.raw_logit).sum::<f64>() / (k as f64);
        let v = ranked
            .iter()
            .map(|c| (c.raw_logit - m).powi(2))
            .sum::<f64>()
            / (k as f64);
        (m, (v + 0.25).sqrt())
    } else {
        (0.0, 1.0)
    };
    let z_pool = if k >= 3 {
        ((best.raw_logit - mean_all) / std_all).clamp(-3.0, 4.0)
    } else {
        0.0
    };

    let entropy_norm = if k >= 2 {
        let mx = ranked[0].raw_logit.max(best.raw_logit);
        let exps: Vec<f64> = ranked.iter().map(|c| (c.raw_logit - mx).exp()).collect();
        let esum = exps.iter().sum::<f64>().max(1e-12);
        let h: f64 = exps
            .iter()
            .map(|e| {
                let p = *e / esum;
                if p > 1e-12 {
                    -p * p.ln()
                } else {
                    0.0
                }
            })
            .sum();
        (h / (k as f64).ln()).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let max_support = best
        .dense_cosine
        .max(best.maxsim_coverage)
        .max(target_extra[2]);
    let r0_agree = if !r0_top_desc_sha.is_empty() && r0_top_desc_sha == best.description_sha256 {
        (0.5 + r0_margin).clamp(0.0, 2.0)
    } else {
        -(0.5 + r0_margin).clamp(0.0, 2.0) * 0.5
    };

    psi[0] = best.raw_logit.clamp(-6.0, 6.0);
    psi[1] = margin_1_2;
    psi[2] = margin_top3;
    psi[3] = z_pool;
    psi[4] = entropy_norm;
    psi[5] = max_support;
    psi[6] = r0_align_of_target;
    psi[7] = r0_agree;
    psi[8] = target_extra[3]; // q_unexplained_idf
    psi[9] = target_extra[5]; // c_unexplained_idf
    psi[10] = target_extra[4]; // q_bottom_q25_sim
    psi[11] = ((k as f64).ln() / 5.0).clamp(0.0, 1.5);
    psi[12] = (best.features[16] + best.features[18] + best.features[19]).clamp(0.0, 3.0);
    psi[13] = (best.features[12].max(best.features[20]) + 0.5 * best.features[13]).clamp(0.0, 2.0);
    psi
}

/// Compute 14 candidate-set-level applicability features centered on `ranked[0]`.
pub fn compute_missing_candidate_features(
    ranked: &[SemanticScoredCandidate],
    best_extra: &[f64; NUM_EXTRA_PAIRWISE_FEATURES],
    r0_best_align: f64,
    r0_top_desc_sha: &str,
    r0_margin: f64,
) -> [f64; NUM_MISSING_CANDIDATE_FEATURES] {
    compute_missing_candidate_features_for(
        ranked,
        0,
        best_extra,
        r0_best_align,
        r0_top_desc_sha,
        r0_margin,
    )
}

#[derive(Debug, Clone, Copy)]
pub struct AcceptancePolicyParams {
    pub accept_prob: f64,
    pub min_sem_margin: f64,
    pub min_raw_support: f64,
    pub strong_r0_rescue_align: f64,
    pub strong_r0_rescue_margin: f64,
    pub strong_r0_max_conflict: f64,
    pub allow_fusion: bool,
    pub has_missing_head: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PolicyCandidateSnapshot {
    pub repr_structural_reason: Option<&'static str>,
    pub has_duplicates: bool,
    pub sem_cmd_neg_conflict: bool,
    pub p_valid_sem: f64,
    pub sem_raw_support: f64,
    pub sem_margin: f64,
    pub sem_conflict: f64,
    pub sem_neg_risk: f64,
    pub sem_unexplained: f64,
    pub sem_compat_prob: f64,
    pub r0_abstained: bool,
    pub r0_has_top: bool,
    pub r0_agrees: bool,
    pub r0_best_align: f64,
    pub r0_align_of_sem: f64,
    pub r0_margin: f64,
    pub has_override_target: bool,
    pub ov_cmd_neg_conflict: bool,
    pub ov_p_valid: f64,
    pub ov_raw_support: f64,
    pub ov_margin: f64,
    pub ov_conflict: f64,
    pub ov_neg_risk: f64,
    pub ov_unexplained: f64,
    pub ov_compat_prob: f64,
}

#[derive(Debug, Clone)]
pub struct PolicyDecision {
    pub accepted: bool,
    pub use_override: bool,
    pub used_rescue: bool,
    pub structural_blocked: bool,
    pub structural_detail: Option<&'static str>,
    pub ambiguous: bool,
    pub missing_candidate: bool,
    pub reason: String,
    pub selected_p_valid: f64,
    pub selected_margin: f64,
    pub reported_confidence: f64,
    pub calibrated_confidence: Option<f64>,
    pub uncalibrated_evidence_strength: f64,
    pub confidence_source: String,
}

/// Single shared acceptance policy used identically by production inference and calibration.
pub fn evaluate_v91_policy(
    params: &AcceptancePolicyParams,
    snap: &PolicyCandidateSnapshot,
) -> PolicyDecision {
    let primary_structural_detail = snap
        .repr_structural_reason
        .or(if snap.sem_cmd_neg_conflict {
            Some("negated_command_conflict")
        } else {
            None
        });
    if let Some(detail) = primary_structural_detail {
        return PolicyDecision {
            accepted: false,
            use_override: false,
            used_rescue: false,
            structural_blocked: true,
            structural_detail: Some(detail),
            ambiguous: false,
            missing_candidate: true,
            reason: "structural_rejection".to_string(),
            selected_p_valid: snap.p_valid_sem,
            selected_margin: snap.sem_margin,
            reported_confidence: snap.p_valid_sem,
            calibrated_confidence: if params.has_missing_head {
                Some(snap.p_valid_sem)
            } else {
                None
            },
            uncalibrated_evidence_strength: snap.sem_compat_prob,
            confidence_source: if params.has_missing_head {
                "missing_head_selected"
            } else {
                "semantic_platt"
            }
            .to_string(),
        };
    }

    if snap.has_duplicates {
        return PolicyDecision {
            accepted: false,
            use_override: false,
            used_rescue: false,
            structural_blocked: false,
            structural_detail: None,
            ambiguous: true,
            missing_candidate: false,
            reason: "ambiguous_candidates".to_string(),
            selected_p_valid: snap.p_valid_sem,
            selected_margin: snap.sem_margin,
            reported_confidence: snap.p_valid_sem,
            calibrated_confidence: if params.has_missing_head {
                Some(snap.p_valid_sem)
            } else {
                None
            },
            uncalibrated_evidence_strength: snap.sem_compat_prob,
            confidence_source: if params.has_missing_head {
                "missing_head_selected"
            } else {
                "semantic_platt"
            }
            .to_string(),
        };
    }

    let sem_accept = snap.p_valid_sem >= params.accept_prob
        && snap.sem_raw_support >= params.min_raw_support
        && snap.sem_margin >= params.min_sem_margin;

    if sem_accept {
        return PolicyDecision {
            accepted: true,
            use_override: false,
            used_rescue: false,
            structural_blocked: false,
            structural_detail: None,
            ambiguous: false,
            missing_candidate: false,
            reason: "semantic_aligned".to_string(),
            selected_p_valid: snap.p_valid_sem,
            selected_margin: snap.sem_margin,
            reported_confidence: snap.p_valid_sem,
            calibrated_confidence: if params.has_missing_head {
                Some(snap.p_valid_sem)
            } else {
                None
            },
            uncalibrated_evidence_strength: snap.sem_compat_prob,
            confidence_source: if params.has_missing_head {
                "missing_head_selected"
            } else {
                "semantic_platt"
            }
            .to_string(),
        };
    }

    if params.allow_fusion
        && !snap.r0_abstained
        && snap.r0_has_top
        && snap.r0_margin >= params.strong_r0_rescue_margin
    {
        let agree_rescue = snap.r0_agrees
            && snap.sem_conflict <= params.strong_r0_max_conflict
            && snap.sem_neg_risk < 0.5
            && snap.sem_unexplained < 0.72
            && snap.r0_best_align >= params.strong_r0_rescue_align
            && snap.sem_margin >= 0.004;
        if agree_rescue {
            // Never report p_valid.max(r0_best_align): report p_valid of selected candidate.
            return PolicyDecision {
                accepted: true,
                use_override: false,
                used_rescue: true,
                structural_blocked: false,
                structural_detail: None,
                ambiguous: false,
                missing_candidate: false,
                reason: "adaptive_fused_aligned".to_string(),
                selected_p_valid: snap.p_valid_sem,
                selected_margin: snap.sem_margin,
                reported_confidence: snap.p_valid_sem,
                calibrated_confidence: if params.has_missing_head {
                    Some(snap.p_valid_sem)
                } else {
                    None
                },
                uncalibrated_evidence_strength: snap.r0_best_align,
                confidence_source: "adaptive_agree_rescue_selected".to_string(),
            };
        }

        let override_eligible = !snap.r0_agrees
            && snap.has_override_target
            && snap.r0_best_align >= params.strong_r0_rescue_align + 0.14
            && snap.r0_margin >= params.strong_r0_rescue_margin + 0.03;
        if override_eligible {
            // Recheck mandatory structural guard on the actual overridden target candidate.
            if snap.ov_cmd_neg_conflict {
                return PolicyDecision {
                    accepted: false,
                    use_override: false,
                    used_rescue: false,
                    structural_blocked: true,
                    structural_detail: Some("negated_command_conflict"),
                    ambiguous: false,
                    missing_candidate: true,
                    reason: "structural_rejection".to_string(),
                    selected_p_valid: snap.ov_p_valid,
                    selected_margin: snap.ov_margin,
                    reported_confidence: snap.ov_p_valid,
                    calibrated_confidence: None,
                    uncalibrated_evidence_strength: snap.r0_best_align,
                    confidence_source: "lexical_override_guard_blocked".to_string(),
                };
            }
            if snap.ov_conflict <= params.strong_r0_max_conflict
                && snap.ov_neg_risk < 0.5
                && snap.ov_unexplained < 0.72
            {
                // Confidence corresponds to the actual selected (overridden) candidate, marked uncalibrated.
                return PolicyDecision {
                    accepted: true,
                    use_override: true,
                    used_rescue: true,
                    structural_blocked: false,
                    structural_detail: None,
                    ambiguous: false,
                    missing_candidate: false,
                    reason: "adaptive_fused_aligned".to_string(),
                    selected_p_valid: snap.ov_p_valid,
                    selected_margin: snap.ov_margin,
                    reported_confidence: snap.ov_p_valid,
                    calibrated_confidence: None,
                    uncalibrated_evidence_strength: snap.r0_best_align.max(snap.ov_compat_prob),
                    confidence_source: "lexical_override_selected_uncalibrated".to_string(),
                };
            }
        }
    }

    // Distinct missing/uncertain/conflicting/unsupported rejection reason codes (wire compatible).
    let (reason, missing_candidate, ambiguous) =
        if snap.sem_conflict > params.strong_r0_max_conflict || snap.sem_neg_risk >= 0.5 {
            ("conflicting_evidence", true, false)
        } else if snap.p_valid_sem >= 0.35
            && snap.sem_raw_support >= params.min_raw_support
            && snap.sem_margin < params.min_sem_margin
        {
            ("ranking_uncertainty", false, true)
        } else if snap.sem_raw_support < 0.08 && snap.sem_unexplained > 0.72 {
            ("unsupported_domain", true, false)
        } else if snap.p_valid_sem < 0.35 {
            ("no_valid_candidate", true, false)
        } else {
            ("insufficient_evidence", true, false)
        };

    PolicyDecision {
        accepted: false,
        use_override: false,
        used_rescue: false,
        structural_blocked: false,
        structural_detail: None,
        ambiguous,
        missing_candidate,
        reason: reason.to_string(),
        selected_p_valid: snap.p_valid_sem,
        selected_margin: snap.sem_margin,
        reported_confidence: snap.p_valid_sem,
        calibrated_confidence: if params.has_missing_head {
            Some(snap.p_valid_sem)
        } else {
            None
        },
        uncalibrated_evidence_strength: snap.sem_compat_prob,
        confidence_source: if params.has_missing_head {
            "missing_head_selected"
        } else {
            "semantic_platt"
        }
        .to_string(),
    }
}

/// Detailed V9.1 calibration/inspection record for one `(query, candidates)` trial.
pub struct V91CalRow {
    pub outcome: SemanticChoiceOutcome,
    pub best_extra: [f64; NUM_EXTRA_PAIRWISE_FEATURES],
    pub psi: [f64; NUM_MISSING_CANDIDATE_FEATURES],
    pub r0_align_of_best: f64,
    pub r0_best_align: f64,
    pub r0_margin: f64,
    pub r0_top_desc_sha: String,
    pub r0_top_label: Option<String>,
    pub r0_agrees: bool,
    pub structural_blocked: bool,
    pub policy_snapshot: PolicyCandidateSnapshot,
}

fn eval_p_valid(
    model: &SemanticCompilerModel,
    cand: &SemanticScoredCandidate,
    psi: &[f64; NUM_MISSING_CANDIDATE_FEATURES],
) -> f64 {
    if let Some(mh) = &model.spec.missing_head {
        let mut z = mh.bias;
        for (w, x) in mh.weights.iter().zip(psi.iter()) {
            z += *w * *x;
        }
        sigmoid(z).clamp(0.0, 1.0)
    } else {
        let cal = &model.spec.calibration;
        let ow =
            cand.raw_logit + cal.w_margin * psi[1] + cal.w_zscore * psi[3] + cal.w_support * psi[5];
        sigmoid(cal.platt_a * ow + cal.platt_b).clamp(0.0, 1.0)
    }
}

pub fn evaluate_v91_with_details(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
) -> V91CalRow {
    if candidates.is_empty() {
        return V91CalRow {
            outcome: SemanticChoiceOutcome {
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
            },
            best_extra: [0.0; NUM_EXTRA_PAIRWISE_FEATURES],
            psi: [0.0; NUM_MISSING_CANDIDATE_FEATURES],
            r0_align_of_best: 0.0,
            r0_best_align: 0.0,
            r0_margin: 0.0,
            r0_top_desc_sha: String::new(),
            r0_top_label: None,
            r0_agrees: false,
            structural_blocked: false,
            policy_snapshot: PolicyCandidateSnapshot::default(),
        };
    }

    // Run canonical R0 baseline cleanly without depending on label IDs (description-hash keyed!).
    let r0_cands: Vec<Candidate> = candidates
        .iter()
        .map(|(l, d)| Candidate::new(l, d))
        .collect();
    let r0_out = dynamic_choice::decide(query, &r0_cands, None, &DynamicChoiceOptions::default());
    let mut r0_by_desc: HashMap<String, f64> = HashMap::with_capacity(candidates.len());
    for (idx, (_, desc)) in candidates.iter().enumerate() {
        let key = text_digest(&extract_text_features(desc).normalized);
        let r_align = r0_out
            .ranking
            .iter()
            .find(|rc| rc.label == candidates[idx].0)
            .map(|rc| rc.alignment)
            .unwrap_or(0.0);
        r0_by_desc.insert(key, r_align);
    }
    let r0_top_label = r0_out.choice.clone();
    let r0_top_desc_sha = r0_out
        .ranking
        .first()
        .and_then(|top| {
            candidates
                .iter()
                .find(|(l, _)| l == &top.label)
                .map(|(_, d)| text_digest(&extract_text_features(d).normalized))
        })
        .unwrap_or_default();
    let r0_best_align = r0_out.ranking.first().map(|c| c.alignment).unwrap_or(0.0);
    let r0_margin = r0_out.margin;

    let repr_struct = extract_intent_representation(query);
    let q_ext = extract_text_features(query);
    let q_enc = encode_extracted_v91(model, &q_ext, true);
    let q_active_asym =
        if !q_ext.active_clause.is_empty() && q_ext.active_clause != q_ext.normalized {
            let active_ext = extract_text_features(&q_ext.active_clause);
            Some(encode_extracted_v91(model, &active_ext, true).asym)
        } else {
            None
        };

    let c_exts: Vec<ExtractedText> = candidates
        .iter()
        .map(|(_, d)| extract_text_features(d))
        .collect();
    let mut cand_df: HashMap<&str, f32> = HashMap::new();
    let mut dup_seen: BTreeMap<String, usize> = BTreeMap::new();
    for ce in &c_exts {
        *dup_seen.entry(ce.normalized.clone()).or_default() += 1;
        let uniq: BTreeSet<&str> = ce.raw_units.iter().map(|u| u.token.as_str()).collect();
        for tok in uniq {
            *cand_df.entry(tok).or_default() += 1.0;
        }
    }
    let has_duplicates = dup_seen.values().any(|&n| n > 1);
    let doc_count = candidates.len().max(1) as f32;

    let mut raw_logits = Vec::with_capacity(candidates.len());
    let mut phis = Vec::with_capacity(candidates.len());
    let mut extras = Vec::with_capacity(candidates.len());
    let mut r0_aligns = Vec::with_capacity(candidates.len());

    let fusion_cfg = model.spec.fusion.as_ref();
    for ce in &c_exts {
        let dsha = text_digest(&ce.normalized);
        let r0_a = *r0_by_desc.get(&dsha).unwrap_or(&0.0);
        let c_enc = encode_extracted_v91(model, ce, false);
        let (phi, extra, hadamard) = compute_pair_v91(
            model,
            &q_ext,
            &q_enc,
            q_active_asym.as_deref(),
            ce,
            &c_enc,
            &cand_df,
            doc_count,
            r0_a,
        );
        let mut logit = score_logit_v91(model, &phi, &extra, hadamard);
        if let Some(fus) = fusion_cfg {
            logit += fus.lex_rank_weight * r0_a
                + fus.concept_rank_weight * phi[11]
                + if !r0_top_desc_sha.is_empty() && r0_top_desc_sha == dsha {
                    fus.agreement_bonus
                } else {
                    0.0
                };
        }
        raw_logits.push(logit);
        phis.push(phi);
        extras.push(extra);
        r0_aligns.push(r0_a);
    }

    let max_logit = raw_logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let exp_sum: f64 = raw_logits
        .iter()
        .map(|l| (*l - max_logit).exp())
        .sum::<f64>()
        .max(1e-12);

    let mut indexed: Vec<(usize, SemanticScoredCandidate)> = c_exts
        .iter()
        .enumerate()
        .map(|(idx, ce)| {
            let logit = raw_logits[idx];
            let soft_p = (logit - max_logit).exp() / exp_sum;
            let compat_p =
                sigmoid(model.spec.calibration.platt_a * logit + model.spec.calibration.platt_b);
            let score_prob = if candidates.len() > 1 {
                (0.55 * compat_p + 0.45 * soft_p).clamp(0.0, 1.0)
            } else {
                compat_p
            };
            let phi = phis[idx];
            let role_penalty = phi[12] + phi[16] + phi[18] + phi[19] + phi[20];
            (
                idx,
                SemanticScoredCandidate {
                    label: candidates[idx].0.clone(),
                    description_sha256: text_digest(&ce.normalized),
                    raw_logit: logit,
                    compatibility_prob: score_prob,
                    dense_cosine: phi[1],
                    maxsim_coverage: phi[2],
                    lexical_support: phi[5],
                    role_penalty,
                    features: phi,
                },
            )
        })
        .collect();

    indexed.sort_by(|(_, a), (_, b)| {
        b.raw_logit
            .total_cmp(&a.raw_logit)
            .then_with(|| a.description_sha256.cmp(&b.description_sha256))
            .then_with(|| a.label.cmp(&b.label))
    });

    let orig_indices: Vec<usize> = indexed.iter().map(|(idx, _)| *idx).collect();
    let mut ranked: Vec<SemanticScoredCandidate> = indexed.into_iter().map(|(_, s)| s).collect();
    let best_orig_idx = orig_indices[0];
    let best_extra = extras[best_orig_idx];
    let r0_align_of_best = r0_aligns[best_orig_idx];
    let raw_best_label = ranked[0].label.clone();
    let r0_agrees = !r0_top_desc_sha.is_empty() && r0_top_desc_sha == ranked[0].description_sha256;

    let psi_sem = compute_missing_candidate_features_for(
        &ranked,
        0,
        &best_extra,
        r0_align_of_best,
        &r0_top_desc_sha,
        r0_margin,
    );
    let p_valid_sem = eval_p_valid(model, &ranked[0], &psi_sem);
    let raw_sem_margin = ranked
        .get(1)
        .map(|c| (sigmoid(ranked[0].raw_logit - c.raw_logit) - 0.5).max(0.0))
        .unwrap_or(p_valid_sem);

    // If R0 disagrees, prepare override target features and rechecked structural guard state.
    let ov_rank_idx = if !r0_agrees {
        r0_top_label
            .as_ref()
            .and_then(|lbl| ranked.iter().position(|r| r.label == *lbl))
    } else {
        None
    };
    let (ov_psi, ov_extra, ov_align, ov_p_valid, ov_margin, ov_cmd_neg, ov_compat_prob) =
        if let Some(oi) = ov_rank_idx {
            let orig_o = orig_indices[oi];
            let o_ext = extras[orig_o];
            let o_al = r0_aligns[orig_o];
            let o_psi = compute_missing_candidate_features_for(
                &ranked,
                oi,
                &o_ext,
                o_al,
                &r0_top_desc_sha,
                r0_margin,
            );
            let o_pv = eval_p_valid(model, &ranked[oi], &o_psi);
            let best_comp = ranked
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != oi)
                .map(|(_, c)| c.raw_logit)
                .fold(f64::NEG_INFINITY, f64::max);
            let o_m = if best_comp.is_finite() {
                (sigmoid(ranked[oi].raw_logit - best_comp) - 0.5).max(0.0)
            } else {
                o_pv
            };
            let o_cneg = q_ext.is_cmd_negated && ranked[oi].features[12] > 0.5;
            (
                o_psi,
                o_ext,
                o_al,
                o_pv,
                o_m,
                o_cneg,
                ranked[oi].compatibility_prob,
            )
        } else {
            (
                [0.0; NUM_MISSING_CANDIDATE_FEATURES],
                [0.0; NUM_EXTRA_PAIRWISE_FEATURES],
                0.0,
                0.0,
                0.0,
                false,
                0.0,
            )
        };

    let repr_structural_reason = if q_ext.is_quoted_or_hypothetical {
        Some("quoted_or_hypothetical_abstain")
    } else if repr_struct.has_internal_contradiction {
        Some("internal_contradiction_abstain")
    } else {
        None
    };

    let snap = PolicyCandidateSnapshot {
        repr_structural_reason,
        has_duplicates,
        sem_cmd_neg_conflict: q_ext.is_cmd_negated && ranked[0].features[12] > 0.5,
        p_valid_sem,
        sem_raw_support: psi_sem[5],
        sem_margin: raw_sem_margin,
        sem_conflict: psi_sem[12],
        sem_neg_risk: psi_sem[13],
        sem_unexplained: best_extra[3],
        sem_compat_prob: ranked[0].compatibility_prob,
        r0_abstained: r0_out.abstained,
        r0_has_top: r0_top_label.is_some(),
        r0_agrees,
        r0_best_align,
        r0_align_of_sem: r0_align_of_best,
        r0_margin,
        has_override_target: ov_rank_idx.is_some(),
        ov_cmd_neg_conflict: ov_cmd_neg,
        ov_p_valid,
        ov_raw_support: ov_psi[5],
        ov_margin,
        ov_conflict: ov_psi[12],
        ov_neg_risk: ov_psi[13],
        ov_unexplained: ov_extra[3],
        ov_compat_prob,
    };

    let cal = &model.spec.calibration;
    let params = AcceptancePolicyParams {
        accept_prob: model
            .spec
            .missing_head
            .as_ref()
            .map(|m| m.accept_prob)
            .unwrap_or(cal.accept_prob),
        min_sem_margin: model
            .spec
            .missing_head
            .as_ref()
            .map(|m| m.min_sem_margin)
            .unwrap_or(cal.min_margin),
        min_raw_support: cal.min_raw_support,
        strong_r0_rescue_align: fusion_cfg.map(|f| f.strong_r0_rescue_align).unwrap_or(1.1),
        strong_r0_rescue_margin: fusion_cfg
            .map(|f| f.strong_r0_rescue_margin)
            .unwrap_or(0.05),
        strong_r0_max_conflict: fusion_cfg.map(|f| f.strong_r0_max_conflict).unwrap_or(0.20),
        allow_fusion: fusion_cfg.is_some(),
        has_missing_head: model.spec.missing_head.is_some(),
    };
    let decision = evaluate_v91_policy(&params, &snap);

    let (raw_ranking, selected_psi, selected_extra, selected_r0_align) = if decision.use_override {
        if let Some(oi) = ov_rank_idx {
            let orig_r = ranked.clone();
            let chosen_cand = ranked.remove(oi);
            ranked.insert(0, chosen_cand);
            (orig_r, ov_psi, ov_extra, ov_align)
        } else {
            (Vec::new(), psi_sem, best_extra, r0_align_of_best)
        }
    } else {
        (Vec::new(), psi_sem, best_extra, r0_align_of_best)
    };

    let choice = if decision.accepted {
        Some(ranked[0].label.clone())
    } else {
        None
    };
    let breakdown = DecisionEvidenceBreakdown {
        raw_lexical_alignment: selected_r0_align,
        raw_semantic_compatibility: ranked[0].compatibility_prob,
        applicability_prob: params.has_missing_head.then_some(decision.selected_p_valid),
        selected_correctness_prob: params.has_missing_head.then_some(decision.selected_p_valid),
        calibrated_confidence: decision.calibrated_confidence,
        uncalibrated_evidence_strength: decision.uncalibrated_evidence_strength,
        confidence_source: decision.confidence_source.clone(),
        raw_semantic_top_label: Some(raw_best_label),
        raw_semantic_margin: raw_sem_margin,
        selected_margin: decision.selected_margin,
        selected_differs_from_raw_semantic: decision.use_override,
        structural_guard_rechecked_selected: true,
        structural_detail: decision.structural_detail.map(str::to_string),
        route_mode: None,
    };

    let outcome = SemanticChoiceOutcome {
        choice,
        abstained: !decision.accepted,
        reason: decision.reason,
        confidence: decision.reported_confidence,
        margin: decision.selected_margin,
        missing_candidate: decision.missing_candidate,
        ambiguous: decision.ambiguous,
        ranking: ranked,
        raw_ranking,
        decision_evidence: Some(breakdown),
    };

    V91CalRow {
        outcome,
        best_extra: selected_extra,
        psi: selected_psi,
        r0_align_of_best: selected_r0_align,
        r0_best_align,
        r0_margin,
        r0_top_desc_sha,
        r0_top_label,
        r0_agrees,
        structural_blocked: decision.structural_blocked,
        policy_snapshot: snap,
    }
}

pub(crate) fn decide_v91(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
) -> SemanticChoiceOutcome {
    evaluate_v91_with_details(model, query, candidates).outcome
}

/// Train compact V9.1 contextual multilingual semantic compiler in pure Rust.
pub fn train_semantic_model_v91(
    groups: &[ContrastiveGroup],
    initial_vocab_embeddings: Option<&[(String, Vec<f32>)]>,
    dense_targets: &[DenseTeacherTarget],
    config: &SemanticTrainConfig,
) -> Result<SemanticCompilerModel> {
    if groups.is_empty() {
        bail!("training needs at least one contrastive group");
    }
    let started = std::time::Instant::now();
    let dim = config.dim.clamp(8, MAX_SEMANTIC_DIM);
    let sub_buckets = config.subword_buckets.clamp(64, MAX_SUBWORD_BUCKETS);

    // 1. Collect vocabulary & IDF from training groups + initial E5 multilingual lexicon.
    let mut doc_freq: HashMap<String, usize> = HashMap::new();
    let mut n_docs = 0usize;
    let mut count_doc = |ext: &ExtractedText| {
        n_docs += 1;
        let uniq: BTreeSet<String> = ext
            .raw_units
            .iter()
            .flat_map(|u| [u.token.clone(), u.stem.clone()])
            .collect();
        for w in uniq {
            *doc_freq.entry(w).or_default() += 1;
        }
    };
    let extract_fn = if config.repr_version >= REPR_VERSION_V9_2 {
        extract_text_features_v92
    } else {
        extract_text_features
    };
    for g in groups {
        count_doc(&extract_fn(&g.query));
        for d in &g.candidate_descriptions {
            count_doc(&extract_fn(d));
        }
    }

    let mut vocab_map: BTreeMap<String, f32> = BTreeMap::new();
    if let Some(init) = initial_vocab_embeddings {
        for (tok, _) in init {
            if !tok.is_empty() && vocab_map.len() < config.max_vocab {
                let df = *doc_freq.get(tok).unwrap_or(&2) as f32;
                let idf = ((n_docs.max(2) as f32 / df).ln().max(0.1) + 0.5).min(4.0);
                vocab_map.insert(tok.clone(), idf);
            }
        }
    }
    let mut freq_sorted: Vec<(String, usize)> = doc_freq.into_iter().collect();
    freq_sorted.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (tok, df) in freq_sorted {
        if vocab_map.len() >= config.max_vocab {
            break;
        }
        let idf = ((n_docs.max(2) as f32 / (df as f32)).ln().max(0.1) + 0.5).min(4.0);
        vocab_map.entry(tok).or_insert(idf);
    }

    let vocab: Vec<String> = vocab_map.keys().cloned().collect();
    let vocab_idf: Vec<f32> = vocab_map.values().copied().collect();
    let vocab_lookup: HashMap<String, usize> = vocab
        .iter()
        .enumerate()
        .map(|(i, t)| (t.clone(), i))
        .collect();

    let mut rng = Rng64(config.seed ^ 0xA076_1D64_78BD_642F);
    let mut vocab_f32 = vec![0.0f32; vocab.len() * dim];
    let mut subword_f32 = vec![0.0f32; sub_buckets * dim];
    let init_scale = (1.0 / (dim as f32)).sqrt() * 0.45;
    for v in vocab_f32.iter_mut() {
        *v = rng.next_f32_signed() * init_scale;
    }
    for v in subword_f32.iter_mut() {
        *v = rng.next_f32_signed() * init_scale * 0.5;
    }
    if let Some(init) = initial_vocab_embeddings {
        for (tok, vec) in init {
            if let Some(&vid) = vocab_lookup.get(tok) {
                if vec.len() == dim {
                    vocab_f32[vid * dim..(vid + 1) * dim].copy_from_slice(vec);
                    l2_normalize_slice(&mut vocab_f32[vid * dim..(vid + 1) * dim]);
                    let bs = extract_token_subword_buckets(tok, sub_buckets);
                    for b in bs {
                        let off = b * dim;
                        for d in 0..dim {
                            subword_f32[off + d] += vec[d] * 0.08;
                        }
                    }
                }
            }
        }
        for b in 0..sub_buckets {
            l2_normalize_slice(&mut subword_f32[b * dim..(b + 1) * dim]);
        }
    }
    let anchor_vocab_f32 = initial_vocab_embeddings.map(|_| vocab_f32.clone());

    let mut mean_center = vec![0.0f32; dim];
    if initial_vocab_embeddings.is_none() && !dense_targets.is_empty() {
        let mut cnt = 0usize;
        for dt in dense_targets {
            if dt.target_vec.len() == dim {
                cnt += 1;
                for (dst, &src) in mean_center.iter_mut().zip(dt.target_vec.iter()) {
                    *dst += src;
                }
            }
        }
        if cnt > 0 {
            for v in &mut mean_center {
                *v /= cnt as f32;
            }
        }
    }

    let mut proj_q = vec![0.0f32; dim * dim];
    let mut proj_c = vec![0.0f32; dim * dim];
    let proj_q_bias = vec![0.0f32; dim];
    let proj_c_bias = vec![0.0f32; dim];
    let mut ctx_proj_left = if config.enable_contextual {
        if config.repr_version >= REPR_VERSION_V9_2 {
            vec![0.65f32; dim]
        } else {
            vec![0.55f32; dim]
        }
    } else {
        Vec::new()
    };
    let mut ctx_proj_right = if config.enable_contextual {
        if config.repr_version >= REPR_VERSION_V9_2 {
            vec![0.45f32; dim]
        } else {
            vec![0.55f32; dim]
        }
    } else {
        Vec::new()
    };
    let mut ctx_gate_weights =
        if config.enable_contextual && config.repr_version >= REPR_VERSION_V9_2 {
            vec![0.06f32; dim]
        } else {
            Vec::new()
        };
    let ctx_neg_proj = if config.enable_contextual {
        if config.repr_version >= REPR_VERSION_V9_2 {
            vec![-0.45f32; dim]
        } else {
            vec![-0.35f32; dim]
        }
    } else {
        Vec::new()
    };
    for d in 0..dim {
        proj_q[d * dim + d] = 1.0;
        proj_c[d * dim + d] = 1.0;
    }

    let mut hadamard_weights = vec![0.0f32; dim];
    let mut head_weights = vec![0.0f32; NUM_PAIRWISE_FEATURES];
    head_weights[0] = 1.4; // dense_cos
    head_weights[1] = 2.4; // asym_cos
    head_weights[2] = 1.9; // cand_maxsim
    head_weights[3] = 0.9; // query_maxsim
    head_weights[4] = 1.1; // maxsim_f1
    head_weights[6] = 1.1; // sp_rec
    head_weights[7] = 0.7; // sp_prec
    head_weights[8] = 0.9; // sp_f1
    head_weights[9] = 0.5; // char4
    head_weights[10] = 0.5; // bigram_j
    head_weights[11] = 0.9; // concept_j
    head_weights[12] = -3.8; // cmd_neg_conflict
    head_weights[13] = -1.8; // clause_neg_mismatch
    head_weights[14] = 1.2; // outcome_neg_match
    head_weights[15] = 0.8; // action_match
    head_weights[16] = -1.9; // action_conflict
    head_weights[17] = 0.8; // target_match
    head_weights[18] = -2.2; // target_conflict
    head_weights[19] = -2.0; // scope_conflict
    head_weights[20] = -2.6; // quoted
    head_weights[21] = 0.6; // active_cos

    let mut extra_head_weights = vec![0.0f32; NUM_EXTRA_PAIRWISE_FEATURES];
    if config.enable_contextual {
        extra_head_weights[0] = 0.9; // phrase_c_maxsim
        extra_head_weights[1] = 0.6; // phrase_q_maxsim
        extra_head_weights[2] = 0.9; // phrase_asym_cos
    }
    extra_head_weights[3] = -1.2; // q_unexplained_idf penalty
    extra_head_weights[4] = 0.8; // q_bottom_q25_sim reward
    extra_head_weights[5] = -0.6; // c_unexplained_idf penalty
                                  // Leave r0_align ranking fusion to AdaptiveFusionSpec (lex_rank_weight) rather than overfit SGD.
    extra_head_weights[8] = 0.5; // concept_ratio
    extra_head_weights[9] = 0.7; // neg_scope_compat
    let mut head_bias = -1.0f32;

    #[derive(Clone)]
    struct ResolvedUnit {
        weight: f32,
        negated: bool,
        v_hit: Option<(usize, f32)>,
        pieces: Vec<(usize, f32)>,
        sids: Vec<usize>,
        tok_str: String,
        stem_str: String,
    }
    let resolve_units = |ext: &ExtractedText, is_query: bool| -> Vec<ResolvedUnit> {
        let units: &[SemanticUnit] = if is_query && !ext.masked_units.is_empty() {
            &ext.masked_units
        } else {
            &ext.raw_units
        };
        units
            .iter()
            .map(|u| {
                let v_hit = vocab_lookup
                    .get(&u.token)
                    .copied()
                    .map(|id| (id, 0.85f32))
                    .or_else(|| vocab_lookup.get(&u.stem).copied().map(|id| (id, 0.70f32)));
                let pieces = if v_hit.is_none() {
                    greedy_subword_piece_ids(&u.token, &vocab_lookup)
                } else {
                    Vec::new()
                };
                ResolvedUnit {
                    weight: u.weight,
                    negated: u.negated,
                    v_hit,
                    pieces,
                    sids: extract_token_subword_buckets(&u.token, sub_buckets),
                    tok_str: u.token.clone(),
                    stem_str: u.stem.clone(),
                }
            })
            .collect()
    };

    struct CandPrecomp {
        units: Vec<ResolvedUnit>,
        bi_ids: Vec<(usize, f32, bool)>,
        sparse: (f64, f64, f64, f64, f64, f64),
        c_is_outcome_neg: bool,
        cmd_neg_conflict: f64,
        clause_neg_mismatch: f64,
        outcome_neg_match: f64,
        action_match: f64,
        action_conflict: f64,
        target_match: f64,
        target_conflict: f64,
        scope_conflict: f64,
        quoted_flag: f64,
        len_ratio: f64,
        concept_ratio: f64,
        neg_scope_compat: f64,
        q_in_c: Vec<bool>,
        c_in_q: Vec<bool>,
    }
    struct PreparedGroupV91 {
        q_is_outcome_neg: bool,
        q_units: Vec<ResolvedUnit>,
        q_bi_ids: Vec<(usize, f32, bool)>,
        q_act_units: Option<Vec<ResolvedUnit>>,
        cands: Vec<CandPrecomp>,
        pos_idx: Option<usize>,
        teacher_probs: Option<Vec<f32>>,
    }

    let resolve_bi = |units: &[ResolvedUnit]| -> Vec<(usize, f32, bool)> {
        units
            .windows(2)
            .filter_map(|p| {
                let k = format!("bi:{}_{}", p[0].stem_str, p[1].stem_str);
                vocab_lookup.get(&k).copied().map(|id| {
                    let bw = (vocab_idf[id] * 0.70 * p[0].weight.min(p[1].weight)).max(0.25);
                    (id, bw, p[0].negated || p[1].negated)
                })
            })
            .collect()
    };

    let prepared: Vec<PreparedGroupV91> = groups
        .iter()
        .filter(|g| !g.candidate_descriptions.is_empty())
        .map(|g| {
            let q_ext = extract_fn(&g.query);
            let q_units = resolve_units(&q_ext, true);
            let q_bi_ids = resolve_bi(&q_units);
            let q_act_units =
                if !q_ext.active_clause.is_empty() && q_ext.active_clause != q_ext.normalized {
                    Some(resolve_units(&extract_fn(&q_ext.active_clause), true))
                } else {
                    None
                };
            let q_tok_set: BTreeSet<&str> = q_units.iter().map(|u| u.tok_str.as_str()).collect();
            let q_stem_set: BTreeSet<&str> = q_units
                .iter()
                .filter(|u| !u.stem_str.is_empty())
                .map(|u| u.stem_str.as_str())
                .collect();

            let c_exts: Vec<ExtractedText> = g
                .candidate_descriptions
                .iter()
                .map(|d| extract_fn(d))
                .collect();
            let mut cand_df: HashMap<&str, f32> = HashMap::new();
            for ce in &c_exts {
                let uniq: BTreeSet<&str> = ce.raw_units.iter().map(|u| u.token.as_str()).collect();
                for t in uniq {
                    *cand_df.entry(t).or_default() += 1.0;
                }
            }
            let doc_count = c_exts.len().max(1) as f32;
            let sparse_list: Vec<(f64, f64, f64, f64, f64, f64)> = c_exts
                .iter()
                .map(|ce| encode_sparse_role_features(&q_ext, ce, &cand_df, doc_count))
                .collect();
            drop(cand_df);

            let q_concept_cnt = q_ext.concepts.len() as f64;
            let cands = c_exts
                .into_iter()
                .enumerate()
                .map(|(ci, ce)| {
                    let units = resolve_units(&ce, false);
                    let bi_ids = resolve_bi(&units);
                    let c_tok_set: BTreeSet<&str> =
                        units.iter().map(|u| u.tok_str.as_str()).collect();
                    let c_stem_set: BTreeSet<&str> = units
                        .iter()
                        .filter(|u| !u.stem_str.is_empty())
                        .map(|u| u.stem_str.as_str())
                        .collect();
                    let q_in_c: Vec<bool> = q_units
                        .iter()
                        .map(|u| {
                            c_tok_set.contains(u.tok_str.as_str())
                                || (!u.stem_str.is_empty()
                                    && c_stem_set.contains(u.stem_str.as_str()))
                        })
                        .collect();
                    let c_in_q: Vec<bool> = units
                        .iter()
                        .map(|u| {
                            q_tok_set.contains(u.tok_str.as_str())
                                || (!u.stem_str.is_empty()
                                    && q_stem_set.contains(u.stem_str.as_str()))
                        })
                        .collect();

                    let c_is_keep = ce
                        .raw_units
                        .iter()
                        .any(|u| KEEP_MARKERS.contains(&u.token.as_str()));
                    let c_is_neg_state = ce
                        .raw_units
                        .iter()
                        .any(|u| MISSING_NEGATIVE_MARKERS.contains(&u.token.as_str()));
                    let cmd_neg_conflict =
                        if q_ext.is_cmd_negated && !c_is_keep && !ce.has_clause_negation {
                            1.0
                        } else {
                            0.0
                        };
                    let clause_neg_mismatch = if !q_ext.is_outcome_neg
                        && (q_ext.has_clause_negation != ce.has_clause_negation)
                        && !c_is_keep
                    {
                        1.0
                    } else {
                        0.0
                    };
                    let outcome_neg_match = if q_ext.is_outcome_neg && c_is_neg_state {
                        1.0
                    } else {
                        0.0
                    };
                    let (action_match, action_conflict) = match (q_ext.action, ce.action) {
                        (Some(qa), Some(ca)) => {
                            if qa == ca {
                                (1.0, 0.0)
                            } else {
                                (0.0, 1.0)
                            }
                        }
                        _ => (0.0, 0.0),
                    };
                    let (target_match, target_conflict) = match (q_ext.target, ce.target) {
                        (Some(qt), Some(ct)) => {
                            if qt == ct {
                                (1.0, 0.0)
                            } else {
                                (0.0, 1.0)
                            }
                        }
                        _ => (0.0, 0.0),
                    };
                    let scope_conflict = match (q_ext.scope, ce.scope) {
                        (Some(qs), Some(cs)) if qs != cs => 1.0,
                        _ => 0.0,
                    };
                    let quoted_flag = if q_ext.is_quoted_or_hypothetical {
                        1.0
                    } else {
                        0.0
                    };
                    let len_ratio = ((q_ext.raw_units.len() as f64 + 1.0)
                        / (ce.raw_units.len() as f64 + 1.0))
                        .ln()
                        .clamp(-2.5, 2.5);
                    let c_hits = q_ext.concepts.intersection(&ce.concepts).count() as f64;
                    let concept_ratio = if q_concept_cnt <= 0.0 {
                        0.0
                    } else {
                        (c_hits / q_concept_cnt).clamp(0.0, 1.0)
                    };
                    let neg_scope_compat = if (q_ext.is_outcome_neg && c_is_neg_state)
                        || (q_ext.is_cmd_negated && c_is_keep)
                    {
                        1.0
                    } else if q_ext.is_cmd_negated && !c_is_keep {
                        -1.0
                    } else {
                        0.0
                    };

                    CandPrecomp {
                        units,
                        bi_ids,
                        sparse: sparse_list[ci],
                        c_is_outcome_neg: ce.is_outcome_neg,
                        cmd_neg_conflict,
                        clause_neg_mismatch,
                        outcome_neg_match,
                        action_match,
                        action_conflict,
                        target_match,
                        target_conflict,
                        scope_conflict,
                        quoted_flag,
                        len_ratio,
                        concept_ratio,
                        neg_scope_compat,
                        q_in_c,
                        c_in_q,
                    }
                })
                .collect();

            PreparedGroupV91 {
                q_is_outcome_neg: q_ext.is_outcome_neg,
                q_units,
                q_bi_ids,
                q_act_units,
                cands,
                pos_idx: g.positive_index,
                teacher_probs: g.teacher_probs.clone(),
            }
        })
        .collect();

    type PreparedTargetItem = (Vec<usize>, Vec<(usize, f32)>, Vec<f32>);
    let prepared_targets: Vec<PreparedTargetItem> = dense_targets
        .iter()
        .filter(|dt| dt.target_vec.len() == dim)
        .map(|dt| {
            let ext = extract_fn(&dt.text);
            let mut tids = Vec::new();
            let mut sids = Vec::new();
            for u in &ext.raw_units {
                if let Some(&id) = vocab_lookup.get(&u.token) {
                    tids.push(id);
                } else if let Some(&id) = vocab_lookup.get(&u.stem) {
                    tids.push(id);
                }
                for b in extract_token_subword_buckets(&u.token, sub_buckets) {
                    sids.push((b, u.weight));
                }
            }
            let mut tvec = dt.target_vec.clone();
            for d in 0..dim {
                tvec[d] -= mean_center[d];
            }
            l2_normalize_slice(&mut tvec);
            (tids, sids, tvec)
        })
        .collect();

    struct EncodeBuf {
        pool: Vec<f32>,
        asym: Vec<f32>,
        phrase_pool: Vec<f32>,
        n_units: usize,
        n_toks: usize,
        tok_vecs: Vec<f32>,
        tok_weights: Vec<f32>,
        tok_negated: Vec<bool>,
        tok_vids: Vec<Option<usize>>,
        tok_unit_idx: Vec<usize>,
        n_phrases: usize,
        phrase_vecs: Vec<f32>,
        phrase_weights: Vec<f32>,
        sub_v: Vec<f32>,
        piece_v: Vec<f32>,
        neg_v: Vec<f32>,
        left_p: Vec<f32>,
        right_p: Vec<f32>,
    }
    impl EncodeBuf {
        fn new(dim: usize) -> Self {
            Self {
                pool: vec![0.0; dim],
                asym: vec![0.0; dim],
                phrase_pool: vec![0.0; dim],
                n_units: 0,
                n_toks: 0,
                tok_vecs: Vec::with_capacity(24 * dim),
                tok_weights: Vec::with_capacity(24),
                tok_negated: Vec::with_capacity(24),
                tok_vids: Vec::with_capacity(24),
                tok_unit_idx: Vec::with_capacity(24),
                n_phrases: 0,
                phrase_vecs: Vec::with_capacity(16 * dim),
                phrase_weights: Vec::with_capacity(16),
                sub_v: vec![0.0; dim],
                piece_v: vec![0.0; dim],
                neg_v: vec![0.0; dim],
                left_p: Vec::with_capacity(16 * dim),
                right_p: Vec::with_capacity(16 * dim),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    let encode_into = |units: &[ResolvedUnit],
                       bi_ids: &[(usize, f32, bool)],
                       vocab_f: &[f32],
                       sub_f: &[f32],
                       pq: &[f32],
                       pc: &[f32],
                       cl: &[f32],
                       cr: &[f32],
                       cgate: &[f32],
                       cneg_mat: &[f32],
                       is_query: bool,
                       is_outcome_neg: bool,
                       use_contextual: bool,
                       buf: &mut EncodeBuf| {
        let nu = units.len();
        let nt = nu + bi_ids.len();
        buf.n_units = nu;
        buf.n_toks = nt;
        buf.pool.fill(0.0);
        buf.tok_vecs.resize(nt * dim, 0.0);
        buf.tok_weights.clear();
        buf.tok_negated.clear();
        buf.tok_vids.clear();
        buf.tok_unit_idx.clear();
        let has_neg_diag = cneg_mat.len() == dim;
        let has_neg_mat = cneg_mat.len() == dim * dim;

        for (ui, u) in units.iter().enumerate() {
            let tv = &mut buf.tok_vecs[ui * dim..(ui + 1) * dim];
            buf.sub_v.fill(0.0);
            for &b in &u.sids {
                let off = b * dim;
                for d in 0..dim {
                    buf.sub_v[d] += sub_f[off + d];
                }
            }
            l2_normalize_slice(&mut buf.sub_v);
            let w = if let Some((vid, alpha)) = u.v_hit {
                let off = vid * dim;
                tv.copy_from_slice(&vocab_f[off..off + dim]);
                l2_normalize_slice(tv);
                let one_m = 1.0 - alpha;
                for (tv_d, &sub_d) in tv.iter_mut().zip(buf.sub_v.iter()) {
                    *tv_d = alpha * *tv_d + one_m * sub_d;
                }
                l2_normalize_slice(tv);
                vocab_idf[vid] * u.weight
            } else if !u.pieces.is_empty() {
                buf.piece_v.fill(0.0);
                for &(pid, pw) in &u.pieces {
                    let off = pid * dim;
                    for (pv_d, &vf_d) in buf.piece_v.iter_mut().zip(vocab_f[off..off + dim].iter())
                    {
                        *pv_d += vf_d * pw;
                    }
                }
                l2_normalize_slice(&mut buf.piece_v);
                for (tv_d, (&pv_d, &sub_d)) in
                    tv.iter_mut().zip(buf.piece_v.iter().zip(buf.sub_v.iter()))
                {
                    *tv_d = 0.78 * pv_d + 0.22 * sub_d;
                }
                l2_normalize_slice(tv);
                u.weight
            } else {
                tv.copy_from_slice(&buf.sub_v);
                u.weight
            };
            if u.negated && !is_outcome_neg && (has_neg_diag || has_neg_mat) {
                if has_neg_diag {
                    for (tv_d, &neg_d) in tv.iter_mut().zip(cneg_mat.iter().take(dim)) {
                        *tv_d += neg_d * *tv_d;
                    }
                } else {
                    mat_vec_mul(cneg_mat, tv, dim, &mut buf.neg_v);
                    for (tv_d, &nv_d) in tv.iter_mut().zip(buf.neg_v.iter()) {
                        *tv_d += nv_d;
                    }
                }
                l2_normalize_slice(tv);
            }
            let sw = if u.negated && !is_outcome_neg {
                -0.50 * w
            } else {
                w
            };
            for (p_d, &tv_d) in buf.pool.iter_mut().zip(tv.iter()) {
                *p_d += tv_d * sw;
            }
            buf.tok_weights.push(w);
            buf.tok_negated.push(u.negated);
            buf.tok_vids.push(u.v_hit.map(|(id, _)| id));
            buf.tok_unit_idx.push(ui);
        }
        for (bi_idx, &(bid, bw, bneg)) in bi_ids.iter().enumerate() {
            let slot = nu + bi_idx;
            let bv = &mut buf.tok_vecs[slot * dim..(slot + 1) * dim];
            let off = bid * dim;
            bv.copy_from_slice(&vocab_f[off..off + dim]);
            l2_normalize_slice(bv);
            for (p_d, &bv_d) in buf.pool.iter_mut().zip(bv.iter()) {
                *p_d += bv_d * bw;
            }
            buf.tok_weights.push(bw);
            buf.tok_negated.push(bneg);
            buf.tok_vids.push(Some(bid));
            buf.tok_unit_idx.push(usize::MAX);
        }
        l2_normalize_slice(&mut buf.pool);
        for (p_d, &mc_d) in buf.pool.iter_mut().zip(mean_center.iter()) {
            *p_d -= mc_d;
        }
        l2_normalize_slice(&mut buf.pool);
        let (mat, bias_sl) = if is_query {
            (pq, &proj_q_bias[..])
        } else {
            (pc, &proj_c_bias[..])
        };
        if mat.len() == dim * dim && bias_sl.len() == dim {
            for (row, (asym_r, &b_r)) in buf
                .asym
                .iter_mut()
                .zip(bias_sl.iter())
                .enumerate()
                .take(dim)
            {
                let off = row * dim;
                *asym_r = b_r + dot_slice(&mat[off..off + dim], &buf.pool);
            }
            l2_normalize_slice(&mut buf.asym);
        } else {
            buf.asym.copy_from_slice(&buf.pool);
        }

        buf.n_phrases = 0;
        buf.phrase_weights.clear();
        if use_contextual && nu >= 2 && cl.len() == dim && cr.len() == dim {
            let np = nu - 1;
            buf.n_phrases = np;
            buf.phrase_vecs.resize(np * dim, 0.0);
            buf.phrase_pool.fill(0.0);
            let use_asym_cross = cgate.len() == dim;
            for i in 0..np {
                let v0 = &buf.tok_vecs[i * dim..(i + 1) * dim];
                let v1 = &buf.tok_vecs[(i + 1) * dim..(i + 2) * dim];
                let pv = &mut buf.phrase_vecs[i * dim..(i + 1) * dim];
                for d in 0..dim {
                    let v = if use_asym_cross {
                        let d1 = (d + 1) % dim;
                        let asym = v0[d] * v1[d1] - v1[d] * v0[d1];
                        cl[d] * v0[d] + cr[d] * v1[d] + cgate[d] * asym
                    } else {
                        cl[d] * v0[d] + cr[d] * v1[d]
                    };
                    pv[d] = if v >= 0.0 { v } else { 0.08 * v };
                }
                l2_normalize_slice(pv);
                let wp = 0.5 * (buf.tok_weights[i] + buf.tok_weights[i + 1]);
                for (pp_d, &pv_d) in buf.phrase_pool.iter_mut().zip(pv.iter()) {
                    *pp_d += pv_d * wp;
                }
                buf.phrase_weights.push(wp);
            }
            l2_normalize_slice(&mut buf.phrase_pool);
        } else if use_contextual && nu >= 2 && cl.len() == dim * dim && cr.len() == dim * dim {
            buf.left_p.resize(nu * dim, 0.0);
            buf.right_p.resize(nu * dim, 0.0);
            for ui in 0..nu {
                let tv = &buf.tok_vecs[ui * dim..(ui + 1) * dim];
                mat_vec_mul(cl, tv, dim, &mut buf.left_p[ui * dim..(ui + 1) * dim]);
                mat_vec_mul(cr, tv, dim, &mut buf.right_p[ui * dim..(ui + 1) * dim]);
            }
            let np = nu - 1;
            buf.n_phrases = np;
            buf.phrase_vecs.resize(np * dim, 0.0);
            buf.phrase_pool.fill(0.0);
            for i in 0..np {
                let lp = &buf.left_p[i * dim..(i + 1) * dim];
                let rp = &buf.right_p[(i + 1) * dim..(i + 2) * dim];
                let pv = &mut buf.phrase_vecs[i * dim..(i + 1) * dim];
                for (pv_d, (&lp_d, &rp_d)) in pv.iter_mut().zip(lp.iter().zip(rp.iter())) {
                    let v = lp_d + rp_d;
                    *pv_d = if v >= 0.0 { v } else { 0.08 * v };
                }
                l2_normalize_slice(pv);
                let wp = 0.5 * (buf.tok_weights[i] + buf.tok_weights[i + 1]);
                for (pp_d, &pv_d) in buf.phrase_pool.iter_mut().zip(pv.iter()) {
                    *pp_d += pv_d * wp;
                }
                buf.phrase_weights.push(wp);
            }
            l2_normalize_slice(&mut buf.phrase_pool);
        }
    };

    let phrase_maxsim_flat = |a: &EncodeBuf, b: &EncodeBuf| -> f64 {
        if a.n_phrases == 0 || b.n_phrases == 0 {
            return 0.0;
        }
        let (mut sum, mut wsum) = (0.0f64, 0.0f64);
        for i in 0..a.n_phrases {
            let av = &a.phrase_vecs[i * dim..(i + 1) * dim];
            let mut best = -1.0f32;
            for j in 0..b.n_phrases {
                let d = dot_slice(av, &b.phrase_vecs[j * dim..(j + 1) * dim]);
                if d > best {
                    best = d;
                }
            }
            let w = a.phrase_weights[i] as f64;
            sum += w * (best.max(-1.0) as f64);
            wsum += w;
        }
        sum / wsum.max(1e-6)
    };

    let fast_unexpl = |src: &EncodeBuf,
                       dst: &EncodeBuf,
                       exact_hits: &[bool],
                       scores_buf: &mut Vec<f64>|
     -> (f64, f64) {
        if src.n_units == 0 {
            return (1.0, 0.0);
        }
        let (mut uw, mut tw) = (0.0f64, 0.0f64);
        scores_buf.clear();
        for (ui, &exact) in exact_hits.iter().enumerate().take(src.n_units) {
            let sem = if exact || dst.n_toks == 0 {
                if exact {
                    1.0
                } else {
                    0.0
                }
            } else {
                let uv = &src.tok_vecs[ui * dim..(ui + 1) * dim];
                let mut best = -1.0f32;
                for tj in 0..dst.n_toks {
                    let d = dot_slice(uv, &dst.tok_vecs[tj * dim..(tj + 1) * dim]);
                    if d > best {
                        best = d;
                    }
                }
                (best as f64).clamp(0.0, 1.0)
            };
            let w = src.tok_weights[ui].max(0.1) as f64;
            tw += w;
            if sem < 0.36 {
                uw += w;
            }
            scores_buf.push(sem);
        }
        if scores_buf.is_empty() {
            return (0.0, 1.0);
        }
        scores_buf.sort_by(|a, b| a.total_cmp(b));
        let qn = (scores_buf.len() / 4).max(1);
        let q25 = scores_buf[..qn].iter().sum::<f64>() / (qn as f64);
        (uw / tw.max(1e-6), q25)
    };

    let mut indices: Vec<usize> = (0..prepared.len()).collect();
    let mut dt_indices: Vec<usize> = (0..prepared_targets.len()).collect();
    let temp_f = (config.temperature as f64).max(0.05);
    let anchor_reg = 0.65f32;
    let proj_reg = 0.25f32;

    let mut dt_pool = vec![0.0f32; dim];
    let mut q_buf = EncodeBuf::new(dim);
    let mut q_act_buf = EncodeBuf::new(dim);
    let mut c_bufs: Vec<EncodeBuf> = Vec::new();
    let mut phis: Vec<[f64; NUM_PAIRWISE_FEATURES]> = Vec::new();
    let mut extras: Vec<[f64; NUM_EXTRA_PAIRWISE_FEATURES]> = Vec::new();
    let mut logits: Vec<f64> = Vec::new();
    let mut exps: Vec<f64> = Vec::new();
    let mut probs: Vec<f64> = Vec::new();
    let mut dlogits: Vec<f32> = Vec::new();
    let mut scores_scratch: Vec<f64> = Vec::new();
    let mut grad_q = vec![0.0f32; dim];
    let mut acc_q_t = vec![0.0f32; dim];

    for epoch in 0..config.epochs {
        let lr = config.learning_rate / (1.0 + (epoch as f32) * 0.15);

        // Pass 1: Dense teacher distillation pass (balanced gentle pull).
        if config.train_embeddings && config.distill_weight > 0.0 && !dt_indices.is_empty() {
            for i in (1..dt_indices.len()).rev() {
                let j = (rng.next_u64() as usize) % (i + 1);
                dt_indices.swap(i, j);
            }
            let dl_rate = lr * config.distill_weight;
            for &di in &dt_indices {
                let (ref tids, ref sids, ref target_vec) = prepared_targets[di];
                if tids.is_empty() && sids.is_empty() {
                    continue;
                }
                dt_pool.fill(0.0);
                for &vid in tids {
                    let off = vid * dim;
                    let w = vocab_idf[vid];
                    for d in 0..dim {
                        dt_pool[d] += vocab_f32[off + d] * w;
                    }
                }
                for &(b, w) in sids {
                    let off = b * dim;
                    for d in 0..dim {
                        dt_pool[d] += subword_f32[off + d] * w * 0.25;
                    }
                }
                l2_normalize_slice(&mut dt_pool);
                let step = dl_rate / ((tids.len() + sids.len()).max(1) as f32).sqrt();
                for &vid in tids {
                    let off = vid * dim;
                    for d in 0..dim {
                        let g = dt_pool[d] - target_vec[d];
                        let reg = anchor_vocab_f32
                            .as_deref()
                            .map(|a| anchor_reg * (vocab_f32[off + d] - a[off + d]))
                            .unwrap_or(config.weight_decay * vocab_f32[off + d]);
                        vocab_f32[off + d] -= step * 0.45 * (g + reg);
                    }
                }
                for &(b, _) in sids {
                    let off = b * dim;
                    for d in 0..dim {
                        let g = dt_pool[d] - target_vec[d];
                        subword_f32[off + d] -=
                            step * 0.30 * (g + config.weight_decay * subword_f32[off + d]);
                    }
                }
            }
        }

        // Pass 2: Listwise InfoNCE + Multi-Teacher KL + LogSumExp Missing-Candidate SGD.
        for i in (1..indices.len()).rev() {
            let j = (rng.next_u64() as usize) % (i + 1);
            indices.swap(i, j);
        }

        for &gi in &indices {
            let g = &prepared[gi];
            let n_c = g.cands.len();
            while c_bufs.len() < n_c {
                c_bufs.push(EncodeBuf::new(dim));
            }
            encode_into(
                &g.q_units,
                &g.q_bi_ids,
                &vocab_f32,
                &subword_f32,
                &proj_q,
                &proj_c,
                &ctx_proj_left,
                &ctx_proj_right,
                &ctx_gate_weights,
                &ctx_neg_proj,
                true,
                g.q_is_outcome_neg,
                config.enable_contextual,
                &mut q_buf,
            );
            let has_q_act = if let Some(qa) = g.q_act_units.as_ref() {
                encode_into(
                    qa,
                    &[],
                    &vocab_f32,
                    &subword_f32,
                    &proj_q,
                    &proj_c,
                    &ctx_proj_left,
                    &ctx_proj_right,
                    &ctx_gate_weights,
                    &ctx_neg_proj,
                    true,
                    g.q_is_outcome_neg,
                    false,
                    &mut q_act_buf,
                );
                true
            } else {
                false
            };

            phis.clear();
            extras.clear();
            logits.clear();

            for (ci, cp) in g.cands.iter().enumerate() {
                let c_buf = &mut c_bufs[ci];
                encode_into(
                    &cp.units,
                    &cp.bi_ids,
                    &vocab_f32,
                    &subword_f32,
                    &proj_q,
                    &proj_c,
                    &ctx_proj_left,
                    &ctx_proj_right,
                    &ctx_gate_weights,
                    &ctx_neg_proj,
                    false,
                    cp.c_is_outcome_neg,
                    config.enable_contextual,
                    c_buf,
                );
                let dense_cos = dot_slice(&q_buf.pool, &c_buf.pool) as f64;
                let asym_cos = dot_slice(&q_buf.asym, &c_buf.asym) as f64;
                let active_cos = if has_q_act {
                    dot_slice(&q_act_buf.asym, &c_buf.asym) as f64
                } else {
                    asym_cos
                };
                let had: f64 = hadamard_weights
                    .iter()
                    .zip(q_buf.asym.iter())
                    .zip(c_buf.asym.iter())
                    .take(dim)
                    .map(|((&h, &q), &c)| (h * q * c) as f64)
                    .sum();

                let (mut c_ms, mut q_ms) = (0.0f64, 0.0f64);
                if q_buf.n_toks > 0 && c_buf.n_toks > 0 {
                    let (mut cs, mut cw) = (0.0f64, 0.0f64);
                    for ct_i in 0..c_buf.n_toks {
                        let cv = &c_buf.tok_vecs[ct_i * dim..(ct_i + 1) * dim];
                        let cneg = c_buf.tok_negated[ct_i];
                        let mut best = -1.0f32;
                        for qt_i in 0..q_buf.n_toks {
                            let d = dot_slice(&q_buf.tok_vecs[qt_i * dim..(qt_i + 1) * dim], cv);
                            let eff = if q_buf.tok_negated[qt_i] != cneg {
                                -0.55 * d
                            } else {
                                d
                            };
                            if eff > best {
                                best = eff;
                            }
                        }
                        let w = c_buf.tok_weights[ct_i] as f64;
                        cs += w * (best as f64);
                        cw += w;
                    }
                    c_ms = cs / cw.max(1e-6);

                    let (mut qs, mut qw) = (0.0f64, 0.0f64);
                    for qt_i in 0..q_buf.n_toks {
                        let qv = &q_buf.tok_vecs[qt_i * dim..(qt_i + 1) * dim];
                        let qneg = q_buf.tok_negated[qt_i];
                        let mut best = -1.0f32;
                        for ct_i in 0..c_buf.n_toks {
                            let d = dot_slice(qv, &c_buf.tok_vecs[ct_i * dim..(ct_i + 1) * dim]);
                            let eff = if qneg != c_buf.tok_negated[ct_i] {
                                -0.55 * d
                            } else {
                                d
                            };
                            if eff > best {
                                best = eff;
                            }
                        }
                        let w = q_buf.tok_weights[qt_i] as f64;
                        qs += w * (best as f64);
                        qw += w;
                    }
                    q_ms = qs / qw.max(1e-6);
                }
                let ms_f1 = if c_ms > 0.0 && q_ms > 0.0 {
                    2.0 * c_ms * q_ms / (c_ms + q_ms)
                } else {
                    c_ms.min(q_ms)
                };
                let (sp_rec, sp_prec, sp_f1, char4_dice, bigram_j, concept_j) = cp.sparse;

                let mut phi = [0.0f64; NUM_PAIRWISE_FEATURES];
                phi[0] = dense_cos;
                phi[1] = asym_cos;
                phi[2] = c_ms;
                phi[3] = q_ms;
                phi[4] = ms_f1;
                phi[5] = c_ms.max(sp_rec);
                phi[6] = sp_rec;
                phi[7] = sp_prec;
                phi[8] = sp_f1;
                phi[9] = char4_dice;
                phi[10] = bigram_j;
                phi[11] = concept_j;
                phi[12] = cp.cmd_neg_conflict;
                phi[13] = cp.clause_neg_mismatch;
                phi[14] = cp.outcome_neg_match;
                phi[15] = cp.action_match;
                phi[16] = cp.action_conflict;
                phi[17] = cp.target_match;
                phi[18] = cp.target_conflict;
                phi[19] = cp.scope_conflict;
                phi[20] = cp.quoted_flag;
                phi[21] = active_cos;
                phi[22] = asym_cos.max(c_ms);
                phi[23] = cp.len_ratio;

                let (ph_c, ph_q, ph_cos) = if config.enable_contextual {
                    let c_max = phrase_maxsim_flat(c_buf, &q_buf);
                    let q_max = phrase_maxsim_flat(&q_buf, c_buf);
                    let cos = if q_buf.n_phrases > 0 && c_buf.n_phrases > 0 {
                        dot_slice(&q_buf.phrase_pool, &c_buf.phrase_pool) as f64
                    } else {
                        0.0
                    };
                    (c_max, q_max, cos)
                } else {
                    (0.0, 0.0, 0.0)
                };
                let (q_unexpl, q_q25) = fast_unexpl(&q_buf, c_buf, &cp.q_in_c, &mut scores_scratch);
                let (c_unexpl, _) = fast_unexpl(c_buf, &q_buf, &cp.c_in_q, &mut scores_scratch);

                let mut extra = [0.0f64; NUM_EXTRA_PAIRWISE_FEATURES];
                extra[0] = ph_c;
                extra[1] = ph_q;
                extra[2] = ph_cos;
                extra[3] = q_unexpl;
                extra[4] = q_q25;
                extra[5] = c_unexpl;
                extra[6] = 0.0;
                extra[7] = 0.0;
                extra[8] = cp.concept_ratio;
                extra[9] = cp.neg_scope_compat;
                extra[10] = sp_rec;
                extra[11] = sp_prec;

                let mut z = head_bias as f64 + had;
                for (w, x) in head_weights.iter().zip(phi.iter()) {
                    z += (*w as f64) * *x;
                }
                for (w, x) in extra_head_weights.iter().zip(extra.iter()) {
                    z += (*w as f64) * *x;
                }
                logits.push(z / temp_f);
                phis.push(phi);
                extras.push(extra);
            }

            let mx = logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            exps.clear();
            let mut esum = 0.0f64;
            for &z in &logits {
                let e = (z - mx).exp();
                exps.push(e);
                esum += e;
            }
            esum = esum.max(1e-12);
            probs.clear();
            for &e in &exps {
                probs.push(e / esum);
            }
            dlogits.resize(n_c, 0.0);
            dlogits.fill(0.0);

            if let Some(pos_i) = g.pos_idx {
                if pos_i < n_c {
                    let kl_w = config.teacher_kl_weight.clamp(0.0, 0.85) as f64;
                    for i in 0..n_c {
                        let y = if i == pos_i { 1.0 } else { 0.0 };
                        let bprob = sigmoid(logits[i] * temp_f);
                        let list_grad = probs[i] - y;
                        let bin_weight = if y > 0.5 {
                            0.45
                        } else {
                            0.45 / ((n_c - 1).max(1) as f64)
                        };
                        let bin_grad = (bprob - y) * bin_weight * 0.45;
                        let teacher_grad = match &g.teacher_probs {
                            Some(tp) if tp.len() == n_c => (probs[i] - tp[i] as f64) * kl_w,
                            _ => 0.0,
                        };
                        dlogits[i] =
                            ((1.0 - 0.5 * kl_w) * list_grad + bin_grad + teacher_grad) as f32;
                    }
                }
            } else if n_c == 1 {
                let bprob = sigmoid(logits[0] * temp_f);
                dlogits[0] = (bprob as f32) * config.oos_loss_weight * 0.35;
            } else {
                let lse = mx + esum.ln();
                let gate = sigmoid(lse + 0.5);
                let scale = config.oos_loss_weight * (gate as f32);
                for i in 0..n_c {
                    dlogits[i] = (probs[i] as f32) * scale;
                }
            }

            let mut dbias = 0.0f32;
            let mut hard_neg_i: Option<usize> = None;
            let mut hard_neg_dz = 0.0f32;
            for i in 0..n_c {
                let dz = dlogits[i].clamp(-2.5, 2.5);
                if Some(i) != g.pos_idx && dz.abs() > hard_neg_dz {
                    hard_neg_dz = dz.abs();
                    hard_neg_i = Some(i);
                }
                if dz.abs() < 1e-8 {
                    continue;
                }
                dbias += dz;
                for (f_idx, w) in head_weights.iter_mut().enumerate() {
                    let gw = dz * (phis[i][f_idx] as f32) + config.weight_decay * *w;
                    *w = (*w - lr * gw.clamp(-2.0, 2.0)).clamp(-6.5, 6.5);
                }
                for (f_idx, w) in extra_head_weights.iter_mut().enumerate() {
                    let gw = dz * (extras[i][f_idx] as f32) + config.weight_decay * *w;
                    *w = (*w - lr * gw.clamp(-2.0, 2.0)).clamp(-6.5, 6.5);
                }
            }
            head_bias = (head_bias - lr * dbias.clamp(-2.0, 2.0)).clamp(-5.0, 5.0);

            // Never corrupt token embeddings or projection geometry on missing/OOS groups;
            // those signals calibrate `head_bias`, `head_weights`, and `MissingCandidateSpec`.
            if g.pos_idx.is_none() {
                continue;
            }

            let asym_coeff = head_weights[1].max(0.2) + head_weights[0].max(0.2);
            grad_q.fill(0.0);
            acc_q_t.fill(0.0);
            let mut has_q_grad = false;

            for (i, c_buf) in c_bufs.iter().enumerate().take(n_c) {
                let dz = dlogits[i].clamp(-2.5, 2.5);
                if dz.abs() < 1e-4 {
                    continue;
                }
                has_q_grad = true;
                let coeff = (dz * asym_coeff * 0.45).clamp(-2.0, 2.0);

                for d in 0..dim {
                    let gh = dz * q_buf.asym[d] * c_buf.asym[d] + 0.03 * hadamard_weights[d];
                    hadamard_weights[d] = (hadamard_weights[d] - lr * 0.16 * gh).clamp(-0.8, 0.8);
                    grad_q[d] += coeff * c_buf.asym[d];
                }

                if config.train_projections {
                    for (acc_r, &ca_r) in acc_q_t.iter_mut().zip(c_buf.asym.iter()).take(dim) {
                        *acc_r += coeff * ca_r;
                    }
                    if dz.abs() >= 0.015 {
                        let plr = lr * 0.14;
                        let preg = if anchor_vocab_f32.is_some() {
                            proj_reg
                        } else {
                            0.04
                        }
                        .max(config.weight_decay);
                        for (row, &hw) in hadamard_weights.iter().enumerate().take(dim) {
                            let c_t = coeff * (q_buf.asym[row] + hw * q_buf.asym[row]);
                            let roff = row * dim;
                            for col in 0..dim {
                                let diag = if row == col { 1.0f32 } else { 0.0f32 };
                                proj_c[roff + col] -= plr
                                    * (c_t * c_buf.pool[col] + preg * (proj_c[roff + col] - diag));
                            }
                        }
                    }
                }

                // Contextual phrase composition update (O(dim) diagonal gates or full matrix).
                if config.enable_contextual
                    && (Some(i) == g.pos_idx || Some(i) == hard_neg_i)
                    && dz.abs() >= 0.02
                    && c_buf.n_units >= 2
                    && q_buf.n_phrases > 0
                {
                    let clr = (lr * 0.08 / (c_buf.n_units as f32)).min(0.01);
                    let pcoeff = (dz * extra_head_weights[2].max(0.2) * 0.3).clamp(-2.0, 2.0);
                    if ctx_proj_left.len() == dim && ctx_proj_right.len() == dim {
                        let use_gate = ctx_gate_weights.len() == dim;
                        for ui in 0..(c_buf.n_units - 1) {
                            let v0 = &c_buf.tok_vecs[ui * dim..(ui + 1) * dim];
                            let v1 = &c_buf.tok_vecs[(ui + 1) * dim..(ui + 2) * dim];
                            for d in 0..dim {
                                let td = pcoeff * q_buf.phrase_pool[d];
                                if use_gate {
                                    let d1 = (d + 1) % dim;
                                    let asym = v0[d] * v1[d1] - v1[d] * v0[d1];
                                    ctx_proj_left[d] = (ctx_proj_left[d]
                                        - clr * (td * v0[d] + 0.05 * (ctx_proj_left[d] - 0.65)))
                                        .clamp(-1.5, 1.5);
                                    ctx_proj_right[d] = (ctx_proj_right[d]
                                        - clr * (td * v1[d] + 0.05 * (ctx_proj_right[d] - 0.45)))
                                        .clamp(-1.5, 1.5);
                                    ctx_gate_weights[d] = (ctx_gate_weights[d]
                                        - clr * (td * asym + 0.05 * (ctx_gate_weights[d] - 0.06)))
                                        .clamp(-1.5, 1.5);
                                } else {
                                    ctx_proj_left[d] = (ctx_proj_left[d]
                                        - clr * (td * v0[d] + 0.05 * (ctx_proj_left[d] - 0.55)))
                                        .clamp(-1.5, 1.5);
                                    ctx_proj_right[d] = (ctx_proj_right[d]
                                        - clr * (td * v1[d] + 0.05 * (ctx_proj_right[d] - 0.55)))
                                        .clamp(-1.5, 1.5);
                                }
                            }
                        }
                    } else if ctx_proj_left.len() == dim * dim && ctx_proj_right.len() == dim * dim
                    {
                        for ui in 0..(c_buf.n_units - 1) {
                            let v0 = &c_buf.tok_vecs[ui * dim..(ui + 1) * dim];
                            let v1 = &c_buf.tok_vecs[(ui + 1) * dim..(ui + 2) * dim];
                            for (row, &qp_d) in q_buf.phrase_pool.iter().enumerate().take(dim) {
                                let roff = row * dim;
                                let target_d = pcoeff * qp_d;
                                for col in 0..dim {
                                    let diag = if row == col { 0.55f32 } else { 0.0f32 };
                                    ctx_proj_left[roff + col] -= clr
                                        * (target_d * v0[col]
                                            + 0.04 * (ctx_proj_left[roff + col] - diag));
                                    ctx_proj_right[roff + col] -= clr
                                        * (target_d * v1[col]
                                            + 0.04 * (ctx_proj_right[roff + col] - diag));
                                }
                            }
                        }
                    }
                }

                if config.train_embeddings && dz.abs() >= 0.004 && c_buf.n_toks > 0 {
                    let (tok_scale, tok_cap, areg) = if anchor_vocab_f32.is_some() {
                        (0.08f32, 0.012f32, anchor_reg)
                    } else {
                        (0.45f32, 0.05f32, 0.0f32)
                    };
                    let tlr = (lr * tok_scale / (c_buf.n_toks.max(1) as f32).sqrt()).min(tok_cap);
                    let cp_ref = &g.cands[i];
                    for ct_i in 0..c_buf.n_toks {
                        let sgn = if c_buf.tok_negated[ct_i] && !cp_ref.c_is_outcome_neg {
                            -0.4
                        } else {
                            1.0
                        };
                        let scoeff = coeff * c_buf.tok_weights[ct_i] * sgn;
                        let cv = &c_buf.tok_vecs[ct_i * dim..(ct_i + 1) * dim];
                        let mut best_qi: Option<usize> = None;
                        let mut best_qd = f32::NEG_INFINITY;
                        for qt_i in 0..q_buf.n_toks {
                            let d = dot_slice(&q_buf.tok_vecs[qt_i * dim..(qt_i + 1) * dim], cv);
                            if d > best_qd {
                                best_qd = d;
                                best_qi = Some(qt_i);
                            }
                        }
                        if let Some(vid) = c_buf.tok_vids[ct_i] {
                            let off = vid * dim;
                            for d in 0..dim {
                                let ms_g = best_qi
                                    .map(|qi| q_buf.tok_vecs[qi * dim + d] * 0.35)
                                    .unwrap_or(0.0);
                                let reg = anchor_vocab_f32
                                    .as_deref()
                                    .map(|a| areg * (vocab_f32[off + d] - a[off + d]))
                                    .unwrap_or(config.weight_decay * vocab_f32[off + d]);
                                vocab_f32[off + d] -= tlr * (scoeff * (q_buf.asym[d] + ms_g) + reg);
                            }
                        }
                        let uidx = c_buf.tok_unit_idx[ct_i];
                        if uidx < cp_ref.units.len() {
                            for &b in &cp_ref.units[uidx].sids {
                                let off = b * dim;
                                for d in 0..dim {
                                    let ms_g = best_qi
                                        .map(|qi| q_buf.tok_vecs[qi * dim + d] * 0.35)
                                        .unwrap_or(0.0);
                                    subword_f32[off + d] -= tlr
                                        * 0.35
                                        * (scoeff * (q_buf.asym[d] + ms_g)
                                            + config.weight_decay * subword_f32[off + d]);
                                }
                            }
                        }
                    }
                }
            }

            if has_q_grad && config.train_projections {
                let plr = lr * 0.14;
                let preg = if anchor_vocab_f32.is_some() {
                    proj_reg
                } else {
                    0.04
                }
                .max(config.weight_decay);
                for (row, &q_t) in acc_q_t.iter().enumerate().take(dim) {
                    let roff = row * dim;
                    for col in 0..dim {
                        let diag = if row == col { 1.0f32 } else { 0.0f32 };
                        proj_q[roff + col] -=
                            plr * (q_t * q_buf.pool[col] + preg * (proj_q[roff + col] - diag));
                    }
                }
            }

            if has_q_grad && config.train_embeddings && q_buf.n_toks > 0 {
                let (tok_scale, tok_cap, areg) = if anchor_vocab_f32.is_some() {
                    (0.08f32, 0.012f32, anchor_reg)
                } else {
                    (0.45f32, 0.05f32, 0.0f32)
                };
                let tlr = (lr * tok_scale / (q_buf.n_toks.max(1) as f32).sqrt()).min(tok_cap);
                for qt_i in 0..q_buf.n_toks {
                    let sgn = if q_buf.tok_negated[qt_i] && !g.q_is_outcome_neg {
                        -0.4
                    } else {
                        1.0
                    };
                    let scoeff = q_buf.tok_weights[qt_i] * sgn;
                    if let Some(vid) = q_buf.tok_vids[qt_i] {
                        let off = vid * dim;
                        for d in 0..dim {
                            let reg = anchor_vocab_f32
                                .as_deref()
                                .map(|a| areg * (vocab_f32[off + d] - a[off + d]))
                                .unwrap_or(config.weight_decay * vocab_f32[off + d]);
                            vocab_f32[off + d] -= tlr * (scoeff * grad_q[d] + reg);
                        }
                    }
                    let uidx = q_buf.tok_unit_idx[qt_i];
                    if uidx < g.q_units.len() {
                        for &b in &g.q_units[uidx].sids {
                            let off = b * dim;
                            for d in 0..dim {
                                subword_f32[off + d] -= tlr
                                    * 0.35
                                    * (scoeff * grad_q[d]
                                        + config.weight_decay * subword_f32[off + d]);
                            }
                        }
                    }
                }
            }
        }
    }

    let (vocab_q, vocab_scales) = quantize_rows(&vocab_f32, vocab.len(), dim);
    let (subword_q, subword_scales) = quantize_rows(&subword_f32, sub_buckets, dim);

    let fusion = if config.enable_fusion {
        Some(AdaptiveFusionSpec::default())
    } else {
        None
    };

    let spec = SemanticModelSpec {
        flavor: config.flavor,
        dim,
        vocab: vocab.clone(),
        vocab_idf,
        vocab_scales,
        subword_buckets: sub_buckets,
        subword_scales,
        mean_center,
        proj_q,
        proj_q_bias,
        proj_c,
        proj_c_bias,
        hadamard_weights,
        head_weights,
        head_bias,
        logit_temp: config.temperature.max(0.05),
        calibration: SemanticCalibration::default(),
        provenance: SemanticProvenance {
            trained_on: config.trained_on.clone(),
            teacher_id: config.teacher_id.clone(),
            seed: config.seed,
            epochs: config.epochs,
            train_pairs: groups.len(),
            vocab_size: vocab.len(),
            subword_buckets: sub_buckets,
            dim,
            train_ms: started.elapsed().as_secs_f64() * 1e3,
        },
        repr_version: if config.repr_version >= REPR_VERSION_V9_2 {
            REPR_VERSION_V9_2
        } else {
            REPR_VERSION_V9_1
        },
        ctx_proj_left,
        ctx_proj_right,
        ctx_neg_proj,
        extra_head_weights,
        fusion,
        missing_head: None,
        ctx_gate_weights,
        factorized_heads: None,
        reranker: None,
        router: None,
        v93: None,
        v94: None,
        v95: None,
    };

    let model = SemanticCompilerModel {
        spec,
        vocab_q,
        subword_q,
        vocab_lookup,
    };
    model.validate()?;
    Ok(model)
}

/// Fit V9.1 14-feature MissingCandidateSpec + AdaptiveFusionSpec strictly on held-out calibration data
/// using the exact production [`evaluate_v91_policy`] helper for zero calibration-runtime divergence.
pub fn calibrate_semantic_model_v91(
    model: &mut SemanticCompilerModel,
    cal_id_examples: &[CalIdExample],
    cal_oos_examples: &[CalOosExample],
    target_oos_far: f64,
    target_missing_far: f64,
    cal_digest: &str,
) {
    struct CalObs {
        psi: [f64; NUM_MISSING_CANDIDATE_FEATURES],
        ov_psi: [f64; NUM_MISSING_CANDIDATE_FEATURES],
        y: f64,
        sample_w: f64,
        kind: u8, // 0=ID, 1=dropped_gold, 2=natural_oos
        id_gold_match: bool,
        r0_gold_match: bool,
        snap: PolicyCandidateSnapshot,
    }
    let mut obs: Vec<CalObs> = Vec::new();
    for (idx, (q, cands, gold)) in cal_id_examples.iter().enumerate() {
        let res = evaluate_v91_with_details(model, q, cands);
        let raw_top = res
            .outcome
            .raw_ranking
            .first()
            .or_else(|| res.outcome.ranking.first());
        let Some(top_cand) = raw_top else {
            continue;
        };
        let sem_top_ok = top_cand.label == *gold;
        let r0_top_ok = res.r0_top_label.as_deref() == Some(gold.as_str());
        let ov_psi = if res.policy_snapshot.has_override_target {
            if let Some(ov_lbl) = &res.r0_top_label {
                let rank_slice = if res.outcome.raw_ranking.is_empty() {
                    &res.outcome.ranking
                } else {
                    &res.outcome.raw_ranking
                };
                if let Some(oi) = rank_slice.iter().position(|r| r.label == *ov_lbl) {
                    compute_missing_candidate_features_for(
                        rank_slice,
                        oi,
                        &res.best_extra,
                        res.r0_best_align,
                        &res.r0_top_desc_sha,
                        res.r0_margin,
                    )
                } else {
                    [0.0; NUM_MISSING_CANDIDATE_FEATURES]
                }
            } else {
                [0.0; NUM_MISSING_CANDIDATE_FEATURES]
            }
        } else {
            [0.0; NUM_MISSING_CANDIDATE_FEATURES]
        };
        obs.push(CalObs {
            psi: res.psi,
            ov_psi,
            y: if sem_top_ok { 1.0 } else { 0.0 },
            sample_w: if sem_top_ok { 1.25 } else { 1.0 },
            kind: 0,
            id_gold_match: sem_top_ok,
            r0_gold_match: r0_top_ok,
            snap: res.policy_snapshot,
        });

        if idx % 2 == 0 && cands.len() >= 4 {
            let dropped: Vec<(String, String)> =
                cands.iter().filter(|(l, _)| l != gold).cloned().collect();
            let d_res = evaluate_v91_with_details(model, q, &dropped);
            if !d_res.outcome.ranking.is_empty() {
                obs.push(CalObs {
                    psi: d_res.psi,
                    ov_psi: [0.0; NUM_MISSING_CANDIDATE_FEATURES],
                    y: 0.0,
                    sample_w: 1.45,
                    kind: 1,
                    id_gold_match: false,
                    r0_gold_match: false,
                    snap: d_res.policy_snapshot,
                });
            }
        }
    }
    for (q, cands) in cal_oos_examples {
        let res = evaluate_v91_with_details(model, q, cands);
        if !res.outcome.ranking.is_empty() {
            obs.push(CalObs {
                psi: res.psi,
                ov_psi: [0.0; NUM_MISSING_CANDIDATE_FEATURES],
                y: 0.0,
                sample_w: 4.5,
                kind: 2,
                id_gold_match: false,
                r0_gold_match: false,
                snap: res.policy_snapshot,
            });
        }
    }

    // 2. Fit L2-regularized logistic MissingCandidateSpec weights on non-structurally-blocked obs.
    let mut weights = vec![0.0f64; NUM_MISSING_CANDIDATE_FEATURES];
    weights[0] = 0.7;
    weights[1] = 0.6;
    weights[2] = 0.4;
    weights[3] = 0.4;
    weights[5] = 0.8;
    weights[8] = -0.9;
    weights[10] = 0.6;
    let mut bias = -0.4f64;

    let train_obs: Vec<&CalObs> = obs
        .iter()
        .filter(|o| o.snap.repr_structural_reason.is_none() && !o.snap.sem_cmd_neg_conflict)
        .collect();
    if !train_obs.is_empty() {
        let total_w: f64 = train_obs.iter().map(|o| o.sample_w).sum::<f64>().max(1.0);
        let lr = 0.14;
        let ridge = 0.025;
        for _ in 0..550 {
            let mut gw = [0.0f64; NUM_MISSING_CANDIDATE_FEATURES];
            let mut gb = 0.0f64;
            for o in &train_obs {
                let mut z = bias;
                for (w, x) in weights.iter().zip(o.psi.iter()) {
                    z += *w * *x;
                }
                let p = sigmoid(z);
                let err = (p - o.y) * o.sample_w;
                gb += err / total_w;
                for (gw_i, x_i) in gw.iter_mut().zip(o.psi.iter()) {
                    *gw_i += err * *x_i / total_w;
                }
            }
            bias -= lr * (gb + 1e-3 * bias);
            for (w_i, &gw_i) in weights.iter_mut().zip(gw.iter()) {
                *w_i = (*w_i - lr * (gw_i + ridge * *w_i)).clamp(-4.0, 4.0);
            }
        }
    }

    let score_psi = |f: &[f64; NUM_MISSING_CANDIDATE_FEATURES]| -> f64 {
        let mut z = bias;
        for (w, x) in weights.iter().zip(f.iter()) {
            z += *w * *x;
        }
        sigmoid(z).clamp(0.0, 1.0)
    };
    let updated_snaps: Vec<(PolicyCandidateSnapshot, f64)> = obs
        .iter()
        .map(|o| {
            let mut s = o.snap.clone();
            let p_sem = score_psi(&o.psi);
            s.p_valid_sem = p_sem;
            if s.has_override_target {
                s.ov_p_valid = score_psi(&o.ov_psi);
            }
            (s, p_sem)
        })
        .collect();

    // 3. Grid-search joint (accept_prob, rescue_align) invoking IDENTICAL `evaluate_v91_policy`.
    let n_id = obs.iter().filter(|o| o.kind == 0).count().max(1);
    let n_drop = obs.iter().filter(|o| o.kind == 1).count();
    let n_oos = obs.iter().filter(|o| o.kind == 2).count();
    let fusion_cfg = model.spec.fusion.as_ref();
    let has_fusion = fusion_cfg.is_some();
    let rescue_margin = fusion_cfg
        .map(|f| f.strong_r0_rescue_margin)
        .unwrap_or(0.05);
    let max_conflict = fusion_cfg.map(|f| f.strong_r0_max_conflict).unwrap_or(0.20);

    let rescue_grid: &[f64] = if has_fusion {
        &[0.32, 0.36, 0.42, 0.50, 0.60, 1.1]
    } else {
        &[1.1]
    };

    let mut best_obj = f64::NEG_INFINITY;
    let mut best_thr = 0.50f64;
    let mut best_rescue = 0.42f64;
    let mut min_raw_sup = 0.14f64;
    let min_sem_m = 0.003f64;
    let sup_grid: &[f64] = &[0.08, 0.14, 0.20, 0.26, 0.32];
    let thr_grid: Vec<f64> = (6..=92).map(|k| (k as f64) * 0.01).collect();

    for &min_sup in sup_grid {
        for &r_thr in rescue_grid {
            for &thr in &thr_grid {
                let params = AcceptancePolicyParams {
                    accept_prob: thr,
                    min_sem_margin: min_sem_m,
                    min_raw_support: min_sup,
                    strong_r0_rescue_align: r_thr,
                    strong_r0_rescue_margin: rescue_margin,
                    strong_r0_max_conflict: max_conflict,
                    allow_fusion: has_fusion,
                    has_missing_head: true,
                };
                let (mut id_acc, mut id_ok, mut drop_fa, mut oos_fa) =
                    (0usize, 0usize, 0usize, 0usize);
                for (o, (snap, _)) in obs.iter().zip(updated_snaps.iter()) {
                    let dec = evaluate_v91_policy(&params, snap);
                    match o.kind {
                        0 => {
                            if dec.accepted {
                                id_acc += 1;
                                let is_ok = if dec.use_override {
                                    o.r0_gold_match
                                } else {
                                    o.id_gold_match
                                };
                                if is_ok {
                                    id_ok += 1;
                                }
                            }
                        }
                        1 => {
                            if dec.accepted {
                                drop_fa += 1;
                            }
                        }
                        _ => {
                            if dec.accepted {
                                oos_fa += 1;
                            }
                        }
                    }
                }
                let drop_far = if n_drop > 0 {
                    (drop_fa as f64) / (n_drop as f64)
                } else {
                    0.0
                };
                let oos_far = if n_oos > 0 {
                    (oos_fa as f64) / (n_oos as f64)
                } else {
                    0.0
                };
                let cr = (id_ok as f64) / (n_id as f64);
                let sel = if id_acc > 0 {
                    (id_ok as f64) / (id_acc as f64)
                } else {
                    0.0
                };
                let satisfies =
                    drop_far <= target_missing_far + 1e-9 && oos_far <= target_oos_far + 1e-9;
                let obj = if satisfies {
                    if sel >= 0.65 {
                        cr + 0.06 * sel - 0.05 * (drop_far + oos_far)
                    } else {
                        0.5 * cr + 0.35 * sel - 1.0
                    }
                } else {
                    -10.0
                        - 20.0 * (drop_far - target_missing_far).max(0.0)
                        - 25.0 * (oos_far - target_oos_far).max(0.0)
                        + cr
                };
                if obj > best_obj {
                    best_obj = obj;
                    best_thr = thr;
                    best_rescue = r_thr;
                    min_raw_sup = min_sup;
                }
            }
        }
    }

    let mut brier = 0.0;
    let mut bins = [(0usize, 0.0f64, 0.0f64); 10];
    for (o, &(_, p)) in obs.iter().zip(updated_snaps.iter()) {
        brier += (p - o.y) * (p - o.y);
        let bi = ((p * 10.0).floor() as usize).min(9);
        bins[bi].0 += 1;
        bins[bi].1 += p;
        bins[bi].2 += o.y;
    }
    let tot = obs.len().max(1) as f64;
    let ece: f64 = bins
        .iter()
        .filter(|(c, _, _)| *c > 0)
        .map(|(c, ps, ys)| ((*ps / *c as f64) - (*ys / *c as f64)).abs() * (*c as f64 / tot))
        .sum();

    model.spec.missing_head = Some(MissingCandidateSpec {
        weights,
        bias,
        accept_prob: best_thr,
        min_sem_margin: min_sem_m,
    });
    if let Some(ref mut fus) = model.spec.fusion {
        fus.strong_r0_rescue_align = best_rescue;
    }
    model.spec.calibration = SemanticCalibration {
        accept_prob: best_thr,
        min_margin: min_sem_m,
        min_raw_support: min_raw_sup,
        platt_a: 1.0,
        platt_b: 0.0,
        w_margin: 0.28,
        w_zscore: 0.12,
        w_support: 0.45,
        cal_ece: ece,
        cal_brier: brier / tot,
        target_oos_far,
        calibration_digest: cal_digest.to_string(),
    };
}
