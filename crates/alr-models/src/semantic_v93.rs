//! V9.3 Contextual Neural Sequence + Cross-Attention Relation Specialist & Task-Conditioned Choice.
//!
//! Pure-Rust CPU neural inference & distillation (zero mandatory ONNX runtime).
//! Implements:
//!   1. `BiGruLayer` + token side-channels (position, negation scope, contrast pivot,
//!      modality uncertainty, IDF) encoding full token order, scope & role direction.
//!   2. Token-level `P <-> H` Cross-Attention + order-reversal covariance + unaligned
//!      novelty + symbolic structural reasoning signals into a 3-way Relation MLP
//!      (`ENTAILMENT / CONTRADICTION / NEUTRAL`).
//!   3. Analytic BPTT + AdamW multi-teacher distillation (`D1..D5` ablation ladder)
//!      supporting both contextual sequence encoding and bag-of-units ablation.
//!   4. Continuous task-conditioned `Choice` routing (`LexicalTrust`, `OpenWorldIntent`,
//!      `PropositionEntailment`) with out-of-fold per-regime calibration, Top-K
//!      relation reranking, and near-neighbor verification — with ZERO dataset IDs
//!      or language-code heuristics.

use crate::dynamic_choice::{Candidate, DynamicChoiceOptions, DynamicChoiceOutcome};
use crate::noul_v93::{
    analyze_clause_negation, content_stems, extract_pair_structural_features,
    tokenize_folded_words, NUM_STRUCTURAL_REL_FEATURES,
};
use crate::semantic_compiler::{
    extract_text_features, l2_normalize_slice, sigmoid, DecisionEvidenceBreakdown,
    SemanticChoiceOutcome, SemanticCompilerModel, SemanticScoredCandidate, REPR_VERSION_V9_3,
};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const NUM_NOUL_RELATIONS: usize = 3;
pub const NUM_TOKEN_SIDE_CHANNELS: usize = 5;
pub const MAX_SEQ_TOKENS: usize = 48;
pub const NUM_TASK_REGIMES: usize = 3;
pub const NUM_REGIME_ROUTER_FEATURES: usize = 10;
pub const NUM_CHOICE_REGIME_FEATURES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChoiceTaskRegime {
    LexicalTrust = 0,
    OpenWorldIntent = 1,
    PropositionEntailment = 2,
}

impl ChoiceTaskRegime {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LexicalTrust => "lexical_trust",
            Self::OpenWorldIntent => "open_world_intent",
            Self::PropositionEntailment => "proposition_entailment",
        }
    }

    pub fn from_index(i: usize) -> Self {
        match i {
            0 => Self::LexicalTrust,
            2 => Self::PropositionEntailment,
            _ => Self::OpenWorldIntent,
        }
    }
}

/// Deterministic Xorshift64 PRNG for repeatable weight initialization & batch shuffling.
#[derive(Debug, Clone)]
struct Rng64(u64);

impl Rng64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_uniform(&mut self) -> f32 {
        let u = (self.next_u64() >> 40) as f32 / ((1u64 << 24) as f32);
        2.0 * u - 1.0
    }
}

