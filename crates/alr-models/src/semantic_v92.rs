//! V9.2 high-resolution candidate-conditioned semantic inference, factorized decision heads,
//! compact Top-K reranker, learned lexical-semantic router, and out-of-fold calibration.
//!
//! Preserves frozen V9.0 (`repr_version == 0`) and V9.1 (`repr_version == 2`) paths untouched
//! while executing `REPR_VERSION_V9_2 (3)` inference and staged calibration in pure Rust (zero ONNX).

use crate::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use crate::intent_representation::{extract_intent_representation, fold_text};
use crate::semantic_compiler::{
    dot_slice, extract_text_features_v92, sigmoid, stem_en_pt_v92, text_digest, CalIdExample,
    CalOosExample, CompactRerankerSpec, ContrastiveGroup, DecisionEvidenceBreakdown,
    DenseTeacherTarget, ExtractedText, FactorizedDecisionHeadsSpec, LexicalSemanticRouterSpec,
    SemanticCalibration, SemanticChoiceOutcome, SemanticCompilerModel, SemanticScoredCandidate,
    SemanticTrainConfig, NUM_APPLICABILITY_FEATURES, NUM_CORRECTNESS_FEATURES,
    NUM_EXTRA_PAIRWISE_FEATURES, NUM_RERANKER_FEATURES, NUM_ROUTER_FEATURES, REPR_VERSION_V9_2,
};
use crate::semantic_v91::{
    compute_pair_v91, encode_extracted_v91, evaluate_v91_with_details, score_logit_v91,
    train_semantic_model_v91, EncodedV91, V91Tok,
};
use anyhow::{bail, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const GENERAL_NEGATORS: &[&str] = &[
    "not", "no", "never", "none", "neither", "nor", "without", "don't", "dont", "doesn't",
    "doesnt", "didn't", "didnt", "isn't", "isnt", "aren't", "arent", "wasn't", "wasnt", "weren't",
    "werent", "haven't", "havent", "hasn't", "hasnt", "won't", "wont", "can't", "cant", "cannot",
    "nao", "nunca", "jamais", "nem", "sem", "nenhum", "nenhuma", "nada",
];

const PROBLEM_MARKERS: &[&str] = &[
    "missing",
    "absent",
    "never",
    "not",
    "no",
    "failed",
    "fail",
    "denied",
    "declined",
    "blocked",
    "unable",
    "cannot",
    "cant",
    "late",
    "delayed",
    "overdue",
    "stuck",
    "unpaid",
    "unrecognized",
    "unrecognised",
    "lost",
    "wrong",
    "error",
    "issue",
    "problem",
    "nao",
    "nunca",
    "ausente",
    "faltando",
    "falha",
    "negado",
    "recusado",
    "bloqueado",
    "atrasado",
    "atrasada",
    "pendente",
    "perdido",
    "extraviado",
    "sem",
    "erro",
    "errado",
    "problema",
];

const STOPWORDS_V92: &[&str] = &[
    "a", "an", "the", "is", "are", "was", "were", "am", "be", "been", "being", "to", "of", "in",
    "on", "at", "for", "with", "by", "from", "and", "or", "if", "as", "it", "this", "that",
    "these", "those", "my", "your", "our", "their", "me", "you", "i", "we", "they", "um", "uma",
    "uns", "umas", "o", "os", "as", "do", "da", "dos", "das", "de", "em", "no", "na", "nos", "nas",
    "por", "para", "com", "e", "ou", "se", "que", "esta", "estao", "estava", "estavam", "sao",
    "foi", "meu", "minha", "seu", "sua", "como", "qual", "quais", "ao", "aos",
];

#[derive(Clone, Debug)]
struct ClausePolarityProfile {
    stem_neg: HashMap<String, bool>,
    order_stems: Vec<String>,
    has_problem_marker: bool,
}

fn build_clause_polarity_profile(raw: &str) -> ClausePolarityProfile {
    let norm = fold_text(raw);
    let mut stem_neg: HashMap<String, bool> = HashMap::new();
    let mut order_stems = Vec::new();
    let mut has_problem_marker = false;
    let mut neg_ttl: usize = 0;

    for raw_w in norm
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .take(48)
    {
        let tok = raw_w.trim_matches('\'');
        if PROBLEM_MARKERS.contains(&tok) {
            has_problem_marker = true;
        }
        if GENERAL_NEGATORS.contains(&tok) {
            neg_ttl = 4;
            continue;
        }
        if matches!(
            tok,
            "but" | "mas" | "instead" | "rather" | "porém" | "porem"
        ) {
            neg_ttl = 0;
        }
        let is_neg = neg_ttl > 0;
        neg_ttl = neg_ttl.saturating_sub(1);

        if tok.len() < 2 || STOPWORDS_V92.contains(&tok) {
            continue;
        }
        let stem = stem_en_pt_v92(tok);
        stem_neg
            .entry(stem.clone())
            .and_modify(|prev| *prev = *prev || is_neg)
            .or_insert(is_neg);
        if order_stems.last().map(|s| s != &stem).unwrap_or(true) {
            order_stems.push(stem);
        }
    }

    ClausePolarityProfile {
        stem_neg,
        order_stems,
        has_problem_marker,
    }
}

fn strict_unexplained_idf(src: &[V91Tok], dst: &[V91Tok], threshold: f64) -> f64 {
    if src.is_empty() {
        return 1.0;
    }
    let mut unexpl_w = 0.0f64;
    let mut tot_w = 0.0f64;
    for u in src {
        if u.token.starts_with("bi:") {
            continue;
        }
        let exact = dst.iter().any(|t| {
            t.token == u.token || (!u.stem.is_empty() && !t.stem.is_empty() && t.stem == u.stem)
        });
        let sim = if exact {
            1.0
        } else if dst.is_empty() {
            0.0
        } else {
            dst.iter()
                .filter(|t| !t.token.starts_with("bi:"))
                .map(|t| dot_slice(&u.vec, &t.vec) as f64)
                .fold(-1.0f64, f64::max)
                .clamp(0.0, 1.0)
        };
        let w = u.idf_w.max(0.1) as f64;
        tot_w += w;
        if sim < threshold {
            unexpl_w += w;
        }
    }
    if tot_w < 1e-6 {
        0.0
    } else {
        (unexpl_w / tot_w).clamp(0.0, 1.0)
    }
}

/// Pairwise linguistic contradiction, word-order swap, and strict unexplained focus metrics.
#[derive(Debug, Clone, Copy, Default)]
pub struct StructuralPairSignals {
    pub general_neg_contradiction: f64,
    pub role_swap_score: f64,
    pub directional_bigram_match: f64,
    pub cand_unexplained_strict: f64,
    pub q_unexplained_strict: f64,
    pub cand_specificity: f64,
}

fn compute_structural_pair_signals(
    q_prof: &ClausePolarityProfile,
    c_prof: &ClausePolarityProfile,
    q_toks: &[V91Tok],
    c_toks: &[V91Tok],
) -> StructuralPairSignals {
    let mut shared = 0usize;
    let mut opp = 0usize;
    for (stem, &q_neg) in &q_prof.stem_neg {
        if let Some(&c_neg) = c_prof.stem_neg.get(stem) {
            shared += 1;
            if q_neg != c_neg {
                opp += 1;
            }
        }
    }
    let opp_ratio = if shared > 0 {
        (opp as f64) / (shared as f64)
    } else {
        0.0
    };
    let general_neg_contradiction = if c_prof.has_problem_marker {
        opp_ratio * 0.15
    } else {
        opp_ratio
    };

    let build_ordered_pairs = |stems: &[String]| -> BTreeSet<(String, String)> {
        let mut set = BTreeSet::new();
        for i in 0..stems.len() {
            let max_j = (i + 5).min(stems.len());
            for j in (i + 1)..max_j {
                if stems[i] != stems[j] {
                    set.insert((stems[i].clone(), stems[j].clone()));
                }
            }
        }
        set
    };
    let q_pairs = build_ordered_pairs(&q_prof.order_stems);
    let c_pairs = build_ordered_pairs(&c_prof.order_stems);
    let mut forward_hits = 0usize;
    let mut reversed_hits = 0usize;
    let mut comparable = 0usize;
    for (u, v) in &q_pairs {
        let has_fwd = c_pairs.contains(&(u.clone(), v.clone()));
        let has_rev = c_pairs.contains(&(v.clone(), u.clone()));
        if has_fwd || has_rev {
            comparable += 1;
            if has_fwd {
                forward_hits += 1;
            } else if has_rev {
                reversed_hits += 1;
            }
        }
    }
    let role_swap_score = if comparable >= 3 && reversed_hits >= 2 {
        (reversed_hits as f64) / (comparable as f64)
    } else {
        0.0
    };
    let directional_bigram_match = if !q_pairs.is_empty() {
        (forward_hits as f64) / (q_pairs.len() as f64)
    } else {
        0.0
    };

    let cand_unexplained_strict = strict_unexplained_idf(c_toks, q_toks, 0.68);
    let q_unexplained_strict = strict_unexplained_idf(q_toks, c_toks, 0.68);
    let cand_idf_sum: f64 = c_toks
        .iter()
        .filter(|t| !t.token.starts_with("bi:"))
        .map(|t| t.idf_w as f64)
        .sum();
    let cand_specificity = (cand_idf_sum / 6.0).clamp(0.0, 2.0);

    StructuralPairSignals {
        general_neg_contradiction,
        role_swap_score,
        directional_bigram_match,
        cand_unexplained_strict,
        q_unexplained_strict,
        cand_specificity,
    }
}

/// Extract 14 interaction features over shortlisted candidate `cand` relative to top-1 logit.
pub fn compute_reranker_features(
    cand: &SemanticScoredCandidate,
    extra: &[f64; NUM_EXTRA_PAIRWISE_FEATURES],
    sig: &StructuralPairSignals,
    top1_raw_logit: f64,
    r0_align: f64,
    r0_best_align: f64,
) -> [f64; NUM_RERANKER_FEATURES] {
    let mut f = [0.0f64; NUM_RERANKER_FEATURES];
    f[0] = (cand.raw_logit - top1_raw_logit).clamp(-4.0, 2.0);
    f[1] = cand.compatibility_prob;
    f[2] = extra[2]; // phrase_cos
    f[3] = extra[0]; // cand_phrase_cov
    f[4] = sig.directional_bigram_match;
    f[5] = sig.role_swap_score;
    f[6] = sig.general_neg_contradiction;
    f[7] = extra[9]; // neg_scope_compat
    f[8] = sig.cand_unexplained_strict;
    f[9] = sig.q_unexplained_strict;
    f[10] = (cand.features[15] + cand.features[17]) - 1.5 * (cand.features[16] + cand.features[18]);
    f[11] = (r0_align - r0_best_align).clamp(-1.0, 1.0);
    f[12] = r0_align;
    f[13] = extra[8]; // concept_ratio
    f
}

/// Observed request + candidate-pool signals consumed by [`compute_router_features`].
pub struct RouterObservation<'a> {
    pub r0_best_align: f64,
    pub r0_margin: f64,
    pub sem_top1: &'a SemanticScoredCandidate,
    pub sem_top1_extra: &'a [f64; NUM_EXTRA_PAIRWISE_FEATURES],
    pub sem_margin: f64,
    pub r0_agrees: bool,
}

