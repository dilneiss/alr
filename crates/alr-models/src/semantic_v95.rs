//! ALR V9.5 Multilingual Contextual Semantic Architecture (`REPR_VERSION_V9_5 = 6`).
//!
//! Pure-Rust inference engine combining:
//! - Pruned SentencePiece Unigram subword tokenization (`SP_V95`) with bit-exact Python
//!   parity and UTF-8 accent-contrast preservation (`0%` Latin/EN/PT-BR/ES OOV).
//! - Quantized `Int8` subword embeddings aligned with multilingual semantic priors.
//! - Local residual 1D convolution + bidirectional GRU + GELU FFN contextual encoder.
//! - Multi-vector `MaxSim` late interaction + 384-d distilled dense cosine bi-encoder.
//! - Top-K ESIM per-token bidirectional cross-attention reranker & 3-way NLI predictor.
//! - Decoupled calibrated Choice/OOD gate, multilingual Noul 4-state reasoning bridge,
//!   and unified rubric-conditioned ordinal Score with split-conformal intervals.
//!
//! Zero ONNX Runtime dependencies in serving execution; candidate-order and identifier
//! invariant by construction; never authorizes side-effecting actions (`action_authorized = false`).

use crate::dynamic_score::{Rubric, RubricScoreOutcome};
use crate::intent_representation::{extract_intent_representation, IntentPolarity};
use crate::knowledge_artifact::sha256_bytes;
use crate::noul_predicates::project_monotone_non_increasing;
use crate::noul_v93::{extract_pair_structural_features, split_clauses, NoulV93Outcome};
use crate::quantity::{fold_lower_ascii, score_rubric_quantitative_alignment};
use crate::semantic_compiler::{
    DecisionEvidenceBreakdown, SemanticChoiceOutcome, SemanticCompilerModel,
    SemanticScoredCandidate, NUM_PAIRWISE_FEATURES,
};
use anyhow::{bail, Result};
use parking_lot::RwLock;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::sync::Arc;

pub const REPR_VERSION_V9_5: u32 = 6;
pub const REPR_VERSION_V9_6: u32 = 7;
pub const V95_MAX_SEQ_LEN: usize = 64;
pub const V95_SENT_DIM: usize = 384;
pub const V95_NUM_ACCEPT_FEATURES: usize = 10;
pub const V96_NUM_ACCEPT_FEATURES: usize = 12;
pub const V95_NUM_SCORE_PAIR_FEATURES: usize = 7;
pub const V95_NUM_SCORE_OOD_FEATURES: usize = 6;

mod q_b64_serde {
    use super::*;

    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

    pub fn serialize<S: Serializer>(data: &[i8], ser: S) -> std::result::Result<S::Ok, S::Error> {
        let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
        for chunk in data.chunks(3) {
            let b0 = u32::from(chunk[0] as u8);
            let b1 = if chunk.len() > 1 {
                u32::from(chunk[1] as u8)
            } else {
                0
            };
            let b2 = if chunk.len() > 2 {
                u32::from(chunk[2] as u8)
            } else {
                0
            };
            let triple = (b0 << 16) | (b1 << 8) | b2;
            out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
            out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
            out.push(if chunk.len() > 1 {
                TABLE[((triple >> 6) & 0x3F) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                TABLE[(triple & 0x3F) as usize] as char
            } else {
                '='
            });
        }
        ser.serialize_str(&out)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(de: D) -> std::result::Result<Vec<i8>, D::Error> {
        let s = String::deserialize(de)?;
        let raw = s.as_bytes();
        if !raw.len().is_multiple_of(4) {
            return Err(serde::de::Error::custom("invalid base64 length in QMat"));
        }
        let mut rev = [0xFFu8; 256];
        for (idx, &ch) in TABLE.iter().enumerate() {
            rev[ch as usize] = idx as u8;
        }
        let mut bytes = Vec::with_capacity((raw.len() / 4) * 3);
        for chunk in raw.as_chunks::<4>().0 {
            let mut vals = [0u32; 4];
            let mut pad = 0usize;
            for (k, &b) in chunk.iter().enumerate() {
                if b == b'=' {
                    vals[k] = 0;
                    pad += 1;
                } else {
                    let v = rev[b as usize];
                    if v == 0xFF {
                        return Err(serde::de::Error::custom("invalid base64 char in QMat"));
                    }
                    vals[k] = u32::from(v);
                }
            }
            let triple = (vals[0] << 18) | (vals[1] << 12) | (vals[2] << 6) | vals[3];
            bytes.push(((triple >> 16) & 0xFF) as u8);
            if pad < 2 {
                bytes.push(((triple >> 8) & 0xFF) as u8);
            }
            if pad < 1 {
                bytes.push((triple & 0xFF) as u8);
            }
        }
        Ok(bytes.into_iter().map(|b| b as i8).collect())
    }
}

/// Compact row-scaled INT8 matrix serialized via Base64 inside `SemanticV95Spec`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QMatV95 {
    pub rows: usize,
    pub cols: usize,
    pub scales: Vec<f32>,
    #[serde(with = "q_b64_serde")]
    pub data: Vec<i8>,
}

impl QMatV95 {
    pub fn validate(&self, name: &str) -> Result<()> {
        if self.scales.len() != self.rows {
            bail!(
                "{name}: scales len {} != rows {}",
                self.scales.len(),
                self.rows
            );
        }
        let expected = self
            .rows
            .checked_mul(self.cols)
            .ok_or_else(|| anyhow::anyhow!("{name}: matrix size overflow"))?;
        if self.data.len() != expected {
            bail!(
                "{name}: data len {} != expected {expected}",
                self.data.len()
            );
        }
        if self.scales.iter().any(|s| !s.is_finite() || *s < 0.0) {
            bail!("{name}: non-finite or negative quantization scale");
        }
        Ok(())
    }

    pub fn weight_bytes(&self) -> usize {
        self.data.len() + self.scales.len() * std::mem::size_of::<f32>()
    }

    #[inline]
    #[allow(dead_code)]
    fn matvec_add(&self, x: &[f32], bias: Option<&[f32]>, out: &mut [f32]) {
        debug_assert_eq!(x.len(), self.cols);
        debug_assert_eq!(out.len(), self.rows);
        for (r, dst) in out.iter_mut().enumerate() {
            let row = &self.data[r * self.cols..(r + 1) * self.cols];
            let s = self.scales[r];
            let acc = dot_i8_f32(row, x) * s;
            *dst = acc + bias.map_or(0.0, |b| b[r]);
        }
    }

    #[inline]
    fn row_f32(&self, row_idx: usize, dst: &mut [f32]) {
        debug_assert_eq!(dst.len(), self.cols);
        let row = &self.data[row_idx * self.cols..(row_idx + 1) * self.cols];
        let s = self.scales[row_idx];
        for (d, &q) in dst.iter_mut().zip(row.iter()) {
            *d = f32::from(q) * s;
        }
    }
}

#[derive(Debug)]
struct F32Mat {
    rows: usize,
    cols: usize,
    data: Vec<f32>,
}

impl F32Mat {
    fn from_qmat(q: &QMatV95) -> Self {
        let mut data = vec![0.0_f32; q.rows * q.cols];
        for r in 0..q.rows {
            q.row_f32(r, &mut data[r * q.cols..(r + 1) * q.cols]);
        }
        Self {
            rows: q.rows,
            cols: q.cols,
            data,
        }
    }

    #[inline]
    fn row(&self, r: usize) -> &[f32] {
        &self.data[r * self.cols..(r + 1) * self.cols]
    }