fn gru_sigmoid(x: f32) -> f32 {
    let xc = x.clamp(-30.0, 30.0);
    1.0 / (1.0 + (-xc).exp())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UniGruWeights {
    pub in_dim: usize,
    pub hidden: usize,
    /// `3 * hidden * in_dim` (`[z, r, n]`)
    pub w_ih: Vec<f32>,
    /// `3 * hidden * hidden` (`[z, r, n]`)
    pub w_hh: Vec<f32>,
    /// `3 * hidden`
    pub b_h: Vec<f32>,
}

impl UniGruWeights {
    fn random_init(in_dim: usize, hidden: usize, rng: &mut Rng64) -> Self {
        let scale_in = (2.0 / (in_dim + hidden).max(1) as f32).sqrt() * 0.55;
        let scale_hh = (2.0 / (2 * hidden).max(1) as f32).sqrt() * 0.55;
        let w_ih = (0..3 * hidden * in_dim)
            .map(|_| rng.next_uniform() * scale_in)
            .collect();
        let w_hh = (0..3 * hidden * hidden)
            .map(|_| rng.next_uniform() * scale_hh)
            .collect();
        let b_h = vec![0.0; 3 * hidden];
        Self {
            in_dim,
            hidden,
            w_ih,
            w_hh,
            b_h,
        }
    }

    fn validate(&self, expected_in: usize) -> Result<()> {
        if self.in_dim != expected_in {
            bail!("GRU in_dim mismatch: {} != {expected_in}", self.in_dim);
        }
        if self.hidden == 0
            || self.w_ih.len() != 3 * self.hidden * self.in_dim
            || self.w_hh.len() != 3 * self.hidden * self.hidden
            || self.b_h.len() != 3 * self.hidden
        {
            bail!("GRU tensor shape mismatch");
        }
        if self
            .w_ih
            .iter()
            .chain(self.w_hh.iter())
            .chain(self.b_h.iter())
            .any(|v| !v.is_finite())
        {
            bail!("non-finite parameter in UniGruWeights");
        }
        Ok(())
    }

    fn param_count(&self) -> usize {
        self.w_ih.len() + self.w_hh.len() + self.b_h.len()
    }

    /// Forward pass returning hidden states `[T, H]` and intermediate gate cache for BPTT.
    fn forward(&self, xs: &[f32], t_steps: usize, reverse: bool) -> (Vec<f32>, GruTrace) {
        let h_dim = self.hidden;
        let m_dim = self.in_dim;
        let mut hs = vec![0.0f32; t_steps * h_dim];
        let mut zs = vec![0.0f32; t_steps * h_dim];
        let mut rs = vec![0.0f32; t_steps * h_dim];
        let mut ns = vec![0.0f32; t_steps * h_dim];
        let mut r_prevs = vec![0.0f32; t_steps * h_dim];
        let mut h_prev = vec![0.0f32; h_dim];

        for step in 0..t_steps {
            let t = if reverse { t_steps - 1 - step } else { step };
            let x = &xs[t * m_dim..(t + 1) * m_dim];
            let out_base = t * h_dim;

            for g in 0..h_dim {
                // z gate
                let mut acc_z = self.b_h[g];
                let w_iz_row = &self.w_ih[g * m_dim..(g + 1) * m_dim];
                let w_hz_row = &self.w_hh[g * h_dim..(g + 1) * h_dim];
                for k in 0..m_dim {
                    acc_z += w_iz_row[k] * x[k];
                }
                for k in 0..h_dim {
                    acc_z += w_hz_row[k] * h_prev[k];
                }
                zs[out_base + g] = gru_sigmoid(acc_z);

                // r gate
                let r_row = h_dim + g;
                let mut acc_r = self.b_h[r_row];
                let w_ir_row = &self.w_ih[r_row * m_dim..(r_row + 1) * m_dim];
                let w_hr_row = &self.w_hh[r_row * h_dim..(r_row + 1) * h_dim];
                for k in 0..m_dim {
                    acc_r += w_ir_row[k] * x[k];
                }
                for k in 0..h_dim {
                    acc_r += w_hr_row[k] * h_prev[k];
                }
                let r_val = gru_sigmoid(acc_r);
                rs[out_base + g] = r_val;
                r_prevs[out_base + g] = r_val * h_prev[g];
            }

            for g in 0..h_dim {
                let n_row = 2 * h_dim + g;
                let mut acc_n = self.b_h[n_row];
                let w_in_row = &self.w_ih[n_row * m_dim..(n_row + 1) * m_dim];
                let w_hn_row = &self.w_hh[n_row * h_dim..(n_row + 1) * h_dim];
                for k in 0..m_dim {
                    acc_n += w_in_row[k] * x[k];
                }
                for k in 0..h_dim {
                    acc_n += w_hn_row[k] * r_prevs[out_base + k];
                }
                let n_val = acc_n.clamp(-20.0, 20.0).tanh();
                ns[out_base + g] = n_val;
                let z_val = zs[out_base + g];
                hs[out_base + g] = (1.0 - z_val) * n_val + z_val * h_prev[g];
            }
            h_prev.copy_from_slice(&hs[out_base..out_base + h_dim]);
        }

        let trace = GruTrace {
            hs: hs.clone(),
            zs,
            rs,
            ns,
            r_prevs,
        };
        (hs, trace)
    }

    fn backward(
        &self,
        xs: &[f32],
        t_steps: usize,
        reverse: bool,
        trace: &GruTrace,
        grad_hs: &[f32],
        grads: &mut UniGruWeights,
    ) {
        let h_dim = self.hidden;
        let m_dim = self.in_dim;
        let mut dh_next = vec![0.0f32; h_dim];

        for rev_step in (0..t_steps).rev() {
            let t = if reverse {
                t_steps - 1 - rev_step
            } else {
                rev_step
            };
            let prev_t = if reverse {
                t.checked_add(1).filter(|&p| p < t_steps)
            } else {
                t.checked_sub(1)
            };
            let base = t * h_dim;
            let x = &xs[t * m_dim..(t + 1) * m_dim];

            let mut dh = vec![0.0f32; h_dim];
            let mut da_n = vec![0.0f32; h_dim];
            let mut da_z = vec![0.0f32; h_dim];
            let mut d_rprev = vec![0.0f32; h_dim];

            for g in 0..h_dim {
                dh[g] = grad_hs[base + g] + dh_next[g];
                let z = trace.zs[base + g];
                let n = trace.ns[base + g];
                let h_prev_g = prev_t.map(|p| trace.hs[p * h_dim + g]).unwrap_or(0.0);
                let dn = dh[g] * (1.0 - z);
                da_n[g] = dn * (1.0 - n * n);
                let dz = dh[g] * (h_prev_g - n);
                da_z[g] = dz * z * (1.0 - z);
            }

            // Backprop da_n -> d_rprev and grads for W_ih[n], W_hh[n], b_h[n]
            for (g, &grad_val) in da_n.iter().enumerate().take(h_dim) {
                let n_row = 2 * h_dim + g;
                grads.b_h[n_row] += grad_val;
                let gw_ih = &mut grads.w_ih[n_row * m_dim..(n_row + 1) * m_dim];
                for k in 0..m_dim {
                    gw_ih[k] += grad_val * x[k];
                }
                let gw_hh = &mut grads.w_hh[n_row * h_dim..(n_row + 1) * h_dim];
                let w_hn = &self.w_hh[n_row * h_dim..(n_row + 1) * h_dim];
                for k in 0..h_dim {
                    gw_hh[k] += grad_val * trace.r_prevs[base + k];
                    d_rprev[k] += grad_val * w_hn[k];
                }
            }

            let mut dh_prev_new = vec![0.0f32; h_dim];
            for g in 0..h_dim {
                let h_prev_g = prev_t.map(|p| trace.hs[p * h_dim + g]).unwrap_or(0.0);
                let r = trace.rs[base + g];
                let z = trace.zs[base + g];
                let da_r = d_rprev[g] * h_prev_g * r * (1.0 - r);

                dh_prev_new[g] += dh[g] * z + d_rprev[g] * r;

                // z weights
                grads.b_h[g] += da_z[g];
                let gw_iz = &mut grads.w_ih[g * m_dim..(g + 1) * m_dim];
                for k in 0..m_dim {
                    gw_iz[k] += da_z[g] * x[k];
                }
                let gw_hz = &mut grads.w_hh[g * h_dim..(g + 1) * h_dim];
                let w_hz = &self.w_hh[g * h_dim..(g + 1) * h_dim];
                for k in 0..h_dim {
                    let hp = prev_t.map(|p| trace.hs[p * h_dim + k]).unwrap_or(0.0);
                    gw_hz[k] += da_z[g] * hp;
                    dh_prev_new[k] += da_z[g] * w_hz[k];
                }

                // r weights
                let r_row = h_dim + g;
                grads.b_h[r_row] += da_r;
                let gw_ir = &mut grads.w_ih[r_row * m_dim..(r_row + 1) * m_dim];
                for k in 0..m_dim {
                    gw_ir[k] += da_r * x[k];
                }
                let gw_hr = &mut grads.w_hh[r_row * h_dim..(r_row + 1) * h_dim];
                let w_hr = &self.w_hh[r_row * h_dim..(r_row + 1) * h_dim];
                for k in 0..h_dim {
                    let hp = prev_t.map(|p| trace.hs[p * h_dim + k]).unwrap_or(0.0);
                    gw_hr[k] += da_r * hp;
                    dh_prev_new[k] += da_r * w_hr[k];
                }
            }
            dh_next = dh_prev_new;
        }
    }
}

#[derive(Debug, Clone)]
struct GruTrace {
    hs: Vec<f32>,
    zs: Vec<f32>,
    rs: Vec<f32>,
    ns: Vec<f32>,
    r_prevs: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelationMlpSpec {
    pub in_dim: usize,
    pub hidden_dim: usize,
    /// `hidden_dim * in_dim`
    pub w1: Vec<f32>,
    pub b1: Vec<f32>,
    /// `NUM_NOUL_RELATIONS * hidden_dim`
    pub w2: Vec<f32>,
    pub b2: Vec<f32>,
}

impl RelationMlpSpec {
    fn random_init(in_dim: usize, hidden_dim: usize, rng: &mut Rng64) -> Self {
        let s1 = (2.0 / (in_dim + hidden_dim).max(1) as f32).sqrt() * 0.7;
        let s2 = (2.0 / (hidden_dim + NUM_NOUL_RELATIONS).max(1) as f32).sqrt() * 0.7;
        Self {
            in_dim,
            hidden_dim,
            w1: (0..hidden_dim * in_dim)
                .map(|_| rng.next_uniform() * s1)
                .collect(),
            b1: vec![0.0; hidden_dim],
            w2: (0..NUM_NOUL_RELATIONS * hidden_dim)
                .map(|_| rng.next_uniform() * s2)
                .collect(),
            b2: vec![0.0; NUM_NOUL_RELATIONS],
        }
    }

    fn validate(&self, expected_in: usize) -> Result<()> {
        if self.in_dim != expected_in
            || self.hidden_dim == 0
            || self.w1.len() != self.hidden_dim * self.in_dim
            || self.b1.len() != self.hidden_dim
            || self.w2.len() != NUM_NOUL_RELATIONS * self.hidden_dim
            || self.b2.len() != NUM_NOUL_RELATIONS
        {
            bail!("RelationMlpSpec shape mismatch");
        }
        if self
            .w1
            .iter()
            .chain(self.b1.iter())
            .chain(self.w2.iter())
            .chain(self.b2.iter())
            .any(|v| !v.is_finite())
        {
            bail!("non-finite parameter in RelationMlpSpec");
        }
        Ok(())
    }

    fn param_count(&self) -> usize {
        self.w1.len() + self.b1.len() + self.w2.len() + self.b2.len()
    }

    fn forward(&self, x: &[f32]) -> ([f32; NUM_NOUL_RELATIONS], Vec<f32>) {
        let mut h = vec![0.0f32; self.hidden_dim];
        for (i, h_out) in h.iter_mut().enumerate().take(self.hidden_dim) {
            let row = &self.w1[i * self.in_dim..(i + 1) * self.in_dim];
            let mut z = self.b1[i];
            for (w, v) in row.iter().zip(x.iter()) {
                z += *w * *v;
            }
            *h_out = z.clamp(-18.0, 18.0).tanh();
        }
        let mut logits = [0.0f32; NUM_NOUL_RELATIONS];
        for (c, out) in logits.iter_mut().enumerate() {
            let row = &self.w2[c * self.hidden_dim..(c + 1) * self.hidden_dim];
            let mut z = self.b2[c];
            for (w, v) in row.iter().zip(h.iter()) {
                z += *w * *v;
            }
            *out = z;
        }
        (logits, h)
    }

    fn backward(
        &self,
        x: &[f32],
        h: &[f32],
        grad_logits: [f32; NUM_NOUL_RELATIONS],
        grads: &mut RelationMlpSpec,
    ) -> Vec<f32> {
        let mut grad_h = vec![0.0f32; self.hidden_dim];
        for (c, &gl) in grad_logits.iter().enumerate() {
            grads.b2[c] += gl;
            let gw2 = &mut grads.w2[c * self.hidden_dim..(c + 1) * self.hidden_dim];
            let w2 = &self.w2[c * self.hidden_dim..(c + 1) * self.hidden_dim];
            for i in 0..self.hidden_dim {
                gw2[i] += gl * h[i];
                grad_h[i] += gl * w2[i];
            }
        }
        let mut grad_x = vec![0.0f32; self.in_dim];
        for i in 0..self.hidden_dim {
            let dz = grad_h[i] * (1.0 - h[i] * h[i]);
            grads.b1[i] += dz;
            let gw1 = &mut grads.w1[i * self.in_dim..(i + 1) * self.in_dim];
            let w1 = &self.w1[i * self.in_dim..(i + 1) * self.in_dim];
            for k in 0..self.in_dim {
                gw1[k] += dz * x[k];
                grad_x[k] += dz * w1[k];
            }
        }
        grad_x
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceRegimeHeadSpec {
    pub regime: ChoiceTaskRegime,
    pub weights: Vec<f32>,
    pub bias: f32,
    pub platt_a: f64,
    pub platt_b: f64,
    pub accept_threshold: f64,
    pub min_margin: f64,
    pub min_rel_entail_diff: f64,
}

impl Default for ChoiceRegimeHeadSpec {
    fn default() -> Self {
        Self {
            regime: ChoiceTaskRegime::OpenWorldIntent,
            weights: vec![0.0; NUM_CHOICE_REGIME_FEATURES],
            bias: 0.0,
            platt_a: 1.0,
            platt_b: 0.0,
            accept_threshold: 0.50,
            min_margin: 0.015,
            min_rel_entail_diff: -0.5,
        }
    }
}

/// Complete V9.3 neural relation & task-conditioned Choice spec serialized inside `ALRSR1`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticV93Spec {
    pub subversion: u32,
    pub use_sequence_encoder: bool,
    pub token_dim: usize,
    pub seq_hidden: usize,
    pub attn_dim: usize,
    pub ctx_dim: usize,
    pub rel_in_dim: usize,
    pub gru_fwd: Option<UniGruWeights>,
    pub gru_bwd: Option<UniGruWeights>,
    /// Attention pooling vector `[ctx_dim]`
    pub pool_u: Vec<f32>,
    /// Cross-attention projections `[attn_dim * ctx_dim]`
    pub xattn_wq: Vec<f32>,
    pub xattn_wk: Vec<f32>,
    pub rel_mlp: RelationMlpSpec,
    pub rel_temperature: f32,
    pub noul_balanced_entail_thr: f64,
    pub noul_balanced_contra_thr: f64,
    pub noul_balanced_margin: f64,
    /// Continuous 3-regime task router (`NUM_TASK_REGIMES * NUM_REGIME_ROUTER_FEATURES`).
    pub router_weights: Vec<f32>,
    pub router_bias: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub router_means: Vec<f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub router_stds: Vec<f32>,
    pub rerank_rel_weight: f64,
    pub regimes: Vec<ChoiceRegimeHeadSpec>,
    pub teacher_id: String,
}

impl SemanticV93Spec {
    pub fn relation_input_dim_for_subversion(
        subversion: u32,
        use_seq: bool,
        token_dim: usize,
        seq_hidden: usize,
    ) -> (usize, usize) {
        let ctx_dim = if use_seq { 2 * seq_hidden } else { token_dim };
        let rel_in_dim = if use_seq {
            let skip = if subversion >= 2 {
                4 * token_dim + 1
            } else {
                0
            };
            skip + 6 * ctx_dim + 4 + NUM_STRUCTURAL_REL_FEATURES
        } else {
            4 * ctx_dim + 2 + NUM_STRUCTURAL_REL_FEATURES
        };
        (ctx_dim, rel_in_dim)
    }

    pub fn relation_input_dim(
        use_seq: bool,
        token_dim: usize,
        seq_hidden: usize,
    ) -> (usize, usize) {
        Self::relation_input_dim_for_subversion(2, use_seq, token_dim, seq_hidden)
    }

    pub fn random_init(
        use_seq: bool,
        token_dim: usize,
        seq_hidden: usize,
        attn_dim: usize,
        mlp_hidden: usize,
        seed: u64,
        teacher_id: &str,
    ) -> Self {
        let mut rng = Rng64::new(seed);
        let in_dim = token_dim + NUM_TOKEN_SIDE_CHANNELS;
        let (ctx_dim, rel_in_dim) = Self::relation_input_dim(use_seq, token_dim, seq_hidden);

        let (gru_fwd, gru_bwd) = if use_seq {
            (
                Some(UniGruWeights::random_init(in_dim, seq_hidden, &mut rng)),
                Some(UniGruWeights::random_init(in_dim, seq_hidden, &mut rng)),
            )
        } else {
            (None, None)
        };

        let attn_scale = (2.0 / (ctx_dim + attn_dim).max(1) as f32).sqrt() * 0.5;
        let pool_u = (0..ctx_dim).map(|_| rng.next_uniform() * 0.25).collect();
        let xattn_wq = if use_seq {
            (0..attn_dim * ctx_dim)
                .map(|_| rng.next_uniform() * attn_scale)
                .collect()
        } else {
            Vec::new()
        };
        let xattn_wk = if use_seq {
            (0..attn_dim * ctx_dim)
                .map(|_| rng.next_uniform() * attn_scale)
                .collect()
        } else {
            Vec::new()
        };

        let rel_mlp = RelationMlpSpec::random_init(rel_in_dim, mlp_hidden, &mut rng);

        // Sensible continuous default task router prior (refined on training Choice pools).
        let regimes = vec![
            ChoiceRegimeHeadSpec {
                regime: ChoiceTaskRegime::LexicalTrust,
                ..Default::default()
            },
            ChoiceRegimeHeadSpec {
                regime: ChoiceTaskRegime::OpenWorldIntent,
                ..Default::default()
            },
            ChoiceRegimeHeadSpec {
                regime: ChoiceTaskRegime::PropositionEntailment,
                ..Default::default()
            },
        ];

        Self {
            subversion: 2,
            use_sequence_encoder: use_seq,
            token_dim,
            seq_hidden,
            attn_dim,
            ctx_dim,
            rel_in_dim,
            gru_fwd,
            gru_bwd,
            pool_u,
            xattn_wq,
            xattn_wk,
            rel_mlp,
            rel_temperature: 1.0,
            noul_balanced_entail_thr: 0.54,
            noul_balanced_contra_thr: 0.52,
            noul_balanced_margin: 0.12,
            router_weights: vec![0.0; NUM_TASK_REGIMES * NUM_REGIME_ROUTER_FEATURES],
            router_bias: vec![0.0; NUM_TASK_REGIMES],
            router_means: vec![0.0; NUM_REGIME_ROUTER_FEATURES],
            router_stds: vec![1.0; NUM_REGIME_ROUTER_FEATURES],
            rerank_rel_weight: 0.0,
            regimes,
            teacher_id: teacher_id.to_string(),
        }
    }

    pub fn validate(&self, expected_token_dim: usize) -> Result<()> {
        if self.token_dim != expected_token_dim {
            bail!(
                "SemanticV93Spec token_dim {} != model dim {expected_token_dim}",
                self.token_dim
            );
        }
        let in_dim = self.token_dim + NUM_TOKEN_SIDE_CHANNELS;
        let (exp_ctx, exp_rel_in) = Self::relation_input_dim_for_subversion(
            self.subversion,
            self.use_sequence_encoder,
            self.token_dim,
            self.seq_hidden,
        );
        if self.ctx_dim != exp_ctx || self.rel_in_dim != exp_rel_in {
            bail!("SemanticV93Spec derived dim mismatch");
        }
        if self.use_sequence_encoder {
            let fwd = self
                .gru_fwd
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("missing gru_fwd"))?;
            let bwd = self
                .gru_bwd
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("missing gru_bwd"))?;
            fwd.validate(in_dim)?;
            bwd.validate(in_dim)?;
            if self.pool_u.len() != self.ctx_dim
                || self.xattn_wq.len() != self.attn_dim * self.ctx_dim
                || self.xattn_wk.len() != self.attn_dim * self.ctx_dim
            {
                bail!("SemanticV93Spec attention matrix mismatch");
            }
        }
        self.rel_mlp.validate(self.rel_in_dim)?;
        if !self.rel_temperature.is_finite() || self.rel_temperature <= 0.0 {
            bail!("invalid rel_temperature");
        }
        if !self.router_weights.is_empty()
            && self.router_weights.len() != NUM_TASK_REGIMES * NUM_REGIME_ROUTER_FEATURES
        {
            bail!("router_weights shape mismatch");
        }
        if !self.router_bias.is_empty() && self.router_bias.len() != NUM_TASK_REGIMES {
            bail!("router_bias shape mismatch");
        }
        if !self.router_means.is_empty() && self.router_means.len() != NUM_REGIME_ROUTER_FEATURES {
            bail!("router_means shape mismatch");
        }
        if !self.router_stds.is_empty() && self.router_stds.len() != NUM_REGIME_ROUTER_FEATURES {
            bail!("router_stds shape mismatch");
        }
        for rh in &self.regimes {
            if rh.weights.len() != NUM_CHOICE_REGIME_FEATURES {
                bail!("ChoiceRegimeHeadSpec weights mismatch");
            }
            if !rh.bias.is_finite()
                || !rh.platt_a.is_finite()
                || !rh.platt_b.is_finite()
                || !rh.accept_threshold.is_finite()
                || !rh.min_margin.is_finite()
                || !rh.min_rel_entail_diff.is_finite()
                || rh.weights.iter().any(|w| !w.is_finite())
            {
                bail!("non-finite ChoiceRegimeHeadSpec parameter");
            }
        }
        if self
            .pool_u
            .iter()
            .chain(&self.xattn_wq)
            .chain(&self.xattn_wk)
            .chain(&self.router_weights)
            .chain(&self.router_bias)
            .chain(&self.router_means)
            .chain(&self.router_stds)
            .any(|v| !v.is_finite())
            || [
                self.noul_balanced_entail_thr,
                self.noul_balanced_contra_thr,
                self.noul_balanced_margin,
                self.rerank_rel_weight,
            ]
            .iter()
            .any(|v| !v.is_finite())
        {
            bail!("non-finite V9.3 relation or router parameter");
        }
        // Optional serialized tensors must be valid even when inactive.
        if !self.use_sequence_encoder {
            for gru in [&self.gru_fwd, &self.gru_bwd].into_iter().flatten() {
                gru.validate(in_dim)?;
            }
        }
        Ok(())
    }

    pub fn weight_ram_bytes(&self) -> usize {
        let mut f32_count = self.pool_u.len()
            + self.xattn_wq.len()
            + self.xattn_wk.len()
            + self.rel_mlp.param_count()
            + self.router_weights.len()
            + self.router_bias.len()
            + self.router_means.len()
            + self.router_stds.len()
            + 1;
        if let Some(g) = &self.gru_fwd {
            f32_count += g.param_count();
        }
        if let Some(g) = &self.gru_bwd {
            f32_count += g.param_count();
        }
        let mut f64_count = 4;
        for rh in &self.regimes {
            f32_count += rh.weights.len() + 1;
            f64_count += 5;
        }
        f32_count * std::mem::size_of::<f32>() + f64_count * std::mem::size_of::<f64>()
    }
}

fn softmax3(logits: [f32; 3], temp: f32) -> [f64; 3] {
    let t = temp.max(0.05) as f64;
    let z0 = logits[0] as f64 / t;
    let z1 = logits[1] as f64 / t;
    let z2 = logits[2] as f64 / t;
    let m = z0.max(z1).max(z2);
    let e0 = (z0 - m).exp();
    let e1 = (z1 - m).exp();
    let e2 = (z2 - m).exp();
    let s = (e0 + e1 + e2).max(1e-12);
    [e0 / s, e1 / s, e2 / s]
}

const CONTRAST_MARKERS: &[&str] = &[
    "but",
    "however",
    "although",
    "though",
    "actually",
    "instead",
    "correction",
    "mas",
    "porem",
    "contudo",
    "entretanto",
    "embora",
    "na",
    "verdade",
    "retificando",
    "agora",
];

const UNCERTAIN_PARTICLES: &[&str] = &[
    "if",
    "unless",
    "suppose",
    "maybe",
    "might",
    "possibly",
    "would",
    "could",
    "allegedly",
    "unconfirmed",
    "se",
    "caso",
    "talvez",
    "possivelmente",
    "teria",
    "fosse",
    "aparentemente",
];

/// Build `[T, token_dim + 5]` input sequence tensor + sequence length + normalized pooled vector.
fn encode_sequence_inputs(
    model: &SemanticCompilerModel,
    text: &str,
) -> (Vec<f32>, usize, Vec<f32>) {
    let ext = extract_text_features(text);
    let d = model.spec.dim;
    let m = d + NUM_TOKEN_SIDE_CHANNELS;
    let words = tokenize_folded_words(text);
    let has_clause_uncert = words
        .iter()
        .any(|w| UNCERTAIN_PARTICLES.contains(&w.as_str()));

    if ext.raw_units.is_empty() {
        return (vec![0.0; m], 1, vec![0.0; d]);
    }

    let n = ext.raw_units.len().min(MAX_SEQ_TOKENS);
    let mut xs = vec![0.0f32; n * m];
    let mut pooled = vec![0.0f32; d];
    let mut tmp = vec![0.0f32; d];
    let mut seen_contrast = false;

    for (t, unit) in ext.raw_units.iter().take(n).enumerate() {
        let w = model.lookup_unit_vec(unit, &mut tmp);
        let row = &mut xs[t * m..(t + 1) * m];
        row[..d].copy_from_slice(&tmp);

        let sign_w = if unit.negated { -0.45 * w } else { w };
        for (di, dst) in pooled.iter_mut().enumerate() {
            *dst += tmp[di] * sign_w;
        }

        if CONTRAST_MARKERS.contains(&unit.token.as_str()) {
            seen_contrast = true;
        }
        row[d] = if n <= 1 {
            0.0
        } else {
            (t as f32 / (n - 1) as f32) - 0.5
        };
        row[d + 1] = if unit.negated { -1.0 } else { 1.0 };
        row[d + 2] = if seen_contrast { 1.0 } else { 0.0 };
        row[d + 3] = if has_clause_uncert { 1.0 } else { 0.0 };
        row[d + 4] = (w / 5.0).clamp(0.0, 1.5);
    }
    l2_normalize_slice(&mut pooled);
    (xs, n, pooled)
}

#[derive(Debug, Clone)]
struct NeuralForwardCache {
    p_xs: Vec<f32>,
    p_len: usize,
    h_xs: Vec<f32>,
    h_len: usize,
    p_fwd_trace: Option<GruTrace>,
    p_bwd_trace: Option<GruTrace>,
    h_fwd_trace: Option<GruTrace>,
    h_bwd_trace: Option<GruTrace>,
    p_ctx: Vec<f32>,
    h_ctx: Vec<f32>,
    p_alpha: Vec<f32>,
    h_alpha: Vec<f32>,
    p_pool: Vec<f32>,
    h_pool: Vec<f32>,
    b_attn: Vec<f32>,
    h_aligned: Vec<f32>,
    p_queries: Vec<f32>,
    h_keys: Vec<f32>,
    rel_in: Vec<f32>,
    mlp_hidden: Vec<f32>,
    logits: [f32; 3],
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| *x * *y).sum()
}