/// Extract 10 request-conditioned lexical-semantic router features (no dataset IDs/lang rules).
pub fn compute_router_features(
    model: &SemanticCompilerModel,
    q_ext: &ExtractedText,
    obs: &RouterObservation<'_>,
) -> [f64; NUM_ROUTER_FEATURES] {
    let units = if !q_ext.masked_units.is_empty() {
        &q_ext.masked_units
    } else {
        &q_ext.raw_units
    };
    let total_toks = units.len().max(1);
    let oov_toks = units
        .iter()
        .filter(|u| {
            !model.vocab_lookup.contains_key(&u.token) && !model.vocab_lookup.contains_key(&u.stem)
        })
        .count();
    let oov_ratio = (oov_toks as f64) / (total_toks as f64);

    let mut rf = [0.0f64; NUM_ROUTER_FEATURES];
    rf[0] = oov_ratio;
    rf[1] = obs.r0_best_align;
    rf[2] = obs.r0_margin;
    rf[3] = obs.sem_margin;
    rf[4] = (obs.r0_best_align - obs.sem_top1.compatibility_prob).clamp(-1.0, 1.0);
    rf[5] = (q_ext.concepts.len() as f64 / 4.0).clamp(0.0, 1.5);
    rf[6] = (units.len() as f64 / 12.0).clamp(0.0, 2.0);
    rf[7] = obs.sem_top1_extra[3]; // q_unexplained
    rf[8] = obs.sem_top1_extra[5]; // c_unexplained
    rf[9] = if obs.r0_agrees { 1.0 } else { 0.0 };
    rf
}

#[derive(Clone)]
struct CandEvalInfo {
    cand: SemanticScoredCandidate,
    extra: [f64; NUM_EXTRA_PAIRWISE_FEATURES],
    sig: StructuralPairSignals,
    enc: EncodedV91,
    r0_align: f64,
}

fn build_pool_stats(ranked: &[CandEvalInfo], sel_idx: usize) -> (f64, f64, f64, f64, f64, f64) {
    let best = &ranked[sel_idx].cand;
    let k = ranked.len();
    let mut competitors: Vec<f64> = ranked
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != sel_idx)
        .map(|(_, e)| e.cand.raw_logit)
        .collect();
    competitors.sort_by(|a, b| b.total_cmp(a));
    let margin_1_2 = competitors
        .first()
        .map(|s| (best.raw_logit - *s).clamp(-2.0, 5.0))
        .unwrap_or(2.0);
    let top3_mean = if !competitors.is_empty() {
        let sl = &competitors[..competitors.len().min(3)];
        sl.iter().sum::<f64>() / (sl.len() as f64)
    } else {
        best.raw_logit - 1.5
    };
    let margin_top3 = (best.raw_logit - top3_mean).clamp(-2.0, 5.0);

    let (mean_all, std_all) = if k >= 3 {
        let m = ranked.iter().map(|e| e.cand.raw_logit).sum::<f64>() / (k as f64);
        let v = ranked
            .iter()
            .map(|e| (e.cand.raw_logit - m).powi(2))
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

    let (entropy_norm, softmax_p0) = if k >= 2 {
        let mx = ranked
            .iter()
            .map(|e| e.cand.raw_logit)
            .fold(f64::NEG_INFINITY, f64::max);
        let exps: Vec<f64> = ranked
            .iter()
            .map(|e| (e.cand.raw_logit - mx).exp())
            .collect();
        let esum = exps.iter().sum::<f64>().max(1e-12);
        let p0 = exps[sel_idx] / esum;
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
        ((h / (k as f64).ln()).clamp(0.0, 1.0), p0)
    } else {
        (0.0, 1.0)
    };

    let mut comp_sim = 0.0f64;
    if k >= 2 {
        let mut best_comp_idx = if sel_idx == 0 { 1 } else { 0 };
        for (i, e) in ranked.iter().enumerate() {
            if i != sel_idx && e.cand.raw_logit > ranked[best_comp_idx].cand.raw_logit {
                best_comp_idx = i;
            }
        }
        if !ranked[sel_idx].enc.pooled.is_empty() && !ranked[best_comp_idx].enc.pooled.is_empty() {
            comp_sim = dot_slice(
                &ranked[sel_idx].enc.pooled,
                &ranked[best_comp_idx].enc.pooled,
            )
            .clamp(-1.0, 1.0) as f64;
        }
    }
    (
        margin_1_2,
        margin_top3,
        z_pool,
        entropy_norm,
        softmax_p0,
        comp_sim,
    )
}

/// Head B independent Applicability feature vector (`P(valid_exists)`), 16 features.
pub fn compute_app_features_v92(
    ranked: &[SemanticScoredCandidate],
    sel_idx: usize,
    extra: &[f64; NUM_EXTRA_PAIRWISE_FEATURES],
    sig: &StructuralPairSignals,
    r0_align_of_sel: f64,
) -> [f64; NUM_APPLICABILITY_FEATURES] {
    let mut psi = [0.0f64; NUM_APPLICABILITY_FEATURES];
    if ranked.is_empty() || sel_idx >= ranked.len() {
        return psi;
    }
    let best = &ranked[sel_idx];
    let max_support_raw = best.dense_cosine.max(best.maxsim_coverage).max(extra[2]);
    let clean_verified_support = max_support_raw
        * (1.0 - sig.general_neg_contradiction).clamp(0.0, 1.0)
        * (1.0 - sig.role_swap_score).clamp(0.0, 1.0)
        * (1.0 - 0.85 * sig.cand_unexplained_strict).clamp(0.0, 1.0);
    psi[0] = best.raw_logit.clamp(-6.0, 6.0);
    psi[1] = best.compatibility_prob;
    psi[2] = best.dense_cosine;
    psi[3] = best.maxsim_coverage;
    psi[4] = extra[2]; // phrase_cos
    psi[5] = r0_align_of_sel;
    psi[6] = extra[3]; // q_unexplained_038
                       // Structural high-overlap mismatch / contradiction signal breaking sentence-vs-intent convex hull:
                       // fires only in high-overlap proposition regimes (`r0 >= 0.30` or `maxsim >= 0.60`) when
                       // unexplained terms exceed normal noise floors or negation/role-swap conflicts occur.
    let overlap_excess = (r0_align_of_sel - 0.30).max(0.0);
    let maxsim_excess = (best.maxsim_coverage - 0.60).max(0.0);
    let mismatch_mass = (sig.cand_unexplained_strict - 0.14).max(0.0)
        + 0.55 * (sig.q_unexplained_strict - 0.18).max(0.0)
        + 1.80 * sig.general_neg_contradiction
        + 1.20 * sig.role_swap_score;
    let spec_mismatch = (sig.cand_specificity - 0.60).max(0.0)
        * (sig.cand_unexplained_strict - 0.14).max(0.0)
        * maxsim_excess;
    psi[7] = (1.6 * overlap_excess * mismatch_mass
        + 1.6 * maxsim_excess * mismatch_mass
        + spec_mismatch)
        .clamp(0.0, 2.5);
    psi[8] = clean_verified_support;
    psi[9] = sig.cand_unexplained_strict;
    psi[10] = sig.q_unexplained_strict;
    psi[11] = sig.general_neg_contradiction;
    psi[12] = sig.role_swap_score;
    psi[13] = (best.features[16] + best.features[18] + best.features[19]).clamp(0.0, 3.0);
    psi[14] = (best.features[12].max(best.features[20]) + 0.5 * best.features[13]).clamp(0.0, 2.0);
    // Domain-invariant match floor requiring both lexical maxsim and dense/phrase evidence
    // (replaces candidate-count shortcut that biased applicability toward large pools).
    psi[15] = best
        .maxsim_coverage
        .min(best.dense_cosine.max(extra[2]))
        .clamp(0.0, 1.0);
    psi
}