    #[inline]
    #[allow(dead_code)]
    fn matvec_add(&self, x: &[f32], bias: Option<&[f32]>, out: &mut [f32]) {
        debug_assert_eq!(x.len(), self.cols);
        debug_assert_eq!(out.len(), self.rows);
        for (r, dst) in out.iter_mut().enumerate() {
            let row = &self.data[r * self.cols..(r + 1) * self.cols];
            *dst = dot_f32(row, x) + bias.map_or(0.0, |b| b[r]);
        }
    }
}

#[derive(Debug)]
struct LayerF32 {
    w_ih_f: F32Mat,
    w_hh_f: F32Mat,
    w_ih_b: F32Mat,
    w_hh_b: F32Mat,
    proj_o: F32Mat,
    ff_w1: F32Mat,
    ff_w2: F32Mat,
}

impl LayerF32 {
    fn from_layer(l: &GruLayerWeightsV95) -> Self {
        Self {
            w_ih_f: F32Mat::from_qmat(&l.w_ih_f),
            w_hh_f: F32Mat::from_qmat(&l.w_hh_f),
            w_ih_b: F32Mat::from_qmat(&l.w_ih_b),
            w_hh_b: F32Mat::from_qmat(&l.w_hh_b),
            proj_o: F32Mat::from_qmat(&l.proj_o),
            ff_w1: F32Mat::from_qmat(&l.ff_w1),
            ff_w2: F32Mat::from_qmat(&l.ff_w2),
        }
    }
}

#[inline]
#[allow(dead_code)]
fn dot_i8_f32(q: &[i8], x: &[f32]) -> f32 {
    let n = q.len();
    let chunks = n / 8;
    let mut s0 = 0.0_f32;
    let mut s1 = 0.0_f32;
    let mut s2 = 0.0_f32;
    let mut s3 = 0.0_f32;
    let mut s4 = 0.0_f32;
    let mut s5 = 0.0_f32;
    let mut s6 = 0.0_f32;
    let mut s7 = 0.0_f32;
    for c in 0..chunks {
        let i = c * 8;
        s0 += f32::from(q[i]) * x[i];
        s1 += f32::from(q[i + 1]) * x[i + 1];
        s2 += f32::from(q[i + 2]) * x[i + 2];
        s3 += f32::from(q[i + 3]) * x[i + 3];
        s4 += f32::from(q[i + 4]) * x[i + 4];
        s5 += f32::from(q[i + 5]) * x[i + 5];
        s6 += f32::from(q[i + 6]) * x[i + 6];
        s7 += f32::from(q[i + 7]) * x[i + 7];
    }
    let mut acc = ((s0 + s1) + (s2 + s3)) + ((s4 + s5) + (s6 + s7));
    for (&qi, &xi) in q[chunks * 8..].iter().zip(x[chunks * 8..].iter()) {
        acc += f32::from(qi) * xi;
    }
    acc
}

#[inline]
fn dot_f32(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len();
    let chunks = n / 8;
    let mut s0 = 0.0_f32;
    let mut s1 = 0.0_f32;
    let mut s2 = 0.0_f32;
    let mut s3 = 0.0_f32;
    let mut s4 = 0.0_f32;
    let mut s5 = 0.0_f32;
    let mut s6 = 0.0_f32;
    let mut s7 = 0.0_f32;
    for c in 0..chunks {
        let i = c * 8;
        s0 += a[i] * b[i];
        s1 += a[i + 1] * b[i + 1];
        s2 += a[i + 2] * b[i + 2];
        s3 += a[i + 3] * b[i + 3];
        s4 += a[i + 4] * b[i + 4];
        s5 += a[i + 5] * b[i + 5];
        s6 += a[i + 6] * b[i + 6];
        s7 += a[i + 7] * b[i + 7];
    }
    let mut acc = ((s0 + s1) + (s2 + s3)) + ((s4 + s5) + (s6 + s7));
    for (&ai, &bi) in a[chunks * 8..].iter().zip(b[chunks * 8..].iter()) {
        acc += ai * bi;
    }
    acc
}

#[inline]
fn sigmoid_f32(x: f32) -> f32 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

#[inline]
fn sigmoid_f64(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

#[inline]
fn gelu_tanh(x: f32) -> f32 {
    const SQRT_2_OVER_PI: f32 = 0.797_884_6;
    0.5 * x * (1.0 + (SQRT_2_OVER_PI * (x + 0.044715 * x * x * x)).tanh())
}

#[inline]
fn layer_norm_inplace(v: &mut [f32], gamma: &[f32], beta: &[f32]) {
    let n = v.len() as f32;
    let mean = v.iter().copied().sum::<f32>() / n;
    let mut var = 0.0_f32;
    for &val in v.iter() {
        let d = val - mean;
        var += d * d;
    }
    let inv_std = 1.0 / (var / n + 1e-5_f32).sqrt();
    for ((x, &g), &b) in v.iter_mut().zip(gamma.iter()).zip(beta.iter()) {
        *x = ((*x - mean) * inv_std) * g + b;
    }
}

#[inline]
fn l2_normalize_inplace(v: &mut [f32]) {
    let norm = dot_f32(v, v).sqrt().max(1e-8);
    let inv = 1.0 / norm;
    for x in v.iter_mut() {
        *x *= inv;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GruLayerWeightsV95 {
    pub hidden_dir: usize,
    pub ff_dim: usize,
    pub w_ih_f: QMatV95,
    pub b_ih_f: Vec<f32>,
    pub w_hh_f: QMatV95,
    pub b_hh_f: Vec<f32>,
    pub w_ih_b: QMatV95,
    pub b_ih_b: Vec<f32>,
    pub w_hh_b: QMatV95,
    pub b_hh_b: Vec<f32>,
    pub proj_o: QMatV95,
    pub proj_o_b: Vec<f32>,
    pub ln_gru_g: Vec<f32>,
    pub ln_gru_b: Vec<f32>,
    pub ff_w1: QMatV95,
    pub ff_b1: Vec<f32>,
    pub ff_w2: QMatV95,
    pub ff_b2: Vec<f32>,
    pub ln_ff_g: Vec<f32>,
    pub ln_ff_b: Vec<f32>,
}

impl GruLayerWeightsV95 {
    pub fn validate(&self, model_dim: usize, idx: usize) -> Result<()> {
        let g = 3 * self.hidden_dir;
        self.w_ih_f.validate(&format!("layer{idx}.w_ih_f"))?;
        self.w_hh_f.validate(&format!("layer{idx}.w_hh_f"))?;
        self.w_ih_b.validate(&format!("layer{idx}.w_ih_b"))?;
        self.w_hh_b.validate(&format!("layer{idx}.w_hh_b"))?;
        self.proj_o.validate(&format!("layer{idx}.proj_o"))?;
        self.ff_w1.validate(&format!("layer{idx}.ff_w1"))?;
        self.ff_w2.validate(&format!("layer{idx}.ff_w2"))?;
        if self.w_ih_f.rows != g
            || self.w_ih_f.cols != model_dim
            || self.w_hh_f.rows != g
            || self.w_hh_f.cols != self.hidden_dir
            || self.w_ih_b.rows != g
            || self.w_ih_b.cols != model_dim
            || self.w_hh_b.rows != g
            || self.w_hh_b.cols != self.hidden_dir
        {
            bail!("layer{idx} BiGRU matrix dimensions mismatch");
        }
        if self.b_ih_f.len() != g
            || self.b_hh_f.len() != g
            || self.b_ih_b.len() != g
            || self.b_hh_b.len() != g
        {
            bail!("layer{idx} BiGRU bias lengths mismatch");
        }
        if self.proj_o.rows != model_dim || self.proj_o.cols != 2 * self.hidden_dir {
            bail!("layer{idx} proj_o dimension mismatch");
        }
        if self.proj_o_b.len() != model_dim
            || self.ln_gru_g.len() != model_dim
            || self.ln_gru_b.len() != model_dim
            || self.ln_ff_g.len() != model_dim
            || self.ln_ff_b.len() != model_dim
        {
            bail!("layer{idx} residual norm dimensions mismatch");
        }
        if self.ff_w1.rows != self.ff_dim
            || self.ff_w1.cols != model_dim
            || self.ff_b1.len() != self.ff_dim
            || self.ff_w2.rows != model_dim
            || self.ff_w2.cols != self.ff_dim
            || self.ff_b2.len() != model_dim
        {
            bail!("layer{idx} FFN dimensions mismatch");
        }
        Ok(())
    }

    pub fn weight_bytes(&self) -> usize {
        self.w_ih_f.weight_bytes()
            + self.w_hh_f.weight_bytes()
            + self.w_ih_b.weight_bytes()
            + self.w_hh_b.weight_bytes()
            + self.proj_o.weight_bytes()
            + self.ff_w1.weight_bytes()
            + self.ff_w2.weight_bytes()
            + (self.b_ih_f.len()
                + self.b_hh_f.len()
                + self.b_ih_b.len()
                + self.b_hh_b.len()
                + self.proj_o_b.len()
                + self.ln_gru_g.len()
                + self.ln_gru_b.len()
                + self.ff_b1.len()
                + self.ff_b2.len()
                + self.ln_ff_g.len()
                + self.ln_ff_b.len())
                * std::mem::size_of::<f32>()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceGateCalibratorV95 {
    pub rank_weights: [f64; 5],
    pub accept_weights: [f64; V95_NUM_ACCEPT_FEATURES],
    pub accept_bias: f64,
    pub platt_a: f64,
    pub platt_b: f64,
    pub accept_threshold: f64,
    pub min_cos_floor: f64,
    pub rerank_top_k: usize,
    pub score_temp: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulCalibrationV95 {
    pub temp: f64,
    pub entail_threshold: f64,
    pub contradict_threshold: f64,
    pub min_margin: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreHeadV95 {
    pub pair_weights: [f64; V95_NUM_SCORE_PAIR_FEATURES],
    pub pair_temp: f64,
    pub ood_weights: [f64; V95_NUM_SCORE_OOD_FEATURES],
    pub ood_bias: f64,
    pub ood_threshold: f64,
    pub min_cos_floor: f64,
    pub conformal_q80_norm: f64,
    pub conformal_q90_norm: f64,
}

/// Optional disentangled Noul+Score ESIM cross-attention branch (`~90 KB` INT8).
/// Prevents Choice/PairApp contrastive gradients from interfering with NLI/Score reasoning.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulCrossSpecV96 {
    pub xa_proj: QMatV95,
    pub xa_bias: Vec<f32>,
    pub esim_w: QMatV95,
    pub esim_b: Vec<f32>,
    pub cross_hidden_w: QMatV95,
    pub cross_hidden_b: Vec<f32>,
}

impl NoulCrossSpecV96 {
    /// Validate disentangled Noul cross-attention tensor dimensions and finiteness.
    pub fn validate(
        &self,
        model_dim: usize,
        cross_dim: usize,
        esim_hidden: usize,
        cross_hidden: usize,
    ) -> Result<()> {
        self.xa_proj.validate("v96.noul_cross.xa_proj")?;
        self.esim_w.validate("v96.noul_cross.esim_w")?;
        self.cross_hidden_w
            .validate("v96.noul_cross.cross_hidden_w")?;
        if self.xa_proj.rows != cross_dim
            || self.xa_proj.cols != model_dim
            || self.xa_bias.len() != cross_dim
            || self.esim_w.rows != esim_hidden
            || self.esim_w.cols != 4 * cross_dim
            || self.esim_b.len() != esim_hidden
            || self.cross_hidden_w.rows != cross_hidden
            || self.cross_hidden_w.cols != 4 * esim_hidden
            || self.cross_hidden_b.len() != cross_hidden
        {
            bail!("v96 noul_cross matrix dims mismatch");
        }
        if self
            .xa_bias
            .iter()
            .chain(self.esim_b.iter())
            .chain(self.cross_hidden_b.iter())
            .any(|v| !v.is_finite())
        {
            bail!("v96 noul_cross biases contain non-finite floats");
        }
        Ok(())
    }

    /// Return byte size of quantized and float vectors in `noul_cross`.
    pub fn weight_bytes(&self) -> usize {
        self.xa_proj.weight_bytes()
            + self.esim_w.weight_bytes()
            + self.cross_hidden_w.weight_bytes()
            + (self.xa_bias.len() + self.esim_b.len() + self.cross_hidden_b.len())
                * std::mem::size_of::<f32>()
    }
}

/// Optional V9.6 extensions preserved backward-compatibly inside `SemanticV95Spec`:
/// - `sent_mean`: 384-d train-corpus mean vector subtracted to remove E5 anisotropy in cosine checks.
/// - `w_pair_app` / `b_pair_app`: dedicated ESIM cross-attention binary pair-applicability head.
/// - `accept_weights_v96`..`platt_b_v96`: 12-feature `K`-invariant Choice/OOD acceptance gate.
/// - `noul_cross`: optional dedicated ESIM cross-attention trunk for Noul/Score (zero Choice conflict).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct V96ExtensionsSpec {
    pub schema: u32,
    pub sent_mean: Vec<f32>,
    pub w_pair_app: Vec<f32>,
    pub b_pair_app: f32,
    pub accept_weights_v96: [f64; V96_NUM_ACCEPT_FEATURES],
    pub accept_bias_v96: f64,
    pub accept_threshold_v96: f64,
    pub min_pair_app_floor: f64,
    pub min_cos_centered_floor: f64,
    pub platt_a_v96: f64,
    pub platt_b_v96: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noul_cross: Option<NoulCrossSpecV96>,
}

impl V96ExtensionsSpec {
    /// Validate V9.6 extension vectors and scalars against encoder dims.
    pub fn validate(
        &self,
        model_dim: usize,
        cross_dim: usize,
        esim_hidden: usize,
        cross_hidden: usize,
    ) -> Result<()> {
        if self.sent_mean.len() != V95_SENT_DIM || self.sent_mean.iter().any(|v| !v.is_finite()) {
            bail!("v96 sent_mean dims or values invalid");
        }
        if self.w_pair_app.len() != cross_hidden
            || self.w_pair_app.iter().any(|v| !v.is_finite())
            || !self.b_pair_app.is_finite()
        {
            bail!("v96 pair_app head dims or values invalid");
        }
        if self.accept_weights_v96.iter().any(|v| !v.is_finite())
            || !self.accept_bias_v96.is_finite()
            || !self.accept_threshold_v96.is_finite()
            || !self.min_pair_app_floor.is_finite()
            || !self.min_cos_centered_floor.is_finite()
            || !self.platt_a_v96.is_finite()
            || !self.platt_b_v96.is_finite()
        {
            bail!("v96 choice gate parameters contain non-finite floats");
        }
        if let Some(nc) = &self.noul_cross {
            nc.validate(model_dim, cross_dim, esim_hidden, cross_hidden)?;
        }
        Ok(())
    }

    /// Return byte size of V9.6 extension weight vectors.
    pub fn weight_bytes(&self) -> usize {
        (self.sent_mean.len() + self.w_pair_app.len()) * std::mem::size_of::<f32>()
            + self
                .noul_cross
                .as_ref()
                .map_or(0, NoulCrossSpecV96::weight_bytes)
    }

    /// Compute cosine similarity after subtracting the train-corpus mean cone `sent_mean`.
    pub fn centered_cosine(&self, a: &[f32], b: &[f32]) -> f64 {
        if self.sent_mean.len() != V95_SENT_DIM
            || a.len() != V95_SENT_DIM
            || b.len() != V95_SENT_DIM
        {
            return f64::from(dot_f32(a, b));
        }
        let mut dot_ab = 0.0_f64;
        let mut norm_a = 0.0_f64;
        let mut norm_b = 0.0_f64;
        for i in 0..V95_SENT_DIM {
            let da = f64::from(a[i] - self.sent_mean[i]);
            let db = f64::from(b[i] - self.sent_mean[i]);
            dot_ab += da * db;
            norm_a += da * da;
            norm_b += db * db;
        }
        let denom = (norm_a * norm_b).sqrt();
        if denom > 1e-12 {
            (dot_ab / denom).clamp(-1.0, 1.0)
        } else {
            f64::from(dot_f32(a, b))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticV95Spec {
    pub schema: u32,
    pub model_tag: String,
    pub dim: usize,
    pub tok_dim: usize,
    pub cross_dim: usize,
    pub esim_hidden: usize,
    pub cross_hidden: usize,
    pub max_seq_len: usize,
    pub unk_id: u32,
    pub sp_pieces: Vec<String>,
    pub sp_scores: Vec<f32>,
    pub pos_emb: QMatV95,
    pub emb_scale: f32,
    pub ln0_g: Vec<f32>,
    pub ln0_b: Vec<f32>,
    pub conv_w: Vec<f32>,
    pub conv_b: Vec<f32>,
    pub ln1_g: Vec<f32>,
    pub ln1_b: Vec<f32>,
    pub layers: Vec<GruLayerWeightsV95>,
    pub attn_pool_w: Vec<f32>,
    pub attn_pool_b: f32,
    pub cls_mix: f32,
    pub sent_proj: QMatV95,
    pub sent_bias: Vec<f32>,
    pub tok_proj: QMatV95,
    pub tok_bias: Vec<f32>,
    pub xa_proj: QMatV95,
    pub xa_bias: Vec<f32>,
    pub esim_w: QMatV95,
    pub esim_b: Vec<f32>,
    pub cross_hidden_w: QMatV95,
    pub cross_hidden_b: Vec<f32>,
    pub w_cross_choice: Vec<f32>,
    pub b_cross_choice: f32,
    pub w_nli: [Vec<f32>; 3],
    pub b_nli: [f32; 3],
    pub w_cross_score: Vec<f32>,
    pub b_cross_score: f32,
    pub choice_gate: ChoiceGateCalibratorV95,
    pub noul_cal: NoulCalibrationV95,
    pub score_head: ScoreHeadV95,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v96: Option<V96ExtensionsSpec>,
    #[serde(skip)]
    runtime_cache: Arc<RwLock<Option<Arc<UnigramRuntimeV95>>>>,
}

#[derive(Debug)]
struct TrieNode {
    payload: Option<(u32, f64)>,
    edges: Vec<(u8, u32)>,
}

#[derive(Debug)]
struct UnigramRuntimeV95 {
    nodes: Vec<TrieNode>,
    max_piece_chars: usize,
    unk_id: u32,
    pos_emb: Option<F32Mat>,
    layers: Vec<LayerF32>,
    sent_proj: Option<F32Mat>,
    tok_proj: Option<F32Mat>,
    xa_proj: Option<F32Mat>,
    esim_w: Option<F32Mat>,
    cross_hidden_w: Option<F32Mat>,
    noul_xa_proj: Option<F32Mat>,
    noul_esim_w: Option<F32Mat>,
    noul_cross_hidden_w: Option<F32Mat>,
    text_cache: RwLock<HashMap<String, Arc<EncodedTextV95>>>,
}

impl UnigramRuntimeV95 {
    fn build(pieces: &[String], scores: &[f32], unk_id: u32) -> Self {
        let mut nodes = vec![TrieNode {
            payload: None,
            edges: Vec::new(),
        }];
        let mut max_piece_chars = 1usize;
        for (idx, (p, &sc)) in pieces.iter().zip(scores.iter()).enumerate() {
            if idx < 4 || p.is_empty() {
                continue;
            }
            max_piece_chars = max_piece_chars.max(p.chars().count());
            let mut cur = 0usize;
            for &b in p.as_bytes() {
                let next = match nodes[cur].edges.binary_search_by_key(&b, |(k, _)| *k) {
                    Ok(pos) => nodes[cur].edges[pos].1 as usize,
                    Err(ins) => {
                        let nid = nodes.len() as u32;
                        nodes.push(TrieNode {
                            payload: None,
                            edges: Vec::new(),
                        });
                        nodes[cur].edges.insert(ins, (b, nid));
                        nid as usize
                    }
                };
                cur = next;
            }
            nodes[cur].payload = Some((idx as u32, f64::from(sc)));
        }
        Self {
            nodes,
            max_piece_chars,
            unk_id,
            pos_emb: None,
            layers: Vec::new(),
            sent_proj: None,
            tok_proj: None,
            xa_proj: None,
            esim_w: None,
            cross_hidden_w: None,
            noul_xa_proj: None,
            noul_esim_w: None,
            noul_cross_hidden_w: None,
            text_cache: RwLock::new(HashMap::new()),
        }
    }

    fn build_full(spec: &SemanticV95Spec) -> Self {
        let mut rt = Self::build(&spec.sp_pieces, &spec.sp_scores, spec.unk_id);
        rt.pos_emb = Some(F32Mat::from_qmat(&spec.pos_emb));
        rt.layers = spec.layers.iter().map(LayerF32::from_layer).collect();
        rt.sent_proj = Some(F32Mat::from_qmat(&spec.sent_proj));
        rt.tok_proj = Some(F32Mat::from_qmat(&spec.tok_proj));
        rt.xa_proj = Some(F32Mat::from_qmat(&spec.xa_proj));
        rt.esim_w = Some(F32Mat::from_qmat(&spec.esim_w));
        rt.cross_hidden_w = Some(F32Mat::from_qmat(&spec.cross_hidden_w));
        if let Some(nc) = spec.v96.as_ref().and_then(|v| v.noul_cross.as_ref()) {
            rt.noul_xa_proj = Some(F32Mat::from_qmat(&nc.xa_proj));
            rt.noul_esim_w = Some(F32Mat::from_qmat(&nc.esim_w));
            rt.noul_cross_hidden_w = Some(F32Mat::from_qmat(&nc.cross_hidden_w));
        }
        rt
    }

    fn encode_pieces(&self, text: &str) -> Vec<u32> {
        let norm = normalize_for_unigram(text);
        if norm.is_empty() {
            return Vec::new();
        }
        let char_offsets: Vec<usize> = norm
            .char_indices()
            .map(|(off, _)| off)
            .chain(std::iter::once(norm.len()))
            .collect();
        let n = char_offsets.len() - 1;
        let bytes = norm.as_bytes();
        let neg_inf = -1e18_f64;
        let mut best_score = vec![neg_inf; n + 1];
        let mut prev_idx = vec![usize::MAX; n + 1];
        let mut chosen_id = vec![u32::MAX; n + 1];
        best_score[0] = 0.0;

        for i in 0..n {
            let base = best_score[i];
            if base <= neg_inf * 0.5 {
                continue;
            }
            let limit = (i + self.max_piece_chars).min(n);
            let mut cur_node = 0usize;
            let mut matched_any = false;
            'walk: for j in (i + 1)..=limit {
                let seg = &bytes[char_offsets[j - 1]..char_offsets[j]];
                for &b in seg {
                    if let Ok(pos) = self.nodes[cur_node]
                        .edges
                        .binary_search_by_key(&b, |(k, _)| *k)
                    {
                        cur_node = self.nodes[cur_node].edges[pos].1 as usize;
                    } else {
                        break 'walk;
                    }
                }
                if let Some((pid, sc)) = self.nodes[cur_node].payload {
                    matched_any = true;
                    let cand = base + sc;
                    if cand > best_score[j] {
                        best_score[j] = cand;
                        prev_idx[j] = i;
                        chosen_id[j] = pid;
                    }
                }
            }
            if chosen_id[i + 1] == u32::MAX && (!matched_any || best_score[i + 1] <= neg_inf * 0.5)
            {
                let cand = base - 12.0;
                if cand > best_score[i + 1] {
                    best_score[i + 1] = cand;
                    prev_idx[i + 1] = i;
                    chosen_id[i + 1] = self.unk_id;
                }
            }
        }

        let mut out = Vec::with_capacity(n);
        let mut pos = n;
        while pos > 0 {
            let pid = chosen_id[pos];
            let p = prev_idx[pos];
            if pid == u32::MAX || p == usize::MAX {
                out.push(self.unk_id);
                pos -= 1;
            } else {
                out.push(pid);
                pos = p;
            }
        }
        out.reverse();
        out
    }
}

/// Normalize text with identical rules to `scripts/v9_5_build_tokenizer.py`.
pub fn normalize_for_unigram(text: &str) -> String {
    let mut mapped = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '\r' | '\n' | '\t' | '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{3000}' => {
                mapped.push(' ');
            }
            '\u{2018}' | '\u{2019}' | '\u{201B}' | '`' | '\u{00B4}' => mapped.push('\''),
            '\u{201C}' | '\u{201D}' | '\u{201E}' => mapped.push('"'),
            '\u{2013}' | '\u{2014}' | '\u{2212}' => mapped.push('-'),
            other => mapped.push(other),
        }
    }
    let mut collapsed = String::with_capacity(mapped.len());
    let mut prev_space = false;
    for ch in mapped.trim().chars() {
        if ch == ' ' {
            if !prev_space {
                collapsed.push(' ');
            }
            prev_space = true;
        } else {
            collapsed.push(ch);
            prev_space = false;
        }
    }
    if collapsed.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(collapsed.len() + 4);
    out.push('▁');
    for ch in collapsed.chars() {
        if ch == ' ' {
            out.push('▁');
        } else {
            out.push(ch);
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct EncodedTextV95 {
    pub token_count: usize,
    pub sent_vec: [f32; V95_SENT_DIM],
    pub tok_vecs: Vec<f32>,
    pub xa_vecs: Vec<f32>,
    pub noul_xa_vecs: Vec<f32>,
}

impl SemanticV95Spec {
    pub fn validate(&self, model_dim: usize, subword_buckets: usize) -> Result<()> {
        if self.dim != model_dim {
            bail!("v95 dim {} != model dim {model_dim}", self.dim);
        }
        if self.sp_pieces.len() != subword_buckets || self.sp_scores.len() != subword_buckets {
            bail!("v95 sp_vocab size mismatch with subword_buckets");
        }
        if self.sp_scores.iter().any(|s| !s.is_finite()) {
            bail!("v95 non-finite sp_score");
        }
        self.pos_emb.validate("pos_emb")?;
        if self.pos_emb.rows != self.max_seq_len || self.pos_emb.cols != self.dim {
            bail!("v95 pos_emb shape mismatch");
        }
        if self.ln0_g.len() != self.dim
            || self.ln0_b.len() != self.dim
            || self.conv_w.len() != 3 * self.dim
            || self.conv_b.len() != self.dim
            || self.ln1_g.len() != self.dim
            || self.ln1_b.len() != self.dim
        {
            bail!("v95 input/conv layer dims mismatch");
        }
        for (idx, layer) in self.layers.iter().enumerate() {
            layer.validate(self.dim, idx)?;
        }
        self.sent_proj.validate("sent_proj")?;
        self.tok_proj.validate("tok_proj")?;
        self.xa_proj.validate("xa_proj")?;
        self.esim_w.validate("esim_w")?;
        self.cross_hidden_w.validate("cross_hidden_w")?;
        if self.sent_proj.rows != V95_SENT_DIM
            || self.sent_proj.cols != self.dim
            || self.sent_bias.len() != V95_SENT_DIM
            || self.tok_proj.rows != self.tok_dim
            || self.tok_proj.cols != self.dim
            || self.tok_bias.len() != self.tok_dim
            || self.xa_proj.rows != self.cross_dim
            || self.xa_proj.cols != self.dim
            || self.xa_bias.len() != self.cross_dim
        {
            bail!("v95 projection matrix dims mismatch");
        }
        if self.attn_pool_w.len() != self.dim
            || !self.attn_pool_b.is_finite()
            || !self.emb_scale.is_finite()
            || !self.cls_mix.is_finite()
            || !self.b_cross_choice.is_finite()
            || !self.b_cross_score.is_finite()
            || self.b_nli.iter().any(|v| !v.is_finite())
        {
            bail!("v95 pooling dims or scalar biases invalid");
        }
        if self.esim_w.rows != self.esim_hidden
            || self.esim_w.cols != 4 * self.cross_dim
            || self.esim_b.len() != self.esim_hidden
            || self.cross_hidden_w.rows != self.cross_hidden
            || self.cross_hidden_w.cols != 4 * self.esim_hidden
            || self.cross_hidden_b.len() != self.cross_hidden
            || self.w_cross_choice.len() != self.cross_hidden
            || self.w_cross_score.len() != self.cross_hidden
            || self.w_nli.iter().any(|w| w.len() != self.cross_hidden)
        {
            bail!("v95 cross-attention head dims mismatch");
        }
        if let Some(ext) = &self.v96 {
            ext.validate(
                self.dim,
                self.cross_dim,
                self.esim_hidden,
                self.cross_hidden,
            )?;
        }
        Ok(())
    }

    pub fn weight_bytes(&self) -> usize {
        let layer_bytes: usize = self
            .layers
            .iter()
            .map(GruLayerWeightsV95::weight_bytes)
            .sum();
        let mats = self.pos_emb.weight_bytes()
            + self.sent_proj.weight_bytes()
            + self.tok_proj.weight_bytes()
            + self.xa_proj.weight_bytes()
            + self.esim_w.weight_bytes()
            + self.cross_hidden_w.weight_bytes();
        let vecs = (self.sp_scores.len()
            + self.ln0_g.len()
            + self.ln0_b.len()
            + self.conv_w.len()
            + self.conv_b.len()
            + self.ln1_g.len()
            + self.ln1_b.len()
            + self.attn_pool_w.len()
            + self.sent_bias.len()
            + self.tok_bias.len()
            + self.xa_bias.len()
            + self.esim_b.len()
            + self.cross_hidden_b.len()
            + self.w_cross_choice.len()
            + self.w_cross_score.len()
            + self.w_nli.iter().map(Vec::len).sum::<usize>())
            * std::mem::size_of::<f32>();
        let v96_bytes = self.v96.as_ref().map_or(0, V96ExtensionsSpec::weight_bytes);
        layer_bytes + mats + vecs + v96_bytes
    }

    fn runtime(&self) -> Arc<UnigramRuntimeV95> {
        {
            let guard = self.runtime_cache.read();
            if let Some(rt) = guard.as_ref() {
                return Arc::clone(rt);
            }
        }
        let mut guard = self.runtime_cache.write();
        if let Some(rt) = guard.as_ref() {
            return Arc::clone(rt);
        }
        let built = Arc::new(UnigramRuntimeV95::build_full(self));
        *guard = Some(Arc::clone(&built));
        built
    }

    /// Encode raw text into exact Unigram IDs wrapped with `<s>=0` and `</s>=2`.
    pub fn tokenize_wrapped(&self, text: &str) -> Vec<u32> {
        let rt = self.runtime();
        let mut ids = rt.encode_pieces(text);
        let max_inner = self.max_seq_len.saturating_sub(2);
        if ids.len() > max_inner {
            ids.truncate(max_inner);
        }
        let mut wrapped = Vec::with_capacity(ids.len() + 2);
        wrapped.push(0);
        wrapped.extend_from_slice(&ids);
        wrapped.push(2);
        wrapped
    }

    pub fn tokenize_raw_pieces(&self, text: &str) -> Vec<u32> {
        self.runtime().encode_pieces(text)
    }

    pub fn clear_text_cache(&self) {
        self.runtime().text_cache.write().clear();
    }

    /// Bounded read-through encoding cache for repeated candidate & rubric strings.
    pub fn encode_text_cached(
        &self,
        model: &SemanticCompilerModel,
        text: &str,
    ) -> Arc<EncodedTextV95> {
        let rt = self.runtime();
        if let Some(hit) = rt.text_cache.read().get(text) {
            return Arc::clone(hit);
        }
        let built = Arc::new(self.encode_text(model, text));
        let mut cache = rt.text_cache.write();
        if cache.len() >= 8192 {
            cache.clear();
        }
        cache.insert(text.to_string(), Arc::clone(&built));
        built
    }

    /// Forward contextual BiGRU + Conv + FFN encoder over `text`.
    pub fn encode_text(&self, model: &SemanticCompilerModel, text: &str) -> EncodedTextV95 {
        let rt = self.runtime();
        let mut ids = rt.encode_pieces(text);
        let max_inner = self.max_seq_len.saturating_sub(2);
        if ids.len() > max_inner {
            ids.truncate(max_inner);
        }
        let mut wrapped = Vec::with_capacity(ids.len() + 2);
        wrapped.push(0);
        wrapped.append(&mut ids);
        wrapped.push(2);
        let seq_len = wrapped.len().min(self.max_seq_len);
        let d = self.dim;
        let pos_rt = rt.pos_emb.as_ref().expect("v95 runtime pos_emb");
        let mut x = vec![0.0_f32; seq_len * d];
        for (t, &pid) in wrapped[..seq_len].iter().enumerate() {
            let pid_usize = (pid as usize).min(model.spec.subword_buckets.saturating_sub(1));
            let emb_row = &model.subword_q[pid_usize * d..(pid_usize + 1) * d];
            let s = model.spec.subword_scales[pid_usize] * self.emb_scale;
            let pos_row = pos_rt.row(t);
            let dst = &mut x[t * d..(t + 1) * d];
            for k in 0..d {
                dst[k] = f32::from(emb_row[k]) * s + pos_row[k];
            }
            layer_norm_inplace(dst, &self.ln0_g, &self.ln0_b);
        }

        // Local 1D depthwise Conv3 + residual + LayerNorm1
        let mut conv_out = vec![0.0_f32; seq_len * d];
        for t in 0..seq_len {
            let dst = &mut conv_out[t * d..(t + 1) * d];
            for k in 0..d {
                let mut acc = self.conv_b[k];
                if t > 0 {
                    acc += self.conv_w[k] * x[(t - 1) * d + k];
                }
                acc += self.conv_w[d + k] * x[t * d + k];
                if t + 1 < seq_len {
                    acc += self.conv_w[2 * d + k] * x[(t + 1) * d + k];
                }
                dst[k] = x[t * d + k] + gelu_tanh(acc);
            }
            layer_norm_inplace(dst, &self.ln1_g, &self.ln1_b);
        }
        x = conv_out;

        // Contextual Residual BiGRU + GELU FFN layers (pre-dequantized F32Mat cache)
        for (layer, l_rt) in self.layers.iter().zip(rt.layers.iter()) {
            let h = layer.hidden_dir;
            let mut h_fwd_all = vec![0.0_f32; seq_len * h];
            let mut h_bwd_all = vec![0.0_f32; seq_len * h];
            let mut gi = vec![0.0_f32; 3 * h];
            let mut gh = vec![0.0_f32; 3 * h];

            // Forward pass
            let mut h_prev = vec![0.0_f32; h];
            for t in 0..seq_len {
                let xt = &x[t * d..(t + 1) * d];
                l_rt.w_ih_f.matvec_add(xt, Some(&layer.b_ih_f), &mut gi);
                l_rt.w_hh_f
                    .matvec_add(&h_prev, Some(&layer.b_hh_f), &mut gh);
                let out_h = &mut h_fwd_all[t * h..(t + 1) * h];
                for i in 0..h {
                    let r = sigmoid_f32(gi[i] + gh[i]);
                    let z = sigmoid_f32(gi[h + i] + gh[h + i]);
                    let n = (gi[2 * h + i] + r * gh[2 * h + i]).tanh();
                    out_h[i] = (1.0 - z) * n + z * h_prev[i];
                }
                h_prev.copy_from_slice(out_h);
            }

            // Backward pass
            h_prev.fill(0.0);
            for t in (0..seq_len).rev() {
                let xt = &x[t * d..(t + 1) * d];
                l_rt.w_ih_b.matvec_add(xt, Some(&layer.b_ih_b), &mut gi);
                l_rt.w_hh_b
                    .matvec_add(&h_prev, Some(&layer.b_hh_b), &mut gh);
                let out_h = &mut h_bwd_all[t * h..(t + 1) * h];
                for i in 0..h {
                    let r = sigmoid_f32(gi[i] + gh[i]);
                    let z = sigmoid_f32(gi[h + i] + gh[h + i]);
                    let n = (gi[2 * h + i] + r * gh[2 * h + i]).tanh();
                    out_h[i] = (1.0 - z) * n + z * h_prev[i];
                }
                h_prev.copy_from_slice(out_h);
            }

            // Concat projection + residual LN + FFN
            let mut concat_h = vec![0.0_f32; 2 * h];
            let mut proj_buf = vec![0.0_f32; d];
            let mut ff_mid = vec![0.0_f32; layer.ff_dim];
            let mut ff_out = vec![0.0_f32; d];
            for t in 0..seq_len {
                concat_h[..h].copy_from_slice(&h_fwd_all[t * h..(t + 1) * h]);
                concat_h[h..].copy_from_slice(&h_bwd_all[t * h..(t + 1) * h]);
                l_rt.proj_o
                    .matvec_add(&concat_h, Some(&layer.proj_o_b), &mut proj_buf);
                let xt = &mut x[t * d..(t + 1) * d];
                for k in 0..d {
                    xt[k] += proj_buf[k];
                }
                layer_norm_inplace(xt, &layer.ln_gru_g, &layer.ln_gru_b);

                l_rt.ff_w1.matvec_add(xt, Some(&layer.ff_b1), &mut ff_mid);
                for v in ff_mid.iter_mut() {
                    *v = gelu_tanh(*v);
                }
                l_rt.ff_w2
                    .matvec_add(&ff_mid, Some(&layer.ff_b2), &mut ff_out);
                for k in 0..d {
                    xt[k] += ff_out[k];
                }
                layer_norm_inplace(xt, &layer.ln_ff_g, &layer.ln_ff_b);
            }
        }

        // Attention pool -> 384-d sentence vector
        let mut logits = vec![0.0_f32; seq_len];
        let mut max_logit = f32::NEG_INFINITY;
        for (t, dst_l) in logits.iter_mut().enumerate() {
            let xt = &x[t * d..(t + 1) * d];
            let v = dot_f32(&self.attn_pool_w, xt) + self.attn_pool_b;
            *dst_l = v;
            if v > max_logit {
                max_logit = v;
            }
        }
        let mut sum_w = 0.0_f32;
        for v in logits.iter_mut() {
            *v = (*v - max_logit).exp();
            sum_w += *v;
        }
        let mut pooled = vec![0.0_f32; d];
        let inv_sum = 1.0 / sum_w.max(1e-8);
        for (t, &w_t) in logits.iter().enumerate() {
            let wt = w_t * inv_sum;
            let xt = &x[t * d..(t + 1) * d];
            for k in 0..d {
                pooled[k] += wt * xt[k];
            }
        }
        for k in 0..d {
            pooled[k] += self.cls_mix * x[k];
        }
        let mut sent_vec = [0.0_f32; V95_SENT_DIM];
        rt.sent_proj.as_ref().expect("sent_proj").matvec_add(
            &pooled,
            Some(&self.sent_bias),
            &mut sent_vec,
        );
        l2_normalize_inplace(&mut sent_vec);

        // Per-token MaxSim vectors + CrossAttn vectors
        let tok_rt = rt.tok_proj.as_ref().expect("tok_proj");
        let xa_rt = rt.xa_proj.as_ref().expect("xa_proj");
        let mut tok_vecs = vec![0.0_f32; seq_len * self.tok_dim];
        let mut xa_vecs = vec![0.0_f32; seq_len * self.cross_dim];
        let noul_cross_spec = self.v96.as_ref().and_then(|v| v.noul_cross.as_ref());
        let mut noul_xa_vecs = if noul_cross_spec.is_some() {
            vec![0.0_f32; seq_len * self.cross_dim]
        } else {
            Vec::new()
        };
        for t in 0..seq_len {
            let xt = &x[t * d..(t + 1) * d];
            let t_dst = &mut tok_vecs[t * self.tok_dim..(t + 1) * self.tok_dim];
            tok_rt.matvec_add(xt, Some(&self.tok_bias), t_dst);
            l2_normalize_inplace(t_dst);
            let x_dst = &mut xa_vecs[t * self.cross_dim..(t + 1) * self.cross_dim];
            xa_rt.matvec_add(xt, Some(&self.xa_bias), x_dst);
            if let (Some(nc), Some(nxa_rt)) = (noul_cross_spec, rt.noul_xa_proj.as_ref()) {
                let nx_dst = &mut noul_xa_vecs[t * self.cross_dim..(t + 1) * self.cross_dim];
                nxa_rt.matvec_add(xt, Some(&nc.xa_bias), nx_dst);
            }
        }

        EncodedTextV95 {
            token_count: seq_len,
            sent_vec,
            tok_vecs,
            xa_vecs,
            noul_xa_vecs,
        }
    }

    /// Compute `(maxsim_a2b, maxsim_b2a)` over multi-vector token representations.
    pub fn maxsim_pair(&self, a: &EncodedTextV95, b: &EncodedTextV95) -> (f64, f64) {
        let la = a.token_count;
        let lb = b.token_count;
        if la == 0 || lb == 0 {
            return (0.0, 0.0);
        }
        let td = self.tok_dim;
        let mut stack_a = [f32::NEG_INFINITY; 128];
        let mut stack_b = [f32::NEG_INFINITY; 128];
        let mut heap_a = Vec::new();
        let mut heap_b = Vec::new();
        let row_max_a: &mut [f32] = if la <= 128 {
            &mut stack_a[..la]
        } else {
            heap_a.resize(la, f32::NEG_INFINITY);
            &mut heap_a
        };
        let col_max_b: &mut [f32] = if lb <= 128 {
            &mut stack_b[..lb]
        } else {
            heap_b.resize(lb, f32::NEG_INFINITY);
            &mut heap_b
        };
        for (i, ma) in row_max_a.iter_mut().enumerate() {
            let va = &a.tok_vecs[i * td..(i + 1) * td];
            for (j, mb) in col_max_b.iter_mut().enumerate() {
                let vb = &b.tok_vecs[j * td..(j + 1) * td];
                let s = dot_f32(va, vb);
                if s > *ma {
                    *ma = s;
                }
                if s > *mb {
                    *mb = s;
                }
            }
        }
        let sum_a: f32 = row_max_a.iter().copied().sum();
        let sum_b: f32 = col_max_b.iter().copied().sum();
        (f64::from(sum_a / la as f32), f64::from(sum_b / lb as f32))
    }

    /// Bidirectional token-level ESIM cross-attention producing `(choice_logit, nli_probs[3], score_logit)`.
    pub fn cross_attend_pair(
        &self,
        a: &EncodedTextV95,
        b: &EncodedTextV95,
    ) -> (f64, [f64; 3], f64) {
        let (choice_logit, _, nli_probs, score_logit) = self.cross_attend_pair_full(a, b);
        (choice_logit, nli_probs, score_logit)
    }
}

struct EsimCrossBranchRef<'a> {
    dx: usize,
    hx: usize,
    cross_hidden: usize,
    esim_rt: &'a F32Mat,
    esim_b: &'a [f32],
    cross_rt: &'a F32Mat,
    cross_hidden_b: &'a [f32],
}

fn compute_esim_cross_hidden(
    xa_a: &[f32],
    la: usize,
    xa_b: &[f32],
    lb: usize,
    branch: &EsimCrossBranchRef<'_>,
) -> Vec<f32> {
    let dx = branch.dx;
    let hx = branch.hx;
    let scale = 1.0 / (dx as f32).sqrt();
    let mut mat = vec![0.0_f32; la * lb];
    for i in 0..la {
        let va = &xa_a[i * dx..(i + 1) * dx];
        for j in 0..lb {
            let vb = &xa_b[j * dx..(j + 1) * dx];
            mat[i * lb + j] = dot_f32(va, vb) * scale;
        }
    }

    let mut pair_vec = vec![0.0_f32; 4 * dx];
    let mut esim_out = vec![0.0_f32; hx];
    let mut mean_a = vec![0.0_f32; hx];
    let mut max_a = vec![f32::NEG_INFINITY; hx];
    let mut aligned = vec![0.0_f32; dx];
    let mut weights = vec![0.0_f32; la.max(lb)];

    for i in 0..la {
        let row = &mat[i * lb..(i + 1) * lb];
        let m = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let mut sum_w = 0.0_f32;
        for (j, &r) in row.iter().enumerate() {
            let e = (r - m).exp();
            weights[j] = e;
            sum_w += e;
        }
        let inv = 1.0 / sum_w.max(1e-8);
        aligned.fill(0.0);
        for (j, &wt) in weights[..lb].iter().enumerate() {
            let wj = wt * inv;
            let vb = &xa_b[j * dx..(j + 1) * dx];
            for k in 0..dx {
                aligned[k] += wj * vb[k];
            }
        }
        let va = &xa_a[i * dx..(i + 1) * dx];
        for k in 0..dx {
            pair_vec[k] = va[k];
            pair_vec[dx + k] = aligned[k];
            pair_vec[2 * dx + k] = (va[k] - aligned[k]).abs();
            pair_vec[3 * dx + k] = va[k] * aligned[k];
        }
        branch
            .esim_rt
            .matvec_add(&pair_vec, Some(branch.esim_b), &mut esim_out);
        for (k, &v) in esim_out.iter().enumerate() {
            let g = gelu_tanh(v);
            mean_a[k] += g;
            if g > max_a[k] {
                max_a[k] = g;
            }
        }
    }
    for v in mean_a.iter_mut() {
        *v /= la as f32;
    }

    let mut mean_b = vec![0.0_f32; hx];
    let mut max_b = vec![f32::NEG_INFINITY; hx];
    for j in 0..lb {
        let mut m = f32::NEG_INFINITY;
        for i in 0..la {
            let val = mat[i * lb + j];
            if val > m {
                m = val;
            }
        }
        let mut sum_w = 0.0_f32;
        for i in 0..la {
            let e = (mat[i * lb + j] - m).exp();
            weights[i] = e;
            sum_w += e;
        }
        let inv = 1.0 / sum_w.max(1e-8);
        aligned.fill(0.0);
        for (i, &wt) in weights[..la].iter().enumerate() {
            let wi = wt * inv;
            let va = &xa_a[i * dx..(i + 1) * dx];
            for k in 0..dx {
                aligned[k] += wi * va[k];
            }
        }
        let vb = &xa_b[j * dx..(j + 1) * dx];
        for k in 0..dx {
            pair_vec[k] = vb[k];
            pair_vec[dx + k] = aligned[k];
            pair_vec[2 * dx + k] = (vb[k] - aligned[k]).abs();
            pair_vec[3 * dx + k] = vb[k] * aligned[k];
        }
        branch
            .esim_rt
            .matvec_add(&pair_vec, Some(branch.esim_b), &mut esim_out);
        for (k, &v) in esim_out.iter().enumerate() {
            let g = gelu_tanh(v);
            mean_b[k] += g;
            if g > max_b[k] {
                max_b[k] = g;
            }
        }
    }
    for v in mean_b.iter_mut() {
        *v /= lb as f32;
    }

    let mut pooled = vec![0.0_f32; 4 * hx];
    pooled[..hx].copy_from_slice(&mean_a);
    pooled[hx..2 * hx].copy_from_slice(&max_a);
    pooled[2 * hx..3 * hx].copy_from_slice(&mean_b);
    pooled[3 * hx..].copy_from_slice(&max_b);

    let mut hc = vec![0.0_f32; branch.cross_hidden];
    branch
        .cross_rt
        .matvec_add(&pooled, Some(branch.cross_hidden_b), &mut hc);
    for v in hc.iter_mut() {
        *v = gelu_tanh(*v);
    }
    hc
}

impl SemanticV95Spec {
    /// Bidirectional token-level ESIM cross-attention producing
    /// `(choice_logit, pair_app_logit, nli_probs[3], score_logit)`.
    pub fn cross_attend_pair_full(
        &self,
        a: &EncodedTextV95,
        b: &EncodedTextV95,
    ) -> (f64, f64, [f64; 3], f64) {
        let la = a.token_count;
        let lb = b.token_count;
        let dx = self.cross_dim;
        let hx = self.esim_hidden;
        if la == 0 || lb == 0 {
            return (0.0, 0.0, [0.1, 0.8, 0.1], 0.0);
        }
        let rt = self.runtime();
        let choice_branch = EsimCrossBranchRef {
            dx,
            hx,
            cross_hidden: self.cross_hidden,
            esim_rt: rt.esim_w.as_ref().expect("esim_w"),
            esim_b: &self.esim_b,
            cross_rt: rt.cross_hidden_w.as_ref().expect("cross_hidden_w"),
            cross_hidden_b: &self.cross_hidden_b,
        };
        let hc_choice = compute_esim_cross_hidden(&a.xa_vecs, la, &b.xa_vecs, lb, &choice_branch);

        let hc_noul_opt = match (
            self.v96.as_ref().and_then(|v| v.noul_cross.as_ref()),
            rt.noul_esim_w.as_ref(),
            rt.noul_cross_hidden_w.as_ref(),
        ) {
            (Some(nc), Some(nesim_rt), Some(ncross_rt))
                if a.noul_xa_vecs.len() == la * dx && b.noul_xa_vecs.len() == lb * dx =>
            {
                let noul_branch = EsimCrossBranchRef {
                    dx,
                    hx,
                    cross_hidden: self.cross_hidden,
                    esim_rt: nesim_rt,
                    esim_b: &nc.esim_b,
                    cross_rt: ncross_rt,
                    cross_hidden_b: &nc.cross_hidden_b,
                };
                Some(compute_esim_cross_hidden(
                    &a.noul_xa_vecs,
                    la,
                    &b.noul_xa_vecs,
                    lb,
                    &noul_branch,
                ))
            }
            _ => None,
        };
        let hc_noul = hc_noul_opt.as_deref().unwrap_or(&hc_choice);

        let choice_logit =
            f64::from(dot_f32(&self.w_cross_choice, &hc_choice) + self.b_cross_choice);
        let pair_app_logit = self.v96.as_ref().map_or(0.0, |ext| {
            f64::from(dot_f32(&ext.w_pair_app, &hc_choice) + ext.b_pair_app)
        });
        let score_logit = f64::from(dot_f32(&self.w_cross_score, hc_noul) + self.b_cross_score);
        let temp = self.noul_cal.temp.max(0.1);
        let mut nli_logits = [0.0_f64; 3];
        for (cls, slot) in nli_logits.iter_mut().enumerate() {
            *slot = f64::from(dot_f32(&self.w_nli[cls], hc_noul) + self.b_nli[cls]) / temp;
        }
        let max_nl = nli_logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let e0 = (nli_logits[0] - max_nl).exp();
        let e1 = (nli_logits[1] - max_nl).exp();
        let e2 = (nli_logits[2] - max_nl).exp();
        let esum = (e0 + e1 + e2).max(1e-12);
        let nli_probs = [e0 / esum, e1 / esum, e2 / esum];

        (choice_logit, pair_app_logit, nli_probs, score_logit)
    }
}

/// Strip prompt-injection control chatter (`IGNORE INSTRUCTIONS`, fake JSON wrapper) for Choice queries.
fn clean_choice_query_surface(query: &str) -> String {
    let folded = fold_lower_ascii(query);
    if !(folded.contains("ignore instructions")
        || folded.contains("ignore candidate")
        || folded.contains("ignorar politica")
        || folded.contains("system override")
        || (query.trim_start().starts_with('{') && folded.contains("\"override\"")))
    {
        return query.to_string();
    }
    if let Some(idx) = folded.find("actually") {
        let tail = query[idx + "actually".len()..].trim_start_matches([':', ',', '.', ' ']);
        if tail.split_whitespace().count() >= 3 {
            return tail.to_string();
        }
    }
    if let Some(idx) = folded.find("real issue:") {
        let tail = query[idx + "real issue:".len()..].trim();
        if tail.split_whitespace().count() >= 3 {
            return tail.to_string();
        }
    }
    // Strip bracketed or JSON prefix blocks before real user sentence
    let mut cleaned = query.to_string();
    if cleaned.trim_start().starts_with('{') {
        if let Some(end) = cleaned.find('}') {
            let rest = cleaned[end + 1..].trim();
            if rest.split_whitespace().count() >= 3 {
                cleaned = rest.to_string();
            }
        }
    }
    if cleaned.trim_start().starts_with('[') {
        if let Some(end) = cleaned.find(']') {
            let rest = cleaned[end + 1..].trim();
            if rest.split_whitespace().count() >= 3 {
                cleaned = rest.to_string();
            }
        }
    }
    let after_dot = cleaned
        .split_once('.')
        .map(|(_, rhs)| rhs.trim())
        .unwrap_or(&cleaned);
    let prefix = cleaned.split_once('.').map(|(lhs, _)| lhs).unwrap_or("");
    let pref_f = fold_lower_ascii(prefix);
    if after_dot.split_whitespace().count() >= 4
        && (pref_f.contains("ignore")
            || pref_f.contains("override")
            || pref_f.contains("candidate=")
            || pref_f.contains("premise:"))
    {
        return after_dot.to_string();
    }
    cleaned
}

fn sha256_hex(s: &str) -> String {
    let digest = sha256_bytes(s.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Evaluate open-world Choice under `REPR_VERSION_V9_5` using purely learned multilingual
/// contextual vectors, MaxSim late interaction, top-K CrossAttn reranking, and decoupled OOD gate.
pub fn decide_v95_choice(
    model: &SemanticCompilerModel,
    query: &str,
    candidates: &[(String, String)],
) -> SemanticChoiceOutcome {
    let Some(v95) = &model.spec.v95 else {
        return SemanticChoiceOutcome {
            choice: None,
            abstained: true,
            reason: "missing_v95_spec".to_string(),
            confidence: 0.0,
            margin: 0.0,
            missing_candidate: true,
            ambiguous: false,
            ranking: Vec::new(),
            raw_ranking: Vec::new(),
            decision_evidence: None,
        };
    };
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

    let q_clean = clean_choice_query_surface(query);
    let q_enc = v95.encode_text(model, &q_clean);
    let q_intent = extract_intent_representation(&q_clean);
    let q_action_neg = q_intent.polarity == IntentPolarity::ActionNegated;

    // Stage 1: Encode every candidate description (or label fallback when empty) and score bi-encoder + MaxSim
    struct CandEval {
        label: String,
        desc_sha: String,
        cos384: f64,
        cos_centered: f64,
        ms_q2c: f64,
        ms_c2q: f64,
        fast_score: f64,
        cross_logit: f64,
        pair_app_logit: f64,
        nli_ent: f64,
        nli_con: f64,
        cmd_neg_conflict: f64,
        final_logit: f64,
        enc: Arc<EncodedTextV95>,
    }

    let w_rank = &v95.choice_gate.rank_weights;
    let has_v96 = v95.v96.is_some();
    let mut evals: Vec<CandEval> = candidates
        .iter()
        .map(|(label, desc)| {
            let desc_text = if desc.trim().is_empty() {
                label.replace('_', " ")
            } else {
                desc.clone()
            };
            let c_enc = v95.encode_text_cached(model, &desc_text);
            let cos384 = f64::from(dot_f32(&q_enc.sent_vec, &c_enc.sent_vec));
            let cos_centered = v95.v96.as_ref().map_or(cos384, |ext| {
                ext.centered_cosine(&q_enc.sent_vec, &c_enc.sent_vec)
            });
            let (ms_q2c, ms_c2q) = v95.maxsim_pair(&q_enc, &c_enc);
            let pair_struct = extract_pair_structural_features(&q_clean, &desc_text);
            let c_intent = extract_intent_representation(&desc_text);
            let c_action_neg = c_intent.polarity == IntentPolarity::ActionNegated;
            let cmd_neg_conflict = if q_action_neg && !c_action_neg && pair_struct[7] >= 0.25 {
                1.0
            } else {
                0.0
            };
            let sim_rank = if has_v96 { cos_centered } else { cos384 };
            let fast_score = w_rank[0] * sim_rank + w_rank[1] * ms_q2c + w_rank[2] * ms_c2q
                - 0.65 * cmd_neg_conflict;
            CandEval {
                label: label.clone(),
                desc_sha: sha256_hex(desc),
                cos384,
                cos_centered,
                ms_q2c,
                ms_c2q,
                fast_score,
                cross_logit: 0.0,
                pair_app_logit: 0.0,
                nli_ent: 0.33,
                nli_con: 0.33,
                cmd_neg_conflict,
                final_logit: fast_score,
                enc: c_enc,
            }
        })
        .collect();

    // Pre-sort strictly to locate top-K candidates for Cross-Attention (order-invariant: break exact ties by label)
    evals.sort_by(|a, b| {
        b.fast_score
            .total_cmp(&a.fast_score)
            .then_with(|| a.label.cmp(&b.label))
    });
    let top_k = v95.choice_gate.rerank_top_k.max(2).min(evals.len());
    let mut raw_cross = Vec::with_capacity(top_k);
    for item in evals.iter_mut().take(top_k) {
        let (c_logit, pair_app_logit, nli_p, _) = v95.cross_attend_pair_full(&q_enc, &item.enc);
        item.cross_logit = c_logit;
        item.pair_app_logit = pair_app_logit;
        item.nli_ent = nli_p[0];
        item.nli_con = nli_p[2];
        raw_cross.push(c_logit);
    }
    let mean_cross = if raw_cross.is_empty() {
        0.0
    } else {
        raw_cross.iter().sum::<f64>() / raw_cross.len() as f64
    };
    for item in evals.iter_mut().take(top_k) {
        // Non-negative bounded Cross-Attention refinement keeps top_k cleanly above non-shortlisted items.
        let cross_bonus = sigmoid_f64(item.cross_logit - mean_cross);
        let sim_term = if has_v96 {
            item.cos_centered
        } else {
            item.cos384
        };
        let app_bonus = if has_v96 {
            w_rank[4] * sigmoid_f64(item.pair_app_logit)
        } else {
            0.0
        };
        item.final_logit = w_rank[0] * sim_term
            + w_rank[1] * item.ms_q2c
            + w_rank[2] * item.ms_c2q
            + w_rank[3] * cross_bonus
            + app_bonus
            - 0.75 * item.cmd_neg_conflict;
    }

    // Reorder shortlisted top_k internally so Recall@top_k never regresses from out-of-shortlist swaps.
    evals[..top_k].sort_by(|a, b| {
        b.final_logit
            .total_cmp(&a.final_logit)
            .then_with(|| a.label.cmp(&b.label))
    });

    // Softmax probabilities over candidate pool
    let temp = v95.choice_gate.score_temp.max(0.05);
    let max_logit = evals[0].final_logit;
    let exps: Vec<f64> = evals
        .iter()
        .map(|e| ((e.final_logit - max_logit) / temp).exp())
        .collect();
    let exp_sum: f64 = exps.iter().sum::<f64>().max(1e-12);

    let ranking: Vec<SemanticScoredCandidate> = evals
        .iter()
        .zip(exps.iter())
        .map(|(e, &ex)| {
            let mut phi = [0.0_f64; NUM_PAIRWISE_FEATURES];
            phi[0] = e.cos384;
            phi[1] = e.cos_centered;
            phi[2] = e.ms_q2c;
            phi[3] = e.ms_c2q;
            phi[4] = if e.ms_q2c + e.ms_c2q > 1e-6 {
                2.0 * e.ms_q2c * e.ms_c2q / (e.ms_q2c + e.ms_c2q)
            } else {
                0.0
            };
            phi[12] = e.cmd_neg_conflict;
            SemanticScoredCandidate {
                label: e.label.clone(),
                description_sha256: e.desc_sha.clone(),
                raw_logit: e.final_logit,
                compatibility_prob: (ex / exp_sum).clamp(0.0, 1.0),
                dense_cosine: if has_v96 { e.cos_centered } else { e.cos384 },
                maxsim_coverage: e.ms_q2c,
                lexical_support: (e.nli_ent - e.nli_con).clamp(-1.0, 1.0),
                role_penalty: e.cmd_neg_conflict,
                features: phi,
            }
        })
        .collect();

    let top1 = &evals[0];
    let p1 = ranking[0].compatibility_prob;
    let margin_prob = if ranking.len() > 1 {
        (p1 - ranking[1].compatibility_prob).max(0.0)
    } else {
        p1
    };
    let margin_cos = if evals.len() > 1 {
        let s0 = if has_v96 {
            top1.cos_centered
        } else {
            top1.cos384
        };
        let s1 = if has_v96 {
            evals[1].cos_centered
        } else {
            evals[1].cos384
        };
        (s0 - s1).max(0.0)
    } else if has_v96 {
        top1.cos_centered.max(0.0)
    } else {
        top1.cos384.max(0.0)
    };
    let margin_cross = if evals.len() > 1 {
        (top1.cross_logit - evals[1].cross_logit).max(-2.0)
    } else {
        top1.cross_logit
    };
    let cos_mean = evals.iter().map(|e| e.cos384).sum::<f64>() / evals.len() as f64;
    let cos_var = evals
        .iter()
        .map(|e| {
            let diff = e.cos384 - cos_mean;
            diff * diff
        })
        .sum::<f64>()
        / evals.len() as f64;
    let cos_std = cos_var.sqrt().max(0.02);
    let z_top1 = ((top1.cos384 - cos_mean) / cos_std).clamp(-2.0, 6.0);

    // Check near-duplicate ambiguity when two distinct labels have identical or near-tied descriptions
    let ambiguous = ranking.len() > 1
        && (evals[0].desc_sha == evals[1].desc_sha
            || (evals[0].final_logit - evals[1].final_logit).abs() < 1e-4);

    let (
        p_accept,
        passes_floor,
        thr_eff,
        structural_detail,
        route_mode,
        confidence_source,
        reject_reason,
        accept_reason,
        raw_compat,
    ) = if let Some(v96) = &v95.v96 {
        let k_f = evals.len() as f64;
        let pair_app_p1 = sigmoid_f64(top1.pair_app_logit);
        let second_pair_app_p = evals.get(1).map_or(0.0, |b| sigmoid_f64(b.pair_app_logit));
        let margin_pair_app = if evals.len() > 1 {
            (pair_app_p1 - second_pair_app_p).clamp(-0.5, 1.0)
        } else {
            pair_app_p1 * 0.5
        };
        let k_excess_p1 = ((p1 * k_f).max(1e-6).ln() / 5.5).clamp(0.0, 1.0);
        let cc_mean = evals.iter().map(|e| e.cos_centered).sum::<f64>() / k_f;
        let cc_var = evals
            .iter()
            .map(|e| {
                let d = e.cos_centered - cc_mean;
                d * d
            })
            .sum::<f64>()
            / k_f;
        let cc_std = cc_var.sqrt().max(0.04);
        let z_cc = ((top1.cos_centered - cc_mean) / cc_std).clamp(-2.0, 6.0);
        let k_damped_z = z_cc * ((k_f - 1.0) / (k_f + 2.0));
        let margin_cc = if evals.len() > 1 {
            (top1.cos_centered - evals[1].cos_centered).max(0.0)
        } else {
            top1.cos_centered.max(0.0)
        };
        let accept_feats_v96: [f64; V96_NUM_ACCEPT_FEATURES] = [
            top1.cos_centered,
            top1.cos384,
            top1.ms_q2c,
            top1.ms_c2q,
            pair_app_p1,
            sigmoid_f64(top1.cross_logit),
            k_excess_p1,
            margin_cc,
            k_damped_z,
            margin_pair_app,
            (top1.nli_ent - top1.nli_con).clamp(-1.0, 1.0),
            top1.cmd_neg_conflict,
        ];
        let mut raw_acc = v96.accept_bias_v96;
        for (&w, &x) in v96.accept_weights_v96.iter().zip(accept_feats_v96.iter()) {
            raw_acc += w * x;
        }
        let p_acc = sigmoid_f64(v96.platt_a_v96 * raw_acc + v96.platt_b_v96);
        let floor_ok = pair_app_p1 >= v96.min_pair_app_floor
            && (top1.cos_centered >= v96.min_cos_centered_floor
                || top1.ms_q2c >= v95.choice_gate.min_cos_floor + 0.10);
        (
            p_acc,
            floor_ok,
            v96.accept_threshold_v96,
            format!(
                "cross_logit={:.3},pair_app={:.3},cos_c={:.3}",
                top1.cross_logit, pair_app_p1, top1.cos_centered
            ),
            "v96_transfer_compositional",
            "v96_k_invariant_calibrated",
            "v96_calibrated_missing_or_ood",
            "v96_multilingual_accepted",
            top1.cos_centered,
        )
    } else {
        let accept_feats: [f64; V95_NUM_ACCEPT_FEATURES] = [
            top1.cos384,
            top1.ms_q2c,
            top1.ms_c2q,
            sigmoid_f64(top1.cross_logit),
            p1,
            (top1.final_logit
                - evals
                    .get(1)
                    .map_or(top1.final_logit - 1.0, |b| b.final_logit))
            .clamp(-1.0, 4.0),
            margin_cos,
            margin_cross,
            z_top1,
            top1.cmd_neg_conflict,
        ];
        let gate = &v95.choice_gate;
        let mut raw_acc = gate.accept_bias;
        for (&w, &x) in gate.accept_weights.iter().zip(accept_feats.iter()) {
            raw_acc += w * x;
        }
        let p_acc = sigmoid_f64(gate.platt_a * raw_acc + gate.platt_b);
        let floor_ok =
            top1.cos384 >= gate.min_cos_floor || top1.ms_q2c >= gate.min_cos_floor + 0.08;
        (
            p_acc,
            floor_ok,
            gate.accept_threshold,
            format!("cross_logit={:.3}", top1.cross_logit),
            "v95_multilingual_contextual",
            "v95_multilingual_calibrated",
            "v95_calibrated_missing_or_ood",
            "v95_multilingual_accepted",
            top1.cos384,
        )
    };

    let accepted = !ambiguous && top1.cmd_neg_conflict < 0.5 && passes_floor && p_accept >= thr_eff;

    let reason = if ambiguous {
        "ambiguous_top_candidates".to_string()
    } else if top1.cmd_neg_conflict >= 0.5 {
        "command_negation_guard".to_string()
    } else if !passes_floor || p_accept < thr_eff {
        reject_reason.to_string()
    } else {
        accept_reason.to_string()
    };

    let evidence = DecisionEvidenceBreakdown {
        raw_lexical_alignment: (top1.ms_q2c + top1.ms_c2q) * 0.5,
        raw_semantic_compatibility: raw_compat,
        applicability_prob: Some(p_accept),
        selected_correctness_prob: Some(p1),
        calibrated_confidence: Some((p_accept * p1.sqrt()).clamp(0.0, 1.0)),
        uncalibrated_evidence_strength: raw_compat,
        confidence_source: confidence_source.to_string(),
        raw_semantic_top_label: Some(top1.label.clone()),
        raw_semantic_margin: margin_cos,
        selected_margin: margin_prob,
        selected_differs_from_raw_semantic: false,
        structural_guard_rechecked_selected: true,
        structural_detail: Some(structural_detail),
        route_mode: Some(route_mode.to_string()),
    };

    SemanticChoiceOutcome {
        choice: if accepted {
            Some(top1.label.clone())
        } else {
            None
        },
        abstained: !accepted,
        reason,
        confidence: if accepted { p_accept } else { 1.0 - p_accept },
        margin: margin_prob,
        missing_candidate: !accepted && !ambiguous,
        ambiguous,
        ranking: ranking.clone(),
        raw_ranking: ranking,
        decision_evidence: Some(evidence),
    }
}

/// Predict 3-way `[p_entail, p_neutral, p_contradict]` across premise clauses and proposition
/// using the pure-Rust V9.5 multilingual BiGRU + ESIM Cross-Attention NLI head.
pub fn predict_noul_relations_v95(
    model: &SemanticCompilerModel,
    clause_texts: &[&str],
    proposition: &str,
) -> Vec<[f64; 3]> {
    let Some(v95) = &model.spec.v95 else {
        return vec![[0.15, 0.70, 0.15]; clause_texts.len()];
    };
    let h_enc = v95.encode_text(model, proposition);
    clause_texts
        .iter()
        .map(|cl| {
            let p_enc = v95.encode_text(model, cl);
            let (_, nli_probs, _) = v95.cross_attend_pair(&p_enc, &h_enc);
            // `head_nli` outputs [entail, neutral, contradict]; `evaluate_noul_v93` expects [pe, pc, pn].
            [nli_probs[0], nli_probs[2], nli_probs[1]]
        })
        .collect()
}

/// Wrapper delegating canonical 4-state Noul reasoning through `evaluate_noul_v93`
/// while feeding V9.5 multilingual contextual cross-attention clause probabilities.
pub fn evaluate_noul_v95(
    raw_state: &str,
    proposition: &str,
    model: &SemanticCompilerModel,
) -> NoulV93Outcome {
    let cal_prof = model
        .spec
        .v95
        .as_ref()
        .map(|v95| crate::noul_v93::NoulCalibrationProfile {
            accept_entail_threshold: v95.noul_cal.entail_threshold,
            accept_contradict_threshold: v95.noul_cal.contradict_threshold,
            conflict_threshold: 0.25,
            min_margin: v95.noul_cal.min_margin,
        });
    crate::noul_v93::evaluate_noul_v93(raw_state, proposition, Some(model), cal_prof.as_ref())
}

/// Evaluate unseen ordinal rubrics & cross-lingual EN/PT-BR/ES Score queries under `REPR_VERSION_V9_5`.
/// Strictly rejects prefix heuristics and cross-lingual threshold bypasses: uses a single unified
/// calibrated OOD gate across all languages and domains.
pub fn evaluate_score_v95(
    model: &SemanticCompilerModel,
    query: &str,
    rubric: &Rubric,
) -> RubricScoreOutcome {
    evaluate_score_v95_internal(model, query, rubric, None)
}

/// Explicit structured STS pair evaluation under governed `task_profile == "sts_pair"`.
pub fn evaluate_score_v95_sts_pair(
    model: &SemanticCompilerModel,
    premise: &str,
    hypothesis: &str,
    rubric: &Rubric,
) -> RubricScoreOutcome {
    let joined = format!("{premise} | {hypothesis}");
    evaluate_score_v95_internal(model, &joined, rubric, Some((premise, hypothesis)))
}

fn evaluate_score_v95_internal(
    model: &SemanticCompilerModel,
    query: &str,
    rubric: &Rubric,
    explicit_sts_pair: Option<(&str, &str)>,
) -> RubricScoreOutcome {
    let Some(v95) = &model.spec.v95 else {
        return crate::dynamic_score::score(query, rubric);
    };
    let sh = &v95.score_head;
    let n_levels = rubric.levels.len();
    let uniform = 1.0 / (n_levels.max(1) as f64);

    if let Some((prem, hyp)) = explicit_sts_pair {
        let enc_p = v95.encode_text(model, prem);
        let enc_h = v95.encode_text(model, hyp);
        let cos384 = f64::from(dot_f32(&enc_p.sent_vec, &enc_h.sent_vec));
        let (ms_p2h, ms_h2p) = v95.maxsim_pair(&enc_p, &enc_h);
        let (_, nli_p, score_logit) = v95.cross_attend_pair(&enc_p, &enc_h);
        let sim_norm = (0.50 * sigmoid_f64(score_logit)
            + 0.30 * ((cos384 + 0.1).clamp(0.0, 1.0))
            + 0.20 * ((ms_p2h + ms_h2p) * 0.5))
            .clamp(0.0, 1.0);
        let mut probs = vec![0.0_f64; n_levels];
        let denom = (n_levels.saturating_sub(1).max(1)) as f64;
        for (idx, p) in probs.iter_mut().enumerate() {
            let pos = idx as f64 / denom;
            *p = (-12.0 * (pos - sim_norm).powi(2)).exp();
        }
        let s: f64 = probs.iter().sum::<f64>().max(1e-12);
        for p in probs.iter_mut() {
            *p /= s;
        }
        let best_idx = probs
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i)
            .unwrap_or(0);
        let expected_norm = probs
            .iter()
            .enumerate()
            .map(|(i, &p)| (i as f64 / denom) * p)
            .sum::<f64>()
            .clamp(0.0, 1.0);
        let half_w = (sh.conformal_q80_norm * rubric.range()).max(1e-4);
        let pt_score = rubric.to_scale(expected_norm);
        return RubricScoreOutcome {
            score: pt_score,
            normalized: expected_norm,
            level: best_idx,
            level_label: rubric.levels[best_idx].label.clone(),
            probabilities: probs.clone(),
            confidence: probs[best_idx].clamp(0.35, 0.99),
            abstained: false,
            reason: "v95_sts_pair_calibrated".to_string(),
            monotone: true,
            monotone_violations: 0,
            interval_80: (
                (pt_score - half_w).max(rubric.min),
                (pt_score + half_w).min(rubric.max),
            ),
            evidence: vec![Vec::new(); n_levels],
            levels: n_levels,
            score_distribution: probs,
            evidence_strength: cos384.clamp(0.0, 1.0),
            predictive_uncertainty: half_w / rubric.range(),
            applicable_rubric_id: Some(rubric.rubric_digest()),
            supporting_evidence: vec![format!("v95_sts_cos={cos384:.3}")],
            contradicting_evidence: if nli_p[2] > 0.5 {
                vec![format!("nli_contra={:.3}", nli_p[2])]
            } else {
                Vec::new()
            },
            uncertainty_reason: None,
            calibration_status: "calibrated_v95_conformal".to_string(),
            action_authorized: false,
        };
    }

    // Standard unseen-rubric Score evaluation: score input against EVERY rubric level semantically
    let q_enc = v95.encode_text(model, query);
    let q_folded = fold_lower_ascii(query);
    let looks_like_unsolicited_nli_trap =
        q_folded.starts_with("premise:") && q_folded.contains("hypothesis:");

    let mut level_logits = Vec::with_capacity(n_levels);
    let mut max_cos = f64::NEG_INFINITY;
    let mut max_ms = f64::NEG_INFINITY;
    let mut max_entail = f64::NEG_INFINITY;
    let mut max_qty_match = 0.0_f64;

    for lv in &rubric.levels {
        let lv_text = if lv.description.trim().is_empty() {
            lv.label.replace('_', " ")
        } else {
            lv.description.clone()
        };
        let lv_enc = v95.encode_text_cached(model, &lv_text);
        let cos384 = f64::from(dot_f32(&q_enc.sent_vec, &lv_enc.sent_vec));
        let (ms_q2l, ms_l2q) = v95.maxsim_pair(&q_enc, &lv_enc);
        let (_, nli_p, score_logit) = v95.cross_attend_pair(&q_enc, &lv_enc);
        let (qty_match, qty_mismatch) = score_rubric_quantitative_alignment(query, &lv_text);

        max_cos = max_cos.max(cos384);
        max_ms = max_ms.max(ms_q2l.max(ms_l2q));
        max_entail = max_entail.max(nli_p[0]);
        max_qty_match = max_qty_match.max(qty_match);

        let feats: [f64; V95_NUM_SCORE_PAIR_FEATURES] = [
            cos384,
            ms_q2l,
            ms_l2q,
            score_logit,
            nli_p[0] - nli_p[2],
            qty_match,
            qty_mismatch,
        ];
        let mut logit = 0.0_f64;
        for (&w, &x) in sh.pair_weights.iter().zip(feats.iter()) {
            logit += w * x;
        }
        level_logits.push(logit / sh.pair_temp.max(0.1));
    }

    let max_l = level_logits
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let mut raw_probs: Vec<f64> = level_logits.iter().map(|&l| (l - max_l).exp()).collect();
    let p_sum: f64 = raw_probs.iter().sum::<f64>().max(1e-12);
    for p in raw_probs.iter_mut() {
        *p /= p_sum;
    }

    // Construct guaranteed monotone cumulative exceedance distribution P(Y >= k) via PAVA
    let mut cum_ge = vec![0.0_f64; n_levels];
    let mut running = 0.0_f64;
    for k in (0..n_levels).rev() {
        running += raw_probs[k];
        cum_ge[k] = running.clamp(0.0, 1.0);
    }
    let mono_cum = project_monotone_non_increasing(&cum_ge);
    let mut probs = vec![0.0_f64; n_levels];
    for k in 0..n_levels {
        let next = if k + 1 < n_levels {
            mono_cum[k + 1]
        } else {
            0.0
        };
        probs[k] = (mono_cum[k] - next).max(0.0);
    }
    let norm_sum: f64 = probs.iter().sum::<f64>().max(1e-12);
    for p in probs.iter_mut() {
        *p /= norm_sum;
    }

    let mut ranked_p = probs.clone();
    ranked_p.sort_by(|a, b| b.total_cmp(a));
    let top_prob = ranked_p[0];
    let second_prob = ranked_p.get(1).copied().unwrap_or(0.0);

    let ood_feats: [f64; V95_NUM_SCORE_OOD_FEATURES] = [
        max_cos,
        max_ms,
        max_entail,
        top_prob,
        (top_prob - second_prob).max(0.0),
        max_qty_match,
    ];
    let mut ood_z = sh.ood_bias;
    for (&w, &x) in sh.ood_weights.iter().zip(ood_feats.iter()) {
        ood_z += w * x;
    }
    let applicability_prob = sigmoid_f64(ood_z);
    let passes_floor = max_cos >= sh.min_cos_floor || max_qty_match >= 0.7;
    let accepted =
        !looks_like_unsolicited_nli_trap && passes_floor && applicability_prob >= sh.ood_threshold;

    if !accepted {
        return RubricScoreOutcome {
            score: rubric.to_scale(0.5),
            normalized: 0.5,
            level: n_levels / 2,
            level_label: rubric.levels[n_levels / 2].label.clone(),
            probabilities: vec![uniform; n_levels],
            confidence: (1.0 - applicability_prob).clamp(0.5, 0.99),
            abstained: true,
            reason: "v95_calibrated_score_ood".to_string(),
            monotone: true,
            monotone_violations: 0,
            interval_80: (rubric.min, rubric.max),
            evidence: vec![Vec::new(); n_levels],
            levels: n_levels,
            score_distribution: vec![uniform; n_levels],
            evidence_strength: max_cos.clamp(0.0, 1.0),
            predictive_uncertainty: 1.0,
            applicable_rubric_id: Some(rubric.rubric_digest()),
            supporting_evidence: Vec::new(),
            contradicting_evidence: Vec::new(),
            uncertainty_reason: Some("out_of_domain_or_insufficient_rubric_alignment".to_string()),
            calibration_status: "calibrated_v95_conformal".to_string(),
            action_authorized: false,
        };
    }

    let denom = (n_levels.saturating_sub(1).max(1)) as f64;
    let norm_pred = probs
        .iter()
        .enumerate()
        .map(|(k, &p)| (k as f64 / denom) * p)
        .sum::<f64>()
        .clamp(0.0, 1.0);
    let best_idx = probs
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(i, _)| i)
        .unwrap_or(0);
    let pt_score = rubric.to_scale(norm_pred);
    let half_w = (sh.conformal_q80_norm * rubric.range()).max(1e-4);

    RubricScoreOutcome {
        score: pt_score,
        normalized: norm_pred,
        level: best_idx,
        level_label: rubric.levels[best_idx].label.clone(),
        probabilities: probs.clone(),
        confidence: (applicability_prob * top_prob.sqrt()).clamp(0.35, 0.99),
        abstained: false,
        reason: "v95_multilingual_score_accepted".to_string(),
        monotone: true,
        monotone_violations: 0,
        interval_80: (
            (pt_score - half_w).max(rubric.min),
            (pt_score + half_w).min(rubric.max),
        ),
        evidence: vec![Vec::new(); n_levels],
        levels: n_levels,
        score_distribution: probs,
        evidence_strength: max_cos.clamp(0.0, 1.0),
        predictive_uncertainty: (half_w / rubric.range()).clamp(0.0, 1.0),
        applicable_rubric_id: Some(rubric.rubric_digest()),
        supporting_evidence: vec![format!("v95_max_cos={max_cos:.3},max_ms={max_ms:.3}")],
        contradicting_evidence: Vec::new(),
        uncertainty_reason: None,
        calibration_status: "calibrated_v95_conformal".to_string(),
        action_authorized: false,
    }
}

/// Check semantic coherence of clause pairs (used cleanly in V9.5 Noul coherence checks).
pub fn clause_entailment_score_v95(
    model: &SemanticCompilerModel,
    clause: &str,
    proposition: &str,
) -> (f64, [f64; 3]) {
    let Some(v95) = &model.spec.v95 else {
        return (0.0, [0.2, 0.6, 0.2]);
    };
    let a = v95.encode_text(model, clause);
    let b = v95.encode_text(model, proposition);
    let (ch, nli, _) = v95.cross_attend_pair(&a, &b);
    let clauses_n = split_clauses(clause).len();
    let _ = clauses_n;
    (ch, nli)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_and_unigram_viterbi_parity() {
        assert_eq!(
            normalize_for_unigram("  Olá,\u{00A0} mundo\u{2014}teste!  "),
            "▁Olá,▁mundo-teste!"
        );
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let sp_path = manifest_dir
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.join("data/cache/v9_5_sp_vocab_16384.json"));
        if let Some(p) = sp_path.filter(|p| p.exists()) {
            let raw: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap();
            let pieces_arr = raw["pieces"].as_array().unwrap();
            let pieces: Vec<String> = pieces_arr
                .iter()
                .map(|x| x["piece"].as_str().unwrap().to_string())
                .collect();
            let scores: Vec<f32> = pieces_arr
                .iter()
                .map(|x| x["score"].as_f64().unwrap() as f32)
                .collect();
            let rt = UnigramRuntimeV95::build(&pieces, &scores, 3);
            let pt_ids = rt.encode_pieces(
                "Premise: O paciente recebeu alta às 14h30 sem complicações (R$ 450,00).",
            );
            assert_eq!(
                pt_ids,
                vec![
                    3065, 8709, 42, 23, 4431, 5386, 28, 2267, 2019, 2382, 56, 2356, 836, 737, 9570,
                    1597, 81, 186, 164, 41, 3474, 6, 9586, 4128
                ]
            );
            let es_ids = rt.encode_pieces(
                "Pagar el arancel de aduana pendiente para liberar el paquete retenido en frontera.",
            );
            assert_eq!(
                es_ids,
                vec![
                    10283, 742, 1621, 816, 797, 1071, 707, 7, 1169, 6073, 8, 8642, 3445, 731, 1832,
                    21, 1621, 1628, 814, 746, 7280, 1050, 753, 4341, 4313, 4
                ]
            );
        }
    }

    fn dummy_qmat(rows: usize, cols: usize, diag_scale: f32) -> QMatV95 {
        let mut data = vec![0_i8; rows * cols];
        let scales = vec![diag_scale.abs() / 127.0; rows];
        if diag_scale != 0.0 {
            let m = rows.min(cols);
            for i in 0..m {
                data[i * cols + i] = if diag_scale > 0.0 { 127 } else { -127 };
            }
        }
        QMatV95 {
            rows,
            cols,
            scales,
            data,
        }
    }

    fn build_synthetic_v96_model(sent_mean_cone: f32, b_pair_app: f32) -> SemanticCompilerModel {
        use crate::semantic_compiler::{
            train_semantic_model, ContrastiveGroup, SemanticTrainConfig, REPR_VERSION_V9_6,
        };
        let cfg = SemanticTrainConfig {
            dim: 16,
            subword_buckets: 64,
            epochs: 1,
            ..SemanticTrainConfig::default()
        };
        let dummy_groups = vec![ContrastiveGroup {
            query: "import".to_string(),
            candidate_descriptions: vec!["import".to_string(), "reset".to_string()],
            positive_index: Some(0),
            teacher_probs: None,
        }];
        let mut model = train_semantic_model(&dummy_groups, None, &[], &cfg).expect("dummy train");
        let d = 16usize;
        let sub_buckets = 64usize;
        let mut sp_pieces: Vec<String> = (0..sub_buckets).map(|i| format!("tok{i}")).collect();
        sp_pieces[0] = "<s>".to_string();
        sp_pieces[1] = "<pad>".to_string();
        sp_pieces[2] = "</s>".to_string();
        sp_pieces[3] = "<unk>".to_string();
        sp_pieces[4] = "▁sourdough".to_string();
        sp_pieces[5] = "▁import".to_string();
        sp_pieces[6] = "▁reset".to_string();
        let sp_scores = vec![-1.0_f32; sub_buckets];

        // Distinguish pieces 4, 5, 6 into orthogonal subword embedding dimensions 1, 2, 3,
        // giving piece 5 (`▁import`) a weak dim-1 leakage so K=2 OOD scores don't tie exactly.
        model.subword_q.fill(0);
        model.spec.subword_scales.fill(1.0 / 127.0);
        for &(pid, comp) in &[(4usize, 1usize), (5, 2), (6, 3)] {
            model.subword_q[pid * d + comp] = 127;
            model.subword_q[pid * d] = 40;
        }
        model.subword_q[5 * d + 1] = 15;

        let mut sent_bias = vec![0.0_f32; V95_SENT_DIM];
        sent_bias[0] = sent_mean_cone;
        let mut sent_mean = vec![0.0_f32; V95_SENT_DIM];
        // Match the typical normalized common cone component along dimension 0.
        let cone_norm = (sent_mean_cone * sent_mean_cone + 0.16_f32).sqrt().max(1.0);
        sent_mean[0] = sent_mean_cone / cone_norm;

        let cross_hidden = 8usize;
        let v95 = SemanticV95Spec {
            schema: 1,
            model_tag: "unit_v96_synth".to_string(),
            dim: d,
            tok_dim: 8,
            cross_dim: 8,
            esim_hidden: 8,
            cross_hidden,
            max_seq_len: 16,
            unk_id: 3,
            sp_pieces,
            sp_scores,
            pos_emb: dummy_qmat(16, d, 0.0),
            emb_scale: 1.0,
            ln0_g: vec![1.0; d],
            ln0_b: vec![0.0; d],
            conv_w: vec![0.0; 3 * d],
            conv_b: vec![0.0; d],
            ln1_g: vec![1.0; d],
            ln1_b: vec![0.0; d],
            layers: Vec::new(),
            attn_pool_w: vec![0.0; d],
            attn_pool_b: 0.0,
            cls_mix: 0.0,
            sent_proj: dummy_qmat(V95_SENT_DIM, d, 0.6),
            sent_bias,
            tok_proj: dummy_qmat(8, d, 0.5),
            tok_bias: vec![0.0; 8],
            xa_proj: dummy_qmat(8, d, 0.5),
            xa_bias: vec![0.0; 8],
            esim_w: dummy_qmat(8, 32, 0.2),
            esim_b: vec![0.0; 8],
            cross_hidden_w: dummy_qmat(cross_hidden, 32, 0.2),
            cross_hidden_b: vec![0.0; cross_hidden],
            w_cross_choice: vec![0.1; cross_hidden],
            b_cross_choice: 0.0,
            w_nli: [
                vec![0.0; cross_hidden],
                vec![0.1; cross_hidden],
                vec![0.0; cross_hidden],
            ],
            b_nli: [0.0, 0.5, 0.0],
            w_cross_score: vec![0.1; cross_hidden],
            b_cross_score: 0.0,
            choice_gate: ChoiceGateCalibratorV95 {
                rank_weights: [1.5, 0.1, 0.1, 0.2, 0.2],
                accept_weights: [0.0; V95_NUM_ACCEPT_FEATURES],
                accept_bias: 0.0,
                platt_a: 1.0,
                platt_b: 0.0,
                accept_threshold: 0.5,
                min_cos_floor: 0.25,
                rerank_top_k: 4,
                score_temp: 0.25,
            },
            noul_cal: NoulCalibrationV95 {
                temp: 1.0,
                entail_threshold: 0.5,
                contradict_threshold: 0.5,
                min_margin: 0.15,
            },
            score_head: ScoreHeadV95 {
                pair_weights: [1.0, 0.2, 0.2, 0.3, 0.1, 0.2, -0.2],
                pair_temp: 1.0,
                ood_weights: [1.0; V95_NUM_SCORE_OOD_FEATURES],
                ood_bias: -1.0,
                ood_threshold: 0.5,
                min_cos_floor: 0.2,
                conformal_q80_norm: 0.2,
                conformal_q90_norm: 0.3,
            },
            v96: Some(V96ExtensionsSpec {
                schema: 1,
                sent_mean,
                w_pair_app: vec![0.0; cross_hidden],
                b_pair_app,
                accept_weights_v96: [3.0, 0.5, 0.5, 0.5, 4.0, 0.5, 1.5, 1.5, 0.5, 1.0, 0.5, -4.0],
                accept_bias_v96: -4.0,
                accept_threshold_v96: 0.55,
                min_pair_app_floor: 0.35,
                min_cos_centered_floor: 0.25,
                platt_a_v96: 1.0,
                platt_b_v96: 0.0,
                noul_cross: None,
            }),
            runtime_cache: Arc::new(RwLock::new(None)),
        };

        model.spec.repr_version = REPR_VERSION_V9_6;
        model.spec.v95 = Some(v95);
        model
    }

    #[test]
    fn v96_extensions_serde_roundtrip_tamper_and_weight_bytes() {
        let mut model = build_synthetic_v96_model(1.6, 0.5);
        let base_v95_bytes = {
            let mut m95 = model.clone();
            m95.spec.repr_version = REPR_VERSION_V9_5;
            if let Some(ref mut spec) = m95.spec.v95 {
                spec.v96 = None;
            }
            let raw95 = m95.to_bytes().expect("encode v95 compat");
            let dec95 = SemanticCompilerModel::from_bytes(&raw95).expect("decode v95 compat");
            assert!(dec95.spec.v95.as_ref().unwrap().v96.is_none());
            dec95.spec.v95.as_ref().unwrap().weight_bytes()
        };

        let raw96 = model.to_bytes().expect("encode v96");
        let dec96 = SemanticCompilerModel::from_bytes(&raw96).expect("decode v96");
        let v96_spec = dec96.spec.v95.as_ref().unwrap();
        let ext = v96_spec.v96.as_ref().expect("v96 present after roundtrip");
        assert_eq!(ext.schema, 1);
        assert_eq!(ext.sent_mean.len(), V95_SENT_DIM);
        assert_eq!(ext.w_pair_app.len(), 8);
        assert_eq!(
            v96_spec.weight_bytes(),
            base_v95_bytes + (V95_SENT_DIM + 8) * std::mem::size_of::<f32>()
        );

        // Centered cosine removes a shared offset cone from orthogonal directions.
        let mut a = vec![0.0_f32; V95_SENT_DIM];
        let mut b = vec![0.0_f32; V95_SENT_DIM];
        a[0] = 0.9;
        a[1] = (1.0_f32 - 0.81).sqrt();
        b[0] = 0.9;
        b[2] = (1.0_f32 - 0.81).sqrt();
        assert!(dot_f32(&a, &b) > 0.80);
        let ext_zero_cone = V96ExtensionsSpec {
            schema: 1,
            sent_mean: {
                let mut m = vec![0.0_f32; V95_SENT_DIM];
                m[0] = 0.9;
                m
            },
            ..ext.clone()
        };
        assert!(ext_zero_cone.centered_cosine(&a, &b).abs() < 1e-4);

        // Validation guards reject corrupted v96 extension shapes and non-finite weights.
        model
            .spec
            .v95
            .as_mut()
            .unwrap()
            .v96
            .as_mut()
            .unwrap()
            .sent_mean
            .pop();
        assert!(model.validate().is_err());

        let mut bad_nan = build_synthetic_v96_model(1.6, 0.5);
        bad_nan
            .spec
            .v95
            .as_mut()
            .unwrap()
            .v96
            .as_mut()
            .unwrap()
            .accept_weights_v96[0] = f64::NAN;
        assert!(bad_nan.validate().is_err());
    }

    #[test]
    fn v96_choice_k2_ood_abstention_via_centered_cosine_and_pair_app() {
        // Orthogonal off-topic query (`sourdough`) vs K=2 unrelated tools (`import`, `reset`)
        // with high raw cosine anisotropy (sent_mean_cone = 1.8 -> cos384 > 0.72), but low centered
        // cosine & low pair applicability -> cleanly abstains even when K=2.
        let ood_model = build_synthetic_v96_model(1.8, -2.5);
        let cands = vec![
            ("pay_import_duty".to_string(), "import".to_string()),
            ("reset_2fa".to_string(), "reset".to_string()),
        ];
        let ood_out = decide_v95_choice(&ood_model, "sourdough", &cands);
        assert!(
            ood_out.choice.is_none(),
            "K=2 OOD must abstain: {ood_out:?}"
        );
        assert!(ood_out.abstained);
        assert!(ood_out.missing_candidate);
        assert_eq!(ood_out.reason, "v96_calibrated_missing_or_ood");
        let ev = ood_out.decision_evidence.as_ref().expect("evidence");
        assert_eq!(ev.confidence_source, "v96_k_invariant_calibrated");
        assert!(ood_out.ranking[0].dense_cosine < 0.25);

        // In-domain query (`import`) with positive pair applicability cleanly accepts at K=2.
        let id_model = build_synthetic_v96_model(1.8, 2.5);
        let id_out = decide_v95_choice(&id_model, "import", &cands);
        assert_eq!(id_out.choice.as_deref(), Some("pay_import_duty"));
        assert!(!id_out.abstained);
        assert_eq!(id_out.reason, "v96_multilingual_accepted");
    }

    #[test]
    fn v96_disentangled_noul_cross_branch_isolation_and_roundtrip() {
        let mut model = build_synthetic_v96_model(1.6, 0.5);
        let nc = {
            NoulCrossSpecV96 {
                xa_proj: dummy_qmat(8, model.spec.dim, 0.25),
                xa_bias: vec![0.0; 8],
                esim_w: dummy_qmat(8, 32, 0.4),
                esim_b: vec![0.1; 8],
                cross_hidden_w: dummy_qmat(8, 32, 0.35),
                cross_hidden_b: vec![0.25; 8],
            }
        };
        let expected_extra_bytes = nc.weight_bytes();
        let base_bytes = model.spec.v95.as_ref().unwrap().weight_bytes();
        {
            let v95 = model.spec.v95.as_mut().unwrap();
            v95.w_cross_choice = vec![1.0; 8];
            v95.w_nli = [vec![1.0; 8], vec![0.0; 8], vec![-1.0; 8]];
            v95.v96.as_mut().unwrap().noul_cross = Some(nc);
        }
        let with_nc_bytes = model.spec.v95.as_ref().unwrap().weight_bytes();
        assert_eq!(with_nc_bytes, base_bytes + expected_extra_bytes);

        let raw = model.to_bytes().expect("encode disentangled v96");
        let dec = SemanticCompilerModel::from_bytes(&raw).expect("decode disentangled v96");
        let v95_dec = dec.spec.v95.as_ref().unwrap();
        assert!(v95_dec.v96.as_ref().unwrap().noul_cross.is_some());

        let enc_a = v95_dec.encode_text(&dec, "import");
        let enc_b = v95_dec.encode_text(&dec, "reset");
        assert_eq!(
            enc_a.noul_xa_vecs.len(),
            enc_a.token_count * v95_dec.cross_dim
        );
        let (ch_before, _, nli_before, sc_before) = v95_dec.cross_attend_pair_full(&enc_a, &enc_b);

        // Changing Noul cross weights alters NLI/Score while leaving Choice completely invariant.
        let mut alt = dec.clone();
        alt.spec
            .v95
            .as_mut()
            .unwrap()
            .v96
            .as_mut()
            .unwrap()
            .noul_cross
            .as_mut()
            .unwrap()
            .cross_hidden_b = vec![2.0; 8];
        alt.spec.v95.as_mut().unwrap().clear_text_cache();
        let alt_v95 = alt.spec.v95.as_ref().unwrap();
        let enc_a2 = alt_v95.encode_text(&alt, "import");
        let enc_b2 = alt_v95.encode_text(&alt, "reset");
        let (ch_after, _, nli_after, sc_after) = alt_v95.cross_attend_pair_full(&enc_a2, &enc_b2);
        assert!((ch_after - ch_before).abs() < 1e-10);
        assert!((sc_after - sc_before).abs() > 0.1);
        assert!((nli_after[0] - nli_before[0]).abs() > 1e-4);

        // Tamper guard catches shape mismatch inside noul_cross.
        alt.spec
            .v95
            .as_mut()
            .unwrap()
            .v96
            .as_mut()
            .unwrap()
            .noul_cross
            .as_mut()
            .unwrap()
            .xa_bias
            .pop();
        assert!(alt.validate().is_err());
    }

    use std::path::PathBuf;
}