fn matmul_vec(mat: &[f32], rows: usize, cols: usize, x: &[f32]) -> Vec<f32> {
    let mut out = vec![0.0f32; rows];
    for r in 0..rows {
        let row = &mat[r * cols..(r + 1) * cols];
        out[r] = dot(row, x);
    }
    out
}

fn forward_relation_neural(
    v93: &SemanticV93Spec,
    model: &SemanticCompilerModel,
    premise: &str,
    hypothesis: &str,
) -> NeuralForwardCache {
    let (p_xs, p_len, p_bow) = encode_sequence_inputs(model, premise);
    let (h_xs, h_len, h_bow) = encode_sequence_inputs(model, hypothesis);
    let e5_cos = dot(&p_bow, &h_bow).clamp(-1.0, 1.0);
    let struct_feats = extract_pair_structural_features(premise, hypothesis);

    if !v93.use_sequence_encoder {
        let c_dim = v93.ctx_dim;
        let mut rel_in = Vec::with_capacity(v93.rel_in_dim);
        rel_in.extend_from_slice(&p_bow);
        rel_in.extend_from_slice(&h_bow);
        for d in 0..c_dim {
            rel_in.push(p_bow[d] * h_bow[d]);
        }
        for d in 0..c_dim {
            let diff = p_bow[d] - h_bow[d];
            rel_in.push((diff * diff + 1e-4).sqrt());
        }
        let p_neg = if analyze_clause_negation(premise) {
            -1.0f32
        } else {
            1.0f32
        };
        let h_neg = if analyze_clause_negation(hypothesis) {
            -1.0f32
        } else {
            1.0f32
        };
        rel_in.push(e5_cos);
        rel_in.push(p_neg * h_neg);
        for &sf in &struct_feats {
            rel_in.push(sf as f32);
        }
        let (logits, mlp_hidden) = v93.rel_mlp.forward(&rel_in);
        return NeuralForwardCache {
            p_xs,
            p_len,
            h_xs,
            h_len,
            p_fwd_trace: None,
            p_bwd_trace: None,
            h_fwd_trace: None,
            h_bwd_trace: None,
            p_ctx: p_bow.clone(),
            h_ctx: h_bow.clone(),
            p_alpha: vec![1.0],
            h_alpha: vec![1.0],
            p_pool: p_bow,
            h_pool: h_bow,
            b_attn: Vec::new(),
            h_aligned: Vec::new(),
            p_queries: Vec::new(),
            h_keys: Vec::new(),
            rel_in,
            mlp_hidden,
            logits,
        };
    }

    let fwd = v93.gru_fwd.as_ref().expect("validated gru_fwd");
    let bwd = v93.gru_bwd.as_ref().expect("validated gru_bwd");
    let h_dim = v93.seq_hidden;
    let c_dim = v93.ctx_dim;
    let k_dim = v93.attn_dim;

    let (p_hf, p_tf) = fwd.forward(&p_xs, p_len, false);
    let (p_hb, p_tb) = bwd.forward(&p_xs, p_len, true);
    let (h_hf, h_tf) = fwd.forward(&h_xs, h_len, false);
    let (h_hb, h_tb) = bwd.forward(&h_xs, h_len, true);

    let mut p_ctx = vec![0.0f32; p_len * c_dim];
    for t in 0..p_len {
        p_ctx[t * c_dim..t * c_dim + h_dim].copy_from_slice(&p_hf[t * h_dim..(t + 1) * h_dim]);
        p_ctx[t * c_dim + h_dim..(t + 1) * c_dim]
            .copy_from_slice(&p_hb[t * h_dim..(t + 1) * h_dim]);
    }
    let mut h_ctx = vec![0.0f32; h_len * c_dim];
    for t in 0..h_len {
        h_ctx[t * c_dim..t * c_dim + h_dim].copy_from_slice(&h_hf[t * h_dim..(t + 1) * h_dim]);
        h_ctx[t * c_dim + h_dim..(t + 1) * c_dim]
            .copy_from_slice(&h_hb[t * h_dim..(t + 1) * h_dim]);
    }

    // Attention pooling over P & H
    let pool_scale = 1.0 / (c_dim as f32).sqrt().max(1.0);
    let p_scores: Vec<f32> = (0..p_len)
        .map(|i| dot(&p_ctx[i * c_dim..(i + 1) * c_dim], &v93.pool_u) * pool_scale)
        .collect();
    let p_alpha = softmax_vec(&p_scores);
    let mut p_pool = vec![0.0f32; c_dim];
    for i in 0..p_len {
        let a = p_alpha[i];
        let row = &p_ctx[i * c_dim..(i + 1) * c_dim];
        for (dst, val) in p_pool.iter_mut().zip(row.iter()) {
            *dst += a * *val;
        }
    }

    let h_scores: Vec<f32> = (0..h_len)
        .map(|j| dot(&h_ctx[j * c_dim..(j + 1) * c_dim], &v93.pool_u) * pool_scale)
        .collect();
    let h_alpha = softmax_vec(&h_scores);
    let mut h_pool = vec![0.0f32; c_dim];
    for j in 0..h_len {
        let a = h_alpha[j];
        let row = &h_ctx[j * c_dim..(j + 1) * c_dim];
        for (dst, val) in h_pool.iter_mut().zip(row.iter()) {
            *dst += a * *val;
        }
    }

    // Cross-attention H <- P (`b_attn[j, i]` = how much premise token `i` explains hyp token `j`)
    let mut p_queries = vec![0.0f32; p_len * k_dim];
    for i in 0..p_len {
        let qv = matmul_vec(
            &v93.xattn_wq,
            k_dim,
            c_dim,
            &p_ctx[i * c_dim..(i + 1) * c_dim],
        );
        p_queries[i * k_dim..(i + 1) * k_dim].copy_from_slice(&qv);
    }
    let mut h_keys = vec![0.0f32; h_len * k_dim];
    for j in 0..h_len {
        let kv = matmul_vec(
            &v93.xattn_wk,
            k_dim,
            c_dim,
            &h_ctx[j * c_dim..(j + 1) * c_dim],
        );
        h_keys[j * k_dim..(j + 1) * k_dim].copy_from_slice(&kv);
    }

    let k_scale = 1.0 / (k_dim as f32).sqrt().max(1.0);
    let mut b_attn = vec![0.0f32; h_len * p_len];
    let mut h_aligned = vec![0.0f32; h_len * c_dim];
    let mut xattn_diff = vec![0.0f32; c_dim];
    let mut xattn_had = vec![0.0f32; c_dim];
    let mut max_gap = 0.0f32;
    let mut agree_sum = 0.0f32;
    let mut exp_p_positions = vec![0.0f32; h_len];
    let inv_th = 1.0 / (h_len as f32).max(1.0);

    for j in 0..h_len {
        let kj = &h_keys[j * k_dim..(j + 1) * k_dim];
        let mut s_j = vec![0.0f32; p_len];
        for i in 0..p_len {
            let qi = &p_queries[i * k_dim..(i + 1) * k_dim];
            s_j[i] = dot(qi, kj) * k_scale;
        }
        let weights = softmax_vec(&s_j);
        b_attn[j * p_len..(j + 1) * p_len].copy_from_slice(&weights);

        let aligned_j = &mut h_aligned[j * c_dim..(j + 1) * c_dim];
        let mut exp_pos = 0.0f32;
        for i in 0..p_len {
            let w = weights[i];
            let pi_vec = &p_ctx[i * c_dim..(i + 1) * c_dim];
            for d in 0..c_dim {
                aligned_j[d] += w * pi_vec[d];
            }
            let norm_i = if p_len <= 1 {
                0.0
            } else {
                (i as f32 / (p_len - 1) as f32) - 0.5
            };
            exp_pos += w * norm_i;
        }
        exp_p_positions[j] = exp_pos;

        let hj = &h_ctx[j * c_dim..(j + 1) * c_dim];
        let mut sq_gap = 0.0f32;
        for d in 0..c_dim {
            let delta = hj[d] - aligned_j[d];
            let sabs = (delta * delta + 1e-4).sqrt();
            xattn_diff[d] += sabs * inv_th;
            xattn_had[d] += hj[d] * aligned_j[d] * inv_th;
            sq_gap += delta * delta;
        }
        let gap_norm = (sq_gap / (c_dim as f32).max(1.0)).sqrt();
        if gap_norm > max_gap {
            max_gap = gap_norm;
        }
        agree_sum += (dot(hj, aligned_j) * pool_scale).tanh() * inv_th;
    }

    // Order preservation vs swap covariance: positive for matching order, negative for swapped args.
    let order_cov = if h_len >= 2 && p_len >= 2 {
        let mut num = 0.0f32;
        let mean_ep = exp_p_positions.iter().sum::<f32>() * inv_th;
        for (j, &ep_j) in exp_p_positions.iter().enumerate().take(h_len) {
            let pos_h = (j as f32 / (h_len - 1) as f32) - 0.5;
            num += pos_h * (ep_j - mean_ep);
        }
        (num * 6.0 * inv_th).clamp(-1.0, 1.0)
    } else {
        0.0
    };

    let mut rel_in = Vec::with_capacity(v93.rel_in_dim);
    if v93.subversion >= 2 {
        let t_dim = v93.token_dim;
        let p_neg = if analyze_clause_negation(premise) {
            -1.0f32
        } else {
            1.0f32
        };
        let h_neg = if analyze_clause_negation(hypothesis) {
            -1.0f32
        } else {
            1.0f32
        };
        // Residual bag-of-units `e5-small` token subspace so BiGRU preserves pretrained semantics.
        rel_in.extend_from_slice(&p_bow);
        rel_in.extend_from_slice(&h_bow);
        for d in 0..t_dim {
            rel_in.push(p_bow[d] * h_bow[d]);
        }
        for d in 0..t_dim {
            let diff = p_bow[d] - h_bow[d];
            rel_in.push((diff * diff + 1e-4).sqrt());
        }
        rel_in.push(p_neg * h_neg);
    }

    rel_in.extend_from_slice(&p_pool);
    rel_in.extend_from_slice(&h_pool);
    for d in 0..c_dim {
        rel_in.push(p_pool[d] * h_pool[d]);
    }
    for d in 0..c_dim {
        let delta = p_pool[d] - h_pool[d];
        rel_in.push((delta * delta + 1e-4).sqrt());
    }
    rel_in.extend_from_slice(&xattn_diff);
    rel_in.extend_from_slice(&xattn_had);
    rel_in.push(order_cov);
    rel_in.push(max_gap.clamp(0.0, 2.0));
    rel_in.push(agree_sum.clamp(-1.0, 1.0));
    rel_in.push(e5_cos);
    for &sf in &struct_feats {
        rel_in.push(sf as f32);
    }

    let (logits, mlp_hidden) = v93.rel_mlp.forward(&rel_in);
    NeuralForwardCache {
        p_xs,
        p_len,
        h_xs,
        h_len,
        p_fwd_trace: Some(p_tf),
        p_bwd_trace: Some(p_tb),
        h_fwd_trace: Some(h_tf),
        h_bwd_trace: Some(h_tb),
        p_ctx,
        h_ctx,
        p_alpha,
        h_alpha,
        p_pool,
        h_pool,
        b_attn,
        h_aligned,
        p_queries,
        h_keys,
        rel_in,
        mlp_hidden,
        logits,
    }
}