/// Head C independent Selected-Candidate Correctness feature vector (`P(sel == gold | valid)`), 16 features.
fn compute_corr_features_internal(
    ranked: &[CandEvalInfo],
    sel_idx: usize,
    r0_top_desc_sha: &str,
    r0_margin: f64,
    raw_vs_rerank_delta: f64,
) -> [f64; NUM_CORRECTNESS_FEATURES] {
    let mut psi = [0.0f64; NUM_CORRECTNESS_FEATURES];
    if ranked.is_empty() || sel_idx >= ranked.len() {
        return psi;
    }
    let best_info = &ranked[sel_idx];
    let best = &best_info.cand;
    let k = ranked.len();
    let (margin_1_2, margin_top3, z_pool, entropy_norm, softmax_p0, comp_sim) =
        build_pool_stats(ranked, sel_idx);
    let r0_agrees = if !r0_top_desc_sha.is_empty() && r0_top_desc_sha == best.description_sha256 {
        (0.5 + r0_margin).clamp(0.0, 2.0)
    } else {
        -(0.5 + r0_margin).clamp(0.0, 2.0) * 0.5
    };

    psi[0] = margin_1_2;
    psi[1] = margin_top3;
    psi[2] = z_pool;
    psi[3] = entropy_norm;
    psi[4] = softmax_p0;
    psi[5] = best.raw_logit.clamp(-6.0, 6.0);
    psi[6] = best.dense_cosine;
    psi[7] = best.maxsim_coverage;
    psi[8] = r0_agrees;
    psi[9] = best_info.r0_align;
    psi[10] = r0_margin;
    psi[11] = comp_sim;
    psi[12] = (best.features[15] + best.features[17]) - (best.features[16] + best.features[18]);
    psi[13] = raw_vs_rerank_delta.clamp(-2.0, 3.0);
    psi[14] = best_info.sig.cand_specificity;
    psi[15] = ((k as f64).ln() / 5.0).clamp(0.0, 1.5);
    psi
}

/// Shared factorized applicability raw logit combining positive match strength and consistency.
fn compute_raw_app_logit(
    app_weights: &[f64],
    app_bias: f64,
    app_cons_weights: &[f64],
    app_cons_bias: f64,
    psi_app: &[f64; NUM_APPLICABILITY_FEATURES],
    fallback_logit: f64,
) -> f64 {
    let dot = |w: &[f64], b: f64| -> f64 {
        let mut z = b;
        for (wi, xi) in w.iter().zip(psi_app.iter()) {
            z += wi * xi;
        }
        z
    };
    let z_match = if app_weights.len() == NUM_APPLICABILITY_FEATURES {
        dot(app_weights, app_bias)
    } else {
        fallback_logit
    };
    if app_cons_weights.len() == NUM_APPLICABILITY_FEATURES {
        let z_cons = dot(app_cons_weights, app_cons_bias);
        let p_match = sigmoid(z_match).clamp(1e-6, 1.0 - 1e-6);
        let p_cons = sigmoid(z_cons).clamp(1e-6, 1.0 - 1e-6);
        let p_prod = (p_match * p_cons).clamp(1e-6, 1.0 - 1e-6);
        (p_prod / (1.0 - p_prod)).ln()
    } else {
        z_match
    }
}

/// Snapshot fed identically into [`evaluate_v92_policy`] during both runtime and calibration.
#[derive(Debug, Clone)]
pub struct V92PolicySnapshot {
    pub repr_structural_reason: Option<&'static str>,
    pub has_duplicates: bool,
    pub cmd_neg_conflict: bool,
    pub max_support: f64,
    pub selected_margin: f64,
    pub p_app: f64,
    pub p_corr: f64,
    pub p_joint: f64,
    pub selected_compat_prob: f64,
    pub general_neg_contradiction: f64,
    pub role_swap_score: f64,
    pub conflict_sum: f64,
    pub q_unexplained: f64,
    pub route_mode: String,
    pub selected_differs_from_raw_semantic: bool,
}

#[derive(Debug, Clone)]
pub struct V92PolicyDecision {
    pub accepted: bool,
    pub structural_blocked: bool,
    pub structural_detail: Option<&'static str>,
    pub ambiguous: bool,
    pub missing_candidate: bool,
    pub reason: String,
    pub reported_confidence: f64,
    pub calibrated_confidence: Option<f64>,
    pub confidence_source: String,
}

/// Single shared V9.2 acceptance policy guaranteeing zero calibration-runtime divergence.
pub fn evaluate_v92_policy(
    fh: &FactorizedDecisionHeadsSpec,
    min_raw_support: f64,
    snap: &V92PolicySnapshot,
) -> V92PolicyDecision {
    let primary_struct = snap.repr_structural_reason.or(if snap.cmd_neg_conflict {
        Some("negated_command_conflict")
    } else {
        None
    });
    if let Some(detail) = primary_struct {
        return V92PolicyDecision {
            accepted: false,
            structural_blocked: true,
            structural_detail: Some(detail),
            ambiguous: false,
            missing_candidate: true,
            reason: "structural_rejection".to_string(),
            reported_confidence: snap.p_joint,
            calibrated_confidence: Some(snap.p_joint),
            confidence_source: "factorized_head_joint".to_string(),
        };
    }

    if snap.has_duplicates {
        return V92PolicyDecision {
            accepted: false,
            structural_blocked: false,
            structural_detail: None,
            ambiguous: true,
            missing_candidate: false,
            reason: "ambiguous_candidates".to_string(),
            reported_confidence: snap.p_joint,
            calibrated_confidence: Some(snap.p_joint),
            confidence_source: "factorized_head_joint".to_string(),
        };
    }

    let (conf_used, conf_src) = match fh.ablation_mode.as_str() {
        "h1_app_only" | "h2_app_margin" => (snap.p_app, "applicability_head_platt"),
        _ => (snap.p_joint, "factorized_head_joint"),
    };

    let passes_app = snap.p_app >= fh.app_threshold && snap.max_support >= min_raw_support;
    let passes_margin = match fh.ablation_mode.as_str() {
        "h1_app_only" => true,
        _ => snap.selected_margin >= fh.min_sem_margin,
    };
    let passes_corr = match fh.ablation_mode.as_str() {
        "h1_app_only" | "h2_app_margin" => true,
        _ => {
            snap.p_corr >= fh.corr_threshold
                && (!fh.use_joint_product || snap.p_joint >= fh.joint_threshold)
        }
    };

    if passes_app && passes_margin && passes_corr {
        return V92PolicyDecision {
            accepted: true,
            structural_blocked: false,
            structural_detail: None,
            ambiguous: false,
            missing_candidate: false,
            reason: "factorized_semantic_aligned".to_string(),
            reported_confidence: conf_used,
            calibrated_confidence: Some(conf_used),
            confidence_source: conf_src.to_string(),
        };
    }

    // Distinct §8 rejection reason codes separating missing candidate vs ambiguity vs conflict.
    let (reason, missing_cand, ambiguous) = if snap.general_neg_contradiction >= 0.35
        || snap.role_swap_score >= 0.45
        || snap.conflict_sum > 0.30
    {
        ("conflicting_evidence", true, false)
    } else if !passes_app {
        if snap.q_unexplained > 0.72 && snap.max_support < 0.12 {
            ("unsupported_domain", true, false)
        } else {
            ("no_valid_candidate", true, false)
        }
    } else {
        ("ranking_uncertainty", false, true)
    };

    V92PolicyDecision {
        accepted: false,
        structural_blocked: false,
        structural_detail: None,
        ambiguous,
        missing_candidate: missing_cand,
        reason: reason.to_string(),
        reported_confidence: conf_used,
        calibrated_confidence: Some(conf_used),
        confidence_source: conf_src.to_string(),
    }
}

/// Complete trace emitted by V9.2 evaluation for both runtime and staged calibration.
#[derive(Debug, Clone)]
pub struct V92EvalRow {
    pub outcome: SemanticChoiceOutcome,
    pub psi_app: [f64; NUM_APPLICABILITY_FEATURES],
    pub psi_corr: [f64; NUM_CORRECTNESS_FEATURES],
    pub rerank_feats_topk: Vec<([f64; NUM_RERANKER_FEATURES], String)>,
    pub router_feats: [f64; NUM_ROUTER_FEATURES],
    pub r0_top_label: String,
    pub r0_top_desc_sha: String,
    pub r0_best_align: f64,
    pub r0_margin: f64,
    pub policy_snapshot: V92PolicySnapshot,
}

fn empty_v92_row(reason: &str, r0_top_label: String) -> V92EvalRow {
    V92EvalRow {
        outcome: SemanticChoiceOutcome {
            choice: None,
            abstained: true,
            reason: reason.to_string(),
            confidence: 0.0,
            margin: 0.0,
            missing_candidate: true,
            ambiguous: false,
            ranking: Vec::new(),
            raw_ranking: Vec::new(),
            decision_evidence: None,
        },
        psi_app: [0.0; NUM_APPLICABILITY_FEATURES],
        psi_corr: [0.0; NUM_CORRECTNESS_FEATURES],
        rerank_feats_topk: Vec::new(),
        router_feats: [0.0; NUM_ROUTER_FEATURES],
        r0_top_label,
        r0_top_desc_sha: String::new(),
        r0_best_align: 0.0,
        r0_margin: 0.0,
        policy_snapshot: V92PolicySnapshot {
            repr_structural_reason: None,
            has_duplicates: false,
            cmd_neg_conflict: false,
            max_support: 0.0,
            selected_margin: 0.0,
            p_app: 0.0,
            p_corr: 0.0,
            p_joint: 0.0,
            selected_compat_prob: 0.0,
            general_neg_contradiction: 0.0,
            role_swap_score: 0.0,
            conflict_sum: 0.0,
            q_unexplained: 1.0,
            route_mode: "empty".to_string(),
            selected_differs_from_raw_semantic: false,
        },
    }
}