fn softmax_vec(scores: &[f32]) -> Vec<f32> {
    if scores.is_empty() {
        return Vec::new();
    }
    let m = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let exps: Vec<f32> = scores
        .iter()
        .map(|&s| (s - m).clamp(-30.0, 30.0).exp())
        .collect();
    let sum = exps.iter().sum::<f32>().max(1e-12);
    exps.into_iter().map(|e| e / sum).collect()
}

#[derive(Debug, Clone)]
pub(crate) struct SharedPairLatents {
    pub(crate) seq_cos: f32,
    pub(crate) rel_probs: [f64; 3],
    pub(crate) mlp_hidden: Vec<f32>,
}

/// Expose frozen V9.3 neural sequence + cross-attention latents for downstream specialists (V9.4 Score)
/// without duplicating embedding weights or mutating V9.3 Noul predictions.
pub(crate) fn extract_shared_pair_latents(
    model: &SemanticCompilerModel,
    premise: &str,
    hypothesis: &str,
) -> Option<SharedPairLatents> {
    let v93 = model.spec.v93.as_ref()?;
    let cache = forward_relation_neural(v93, model, premise, hypothesis);
    let rel_probs = softmax3(cache.logits, v93.rel_temperature);
    let mut seq_cos = 0.0f32;
    let c_dim = v93.ctx_dim;
    if cache.p_pool.len() == c_dim && cache.h_pool.len() == c_dim {
        seq_cos = dot(&cache.p_pool, &cache.h_pool).clamp(-1.0, 1.0);
    }
    Some(SharedPairLatents {
        seq_cos,
        rel_probs,
        mlp_hidden: cache.mlp_hidden,
    })
}

/// Predict calibrated 3-way probabilities `[p_entailment, p_contradiction, p_neutral]`
/// using the loaded V9.3 model (`SemanticV93Spec`).
pub fn predict_relation_with_model(
    model: &SemanticCompilerModel,
    premise: &str,
    hypothesis: &str,
) -> Option<[f64; 3]> {
    let v93 = model.spec.v93.as_ref()?;
    let cache = forward_relation_neural(v93, model, premise, hypothesis);
    Some(softmax3(cache.logits, v93.rel_temperature))
}

pub fn predict_clause_relations_batch(
    model: &SemanticCompilerModel,
    clauses: &[&str],
    hypothesis: &str,
) -> Vec<[f64; 3]> {
    clauses
        .iter()
        .map(|cl| predict_relation_with_model(model, cl, hypothesis).unwrap_or([0.1, 0.1, 0.8]))
        .collect()
}

/// Backpropagate gradient from `grad_logits` cleanly through MLP, Cross-Attention, Pooling & BiGRU.
fn backward_relation_neural(
    v93: &SemanticV93Spec,
    cache: &NeuralForwardCache,
    grad_logits: [f32; 3],
    grads: &mut SemanticV93Spec,
) {
    let grad_rel_in = v93.rel_mlp.backward(
        &cache.rel_in,
        &cache.mlp_hidden,
        grad_logits,
        &mut grads.rel_mlp,
    );

    if !v93.use_sequence_encoder {
        return;
    }

    let c_dim = v93.ctx_dim;
    let h_dim = v93.seq_hidden;
    let k_dim = v93.attn_dim;
    let p_len = cache.p_len;
    let h_len = cache.h_len;

    let skip_bag = if v93.subversion >= 2 {
        4 * v93.token_dim + 1
    } else {
        0
    };
    let grad_seq = &grad_rel_in[skip_bag..];
    let gp_pool = &grad_seq[0..c_dim];
    let gh_pool = &grad_seq[c_dim..2 * c_dim];
    let g_had = &grad_seq[2 * c_dim..3 * c_dim];
    let g_abs = &grad_seq[3 * c_dim..4 * c_dim];
    let g_xdiff = &grad_seq[4 * c_dim..5 * c_dim];
    let g_xhad = &grad_seq[5 * c_dim..6 * c_dim];
    let g_order_cov = grad_seq[6 * c_dim];

    let mut gp_ctx = vec![0.0f32; p_len * c_dim];
    let mut gh_ctx = vec![0.0f32; h_len * c_dim];

    // 1. Pool & pool comparison gradients
    let mut tot_gp_pool = vec![0.0f32; c_dim];
    let mut tot_gh_pool = vec![0.0f32; c_dim];
    for d in 0..c_dim {
        let delta = cache.p_pool[d] - cache.h_pool[d];
        let sabs = (delta * delta + 1e-4).sqrt();
        let dabs = delta / sabs;
        tot_gp_pool[d] = gp_pool[d] + g_had[d] * cache.h_pool[d] + g_abs[d] * dabs;
        tot_gh_pool[d] = gh_pool[d] + g_had[d] * cache.p_pool[d] - g_abs[d] * dabs;
    }

    let pool_scale = 1.0 / (c_dim as f32).sqrt().max(1.0);
    // P pooling backprop
    let mut gp_alpha = vec![0.0f32; p_len];
    for i in 0..p_len {
        let a = cache.p_alpha[i];
        let pi = &cache.p_ctx[i * c_dim..(i + 1) * c_dim];
        let mut da = 0.0f32;
        for d in 0..c_dim {
            gp_ctx[i * c_dim + d] += a * tot_gp_pool[d];
            da += tot_gp_pool[d] * pi[d];
        }
        gp_alpha[i] = da;
    }
    let dot_pa: f32 = cache
        .p_alpha
        .iter()
        .zip(gp_alpha.iter())
        .map(|(a, g)| *a * *g)
        .sum();
    for i in 0..p_len {
        let ds = cache.p_alpha[i] * (gp_alpha[i] - dot_pa) * pool_scale;
        let pi = &cache.p_ctx[i * c_dim..(i + 1) * c_dim];
        for d in 0..c_dim {
            grads.pool_u[d] += ds * pi[d];
            gp_ctx[i * c_dim + d] += ds * v93.pool_u[d];
        }
    }

    // H pooling backprop
    let mut gh_alpha = vec![0.0f32; h_len];
    for j in 0..h_len {
        let a = cache.h_alpha[j];
        let hj = &cache.h_ctx[j * c_dim..(j + 1) * c_dim];
        let mut da = 0.0f32;
        for d in 0..c_dim {
            gh_ctx[j * c_dim + d] += a * tot_gh_pool[d];
            da += tot_gh_pool[d] * hj[d];
        }
        gh_alpha[j] = da;
    }
    let dot_ha: f32 = cache
        .h_alpha
        .iter()
        .zip(gh_alpha.iter())
        .map(|(a, g)| *a * *g)
        .sum();
    for j in 0..h_len {
        let ds = cache.h_alpha[j] * (gh_alpha[j] - dot_ha) * pool_scale;
        let hj = &cache.h_ctx[j * c_dim..(j + 1) * c_dim];
        for d in 0..c_dim {
            grads.pool_u[d] += ds * hj[d];
            gh_ctx[j * c_dim + d] += ds * v93.pool_u[d];
        }
    }

    // 2. Cross-attention backprop
    let inv_th = 1.0 / (h_len as f32).max(1.0);
    let k_scale = 1.0 / (k_dim as f32).sqrt().max(1.0);
    let mut g_b_attn = vec![0.0f32; h_len * p_len];

    for j in 0..h_len {
        let hj = &cache.h_ctx[j * c_dim..(j + 1) * c_dim];
        let aj = &cache.h_aligned[j * c_dim..(j + 1) * c_dim];
        let mut g_aj = vec![0.0f32; c_dim];
        for d in 0..c_dim {
            let delta = hj[d] - aj[d];
            let sabs = (delta * delta + 1e-4).sqrt();
            let dabs = delta / sabs;
            let gd = g_xdiff[d] * inv_th * dabs;
            let gh = g_xhad[d] * inv_th;
            gh_ctx[j * c_dim + d] += gd + gh * aj[d];
            g_aj[d] = -gd + gh * hj[d];
        }
        // order_cov contribution wrt exp_pos_p[j]
        let pos_h = if h_len <= 1 {
            0.0
        } else {
            (j as f32 / (h_len - 1) as f32) - 0.5
        };
        let d_exp_pos_j = g_order_cov * 6.0 * inv_th * pos_h;
        for i in 0..p_len {
            let w = cache.b_attn[j * p_len + i];
            let pi = &cache.p_ctx[i * c_dim..(i + 1) * c_dim];
            let norm_i = if p_len <= 1 {
                0.0
            } else {
                (i as f32 / (p_len - 1) as f32) - 0.5
            };
            let mut dw = d_exp_pos_j * norm_i;
            for d in 0..c_dim {
                gp_ctx[i * c_dim + d] += w * g_aj[d];
                dw += g_aj[d] * pi[d];
            }
            g_b_attn[j * p_len + i] = dw;
        }

        // Backprop softmax row `j` over `s_{j, i}` -> `xattn_wq`, `xattn_wk`, `p_ctx`, `h_ctx`
        let b_row = &cache.b_attn[j * p_len..(j + 1) * p_len];
        let gb_row = &g_b_attn[j * p_len..(j + 1) * p_len];
        let row_dot: f32 = b_row.iter().zip(gb_row.iter()).map(|(b, g)| *b * *g).sum();
        let kj = &cache.h_keys[j * k_dim..(j + 1) * k_dim];
        let mut g_kj = vec![0.0f32; k_dim];
        for i in 0..p_len {
            let ds = b_row[i] * (gb_row[i] - row_dot) * k_scale;
            let qi = &cache.p_queries[i * k_dim..(i + 1) * k_dim];
            let pi = &cache.p_ctx[i * c_dim..(i + 1) * c_dim];
            for kd in 0..k_dim {
                g_kj[kd] += ds * qi[kd];
                let g_qi = ds * kj[kd];
                let gwq = &mut grads.xattn_wq[kd * c_dim..(kd + 1) * c_dim];
                let wq = &v93.xattn_wq[kd * c_dim..(kd + 1) * c_dim];
                for cd in 0..c_dim {
                    gwq[cd] += g_qi * pi[cd];
                    gp_ctx[i * c_dim + cd] += g_qi * wq[cd];
                }
            }
        }
        for (kd, &gk) in g_kj.iter().enumerate().take(k_dim) {
            let gwk = &mut grads.xattn_wk[kd * c_dim..(kd + 1) * c_dim];
            let wk = &v93.xattn_wk[kd * c_dim..(kd + 1) * c_dim];
            for cd in 0..c_dim {
                gwk[cd] += gk * hj[cd];
                gh_ctx[j * c_dim + cd] += gk * wk[cd];
            }
        }
    }

    // 3. Split `gp_ctx` and `gh_ctx` into forward/backward GRU hidden gradients
    let fwd = v93.gru_fwd.as_ref().expect("fwd");
    let bwd = v93.gru_bwd.as_ref().expect("bwd");
    let gfwd = grads.gru_fwd.as_mut().expect("gfwd");
    let gbwd = grads.gru_bwd.as_mut().expect("gbwd");

    let mut gp_hf = vec![0.0f32; p_len * h_dim];
    let mut gp_hb = vec![0.0f32; p_len * h_dim];
    for t in 0..p_len {
        gp_hf[t * h_dim..(t + 1) * h_dim].copy_from_slice(&gp_ctx[t * c_dim..t * c_dim + h_dim]);
        gp_hb[t * h_dim..(t + 1) * h_dim]
            .copy_from_slice(&gp_ctx[t * c_dim + h_dim..(t + 1) * c_dim]);
    }
    fwd.backward(
        &cache.p_xs,
        p_len,
        false,
        cache.p_fwd_trace.as_ref().expect("pft"),
        &gp_hf,
        gfwd,
    );
    bwd.backward(
        &cache.p_xs,
        p_len,
        true,
        cache.p_bwd_trace.as_ref().expect("pbt"),
        &gp_hb,
        gbwd,
    );

    let mut gh_hf = vec![0.0f32; h_len * h_dim];
    let mut gh_hb = vec![0.0f32; h_len * h_dim];
    for t in 0..h_len {
        gh_hf[t * h_dim..(t + 1) * h_dim].copy_from_slice(&gh_ctx[t * c_dim..t * c_dim + h_dim]);
        gh_hb[t * h_dim..(t + 1) * h_dim]
            .copy_from_slice(&gh_ctx[t * c_dim + h_dim..(t + 1) * c_dim]);
    }
    fwd.backward(
        &cache.h_xs,
        h_len,
        false,
        cache.h_fwd_trace.as_ref().expect("hft"),
        &gh_hf,
        gfwd,
    );
    bwd.backward(
        &cache.h_xs,
        h_len,
        true,
        cache.h_bwd_trace.as_ref().expect("hbt"),
        &gh_hb,
        gbwd,
    );
}

#[derive(Debug, Clone)]
pub struct V93RelationPair {
    pub premise: String,
    pub hypothesis: String,
    pub target_probs: [f32; NUM_NOUL_RELATIONS],
    pub weight: f32,
}

#[derive(Debug, Clone)]
pub struct V93TrainConfig {
    pub use_sequence_encoder: bool,
    pub seq_hidden: usize,
    pub attn_dim: usize,
    pub mlp_hidden: usize,
    pub epochs: usize,
    pub batch_size: usize,
    pub learning_rate: f32,
    pub weight_decay: f32,
    pub seed: u64,
    pub teacher_id: String,
}

impl Default for V93TrainConfig {
    fn default() -> Self {
        Self {
            use_sequence_encoder: true,
            seq_hidden: 48,
            attn_dim: 48,
            mlp_hidden: 96,
            epochs: 12,
            batch_size: 32,
            learning_rate: 0.0024,
            weight_decay: 1e-4,
            seed: 11,
            teacher_id: "d5-multi-teacher+gold".to_string(),
        }
    }
}

struct AdamMoments {
    m: SemanticV93Spec,
    v: SemanticV93Spec,
}

fn zero_like_spec(s: &SemanticV93Spec) -> SemanticV93Spec {
    let mut z = s.clone();
    if let Some(g) = &mut z.gru_fwd {
        g.w_ih.fill(0.0);
        g.w_hh.fill(0.0);
        g.b_h.fill(0.0);
    }
    if let Some(g) = &mut z.gru_bwd {
        g.w_ih.fill(0.0);
        g.w_hh.fill(0.0);
        g.b_h.fill(0.0);
    }
    z.pool_u.fill(0.0);
    z.xattn_wq.fill(0.0);
    z.xattn_wk.fill(0.0);
    z.rel_mlp.w1.fill(0.0);
    z.rel_mlp.b1.fill(0.0);
    z.rel_mlp.w2.fill(0.0);
    z.rel_mlp.b2.fill(0.0);
    z
}

struct AdamStepCfg {
    inv_bs: f32,
    lr: f32,
    wd: f32,
    b1_corr: f32,
    b2_corr: f32,
}

fn adamw_step_slice(w: &mut [f32], g: &[f32], m: &mut [f32], v: &mut [f32], cfg: &AdamStepCfg) {
    let (b1, b2, eps) = (0.9f32, 0.999f32, 1e-8f32);
    for i in 0..w.len() {
        let gi = (g[i] * cfg.inv_bs).clamp(-5.0, 5.0);
        m[i] = b1 * m[i] + (1.0 - b1) * gi;
        v[i] = b2 * v[i] + (1.0 - b2) * gi * gi;
        let mh = m[i] / cfg.b1_corr;
        let vh = v[i] / cfg.b2_corr;
        w[i] = ((1.0 - cfg.lr * cfg.wd) * w[i] - cfg.lr * mh / (vh.sqrt() + eps)).clamp(-6.0, 6.0);
    }
}

fn apply_adamw_update(
    w: &mut SemanticV93Spec,
    g: &SemanticV93Spec,
    moments: &mut AdamMoments,
    step: usize,
    inv_bs: f32,
    lr: f32,
    wd: f32,
) {
    let b1_corr = 1.0 - 0.9f32.powi(step as i32);
    let b2_corr = 1.0 - 0.999f32.powi(step as i32);
    let cfg = AdamStepCfg {
        inv_bs,
        lr,
        wd,
        b1_corr,
        b2_corr,
    };
    let cfg_nobias = AdamStepCfg {
        inv_bs,
        lr,
        wd: 0.0,
        b1_corr,
        b2_corr,
    };
    if let (Some(wg), Some(gg), Some(mg), Some(vg)) = (
        &mut w.gru_fwd,
        &g.gru_fwd,
        &mut moments.m.gru_fwd,
        &mut moments.v.gru_fwd,
    ) {
        adamw_step_slice(&mut wg.w_ih, &gg.w_ih, &mut mg.w_ih, &mut vg.w_ih, &cfg);
        adamw_step_slice(&mut wg.w_hh, &gg.w_hh, &mut mg.w_hh, &mut vg.w_hh, &cfg);
        adamw_step_slice(&mut wg.b_h, &gg.b_h, &mut mg.b_h, &mut vg.b_h, &cfg_nobias);
    }
    if let (Some(wg), Some(gg), Some(mg), Some(vg)) = (
        &mut w.gru_bwd,
        &g.gru_bwd,
        &mut moments.m.gru_bwd,
        &mut moments.v.gru_bwd,
    ) {
        adamw_step_slice(&mut wg.w_ih, &gg.w_ih, &mut mg.w_ih, &mut vg.w_ih, &cfg);
        adamw_step_slice(&mut wg.w_hh, &gg.w_hh, &mut mg.w_hh, &mut vg.w_hh, &cfg);
        adamw_step_slice(&mut wg.b_h, &gg.b_h, &mut mg.b_h, &mut vg.b_h, &cfg_nobias);
    }
    adamw_step_slice(
        &mut w.pool_u,
        &g.pool_u,
        &mut moments.m.pool_u,
        &mut moments.v.pool_u,
        &cfg,
    );
    adamw_step_slice(
        &mut w.xattn_wq,
        &g.xattn_wq,
        &mut moments.m.xattn_wq,
        &mut moments.v.xattn_wq,
        &cfg,
    );
    adamw_step_slice(
        &mut w.xattn_wk,
        &g.xattn_wk,
        &mut moments.m.xattn_wk,
        &mut moments.v.xattn_wk,
        &cfg,
    );
    adamw_step_slice(
        &mut w.rel_mlp.w1,
        &g.rel_mlp.w1,
        &mut moments.m.rel_mlp.w1,
        &mut moments.v.rel_mlp.w1,
        &cfg,
    );
    adamw_step_slice(
        &mut w.rel_mlp.b1,
        &g.rel_mlp.b1,
        &mut moments.m.rel_mlp.b1,
        &mut moments.v.rel_mlp.b1,
        &cfg_nobias,
    );
    adamw_step_slice(
        &mut w.rel_mlp.w2,
        &g.rel_mlp.w2,
        &mut moments.m.rel_mlp.w2,
        &mut moments.v.rel_mlp.w2,
        &cfg,
    );
    adamw_step_slice(
        &mut w.rel_mlp.b2,
        &g.rel_mlp.b2,
        &mut moments.m.rel_mlp.b2,
        &mut moments.v.rel_mlp.b2,
        &cfg_nobias,
    );
}

/// Distill V9.3 Contextual Sequence + Cross-Attention Relation Specialist into `base_model`.
pub fn train_semantic_v93_model(
    base_model: &SemanticCompilerModel,
    pairs: &[V93RelationPair],
    cfg: &V93TrainConfig,
) -> Result<SemanticCompilerModel> {
    if pairs.is_empty() {
        bail!("train_semantic_v93_model requires non-empty relation pairs");
    }
    let mut spec = SemanticV93Spec::random_init(
        cfg.use_sequence_encoder,
        base_model.spec.dim,
        cfg.seq_hidden,
        cfg.attn_dim,
        cfg.mlp_hidden,
        cfg.seed,
        &cfg.teacher_id,
    );
    let mut moments = AdamMoments {
        m: zero_like_spec(&spec),
        v: zero_like_spec(&spec),
    };
    let mut rng = Rng64::new(cfg.seed ^ 0xA5A5_5A5A);
    let mut order: Vec<usize> = (0..pairs.len()).collect();
    let mut opt_step = 0usize;

    for ep in 0..cfg.epochs {
        // Fisher-Yates shuffle
        for i in (1..order.len()).rev() {
            let j = (rng.next_u64() as usize) % (i + 1);
            order.swap(i, j);
        }
        let lr = cfg.learning_rate * (0.93f32).powi(ep as i32);

        for chunk in order.chunks(cfg.batch_size.max(1)) {
            let mut grads = zero_like_spec(&spec);
            let mut batch_weight_sum = 0.0f32;
            for &idx in chunk {
                let item = &pairs[idx];
                let cache =
                    forward_relation_neural(&spec, base_model, &item.premise, &item.hypothesis);
                let probs = softmax3(cache.logits, 1.0);
                let mut d_logits = [0.0f32; 3];
                for c in 0..3 {
                    d_logits[c] = ((probs[c] as f32) - item.target_probs[c]) * item.weight;
                }
                batch_weight_sum += item.weight;
                backward_relation_neural(&spec, &cache, d_logits, &mut grads);
            }
            opt_step += 1;
            apply_adamw_update(
                &mut spec,
                &grads,
                &mut moments,
                opt_step,
                1.0 / batch_weight_sum.max(1.0),
                lr,
                cfg.weight_decay,
            );
        }
    }

    let mut out = base_model.clone();
    out.spec.repr_version = REPR_VERSION_V9_3;
    out.spec.v93 = Some(spec);
    out.validate()?;
    Ok(out)
}

/// Calibrate temperature `rel_temperature` cleanly on held-out calibration relation pairs ONLY.
pub fn calibrate_v93_relation_temperature(
    model: &mut SemanticCompilerModel,
    cal_pairs: &[V93RelationPair],
) {
    let Some(v93) = model.spec.v93.as_ref() else {
        return;
    };
    if cal_pairs.is_empty() {
        return;
    }
    let raw_logits: Vec<([f32; 3], usize)> = cal_pairs
        .iter()
        .map(|p| {
            let cache = forward_relation_neural(v93, model, &p.premise, &p.hypothesis);
            let mut best_c = 0usize;
            let mut best_v = p.target_probs[0];
            for (c, &prob) in p.target_probs.iter().enumerate().skip(1) {
                if prob > best_v {
                    best_v = prob;
                    best_c = c;
                }
            }
            (cache.logits, best_c)
        })
        .collect();

    let mut best_temp = 1.0f32;
    let mut best_nll = f64::INFINITY;
    for k in 9..=32 {
        let t = k as f32 * 0.05;
        let mut nll = 0.0f64;
        for (logits, gold) in &raw_logits {
            let p = softmax3(*logits, t);
            nll -= p[*gold].max(1e-9).ln();
        }
        if nll < best_nll {
            best_nll = nll;
            best_temp = t;
        }
    }
    if let Some(v93_mut) = model.spec.v93.as_mut() {
        v93_mut.rel_temperature = best_temp;
    }
}

/// Purely continuous Choice task-regime features (NEVER inspect dataset_id or lang!).
pub fn extract_choice_regime_features(
    query: &str,
    candidates: &[(String, String)],
    r0_out: &DynamicChoiceOutcome,
    sem_ranked: &[SemanticScoredCandidate],
) -> [f64; NUM_REGIME_ROUTER_FEATURES] {
    let k = candidates.len().max(1);
    let pool_log_k = (k as f64).ln() / 5.0;

    let mut total_words = 0usize;
    let mut sent_count = 0usize;
    let mut compact_count = 0usize;
    for (_, desc) in candidates {
        let cw = tokenize_folded_words(desc);
        total_words += cw.len();
        if cw.len() >= 5 {
            sent_count += 1;
        }
        if cw.len() <= 3 {
            compact_count += 1;
        }
    }
    let kf = k as f64;
    let cand_len_mean = (total_words as f64 / kf) / 12.0;
    let cand_sent_frac = sent_count as f64 / kf;
    let cand_compact_frac = compact_count as f64 / kf;

    let r0_align = r0_out.ranking.first().map(|c| c.alignment).unwrap_or(0.0);
    let r0_second = r0_out.ranking.get(1).map(|c| c.alignment).unwrap_or(0.0);
    let r0_margin = (r0_align - r0_second).max(0.0);

    let q_words = tokenize_folded_words(query).len() as f64;
    let q_len_norm = (q_words / 20.0).min(2.0);

    let sem_compat = sem_ranked
        .first()
        .map(|c| c.compatibility_prob)
        .unwrap_or(0.0);
    let sem_margin = sem_ranked
        .first()
        .map(|c0| {
            let s1 = sem_ranked
                .get(1)
                .map(|c1| c1.raw_logit)
                .unwrap_or(c0.raw_logit - 1.0);
            ((c0.raw_logit - s1) / 4.0).clamp(0.0, 2.0)
        })
        .unwrap_or(0.0);

    let top_desc = sem_ranked
        .first()
        .and_then(|top| candidates.iter().find(|(lbl, _)| *lbl == top.label))
        .map(|(_, d)| d.as_str())
        .unwrap_or("");
    let q_stems: HashSet<String> = content_stems(query).into_iter().collect();
    let d_stems = content_stems(top_desc);
    let exact_stem_cov = if d_stems.is_empty() {
        0.0
    } else {
        d_stems.iter().filter(|s| q_stems.contains(*s)).count() as f64 / d_stems.len() as f64
    };

    [
        pool_log_k,
        cand_len_mean,
        cand_sent_frac,
        cand_compact_frac,
        r0_align,
        r0_margin,
        q_len_norm,
        sem_compat,
        sem_margin,
        exact_stem_cov,
    ]
}