/// Evaluate V9.2 candidate-conditioned decision using exact runtime semantics.
pub fn evaluate_v92_with_details(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
) -> V92EvalRow {
    if query.trim().is_empty() || candidates.is_empty() {
        return empty_v92_row("no_valid_candidate", String::new());
    }

    // Fallback cleanly to V9.1 unified policy if ablation explicitly asks for `h0_v91_fixed`
    // or if factorized heads have not yet been initialized.
    if let Some(fh) = &model.spec.factorized_heads {
        if fh.ablation_mode == "h0_v91_fixed" {
            let v91_row = evaluate_v91_with_details(model, query, candidates);
            let selected_differs = v91_row
                .outcome
                .decision_evidence
                .as_ref()
                .is_some_and(|e| e.selected_differs_from_raw_semantic);
            return V92EvalRow {
                outcome: v91_row.outcome,
                psi_app: [0.0; NUM_APPLICABILITY_FEATURES],
                psi_corr: [0.0; NUM_CORRECTNESS_FEATURES],
                rerank_feats_topk: Vec::new(),
                router_feats: [0.0; NUM_ROUTER_FEATURES],
                r0_top_label: v91_row.r0_top_label.unwrap_or_default(),
                r0_top_desc_sha: v91_row.r0_top_desc_sha,
                r0_best_align: v91_row.r0_best_align,
                r0_margin: v91_row.r0_margin,
                policy_snapshot: V92PolicySnapshot {
                    repr_structural_reason: v91_row.policy_snapshot.repr_structural_reason,
                    has_duplicates: v91_row.policy_snapshot.has_duplicates,
                    cmd_neg_conflict: v91_row.policy_snapshot.sem_cmd_neg_conflict,
                    max_support: v91_row.policy_snapshot.sem_raw_support,
                    selected_margin: v91_row.policy_snapshot.sem_margin,
                    p_app: v91_row.policy_snapshot.p_valid_sem,
                    p_corr: 1.0,
                    p_joint: v91_row.policy_snapshot.p_valid_sem,
                    selected_compat_prob: v91_row.policy_snapshot.sem_compat_prob,
                    general_neg_contradiction: 0.0,
                    role_swap_score: 0.0,
                    conflict_sum: v91_row.policy_snapshot.sem_conflict,
                    q_unexplained: v91_row.policy_snapshot.sem_unexplained,
                    route_mode: "h0_v91_fixed".to_string(),
                    selected_differs_from_raw_semantic: selected_differs,
                },
            };
        }
    }

    let r0_cands: Vec<Candidate> = candidates
        .iter()
        .map(|(l, d)| Candidate::new(l, d))
        .collect();
    let r0_out = dynamic_choice::decide(query, &r0_cands, None, &DynamicChoiceOptions::default());
    let mut r0_label_align: HashMap<&str, f64> = HashMap::with_capacity(r0_out.ranking.len());
    for rc in &r0_out.ranking {
        r0_label_align.insert(rc.label.as_str(), rc.alignment);
    }
    let mut r0_by_sha: HashMap<String, f64> = HashMap::with_capacity(candidates.len());
    for (label, desc) in candidates {
        let key = text_digest(&extract_text_features_v92(desc).normalized);
        let align = *r0_label_align.get(label.as_str()).unwrap_or(&0.0);
        r0_by_sha
            .entry(key)
            .and_modify(|v| *v = (*v).max(align))
            .or_insert(align);
    }
    let r0_best_align = r0_out.ranking.first().map(|r| r.alignment).unwrap_or(0.0);
    let r0_second_align = r0_out.ranking.get(1).map(|r| r.alignment).unwrap_or(0.0);
    let r0_margin = (r0_best_align - r0_second_align).max(0.0);
    let r0_top_label = r0_out
        .ranking
        .first()
        .map(|r| r.label.clone())
        .unwrap_or_default();
    let r0_top_desc_sha = r0_out
        .ranking
        .first()
        .and_then(|top| {
            candidates
                .iter()
                .find(|(l, _)| l == &top.label)
                .map(|(_, d)| text_digest(&extract_text_features_v92(d).normalized))
        })
        .unwrap_or_default();

    let repr_struct = extract_intent_representation(query);
    let q_ext = extract_text_features_v92(query);
    let q_enc = encode_extracted_v91(model, &q_ext, true);
    let q_prof = build_clause_polarity_profile(query);
    let q_active_asym =
        if !q_ext.active_clause.is_empty() && q_ext.active_clause != q_ext.normalized {
            let active_ext = extract_text_features_v92(&q_ext.active_clause);
            Some(encode_extracted_v91(model, &active_ext, true).asym)
        } else {
            None
        };

    let c_exts: Vec<ExtractedText> = candidates
        .iter()
        .map(|(_, d)| extract_text_features_v92(d))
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

    let mut infos: Vec<CandEvalInfo> = c_exts
        .iter()
        .enumerate()
        .map(|(idx, ce)| {
            let c_enc = encode_extracted_v91(model, ce, false);
            let c_prof = build_clause_polarity_profile(&candidates[idx].1);
            let sha = text_digest(&ce.normalized);
            let r0_align = *r0_by_sha.get(&sha).unwrap_or(&0.0);
            let (mut phi, mut extra, hadamard) = compute_pair_v91(
                model,
                &q_ext,
                &q_enc,
                q_active_asym.as_deref(),
                ce,
                &c_enc,
                &cand_df,
                doc_count,
                r0_align,
            );
            let sig = compute_structural_pair_signals(&q_prof, &c_prof, &q_enc.toks, &c_enc.toks);
            let cand_is_keep = ce.action == Some("keep_active");
            if q_ext.is_cmd_negated && !cand_is_keep {
                phi[12] = 1.0;
            }
            extra[6] = sig.general_neg_contradiction;
            extra[7] = sig.role_swap_score;

            let logit = score_logit_v91(model, &phi, &extra, hadamard);
            let compat = sigmoid(logit * model.spec.logit_temp.max(0.1) as f64);
            let role_penalty = phi[12] + phi[16] + phi[18] + phi[19] + phi[20];
            CandEvalInfo {
                cand: SemanticScoredCandidate {
                    label: candidates[idx].0.clone(),
                    description_sha256: sha,
                    raw_logit: logit,
                    compatibility_prob: compat,
                    dense_cosine: phi[1],
                    maxsim_coverage: phi[2],
                    lexical_support: phi[5],
                    role_penalty,
                    features: phi,
                },
                extra,
                sig,
                enc: c_enc,
                r0_align,
            }
        })
        .collect();

    infos.sort_by(|a, b| {
        b.cand
            .raw_logit
            .total_cmp(&a.cand.raw_logit)
            .then_with(|| a.cand.description_sha256.cmp(&b.cand.description_sha256))
            .then_with(|| a.cand.label.cmp(&b.cand.label))
    });

    let raw_semantic_ranking: Vec<SemanticScoredCandidate> =
        infos.iter().map(|i| i.cand.clone()).collect();
    let raw_best_label = raw_semantic_ranking[0].label.clone();
    let raw_best_logit = raw_semantic_ranking[0].raw_logit;
    let raw_sem_margin = raw_semantic_ranking
        .get(1)
        .map(|s| (raw_best_logit - s.raw_logit).max(0.0))
        .unwrap_or(2.0);
    let r0_agrees_raw = !r0_top_desc_sha.is_empty()
        && r0_top_desc_sha == raw_semantic_ranking[0].description_sha256;

    let router_feats = compute_router_features(
        model,
        &q_ext,
        &RouterObservation {
            r0_best_align,
            r0_margin,
            sem_top1: &infos[0].cand,
            sem_top1_extra: &infos[0].extra,
            sem_margin: raw_sem_margin,
            r0_agrees: r0_agrees_raw,
        },
    );

    let rerank_top_n = model
        .spec
        .reranker
        .as_ref()
        .map(|r| r.top_k.max(2))
        .unwrap_or(5)
        .min(infos.len());
    let mut rerank_feats_topk = Vec::with_capacity(rerank_top_n);
    for info in infos.iter().take(rerank_top_n) {
        let rf = compute_reranker_features(
            &info.cand,
            &info.extra,
            &info.sig,
            raw_best_logit,
            info.r0_align,
            r0_best_align,
        );
        rerank_feats_topk.push((rf, info.cand.label.clone()));
    }

    let fh = model.spec.factorized_heads.clone().unwrap_or_default();
    let use_reranker = match fh.ablation_mode.as_str() {
        "h4_factorized_rerank" | "h5_factorized_rerank_router" => model
            .spec
            .reranker
            .as_ref()
            .is_some_and(|r| r.enabled && r.weights.len() == NUM_RERANKER_FEATURES),
        _ => false,
    };
    let use_router = match fh.ablation_mode.as_str() {
        "h5_factorized_rerank_router" => model
            .spec
            .router
            .as_ref()
            .is_some_and(|rt| rt.enabled && rt.weights.len() == NUM_ROUTER_FEATURES),
        _ => false,
    };

    let mut route_mode = "semantic_pure".to_string();
    let mut raw_vs_rerank_delta = 0.0f64;

    if use_reranker {
        if let Some(rk) = &model.spec.reranker {
            let k_lim = rk.top_k.max(2).min(infos.len());
            for (idx, info) in infos.iter_mut().take(k_lim).enumerate() {
                let (rf, _) = &rerank_feats_topk[idx];
                let mut r_score = rk.bias;
                for (w, x) in rk.weights.iter().zip(rf.iter()) {
                    r_score += *w * *x;
                }
                info.cand.raw_logit += rk.blend_weight * r_score;
            }
            infos[..k_lim].sort_by(|a, b| {
                b.cand
                    .raw_logit
                    .total_cmp(&a.cand.raw_logit)
                    .then_with(|| a.cand.description_sha256.cmp(&b.cand.description_sha256))
                    .then_with(|| a.cand.label.cmp(&b.cand.label))
            });
            raw_vs_rerank_delta = infos[0].cand.raw_logit - raw_best_logit;
            route_mode = if infos[0].cand.label != raw_best_label {
                "reranked_top_k".to_string()
            } else {
                "semantic_rerank_confirmed".to_string()
            };
        }
    }

    if use_router {
        if let Some(rt) = &model.spec.router {
            let mut z_rt = rt.bias;
            for (w, x) in rt.weights.iter().zip(router_feats.iter()) {
                z_rt += *w * *x;
            }
            let p_lex_route = sigmoid(z_rt);
            if p_lex_route >= rt.lex_dominance_threshold {
                let gate_w = ((p_lex_route - rt.lex_dominance_threshold + 0.15)
                    / (1.0 - rt.lex_dominance_threshold + 0.15))
                    .clamp(0.0, 1.0);
                for info in infos.iter_mut() {
                    let is_r0 = !r0_top_desc_sha.is_empty()
                        && info.cand.description_sha256 == r0_top_desc_sha;
                    let lex_boost = gate_w
                        * (rt.lex_fusion_weight * info.r0_align
                            + if is_r0 && r0_best_align >= rt.override_min_r0_align {
                                rt.agree_bonus
                            } else {
                                0.0
                            });
                    info.cand.raw_logit += lex_boost;
                }
                infos.sort_by(|a, b| {
                    b.cand
                        .raw_logit
                        .total_cmp(&a.cand.raw_logit)
                        .then_with(|| a.cand.description_sha256.cmp(&b.cand.description_sha256))
                        .then_with(|| a.cand.label.cmp(&b.cand.label))
                });
                route_mode = if infos[0].cand.label != raw_best_label {
                    "router_lexical_promoted".to_string()
                } else if p_lex_route >= rt.lex_dominance_threshold {
                    "router_lexical_confirmed".to_string()
                } else {
                    route_mode
                };
            }
        }
    }

    let ranked_cands: Vec<SemanticScoredCandidate> = infos.iter().map(|i| i.cand.clone()).collect();
    let best_info = &infos[0];
    let best = &best_info.cand;
    let max_support = best
        .dense_cosine
        .max(best.maxsim_coverage)
        .max(best_info.extra[2]);

    let selected_margin = ranked_cands
        .get(1)
        .map(|c| (best.raw_logit - c.raw_logit).max(0.0))
        .unwrap_or(2.0);
    let psi_app = compute_app_features_v92(
        &ranked_cands,
        0,
        &best_info.extra,
        &best_info.sig,
        best_info.r0_align,
    );
    let psi_corr =
        compute_corr_features_internal(&infos, 0, &r0_top_desc_sha, r0_margin, raw_vs_rerank_delta);

    let z_app = compute_raw_app_logit(
        &fh.app_weights,
        fh.app_bias,
        &fh.app_cons_weights,
        fh.app_cons_bias,
        &psi_app,
        best.raw_logit,
    );
    let p_app = sigmoid(fh.app_platt_a * z_app + fh.app_platt_b).clamp(1e-6, 1.0 - 1e-6);

    let z_corr = if fh.corr_weights.len() == NUM_CORRECTNESS_FEATURES {
        let mut z = fh.corr_bias;
        for (w, x) in fh.corr_weights.iter().zip(psi_corr.iter()) {
            z += *w * *x;
        }
        z
    } else {
        selected_margin - 0.3
    };
    let p_corr = sigmoid(fh.corr_platt_a * z_corr + fh.corr_platt_b).clamp(1e-6, 1.0 - 1e-6);
    let p_joint = (p_app * p_corr).clamp(1e-6, 1.0 - 1e-6);

    let repr_structural_reason = if repr_struct.is_quoted_or_hypothetical {
        Some("quoted_or_hypothetical_abstain")
    } else if repr_struct.has_internal_contradiction {
        Some("internal_contradiction_abstain")
    } else {
        None
    };

    let selected_differs_from_raw_semantic = best.label != raw_best_label;
    let snap = V92PolicySnapshot {
        repr_structural_reason,
        has_duplicates,
        cmd_neg_conflict: best.features[12] > 0.5,
        max_support,
        selected_margin,
        p_app,
        p_corr,
        p_joint,
        selected_compat_prob: best.compatibility_prob,
        general_neg_contradiction: best_info.sig.general_neg_contradiction,
        role_swap_score: best_info.sig.role_swap_score,
        conflict_sum: (best.features[16] + best.features[18] + best.features[19]).clamp(0.0, 3.0),
        q_unexplained: best_info.extra[3],
        route_mode: route_mode.clone(),
        selected_differs_from_raw_semantic,
    };

    let decision = evaluate_v92_policy(&fh, model.spec.calibration.min_raw_support, &snap);
    let choice = if decision.accepted {
        Some(best.label.clone())
    } else {
        None
    };
    let raw_ranking = if selected_differs_from_raw_semantic {
        raw_semantic_ranking
    } else {
        Vec::new()
    };

    let breakdown = DecisionEvidenceBreakdown {
        raw_lexical_alignment: best_info.r0_align,
        raw_semantic_compatibility: best.compatibility_prob,
        applicability_prob: Some(p_app),
        selected_correctness_prob: Some(p_corr),
        calibrated_confidence: decision.calibrated_confidence,
        uncalibrated_evidence_strength: best.compatibility_prob,
        confidence_source: decision.confidence_source.clone(),
        raw_semantic_top_label: Some(raw_best_label),
        raw_semantic_margin: raw_sem_margin,
        selected_margin,
        selected_differs_from_raw_semantic,
        structural_guard_rechecked_selected: true,
        structural_detail: decision.structural_detail.map(str::to_string),
        route_mode: Some(route_mode),
    };

    V92EvalRow {
        outcome: SemanticChoiceOutcome {
            choice,
            abstained: !decision.accepted,
            reason: decision.reason,
            confidence: decision.reported_confidence,
            margin: selected_margin,
            missing_candidate: decision.missing_candidate,
            ambiguous: decision.ambiguous,
            ranking: ranked_cands,
            raw_ranking,
            decision_evidence: Some(breakdown),
        },
        psi_app,
        psi_corr,
        rerank_feats_topk,
        router_feats,
        r0_top_label,
        r0_top_desc_sha,
        r0_best_align,
        r0_margin,
        policy_snapshot: snap,
    }
}