fn router_probs(
    v93: &SemanticV93Spec,
    rf: &[f64; NUM_REGIME_ROUTER_FEATURES],
) -> [f64; NUM_TASK_REGIMES] {
    if v93.router_weights.len() != NUM_TASK_REGIMES * NUM_REGIME_ROUTER_FEATURES
        || v93.router_bias.len() != NUM_TASK_REGIMES
    {
        return [0.0, 1.0, 0.0];
    }
    let has_norm = v93.router_means.len() == NUM_REGIME_ROUTER_FEATURES
        && v93.router_stds.len() == NUM_REGIME_ROUTER_FEATURES;
    let mut logits = [0.0f64; NUM_TASK_REGIMES];
    for (r, out) in logits.iter_mut().enumerate().take(NUM_TASK_REGIMES) {
        let mut z = v93.router_bias[r] as f64;
        let row = &v93.router_weights
            [r * NUM_REGIME_ROUTER_FEATURES..(r + 1) * NUM_REGIME_ROUTER_FEATURES];
        for (j, (w, x)) in row.iter().zip(rf.iter()).enumerate() {
            let xn = if has_norm {
                (*x - v93.router_means[j] as f64) / (v93.router_stds[j] as f64).max(0.05)
            } else {
                *x
            };
            z += (*w as f64) * xn;
        }
        *out = z;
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

#[derive(Debug, Clone)]
pub struct ChoiceCandidateAnalysis {
    pub feats: [f64; NUM_CHOICE_REGIME_FEATURES],
    pub regime_feats: [f64; NUM_REGIME_ROUTER_FEATURES],
    pub regime_probs: [f64; NUM_TASK_REGIMES],
    pub top1_label: String,
    pub top1_rel_probs: [f64; 3],
    pub top2_rel_probs: [f64; 3],
    pub used_r0_override: bool,
    pub r0_best_label: Option<String>,
    pub structural_conflict: bool,
}

/// Extract continuous Choice + Top-K relation features for task-conditioned routing & calibration.
pub fn analyze_choice_for_v93(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
    r0_out: &DynamicChoiceOutcome,
    sem_ranked: &[SemanticScoredCandidate],
) -> ChoiceCandidateAnalysis {
    let regime_feats = extract_choice_regime_features(query, candidates, r0_out, sem_ranked);
    let regime_probs = model
        .spec
        .v93
        .as_ref()
        .map(|v| router_probs(v, &regime_feats))
        .unwrap_or([0.0, 1.0, 0.0]);

    let top1 = &sem_ranked[0];
    let top2 = sem_ranked.get(1);
    let desc1 = candidates
        .iter()
        .find(|(lbl, _)| *lbl == top1.label)
        .map(|(_, d)| d.as_str())
        .unwrap_or("");
    let desc2 = top2
        .and_then(|t2| candidates.iter().find(|(lbl, _)| *lbl == t2.label))
        .map(|(_, d)| d.as_str())
        .unwrap_or("");

    let rel1 = predict_relation_with_model(model, query, desc1).unwrap_or([0.33, 0.05, 0.62]);
    let rel2 = if desc2.is_empty() {
        [0.05, 0.05, 0.90]
    } else {
        predict_relation_with_model(model, query, desc2).unwrap_or([0.20, 0.10, 0.70])
    };
    let struct1 = extract_pair_structural_features(query, desc1);

    let r0_align = r0_out.ranking.first().map(|c| c.alignment).unwrap_or(0.0);
    let r0_margin = r0_out
        .ranking
        .get(1)
        .map(|c1| (r0_align - c1.alignment).max(0.0))
        .unwrap_or(r0_align);

    let second_logit = top2.map(|t| t.raw_logit).unwrap_or(top1.raw_logit - 1.0);
    let sem_margin = (top1.raw_logit - second_logit).clamp(0.0, 5.0);
    let z_pool = if sem_ranked.len() >= 3 {
        let n = sem_ranked.len() as f64;
        let m = sem_ranked.iter().map(|c| c.raw_logit).sum::<f64>() / n;
        let v = sem_ranked
            .iter()
            .map(|c| (c.raw_logit - m).powi(2))
            .sum::<f64>()
            / n;
        ((top1.raw_logit - m) / (v + 0.25).sqrt()).clamp(-3.0, 4.0)
    } else {
        0.0
    };
    let max_support = top1
        .dense_cosine
        .max(top1.maxsim_coverage)
        .max(top1.lexical_support);
    let rel_margin = (rel1[0] - rel1[1]) - (rel2[0] - rel2[1]);

    // Near-neighbor similarity between top-1 and top-2 candidate descriptions
    let d1_stems: HashSet<String> = content_stems(desc1).into_iter().collect();
    let d2_stems: HashSet<String> = content_stems(desc2).into_iter().collect();
    let nn_overlap = if d1_stems.is_empty() || d2_stems.is_empty() {
        0.0
    } else {
        let inter = d1_stems.intersection(&d2_stems).count() as f64;
        let uni = d1_stems.union(&d2_stems).count() as f64;
        inter / uni.max(1.0)
    };

    let q_stems: HashSet<String> = content_stems(query).into_iter().collect();
    let exact_cov = if d1_stems.is_empty() {
        0.0
    } else {
        d1_stems.iter().filter(|s| q_stems.contains(*s)).count() as f64 / d1_stems.len() as f64
    };

    let action_conflict =
        top1.features[12] + top1.features[16] + top1.features[18] + top1.features[19];
    let struct_diff = struct1[7] - struct1[8] - 2.0 * (struct1[0] + struct1[1] + struct1[2]);
    let structural_conflict = top1.features[12] > 0.5
        || top1.features[20] > 0.5
        || struct1[0] > 0.5
        || struct1[1] > 0.5
        || struct1[4] > 0.5;

    let feats = [
        r0_align,
        r0_margin,
        top1.raw_logit,
        sem_margin,
        z_pool,
        max_support,
        top1.maxsim_coverage,
        rel1[0] - rel1[1],
        rel1[2],
        rel_margin,
        exact_cov,
        action_conflict,
        top1.features[12],
        top1.features[20],
        top1.dense_cosine,
        struct_diff,
    ];
    let _ = nn_overlap;

    let r0_best = r0_out.ranking.first().map(|c| c.label.clone());
    // In LexicalTrust regime (`regime_probs[0]` dominant) when R0 has clean unconflicted
    // support, trust R0's candidate ranking over noisy open-world semantic drift.
    let used_r0_override = regime_probs[0] >= 0.45
        && !structural_conflict
        && r0_align > 0.05
        && r0_best.as_deref() != Some(top1.label.as_str());

    ChoiceCandidateAnalysis {
        feats,
        regime_feats,
        regime_probs,
        top1_label: top1.label.clone(),
        top1_rel_probs: rel1,
        top2_rel_probs: rel2,
        used_r0_override,
        r0_best_label: r0_best,
        structural_conflict,
    }
}

/// Evaluate V9.3 task-conditioned Choice decision cleanly using `ALRSR1` `v93` weights.
pub fn evaluate_v93_choice(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
    r0_out: &DynamicChoiceOutcome,
    options: &DynamicChoiceOptions,
) -> SemanticChoiceOutcome {
    if candidates.is_empty() || query.trim().is_empty() {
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

    let v93 = match &model.spec.v93 {
        Some(v) => v,
        None => {
            return crate::semantic_v92::evaluate_v92_with_details(model, query, candidates)
                .outcome;
        }
    };

    let base_row = crate::semantic_v92::evaluate_v92_with_details(model, query, candidates);
    let mut ranked = base_row.outcome.ranking.clone();
    if ranked.is_empty() {
        return base_row.outcome;
    }

    if v93.rerank_rel_weight.abs() > 1e-6 && ranked.len() >= 2 {
        let prelim_rf = extract_choice_regime_features(query, candidates, r0_out, &ranked);
        let prelim_rp = router_probs(v93, &prelim_rf);
        if prelim_rp[2] >= 0.35 {
            let eff_w = v93.rerank_rel_weight * prelim_rp[2];
            let top_k = ranked.len().min(5);
            for item in ranked.iter_mut().take(top_k) {
                if let Some((_, desc)) = candidates.iter().find(|(lbl, _)| *lbl == item.label) {
                    if let Some(rp) = predict_relation_with_model(model, query, desc) {
                        let sf = extract_pair_structural_features(query, desc);
                        let rel_score =
                            (rp[0] - 0.90 * rp[1] - 0.25 * rp[2]) - 0.75 * (sf[0] + sf[1] + sf[2]);
                        item.raw_logit += eff_w * rel_score;
                        item.compatibility_prob = (1.0
                            / (1.0 + (-item.raw_logit).clamp(-40.0, 40.0).exp()))
                        .clamp(0.0, 1.0);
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
    }

    let analysis = analyze_choice_for_v93(model, query, candidates, r0_out, &ranked);
    let q_ext = extract_text_features(query);

    if q_ext.is_quoted_or_hypothetical {
        return SemanticChoiceOutcome {
            choice: None,
            abstained: true,
            reason: "quoted_or_hypothetical_abstain".to_string(),
            confidence: 0.12,
            margin: 0.0,
            missing_candidate: true,
            ambiguous: false,
            ranking: ranked,
            raw_ranking: base_row.outcome.raw_ranking,
            decision_evidence: None,
        };
    }

    let chosen_label = if analysis.used_r0_override {
        analysis
            .r0_best_label
            .clone()
            .unwrap_or_else(|| analysis.top1_label.clone())
    } else {
        analysis.top1_label.clone()
    };

    // Mix per-regime calibrated acceptance probabilities weighted by continuous router weights.
    let mut mixed_prob = 0.0f64;
    let mut mixed_thr = 0.0f64;
    let mut mixed_margin_req = 0.0f64;
    for (r_idx, rh) in v93.regimes.iter().enumerate() {
        let w_r = analysis.regime_probs[r_idx];
        let mut z = rh.bias as f64;
        for (wi, xi) in rh.weights.iter().zip(analysis.feats.iter()) {
            z += (*wi as f64) * *xi;
        }
        let p_r = sigmoid(rh.platt_a * z + rh.platt_b).clamp(0.0, 1.0);
        mixed_prob += w_r * p_r;
        mixed_thr += w_r * rh.accept_threshold;
        mixed_margin_req += w_r * rh.min_margin;
    }

    let mut dom_r = 1usize;
    if analysis.regime_probs[0] >= analysis.regime_probs[1]
        && analysis.regime_probs[0] >= analysis.regime_probs[2]
    {
        dom_r = 0;
    } else if analysis.regime_probs[2] >= analysis.regime_probs[1]
        && analysis.regime_probs[2] >= analysis.regime_probs[0]
    {
        dom_r = 2;
    }
    let dom_regime = ChoiceTaskRegime::from_index(dom_r);

    let effective_prob = if analysis.structural_conflict {
        mixed_prob.min(0.18)
    } else {
        mixed_prob
    };

    let rel_diff = analysis.top1_rel_probs[0] - analysis.top1_rel_probs[1];
    let margin = if analysis.used_r0_override || dom_r == 0 {
        analysis.feats[1]
    } else {
        let best_l = ranked[0].raw_logit;
        ranked
            .get(1)
            .map(|c| (sigmoid(best_l - c.raw_logit) - 0.5).max(0.0))
            .unwrap_or(effective_prob)
    };

    let prop_rejected = dom_regime == ChoiceTaskRegime::PropositionEntailment
        && (rel_diff < v93.regimes[2].min_rel_entail_diff || analysis.top1_rel_probs[1] > 0.52);
    let r0_min_gate = if dom_regime == ChoiceTaskRegime::LexicalTrust {
        0.0
    } else {
        options.min_alignment * 0.5
    };
    let accept = !analysis.structural_conflict
        && !prop_rejected
        && effective_prob >= mixed_thr.max(r0_min_gate)
        && (margin
            >= mixed_margin_req.max(if dom_regime == ChoiceTaskRegime::LexicalTrust {
                0.0
            } else {
                options.min_margin * 0.25
            })
            || analysis.used_r0_override
            || dom_regime == ChoiceTaskRegime::LexicalTrust);

    let raw_sem_top = base_row.outcome.ranking.first().map(|c| c.label.clone());
    let ev = DecisionEvidenceBreakdown {
        raw_lexical_alignment: analysis.feats[0],
        raw_semantic_compatibility: analysis.feats[2],
        applicability_prob: Some(analysis.regime_probs[1] + analysis.regime_probs[2]),
        selected_correctness_prob: Some(effective_prob),
        calibrated_confidence: Some(effective_prob),
        uncalibrated_evidence_strength: analysis.top1_rel_probs[0] - analysis.top1_rel_probs[1],
        confidence_source: format!("v93:{}", dom_regime.as_str()),
        raw_semantic_top_label: raw_sem_top.clone(),
        raw_semantic_margin: base_row.outcome.margin,
        selected_margin: margin,
        selected_differs_from_raw_semantic: raw_sem_top.as_deref() != Some(chosen_label.as_str()),
        structural_guard_rechecked_selected: analysis.structural_conflict || prop_rejected,
        structural_detail: Some(format!(
            "rel=[{:.3},{:.3},{:.3}] regimes=[{:.2},{:.2},{:.2}]",
            analysis.top1_rel_probs[0],
            analysis.top1_rel_probs[1],
            analysis.top1_rel_probs[2],
            analysis.regime_probs[0],
            analysis.regime_probs[1],
            analysis.regime_probs[2]
        )),
        route_mode: Some(format!("v93_{}", dom_regime.as_str())),
    };

    if accept {
        SemanticChoiceOutcome {
            choice: Some(chosen_label),
            abstained: false,
            reason: format!("v93_{}_accepted", dom_regime.as_str()),
            confidence: effective_prob,
            margin,
            missing_candidate: false,
            ambiguous: false,
            ranking: ranked,
            raw_ranking: base_row.outcome.raw_ranking,
            decision_evidence: Some(ev),
        }
    } else {
        let reason = if analysis.structural_conflict {
            "v93_structural_or_role_conflict".to_string()
        } else if prop_rejected {
            "v93_proposition_not_entailed".to_string()
        } else if margin < mixed_margin_req && effective_prob >= mixed_thr {
            "v93_near_neighbor_ambiguous".to_string()
        } else {
            format!("v93_{}_missing_candidate", dom_regime.as_str())
        };
        SemanticChoiceOutcome {
            choice: None,
            abstained: true,
            reason,
            confidence: effective_prob,
            margin,
            missing_candidate: margin >= mixed_margin_req || effective_prob < mixed_thr,
            ambiguous: margin < mixed_margin_req && effective_prob >= mixed_thr,
            ranking: ranked,
            raw_ranking: base_row.outcome.raw_ranking,
            decision_evidence: Some(ev),
        }
    }
}

/// Canonical `SemanticCompilerModel::decide` entry point for V9.3 artifacts.
pub fn decide_v93(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
) -> SemanticChoiceOutcome {
    let cand_specs: Vec<Candidate> = candidates
        .iter()
        .map(|(l, d)| Candidate {
            label: l.clone(),
            description: d.clone(),
        })
        .collect();
    let opts = DynamicChoiceOptions::default();
    let r0_out = crate::dynamic_choice::decide(query, &cand_specs, None, &opts);
    evaluate_v93_choice(model, query, candidates, &r0_out, &opts)
}

/// Multinomial L2 softmax regression for the continuous 3-regime Choice task router (`train` ONLY).
/// Standardized and inverse-frequency balanced across regimes so minority pools (`LexicalTrust`,
/// `PropositionEntailment`) are routed as reliably as large `OpenWorldIntent` pools.
pub fn fit_continuous_task_router(
    xs: &[Vec<f64>],
    labels: &[usize],
    l2: f64,
    epochs: usize,
) -> (Vec<f32>, Vec<f32>, Vec<f32>, Vec<f32>) {
    let mut w = vec![0.0f64; NUM_TASK_REGIMES * NUM_REGIME_ROUTER_FEATURES];
    let mut b = vec![0.0f64; NUM_TASK_REGIMES];
    if xs.is_empty() || xs.len() != labels.len() {
        return (
            vec![0.0; w.len()],
            vec![0.0; b.len()],
            vec![0.0; NUM_REGIME_ROUTER_FEATURES],
            vec![1.0; NUM_REGIME_ROUTER_FEATURES],
        );
    }
    let n = xs.len() as f64;
    let mut means = [0.0f64; NUM_REGIME_ROUTER_FEATURES];
    for x in xs {
        for j in 0..NUM_REGIME_ROUTER_FEATURES {
            means[j] += x[j] / n;
        }
    }
    let mut vars = [0.0f64; NUM_REGIME_ROUTER_FEATURES];
    for x in xs {
        for j in 0..NUM_REGIME_ROUTER_FEATURES {
            vars[j] += (x[j] - means[j]).powi(2) / n;
        }
    }
    let stds: Vec<f64> = vars.iter().map(|v| v.sqrt().max(0.05)).collect();

    let mut counts = [0usize; NUM_TASK_REGIMES];
    for &y in labels {
        if y < NUM_TASK_REGIMES {
            counts[y] += 1;
        }
    }
    let active_cls = counts.iter().filter(|&&c| c > 0).count().max(1) as f64;
    let sample_weights: Vec<f64> = labels
        .iter()
        .map(|&y| {
            let c = counts[y.min(NUM_TASK_REGIMES - 1)].max(1) as f64;
            1.0 / (active_cls * c)
        })
        .collect();

    let xs_std: Vec<Vec<f64>> = xs
        .iter()
        .map(|x| {
            (0..NUM_REGIME_ROUTER_FEATURES)
                .map(|j| (x[j] - means[j]) / stds[j])
                .collect()
        })
        .collect();

    let lr = 0.14f64;
    for _ in 0..epochs.max(350) {
        let mut gw = vec![0.0f64; w.len()];
        let mut gb = vec![0.0f64; b.len()];
        for ((x, &y), &wi) in xs_std.iter().zip(labels.iter()).zip(sample_weights.iter()) {
            let mut logits = [0.0f64; NUM_TASK_REGIMES];
            for (r, out) in logits.iter_mut().enumerate().take(NUM_TASK_REGIMES) {
                let mut z = b[r];
                for (j, &xj) in x.iter().enumerate().take(NUM_REGIME_ROUTER_FEATURES) {
                    z += w[r * NUM_REGIME_ROUTER_FEATURES + j] * xj;
                }
                *out = z;
            }
            let m = logits[0].max(logits[1]).max(logits[2]);
            let exps = [
                (logits[0] - m).exp(),
                (logits[1] - m).exp(),
                (logits[2] - m).exp(),
            ];
            let s = (exps[0] + exps[1] + exps[2]).max(1e-12);
            for r in 0..NUM_TASK_REGIMES {
                let target = if r == y { 1.0 } else { 0.0 };
                let d = (exps[r] / s - target) * wi;
                gb[r] += d;
                for (j, &xj) in x.iter().enumerate().take(NUM_REGIME_ROUTER_FEATURES) {
                    gw[r * NUM_REGIME_ROUTER_FEATURES + j] += d * xj;
                }
            }
        }
        for r in 0..NUM_TASK_REGIMES {
            b[r] = (b[r] - lr * gb[r]).clamp(-6.0, 6.0);
            for j in 0..NUM_REGIME_ROUTER_FEATURES {
                let idx = r * NUM_REGIME_ROUTER_FEATURES + j;
                w[idx] = (w[idx] - lr * (gw[idx] + l2 * w[idx])).clamp(-6.0, 6.0);
            }
        }
    }
    (
        w.into_iter().map(|v| v as f32).collect(),
        b.into_iter().map(|v| v as f32).collect(),
        means.into_iter().map(|v| v as f32).collect(),
        stds.into_iter().map(|v| v as f32).collect(),
    )
}

#[derive(Debug, Clone)]
pub struct V93ChoiceExample {
    pub query: String,
    pub candidates: Vec<(String, String)>,
    /// `None` = Missing-candidate / OOS negative example.
    pub gold_label: Option<String>,
    /// Ground-truth task regime used ONLY during supervised router training (`head_fit`).
    pub regime_hint: ChoiceTaskRegime,
    pub weight: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V93ChoiceFitMode {
    T1OpenWorldHead,
    T2LexicalTrustRouter,
    T3PropEntailChoice,
    T4JointRouterUncalibrated,
    T5JointRouterOOFCalibrated,
    T6FullV93,
}

/// 1D regularized logistic calibration `(a, b)` fit strictly on held-out calibration scores.
pub fn fit_platt_1d(logits: &[f64], labels: &[f64], weights: &[f64]) -> (f64, f64) {
    if logits.len() < 4 || logits.len() != labels.len() {
        return (1.0, 0.0);
    }
    let xs: Vec<Vec<f64>> = logits.iter().map(|&z| vec![z]).collect();
    let (w, b) = crate::semantic_v92::fit_weighted_logistic_l2(&xs, labels, weights, 0.01, 400);
    (
        w.first().copied().unwrap_or(1.0).clamp(0.15, 6.0),
        b.clamp(-6.0, 6.0),
    )
}

/// Standardizes features per regime, optimizes L2-regularized weighted logistic regression,
/// and folds `(mean, std)` algebraically back into raw `(weights, bias)` so inference runs
/// cleanly without changing `ChoiceRegimeHeadSpec`.
pub(crate) fn fit_standardized_weighted_logistic_l2(
    xs: &[Vec<f64>],
    ys: &[f64],
    ws: &[f64],
    damp: &[f64],
    l2: f64,
    epochs: usize,
) -> (Vec<f64>, f64) {
    let d = xs.first().map(|r| r.len()).unwrap_or(0);
    if d == 0 || xs.is_empty() {
        return (vec![0.0; d], 0.0);
    }
    let n = xs.len() as f64;
    let mut means = vec![0.0f64; d];
    for x in xs {
        for j in 0..d {
            means[j] += x[j] / n;
        }
    }
    let mut stds = vec![0.0f64; d];
    for x in xs {
        for j in 0..d {
            stds[j] += (x[j] - means[j]).powi(2) / n;
        }
    }
    for s in &mut stds {
        *s = s.sqrt().max(0.05);
    }
    let xs_std: Vec<Vec<f64>> = xs
        .iter()
        .map(|x| {
            (0..d)
                .map(|j| {
                    let g = damp.get(j).copied().unwrap_or(1.0);
                    ((x[j] - means[j]) / stds[j]).clamp(-6.0, 6.0) * g
                })
                .collect()
        })
        .collect();
    let (w_std, b_std) = crate::semantic_v92::fit_weighted_logistic_l2(&xs_std, ys, ws, l2, epochs);
    let mut w_raw = vec![0.0f64; d];
    let mut b_raw = b_std;
    for j in 0..d {
        let g = damp.get(j).copied().unwrap_or(1.0);
        let scale = g / stds[j];
        w_raw[j] = w_std[j] * scale;
        b_raw -= w_raw[j] * means[j];
    }
    (w_raw, b_raw)
}

fn extract_choice_analyses<'a>(
    m: &SemanticCompilerModel,
    rows: &'a [V93ChoiceExample],
) -> Vec<(&'a V93ChoiceExample, ChoiceCandidateAnalysis)> {
    let mut out = Vec::with_capacity(rows.len());
    let opts = DynamicChoiceOptions::default();
    for ex in rows {
        let cand_specs: Vec<Candidate> = ex
            .candidates
            .iter()
            .map(|(l, d)| Candidate {
                label: l.clone(),
                description: d.clone(),
            })
            .collect();
        let r0_out = crate::dynamic_choice::decide(&ex.query, &cand_specs, None, &opts);
        let mut ranked =
            crate::semantic_v92::evaluate_v92_with_details(m, &ex.query, &ex.candidates)
                .outcome
                .ranking;
        if let Some(v93) = &m.spec.v93 {
            if v93.rerank_rel_weight.abs() > 1e-6 && ranked.len() >= 2 {
                let rf_pre =
                    extract_choice_regime_features(&ex.query, &ex.candidates, &r0_out, &ranked);
                let rp_pre = router_probs(v93, &rf_pre);
                if rp_pre[2] >= 0.35 {
                    let eff_w = v93.rerank_rel_weight * rp_pre[2];
                    let top_k = ranked.len().min(5);
                    for item in ranked.iter_mut().take(top_k) {
                        if let Some((_, desc)) =
                            ex.candidates.iter().find(|(lbl, _)| *lbl == item.label)
                        {
                            if let Some(rp) = predict_relation_with_model(m, &ex.query, desc) {
                                let sf = extract_pair_structural_features(&ex.query, desc);
                                let rel_score = (rp[0] - 0.90 * rp[1] - 0.25 * rp[2])
                                    - 0.75 * (sf[0] + sf[1] + sf[2]);
                                item.raw_logit += eff_w * rel_score;
                                item.compatibility_prob = (1.0
                                    / (1.0 + (-item.raw_logit).clamp(-40.0, 40.0).exp()))
                                .clamp(0.0, 1.0);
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
            }
        }
        if ranked.is_empty() {
            continue;
        }
        let an = analyze_choice_for_v93(m, &ex.query, &ex.candidates, &r0_out, &ranked);
        out.push((ex, an));
    }
    out
}

/// Fit continuous task router (`head_fit` ONLY), per-regime decision heads (`head_fit` ONLY),
/// and per-regime Platt + threshold operating points (`cal` ONLY).
pub fn fit_task_conditioned_choice_v93(
    model: &mut SemanticCompilerModel,
    head_fit: &[V93ChoiceExample],
    cal_set: &[V93ChoiceExample],
    mode: V93ChoiceFitMode,
) -> Result<()> {
    if model.spec.v93.is_none() {
        bail!("fit_task_conditioned_choice_v93 requires SemanticV93Spec initialized on model");
    }

    let use_rerank = matches!(
        mode,
        V93ChoiceFitMode::T3PropEntailChoice | V93ChoiceFitMode::T6FullV93
    );
    if let Some(v93_mut) = model.spec.v93.as_mut() {
        v93_mut.rerank_rel_weight = if use_rerank { 1.35 } else { 0.0 };
    }

    // 1. Fit continuous 3-regime router purely on `head_fit` observable pool geometry & align features.
    let fit_rows = extract_choice_analyses(model, head_fit);
    match mode {
        V93ChoiceFitMode::T1OpenWorldHead => {
            if let Some(v93_mut) = model.spec.v93.as_mut() {
                v93_mut.router_weights.fill(0.0);
                v93_mut.router_bias = vec![-25.0, 0.0, -25.0];
                v93_mut.router_means = vec![0.0; NUM_REGIME_ROUTER_FEATURES];
                v93_mut.router_stds = vec![1.0; NUM_REGIME_ROUTER_FEATURES];
            }
        }
        V93ChoiceFitMode::T2LexicalTrustRouter => {
            let mut rxs = Vec::new();
            let mut rys = Vec::new();
            for (ex, an) in &fit_rows {
                let y = if ex.regime_hint == ChoiceTaskRegime::LexicalTrust {
                    0usize
                } else {
                    1usize
                };
                rxs.push(an.regime_feats.to_vec());
                rys.push(y);
            }
            let (mut rw, mut rb, rm, rs) = fit_continuous_task_router(&rxs, &rys, 0.03, 350);
            rb[2] = -25.0;
            for j in 0..NUM_REGIME_ROUTER_FEATURES {
                rw[2 * NUM_REGIME_ROUTER_FEATURES + j] = 0.0;
            }
            if let Some(v93_mut) = model.spec.v93.as_mut() {
                v93_mut.router_weights = rw;
                v93_mut.router_bias = rb;
                v93_mut.router_means = rm;
                v93_mut.router_stds = rs;
            }
        }
        _ => {
            let mut rxs = Vec::new();
            let mut rys = Vec::new();
            for (ex, an) in &fit_rows {
                rxs.push(an.regime_feats.to_vec());
                rys.push(ex.regime_hint as usize);
            }
            let (rw, rb, rm, rs) = fit_continuous_task_router(&rxs, &rys, 0.03, 400);
            if let Some(v93_mut) = model.spec.v93.as_mut() {
                v93_mut.router_weights = rw;
                v93_mut.router_bias = rb;
                v93_mut.router_means = rm;
                v93_mut.router_stds = rs;
            }
        }
    }

    // 2. Fit each regime's decision head strictly on `head_fit` examples assigned to that regime
    //    (`LexicalTrust`, `OpenWorldIntent`, `PropositionEntailment`).
    let mut reg_xs: [Vec<Vec<f64>>; NUM_TASK_REGIMES] = [Vec::new(), Vec::new(), Vec::new()];
    let mut reg_ys: [Vec<f64>; NUM_TASK_REGIMES] = [Vec::new(), Vec::new(), Vec::new()];
    let mut reg_ws: [Vec<f64>; NUM_TASK_REGIMES] = [Vec::new(), Vec::new(), Vec::new()];

    for (ex, an) in &fit_rows {
        let r = match mode {
            V93ChoiceFitMode::T1OpenWorldHead => 1usize,
            V93ChoiceFitMode::T2LexicalTrustRouter => {
                if ex.regime_hint == ChoiceTaskRegime::LexicalTrust {
                    0
                } else {
                    1
                }
            }
            _ => ex.regime_hint as usize,
        };
        let selected = if an.used_r0_override || r == 0 {
            an.r0_best_label.as_deref().unwrap_or(&an.top1_label)
        } else {
            an.top1_label.as_str()
        };
        let is_correct = match &ex.gold_label {
            Some(g) => selected == g.as_str(),
            None => false,
        };
        let y = if is_correct { 1.0 } else { 0.0 };
        reg_xs[r].push(an.feats.to_vec());
        reg_ys[r].push(y);
        let w = if ex.gold_label.is_none() {
            ex.weight * 1.40
        } else if !is_correct {
            ex.weight * 0.72
        } else {
            ex.weight
        };
        reg_ws[r].push(w);
    }

    let mut fitted_heads = vec![ChoiceRegimeHeadSpec::default(); NUM_TASK_REGIMES];
    for r in 0..NUM_TASK_REGIMES {
        fitted_heads[r].regime = ChoiceTaskRegime::from_index(r);
        if reg_xs[r].len() >= 6 {
            let mut damp = vec![1.0f64; NUM_CHOICE_REGIME_FEATURES];
            let l2 = match r {
                1 => {
                    // Damp lexical exact_cov & r0_margin so pool-invariant similarity signals lead OpenWorld.
                    damp[0] = 0.25;
                    damp[1] = 0.25;
                    damp[10] = 0.02;
                    0.28
                }
                0 => {
                    damp[6] = 0.25;
                    damp[5] = 0.35;
                    0.20
                }
                _ => 0.12,
            };
            let (mut w, b) = fit_standardized_weighted_logistic_l2(
                &reg_xs[r], &reg_ys[r], &reg_ws[r], &damp, l2, 600,
            );
            // Enforce monotonic non-negativity on positive alignment/similarity features so
            // multicollinearity across pools never inverts `maxsim_cov` or `dense_cos`.
            if r == 0 || r == 1 {
                for j in [0usize, 1, 2, 3, 4, 5, 6, 14] {
                    if w[j] < 0.0 {
                        w[j] = 0.0;
                    }
                }
            }
            fitted_heads[r].weights = w.into_iter().map(|v| v as f32).collect();
            fitted_heads[r].bias = b as f32;
        } else {
            // Clean analytic prior when sparse in one regime slice
            fitted_heads[r].weights = match r {
                0 => vec![
                    4.5, 5.0, 1.0, 0.2, 0.0, 0.5, 0.0, -2.0, -0.5, 0.0, 2.5, -4.0, -4.0, -4.0, 0.0,
                    1.5,
                ],
                2 => vec![
                    0.8, 0.6, 1.5, 1.2, 0.3, 0.6, 4.2, -4.8, -1.8, 2.8, 0.5, -4.0, -4.0, -4.0,
                    -0.8, 1.6,
                ],
                _ => vec![
                    1.2, 1.0, 3.2, 1.6, 0.4, 1.2, 1.4, -2.0, -0.8, 0.8, 0.4, -3.5, -3.5, -3.5,
                    -0.5, 0.8,
                ],
            };
            fitted_heads[r].bias = match r {
                0 => -1.5,
                2 => -1.6,
                _ => -2.2,
            };
        }
        // Regime-specific safe defaults prior to held-out calibration
        fitted_heads[r].min_margin = match r {
            0 => 0.02,
            2 => 0.005,
            _ => 0.012,
        };
        fitted_heads[r].min_rel_entail_diff = if matches!(
            mode,
            V93ChoiceFitMode::T3PropEntailChoice | V93ChoiceFitMode::T6FullV93
        ) && r == 2
        {
            0.05
        } else {
            -0.80
        };
    }

    if let Some(v93_mut) = model.spec.v93.as_mut() {
        v93_mut.regimes = fitted_heads;
    }

    if matches!(mode, V93ChoiceFitMode::T4JointRouterUncalibrated) || cal_set.is_empty() {
        return Ok(());
    }

    // 3. Out-of-fold / held-out `cal_set` ONLY calibration: fit per-regime Platt `(a_r, b_r)`
    //    and optimize acceptance thresholds per regime to maximize ID CR with bounded FAR.
    #[derive(Clone, Copy)]
    struct CalRow {
        z: f64,
        is_correct: bool,
        is_id: bool,
        rel_diff: f64,
        weight: f64,
    }
    let cal_rows = extract_choice_analyses(model, cal_set);
    let mut cal_scores: [Vec<CalRow>; NUM_TASK_REGIMES] = [Vec::new(), Vec::new(), Vec::new()];

    let cur_regimes = model.spec.v93.as_ref().expect("v93").regimes.clone();
    for (ex, an) in &cal_rows {
        let mut dom_r = 1usize;
        if an.regime_probs[0] >= an.regime_probs[1] && an.regime_probs[0] >= an.regime_probs[2] {
            dom_r = 0;
        } else if an.regime_probs[2] >= an.regime_probs[1]
            && an.regime_probs[2] >= an.regime_probs[0]
        {
            dom_r = 2;
        }
        if mode == V93ChoiceFitMode::T1OpenWorldHead {
            dom_r = 1;
        }
        let rh = &cur_regimes[dom_r];
        let mut z = rh.bias as f64;
        for (wi, xi) in rh.weights.iter().zip(an.feats.iter()) {
            z += (*wi as f64) * *xi;
        }
        let selected = if an.used_r0_override || dom_r == 0 {
            an.r0_best_label.as_deref().unwrap_or(&an.top1_label)
        } else {
            an.top1_label.as_str()
        };
        let is_id = ex.gold_label.is_some();
        let is_correct = ex.gold_label.as_deref() == Some(selected);
        cal_scores[dom_r].push(CalRow {
            z,
            is_correct,
            is_id,
            rel_diff: an.top1_rel_probs[0] - an.top1_rel_probs[1],
            weight: ex.weight,
        });
    }

    if let Some(v93_mut) = model.spec.v93.as_mut() {
        for (r, r_scores) in cal_scores.iter().enumerate().take(NUM_TASK_REGIMES) {
            if r_scores.len() < 4 {
                continue;
            }
            let zs: Vec<f64> = r_scores.iter().map(|x| x.z).collect();
            let ys: Vec<f64> = r_scores
                .iter()
                .map(|x| if x.is_correct { 1.0 } else { 0.0 })
                .collect();
            let ws: Vec<f64> = r_scores.iter().map(|x| x.weight).collect();
            let (pa, pb) = fit_platt_1d(&zs, &ys, &ws);
            v93_mut.regimes[r].platt_a = pa;
            v93_mut.regimes[r].platt_b = pb;

            let n_id = r_scores.iter().filter(|x| x.is_id).count().max(1);
            let n_miss = r_scores.iter().filter(|x| !x.is_id).count();
            let max_far = match r {
                0 => 0.30,
                2 => 0.125,
                _ => 0.112,
            };
            let wrong_w = if r == 2 { 0.05 } else { 0.015 };

            let rel_grid: &[f64] = if r == 2
                && matches!(
                    mode,
                    V93ChoiceFitMode::T3PropEntailChoice | V93ChoiceFitMode::T6FullV93
                ) {
                &[0.0, 0.05, 0.10, 0.16, 0.24]
            } else {
                &[v93_mut.regimes[r].min_rel_entail_diff]
            };

            let max_ti = if r == 2 { 64 } else { 86 };
            let mut best_thr = 0.45f64;
            let mut best_rel_diff = v93_mut.regimes[r].min_rel_entail_diff;
            let mut best_obj = f64::NEG_INFINITY;
            for &rel_req in rel_grid {
                for ti in 4..=max_ti {
                    let thr = ti as f64 * 0.01;
                    let mut right_id = 0usize;
                    let mut wrong_id = 0usize;
                    let mut fp_miss = 0usize;
                    for item in r_scores {
                        let p = sigmoid(pa * item.z + pb);
                        let prop_ok = r != 2 || item.rel_diff >= rel_req;
                        if p >= thr && prop_ok {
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
                    let penalty = if far > max_far {
                        12.0 * (far - max_far)
                    } else {
                        0.0
                    };
                    let obj = cr - wrong_w * wrong_rate - penalty;
                    if obj > best_obj {
                        best_obj = obj;
                        best_thr = thr;
                        best_rel_diff = rel_req;
                    }
                }
            }
            v93_mut.regimes[r].accept_threshold = best_thr;
            v93_mut.regimes[r].min_rel_entail_diff = best_rel_diff;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic_compiler::{ContrastiveGroup, RepresentationFlavor, SemanticTrainConfig};
    use crate::semantic_v91::train_semantic_model_v91;

    fn tiny_base_model() -> SemanticCompilerModel {
        let groups = vec![
            ContrastiveGroup {
                query: "Alice hired Bob for the audit".to_string(),
                candidate_descriptions: vec![
                    "Alice recruited Bob".to_string(),
                    "Bob hired Alice".to_string(),
                    "Order refunded".to_string(),
                ],
                positive_index: Some(0),
                teacher_probs: None,
            },
            ContrastiveGroup {
                query: "Pagamento aprovado no cartao".to_string(),
                candidate_descriptions: vec![
                    "Cobranca confirmada".to_string(),
                    "Fatura pendente".to_string(),
                ],
                positive_index: Some(0),
                teacher_probs: None,
            },
        ];
        let mut init = Vec::new();
        for tok in [
            "alice",
            "hired",
            "bob",
            "audit",
            "recruited",
            "order",
            "refunded",
            "pagamento",
            "aprovado",
            "cartao",
            "cobranca",
            "confirmada",
            "fatura",
            "pendente",
        ] {
            init.push((tok.to_string(), vec![0.1; 16]));
        }
        let cfg = SemanticTrainConfig {
            flavor: RepresentationFlavor::DistilledContextualV91,
            dim: 16,
            subword_buckets: 128,
            max_vocab: 256,
            epochs: 2,
            ..Default::default()
        };
        train_semantic_model_v91(&groups, Some(&init), &[], &cfg).expect("tiny base model")
    }

    #[test]
    fn test_bptt_finite_difference_gradient_check() {
        let base = tiny_base_model();
        let spec = SemanticV93Spec::random_init(true, 16, 8, 8, 12, 42, "test");
        let prem = "Alice hired Bob";
        let hyp = "Alice recruited Bob";
        let target = [0.85f32, 0.05, 0.10];

        let cache = forward_relation_neural(&spec, &base, prem, hyp);
        let p = softmax3(cache.logits, 1.0);
        let d_logits = [
            p[0] as f32 - target[0],
            p[1] as f32 - target[1],
            p[2] as f32 - target[2],
        ];
        let mut grads = zero_like_spec(&spec);
        backward_relation_neural(&spec, &cache, d_logits, &mut grads);

        let ce_loss = |s: &SemanticV93Spec| -> f64 {
            let c = forward_relation_neural(s, &base, prem, hyp);
            let q = softmax3(c.logits, 1.0);
            -(target[0] as f64 * q[0].ln()
                + target[1] as f64 * q[1].ln()
                + target[2] as f64 * q[2].ln())
        };

        let eps = 1e-3f32;
        // Check a representative sample across MLP, Cross-Attention, Pool-U, and Forward/Backward GRU weights
        let probes: [(&str, f32, usize); 5] = [
            ("w2", grads.rel_mlp.w2[1], 1),
            ("wq", grads.xattn_wq[3], 3),
            ("pool_u", grads.pool_u[2], 2),
            ("gru_fwd_w_ih", grads.gru_fwd.as_ref().unwrap().w_ih[5], 5),
            ("gru_bwd_w_hh", grads.gru_bwd.as_ref().unwrap().w_hh[7], 7),
        ];

        for (name, analytic, idx) in probes {
            let mut s_plus = spec.clone();
            let mut s_minus = spec.clone();
            match name {
                "w2" => {
                    s_plus.rel_mlp.w2[idx] += eps;
                    s_minus.rel_mlp.w2[idx] -= eps;
                }
                "wq" => {
                    s_plus.xattn_wq[idx] += eps;
                    s_minus.xattn_wq[idx] -= eps;
                }
                "pool_u" => {
                    s_plus.pool_u[idx] += eps;
                    s_minus.pool_u[idx] -= eps;
                }
                "gru_fwd_w_ih" => {
                    s_plus.gru_fwd.as_mut().unwrap().w_ih[idx] += eps;
                    s_minus.gru_fwd.as_mut().unwrap().w_ih[idx] -= eps;
                }
                "gru_bwd_w_hh" => {
                    s_plus.gru_bwd.as_mut().unwrap().w_hh[idx] += eps;
                    s_minus.gru_bwd.as_mut().unwrap().w_hh[idx] -= eps;
                }
                _ => unreachable!(),
            }
            let num = ((ce_loss(&s_plus) - ce_loss(&s_minus)) / (2.0 * eps as f64)) as f32;
            let err = (analytic - num).abs();
            assert!(
                err < 2e-3,
                "gradient mismatch on {name}: analytic={analytic}, numeric={num}, err={err}"
            );
        }
    }

    #[test]
    fn test_distillation_learns_non_trivial_relations_and_serializes() {
        let base = tiny_base_model();
        let pairs = vec![
            V93RelationPair {
                premise: "Alice hired Bob".to_string(),
                hypothesis: "Alice recruited Bob".to_string(),
                target_probs: [0.92, 0.03, 0.05],
                weight: 1.5,
            },
            V93RelationPair {
                premise: "Alice hired Bob".to_string(),
                hypothesis: "Bob hired Alice".to_string(),
                target_probs: [0.03, 0.92, 0.05],
                weight: 1.5,
            },
            V93RelationPair {
                premise: "Fatura cancelada".to_string(),
                hypothesis: "Cliente comprou notebook".to_string(),
                target_probs: [0.04, 0.06, 0.90],
                weight: 1.0,
            },
        ];
        let cfg = V93TrainConfig {
            seq_hidden: 8,
            attn_dim: 8,
            mlp_hidden: 16,
            epochs: 25,
            batch_size: 3,
            learning_rate: 0.015,
            ..Default::default()
        };
        let trained = train_semantic_v93_model(&base, &pairs, &cfg).expect("train v93");
        let bytes = trained.to_bytes().expect("serialize");
        let reloaded = SemanticCompilerModel::from_bytes(&bytes).expect("reload");
        let p_ent =
            predict_relation_with_model(&reloaded, "Alice hired Bob", "Alice recruited Bob")
                .expect("pred");
        let p_con = predict_relation_with_model(&reloaded, "Alice hired Bob", "Bob hired Alice")
            .expect("pred");
        assert!(p_ent[0] > p_ent[1] && p_ent[0] > 0.5, "got {:?}", p_ent);
        assert!(p_con[1] > p_con[0] && p_con[1] > 0.5, "got {:?}", p_con);
    }
}