pub(crate) fn decide_v92(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
) -> SemanticChoiceOutcome {
    evaluate_v92_with_details(model, query, candidates).outcome
}

/// Train a V9.2 contextual semantic representation (reusing the vectorized SGD core with
/// V9.2 stemming and asymmetric contextual composition initialization).
pub fn train_semantic_model_v92(
    groups: &[ContrastiveGroup],
    initial_vocab_embeddings: Option<&[(String, Vec<f32>)]>,
    dense_targets: &[DenseTeacherTarget],
    config: &SemanticTrainConfig,
) -> Result<SemanticCompilerModel> {
    let mut cfg = config.clone();
    cfg.repr_version = REPR_VERSION_V9_2;
    let model = train_semantic_model_v91(groups, initial_vocab_embeddings, dense_targets, &cfg)?;
    model.validate()?;
    Ok(model)
}

/// Binary L2-regularized logistic regression fit using deterministic Adam so both dense
/// logit/margin features and sparse contradiction/OOV indicators converge cleanly.
pub fn fit_weighted_logistic_l2(
    xs: &[Vec<f64>],
    ys: &[f64],
    sample_weights: &[f64],
    l2: f64,
    epochs: usize,
) -> (Vec<f64>, f64) {
    if xs.is_empty() || ys.len() != xs.len() {
        return (Vec::new(), 0.0);
    }
    let d = xs[0].len();
    let tot_w: f64 = sample_weights.iter().sum::<f64>().max(1e-6);

    // Weighted column standardization ensures L2 regularization applies fairly across dense logits
    // and small-magnitude structural contradiction/mismatch signals before unscaling back.
    let mut means = vec![0.0f64; d];
    for (i, x) in xs.iter().enumerate() {
        let wi = sample_weights[i];
        for (j, xj) in x.iter().enumerate() {
            means[j] += wi * xj;
        }
    }
    for mj in &mut means {
        *mj /= tot_w;
    }
    let mut vars = vec![0.0f64; d];
    for (i, x) in xs.iter().enumerate() {
        let wi = sample_weights[i];
        for (j, xj) in x.iter().enumerate() {
            let diff = xj - means[j];
            vars[j] += wi * diff * diff;
        }
    }
    let stds: Vec<f64> = vars
        .iter()
        .map(|vj| (*vj / tot_w).sqrt().max(0.05))
        .collect();
    let xs_norm: Vec<Vec<f64>> = xs
        .iter()
        .map(|x| {
            (0..d)
                .map(|j| (x[j] - means[j]) / stds[j])
                .collect::<Vec<f64>>()
        })
        .collect();

    let mut w = vec![0.0f64; d];
    let mut b = 0.0f64;
    let mut mw = vec![0.0f64; d];
    let mut vw = vec![0.0f64; d];
    let mut mb = 0.0f64;
    let mut vb = 0.0f64;
    let steps = epochs.max(480);
    let (beta1, beta2, eps, lr) = (0.9f64, 0.999f64, 1e-8f64, 0.065f64);

    for ep in 1..=steps {
        let mut gw = vec![0.0f64; d];
        let mut gb = 0.0f64;
        for (i, x) in xs_norm.iter().enumerate() {
            let mut z = b;
            for (wj, xj) in w.iter().zip(x.iter()) {
                z += wj * xj;
            }
            let p = sigmoid(z);
            let diff = (p - ys[i]) * sample_weights[i];
            gb += diff;
            for (gj, xj) in gw.iter_mut().zip(x.iter()) {
                *gj += diff * xj;
            }
        }
        let g_b = gb / tot_w;
        mb = beta1 * mb + (1.0 - beta1) * g_b;
        vb = beta2 * vb + (1.0 - beta2) * g_b * g_b;
        let b1_corr = 1.0 - beta1.powi(ep as i32);
        let b2_corr = 1.0 - beta2.powi(ep as i32);
        let mb_hat = mb / b1_corr;
        let vb_hat = vb / b2_corr;
        b = (b - lr * mb_hat / (vb_hat.sqrt() + eps)).clamp(-8.0, 8.0);

        for j in 0..d {
            let grad = (gw[j] / tot_w) + l2 * w[j];
            mw[j] = beta1 * mw[j] + (1.0 - beta1) * grad;
            vw[j] = beta2 * vw[j] + (1.0 - beta2) * grad * grad;
            let mh = mw[j] / b1_corr;
            let vh = vw[j] / b2_corr;
            w[j] = (w[j] - lr * mh / (vh.sqrt() + eps)).clamp(-8.0, 8.0);
        }
    }

    let mut w_orig = vec![0.0f64; d];
    let mut b_orig = b;
    for j in 0..d {
        w_orig[j] = w[j] / stds[j];
        b_orig -= w_orig[j] * means[j];
    }
    (w_orig, b_orig)
}

/// 1D Platt scaling fit (`sigmoid(a * z + b)`) minimizing weighted binary cross-entropy.
pub fn fit_platt_1d(logits: &[f64], ys: &[f64], sample_weights: &[f64]) -> (f64, f64) {
    if logits.is_empty() || logits.len() != ys.len() {
        return (1.0, 0.0);
    }
    let mut a = 1.0f64;
    let mut b = 0.0f64;
    let (mut ma, mut va, mut mb, mut vb) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let tot_w: f64 = sample_weights.iter().sum::<f64>().max(1e-6);
    let (beta1, beta2, eps, lr) = (0.9f64, 0.999f64, 1e-8f64, 0.05f64);
    for ep in 1..=360 {
        let mut ga = 0.0f64;
        let mut gb = 0.0f64;
        for i in 0..logits.len() {
            let p = sigmoid(a * logits[i] + b);
            let diff = (p - ys[i]) * sample_weights[i];
            ga += diff * logits[i];
            gb += diff;
        }
        let g_a = (ga / tot_w) + 1e-3 * (a - 1.0);
        let g_b = (gb / tot_w) + 1e-4 * b;
        ma = beta1 * ma + (1.0 - beta1) * g_a;
        va = beta2 * va + (1.0 - beta2) * g_a * g_a;
        mb = beta1 * mb + (1.0 - beta1) * g_b;
        vb = beta2 * vb + (1.0 - beta2) * g_b * g_b;
        let b1c = 1.0 - beta1.powi(ep);
        let b2c = 1.0 - beta2.powi(ep);
        a = (a - lr * (ma / b1c) / ((va / b2c).sqrt() + eps)).clamp(0.15, 6.0);
        b = (b - lr * (mb / b1c) / ((vb / b2c).sqrt() + eps)).clamp(-6.0, 6.0);
    }
    (a, b)
}

/// Compute Expected Calibration Error (10 equal-width bins), Brier score, and binary NLL.
pub fn compute_calibration_metrics(probs: &[f64], ys: &[f64]) -> (f64, f64, f64) {
    let n = probs.len().min(ys.len());
    if n == 0 {
        return (0.0, 0.0, 0.0);
    }
    let mut bin_sum_p = [0.0f64; 10];
    let mut bin_sum_y = [0.0f64; 10];
    let mut bin_cnt = [0usize; 10];
    let mut brier = 0.0f64;
    let mut nll = 0.0f64;

    for i in 0..n {
        let p = probs[i].clamp(1e-6, 1.0 - 1e-6);
        let y = ys[i];
        let b = ((p * 10.0) as usize).min(9);
        bin_sum_p[b] += p;
        bin_sum_y[b] += y;
        bin_cnt[b] += 1;
        brier += (p - y).powi(2);
        nll -= y * p.ln() + (1.0 - y) * (1.0 - p).ln();
    }
    let nf = n as f64;
    let mut ece = 0.0f64;
    for b in 0..10 {
        if bin_cnt[b] > 0 {
            let c = bin_cnt[b] as f64;
            ece += (c / nf) * ((bin_sum_p[b] / c) - (bin_sum_y[b] / c)).abs();
        }
    }
    (ece, brier / nf, nll / nf)
}

/// Fit the compact Top-K interaction reranker strictly on non-overlapping fit examples.
pub fn fit_compact_reranker_v92(
    model: &mut SemanticCompilerModel,
    fit_id: &[CalIdExample],
    fit_oos: &[CalOosExample],
    top_k: usize,
) -> Result<()> {
    // Temporarily evaluate with pure semantic ranker (reranker/router disabled).
    model.spec.reranker = None;
    model.spec.router = None;
    if model.spec.factorized_heads.is_none() {
        model.spec.factorized_heads = Some(FactorizedDecisionHeadsSpec {
            ablation_mode: "h3_factorized".to_string(),
            ..Default::default()
        });
    } else if let Some(fh) = &mut model.spec.factorized_heads {
        fh.ablation_mode = "h3_factorized".to_string();
    }

    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut ws = Vec::new();
    for (q, cands, gold) in fit_id {
        let row = evaluate_v92_with_details(model, q, cands);
        for (rf, lbl) in row.rerank_feats_topk.iter().take(top_k.max(2)) {
            xs.push(rf.to_vec());
            let is_pos = lbl == gold;
            ys.push(if is_pos { 1.0 } else { 0.0 });
            ws.push(if is_pos { 2.0 } else { 1.0 });
        }
    }
    for (q, cands) in fit_oos {
        let row = evaluate_v92_with_details(model, q, cands);
        for (rf, _) in row.rerank_feats_topk.iter().take(2) {
            xs.push(rf.to_vec());
            ys.push(0.0);
            ws.push(1.5);
        }
    }

    let (w, b) = fit_weighted_logistic_l2(&xs, &ys, &ws, 0.02, 220);
    model.spec.reranker = Some(CompactRerankerSpec {
        top_k: top_k.max(2),
        blend_weight: 0.65,
        weights: if w.len() == NUM_RERANKER_FEATURES {
            w
        } else {
            vec![0.0; NUM_RERANKER_FEATURES]
        },
        bias: b,
        enabled: true,
    });
    Ok(())
}

/// Fit the request-conditioned lexical-semantic router strictly on observable request statistics.
pub fn fit_router_v92(model: &mut SemanticCompilerModel, fit_id: &[CalIdExample]) -> Result<()> {
    let mut pos_xs = Vec::new();
    let mut neg_xs = Vec::new();
    let mut tie_xs = Vec::new();
    let mut tie_ys = Vec::new();

    for (q, cands, gold) in fit_id {
        let row = evaluate_v92_with_details(model, q, cands);
        let sem_top = row.outcome.ranking.first().map(|c| c.label.as_str());
        let r0_ok = row.r0_top_label == *gold;
        let sem_ok = sem_top == Some(gold.as_str());
        // Train strictly on genuine disagreement cases so tie majority cannot force negative bias.
        if r0_ok && !sem_ok {
            pos_xs.push(row.router_feats.to_vec());
        } else if sem_ok && !r0_ok {
            neg_xs.push(row.router_feats.to_vec());
        } else if r0_ok && sem_ok {
            tie_xs.push(row.router_feats.to_vec());
            tie_ys.push(0.5);
        }
    }

    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut ws = Vec::new();
    if !pos_xs.is_empty() && !neg_xs.is_empty() {
        let pos_w = ((neg_xs.len() as f64) / (pos_xs.len() as f64)).clamp(1.0, 4.0);
        for x in pos_xs {
            xs.push(x);
            ys.push(1.0);
            ws.push(pos_w);
        }
        for x in neg_xs {
            xs.push(x);
            ys.push(0.0);
            ws.push(1.0);
        }
    } else {
        for x in pos_xs {
            xs.push(x);
            ys.push(1.0);
            ws.push(2.0);
        }
        for x in neg_xs {
            xs.push(x);
            ys.push(0.0);
            ws.push(1.5);
        }
        for (x, y) in tie_xs.into_iter().zip(tie_ys) {
            xs.push(x);
            ys.push(y);
            ws.push(0.5);
        }
    }

    let (w, b) = fit_weighted_logistic_l2(&xs, &ys, &ws, 0.04, 240);
    model.spec.router = Some(LexicalSemanticRouterSpec {
        weights: if w.len() == NUM_ROUTER_FEATURES {
            w
        } else {
            vec![0.0; NUM_ROUTER_FEATURES]
        },
        bias: b,
        lex_dominance_threshold: 0.45,
        lex_fusion_weight: 2.20,
        sem_fusion_weight: 0.75,
        agree_bonus: 0.50,
        override_min_r0_align: 0.34,
        override_min_r0_margin: 0.04,
        override_max_conflict: 0.25,
        enabled: true,
    });
    Ok(())
}

/// Fit Head B (`P(valid_exists) = P_match * P_cons`) and Head C (`P(sel == gold | valid)`)
/// cleanly in two separated stages: weights learned on `fit_id` / `fit_oos`; Platt scaling and
/// thresholds fitted strictly on held-out `cal_id` / `cal_oos` for exact `target_oos_far` budget.
#[allow(clippy::too_many_arguments)]
pub fn fit_factorized_heads_staged_v92(
    model: &mut SemanticCompilerModel,
    fit_id: &[CalIdExample],
    fit_oos: &[CalOosExample],
    cal_id: &[CalIdExample],
    cal_oos: &[CalOosExample],
    target_oos_far: f64,
    ablation_mode: &str,
    use_joint_product: bool,
) -> Result<()> {
    if fit_id.is_empty() || cal_id.is_empty() {
        bail!("staged factorized head fitting requires non-empty fit and cal splits");
    }
    model.spec.repr_version = REPR_VERSION_V9_2;
    model.spec.factorized_heads = Some(FactorizedDecisionHeadsSpec {
        ablation_mode: ablation_mode.to_string(),
        ..Default::default()
    });

    // Stage 1: Collect features on `fit_id` + `fit_oos` using identical runtime pipeline.
    let mask_match = |p: &[f64; NUM_APPLICABILITY_FEATURES]| -> Vec<f64> {
        let mut v = p.to_vec();
        // Zero structural contradiction/trap slots in positive Match head to prevent censoring bias.
        for j in [7, 11, 12, 13, 14] {
            v[j] = 0.0;
        }
        v
    };
    let mask_cons = |p: &[f64; NUM_APPLICABILITY_FEATURES]| -> Vec<f64> {
        let mut v = p.to_vec();
        // Focus Consistency head on contradiction/mismatch/residual logit rather than raw bag overlap.
        for j in [2, 3, 4, 15] {
            v[j] = 0.0;
        }
        v
    };

    let mut match_x = Vec::with_capacity(fit_id.len() + fit_oos.len());
    let mut match_y = Vec::with_capacity(fit_id.len() + fit_oos.len());
    let mut match_w = Vec::with_capacity(fit_id.len() + fit_oos.len());

    let mut cons_x = Vec::with_capacity(fit_id.len() + fit_oos.len());
    let mut cons_y = Vec::with_capacity(fit_id.len() + fit_oos.len());
    let mut cons_w = Vec::with_capacity(fit_id.len() + fit_oos.len());

    let mut corr_x = Vec::with_capacity(fit_id.len());
    let mut corr_y = Vec::with_capacity(fit_id.len());
    let mut corr_w = Vec::with_capacity(fit_id.len());

    for (q, cands, gold) in fit_id {
        let row = evaluate_v92_with_details(model, q, cands);
        match_x.push(mask_match(&row.psi_app));
        match_y.push(1.0);
        match_w.push(1.0);

        cons_x.push(mask_cons(&row.psi_app));
        cons_y.push(1.0);
        cons_w.push(1.0);

        let sel_ok = row
            .outcome
            .ranking
            .first()
            .is_some_and(|c| c.label == *gold);
        corr_x.push(row.psi_corr.to_vec());
        corr_y.push(if sel_ok { 1.0 } else { 0.0 });
        corr_w.push(if sel_ok { 1.0 } else { 1.1 });
    }

    let mut oos_match_feats = Vec::new();
    let mut oos_all_match_feats = Vec::with_capacity(fit_oos.len());
    let mut oos_cons_tagged = Vec::with_capacity(fit_oos.len());
    for (q, cands) in fit_oos {
        let row = evaluate_v92_with_details(model, q, cands);
        let maxsim = row.psi_app[3];
        let r0_a = row.psi_app[5];
        let trap_sig = row.psi_app[7];
        let c_strict = row.psi_app[9];
        let q_strict = row.psi_app[10];
        let neg_contra = row.psi_app[11];
        let role_swap = row.psi_app[12];
        // Identify high-overlap / contradiction OOS traps while still passing all fit_oos
        // cleanly to Consistency head (weighted) so negative monotonicity holds without bias.
        let is_cons_trap = neg_contra >= 0.25
            || role_swap >= 0.25
            || trap_sig >= 0.06
            || (r0_a >= 0.28 && (c_strict >= 0.18 || q_strict >= 0.22))
            || (maxsim >= 0.60 && (c_strict >= 0.22 || q_strict >= 0.28));
        if !is_cons_trap {
            oos_match_feats.push(mask_match(&row.psi_app));
        }
        oos_all_match_feats.push(mask_match(&row.psi_app));
        oos_cons_tagged.push((mask_cons(&row.psi_app), is_cons_trap));
    }

    let match_negs = if oos_match_feats.is_empty() {
        &oos_all_match_feats
    } else {
        &oos_match_feats
    };
    let match_w_neg = ((fit_id.len() as f64) / (match_negs.len().max(1) as f64)).clamp(0.8, 3.0);
    for feat in match_negs {
        match_x.push(feat.clone());
        match_y.push(0.0);
        match_w.push(match_w_neg);
    }

    let cons_trap_cnt = oos_cons_tagged.iter().filter(|(_, tr)| *tr).count();
    let base_cons_w =
        ((fit_id.len() as f64) / (oos_cons_tagged.len().max(1) as f64)).clamp(0.8, 3.0);
    for (feat, is_trap) in oos_cons_tagged {
        cons_x.push(feat);
        cons_y.push(0.0);
        let w = if cons_trap_cnt > 0 {
            if is_trap {
                (base_cons_w * 1.45).clamp(1.0, 4.0)
            } else {
                (base_cons_w * 0.45).clamp(0.3, 1.5)
            }
        } else {
            base_cons_w
        };
        cons_w.push(w);
    }

    let (mut app_weights, app_bias) =
        fit_weighted_logistic_l2(&match_x, &match_y, &match_w, 0.015, 320);
    for j in [7, 11, 12, 13, 14] {
        if j < app_weights.len() {
            app_weights[j] = 0.0;
        }
    }
    let (mut app_cons_weights, app_cons_bias) =
        fit_weighted_logistic_l2(&cons_x, &cons_y, &cons_w, 0.015, 320);
    for j in [2, 3, 4, 15] {
        if j < app_cons_weights.len() {
            app_cons_weights[j] = 0.0;
        }
    }
    for j in [7, 11, 12, 13, 14] {
        if j < app_cons_weights.len() {
            app_cons_weights[j] = app_cons_weights[j].min(0.0);
        }
    }
    let (corr_weights, corr_bias) = fit_weighted_logistic_l2(&corr_x, &corr_y, &corr_w, 0.02, 320);

    // Stage 2: Held-out Platt scaling & operating threshold selection purely on `cal_id` + `cal_oos`.
    let eval_dot = |w: &[f64], b: f64, x: &[f64]| -> f64 {
        let mut z = b;
        for (wi, xi) in w.iter().zip(x.iter()) {
            z += wi * xi;
        }
        z
    };

    let mut cal_id_rows = Vec::with_capacity(cal_id.len());
    let mut cal_id_gold_ok = Vec::with_capacity(cal_id.len());
    let mut cal_app_z = Vec::with_capacity(cal_id.len() + cal_oos.len());
    let mut cal_app_y = Vec::with_capacity(cal_id.len() + cal_oos.len());
    let mut cal_app_w = Vec::with_capacity(cal_id.len() + cal_oos.len());
    let mut cal_corr_z = Vec::with_capacity(cal_id.len());
    let mut cal_corr_y = Vec::with_capacity(cal_id.len());
    let mut cal_corr_w = Vec::with_capacity(cal_id.len());

    for (q, cands, gold) in cal_id {
        let row = evaluate_v92_with_details(model, q, cands);
        let sel_ok = row
            .outcome
            .ranking
            .first()
            .is_some_and(|c| c.label == *gold);
        let az = compute_raw_app_logit(
            &app_weights,
            app_bias,
            &app_cons_weights,
            app_cons_bias,
            &row.psi_app,
            0.0,
        );
        let cz = eval_dot(&corr_weights, corr_bias, &row.psi_corr);
        cal_app_z.push(az);
        cal_app_y.push(1.0);
        cal_app_w.push(1.0);
        cal_corr_z.push(cz);
        cal_corr_y.push(if sel_ok { 1.0 } else { 0.0 });
        cal_corr_w.push(1.0);
        cal_id_rows.push((row, az, cz));
        cal_id_gold_ok.push(sel_ok);
    }

    let mut cal_oos_rows = Vec::with_capacity(cal_oos.len());
    for (q, cands) in cal_oos {
        let row = evaluate_v92_with_details(model, q, cands);
        let az = compute_raw_app_logit(
            &app_weights,
            app_bias,
            &app_cons_weights,
            app_cons_bias,
            &row.psi_app,
            0.0,
        );
        let cz = eval_dot(&corr_weights, corr_bias, &row.psi_corr);
        cal_app_z.push(az);
        cal_app_y.push(0.0);
        cal_app_w.push(1.0);
        cal_oos_rows.push((row, az, cz));
    }

    let (app_platt_a, app_platt_b) = fit_platt_1d(&cal_app_z, &cal_app_y, &cal_app_w);
    let (corr_platt_a, corr_platt_b) = fit_platt_1d(&cal_corr_z, &cal_corr_y, &cal_corr_w);

    let cal_app_probs: Vec<f64> = cal_app_z
        .iter()
        .map(|z| sigmoid(app_platt_a * z + app_platt_b))
        .collect();
    let cal_corr_probs: Vec<f64> = cal_corr_z
        .iter()
        .map(|z| sigmoid(corr_platt_a * z + corr_platt_b))
        .collect();
    let (cal_app_ece, cal_app_brier, _) = compute_calibration_metrics(&cal_app_probs, &cal_app_y);
    let (cal_corr_ece, cal_corr_brier, _) =
        compute_calibration_metrics(&cal_corr_probs, &cal_corr_y);

    let mut joint_probs = Vec::with_capacity(cal_id_rows.len() + cal_oos_rows.len());
    let mut joint_ys = Vec::with_capacity(cal_id_rows.len() + cal_oos_rows.len());
    for i in 0..cal_id_rows.len() {
        let pa = sigmoid(app_platt_a * cal_id_rows[i].1 + app_platt_b);
        let pc = sigmoid(corr_platt_a * cal_id_rows[i].2 + corr_platt_b);
        joint_probs.push(
            if ablation_mode == "h1_app_only" || ablation_mode == "h2_app_margin" {
                pa
            } else {
                pa * pc
            },
        );
        joint_ys.push(if cal_id_gold_ok[i] { 1.0 } else { 0.0 });
    }
    for &(_, az, cz) in &cal_oos_rows {
        let pa = sigmoid(app_platt_a * az + app_platt_b);
        let pc = sigmoid(corr_platt_a * cz + corr_platt_b);
        joint_probs.push(
            if ablation_mode == "h1_app_only" || ablation_mode == "h2_app_margin" {
                pa
            } else {
                pa * pc
            },
        );
        joint_ys.push(0.0);
    }
    let (cal_joint_ece, cal_joint_brier, cal_joint_nll) =
        compute_calibration_metrics(&joint_probs, &joint_ys);

    // Search threshold tuple strictly using `evaluate_v92_policy` on held-out `cal` set.
    let mut base_fh = FactorizedDecisionHeadsSpec {
        ablation_mode: ablation_mode.to_string(),
        app_weights,
        app_bias,
        app_cons_weights,
        app_cons_bias,
        app_platt_a,
        app_platt_b,
        app_threshold: 0.48,
        corr_weights,
        corr_bias,
        corr_platt_a,
        corr_platt_b,
        corr_threshold: 0.45,
        joint_threshold: 0.35,
        use_joint_product,
        min_sem_margin: 0.015,
        oof_trained: true,
        cal_app_ece,
        cal_app_brier,
        cal_corr_ece,
        cal_corr_brier,
        cal_joint_ece,
        cal_joint_brier,
        cal_joint_nll,
    };

    let make_snap = |row: &V92EvalRow, az: f64, cz: f64| -> V92PolicySnapshot {
        let pa = sigmoid(app_platt_a * az + app_platt_b).clamp(1e-6, 1.0 - 1e-6);
        let pc = sigmoid(corr_platt_a * cz + corr_platt_b).clamp(1e-6, 1.0 - 1e-6);
        let mut s = row.policy_snapshot.clone();
        s.p_app = pa;
        s.p_corr = pc;
        s.p_joint = (pa * pc).clamp(1e-6, 1.0 - 1e-6);
        s
    };
    let id_snaps: Vec<V92PolicySnapshot> = cal_id_rows
        .iter()
        .map(|(r, az, cz)| make_snap(r, *az, *cz))
        .collect();
    let oos_snaps: Vec<V92PolicySnapshot> = cal_oos_rows
        .iter()
        .map(|(r, az, cz)| make_snap(r, *az, *cz))
        .collect();

    let min_support = 0.12f64;
    let max_oos_rate = target_oos_far.clamp(0.02, 0.15);

    // Stage 2a: Select applicability cutoff purely on Head B (decoupled from Head C margin/correctness).
    let mut best_app_th = 0.54f64;
    let mut best_app_obj = f64::NEG_INFINITY;
    for &app_th in &[
        0.32, 0.38, 0.44, 0.50, 0.56, 0.62, 0.68, 0.74, 0.78, 0.82, 0.86, 0.90,
    ] {
        let tpr = (id_snaps
            .iter()
            .filter(|s| s.p_app >= app_th && s.max_support >= min_support)
            .count() as f64)
            / (id_snaps.len().max(1) as f64);
        let far_app = if oos_snaps.is_empty() {
            0.0
        } else {
            (oos_snaps
                .iter()
                .filter(|s| s.p_app >= app_th && s.max_support >= min_support)
                .count() as f64)
                / (oos_snaps.len() as f64)
        };
        let obj_app = tpr
            - 1.8 * far_app
            - if far_app > max_oos_rate + 0.03 {
                4.2 * (far_app - (max_oos_rate + 0.03))
            } else {
                0.0
            }
            - if tpr < 0.76 { 1.6 * (0.76 - tpr) } else { 0.0 };
        if obj_app > best_app_obj {
            best_app_obj = obj_app;
            best_app_th = app_th;
        }
    }

    // Stage 2b: Optimize correctness/joint cutoff cleanly at or near `best_app_th` without collapsing ID coverage.
    let app_search: Vec<f64> = vec![
        best_app_th,
        (best_app_th - 0.03).max(0.30),
        (best_app_th - 0.06).max(0.30),
        (best_app_th + 0.03).min(0.90),
    ];
    let corr_grid: &[f64] = match ablation_mode {
        "h1_app_only" | "h2_app_margin" => &[0.0],
        _ => &[0.25, 0.34, 0.42, 0.48, 0.54, 0.60],
    };
    let joint_grid: &[f64] = match (ablation_mode, use_joint_product) {
        ("h1_app_only" | "h2_app_margin", _) | (_, false) => &[0.0],
        _ => &[0.20, 0.28, 0.35, 0.42, 0.48],
    };
    let margin_grid: &[f64] = match ablation_mode {
        "h1_app_only" => &[0.0],
        _ => &[0.0, 0.012, 0.03],
    };

    let mut best_obj = f64::NEG_INFINITY;
    let mut best_tuple = (best_app_th, 0.42, 0.32, 0.012);

    for &app_th in &app_search {
        for &corr_th in corr_grid {
            for &j_th in joint_grid {
                for &m_th in margin_grid {
                    base_fh.app_threshold = app_th;
                    base_fh.corr_threshold = corr_th;
                    base_fh.joint_threshold = j_th;
                    base_fh.min_sem_margin = m_th;

                    let mut oos_fa = 0usize;
                    for s in &oos_snaps {
                        if evaluate_v92_policy(&base_fh, min_support, s).accepted {
                            oos_fa += 1;
                        }
                    }
                    let far = if oos_snaps.is_empty() {
                        0.0
                    } else {
                        (oos_fa as f64) / (oos_snaps.len() as f64)
                    };

                    let mut correct = 0usize;
                    let mut wrong = 0usize;
                    for (idx, s) in id_snaps.iter().enumerate() {
                        if evaluate_v92_policy(&base_fh, min_support, s).accepted {
                            if cal_id_gold_ok[idx] {
                                correct += 1;
                            } else {
                                wrong += 1;
                            }
                        }
                    }
                    let acc = correct + wrong;
                    let n_id = id_snaps.len().max(1) as f64;
                    let cr = (correct as f64) / n_id;
                    let cov = (acc as f64) / n_id;
                    let sel_acc = if acc > 0 {
                        (correct as f64) / (acc as f64)
                    } else {
                        0.0
                    };
                    let far_pen = if far > max_oos_rate {
                        2.8 * (far - max_oos_rate)
                    } else {
                        0.25 * far
                    };
                    let cov_pen = if cov < 0.48 { 1.4 * (0.48 - cov) } else { 0.0 };
                    let sel_term = if sel_acc >= 0.78 {
                        0.15 + 0.15 * (sel_acc - 0.78)
                    } else {
                        -0.65 * (0.78 - sel_acc)
                    };
                    let obj = cr + sel_term - 0.35 * ((wrong as f64) / n_id) - far_pen - cov_pen;
                    if obj > best_obj {
                        best_obj = obj;
                        best_tuple = (app_th, corr_th, j_th, m_th);
                    }
                }
            }
        }
    }

    base_fh.app_threshold = best_tuple.0;
    base_fh.corr_threshold = best_tuple.1;
    base_fh.joint_threshold = best_tuple.2;
    base_fh.min_sem_margin = best_tuple.3;

    model.spec.factorized_heads = Some(base_fh);
    let cal_digest = format!(
        "v92:{}:{}:{:.3}",
        ablation_mode,
        cal_id.len() + cal_oos.len(),
        target_oos_far
    );
    model.spec.calibration = SemanticCalibration {
        accept_prob: best_tuple.0,
        min_margin: best_tuple.3,
        min_raw_support: min_support,
        platt_a: app_platt_a,
        platt_b: app_platt_b,
        cal_ece: cal_joint_ece,
        cal_brier: cal_joint_brier,
        target_oos_far,
        calibration_digest: text_digest(&cal_digest),
        ..Default::default()
    };
    model.validate()?;
    Ok(())
}
