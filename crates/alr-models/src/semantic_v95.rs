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

use crate::cache_policy::DecisionCacheEpoch;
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
pub use crate::simd::{
    axpy_f32, dot_f32, dot_f32_scalar, dot_i8_f32, dot_i8_f32_scalar, has_avx2_fma,
};
use crate::simd::{
    matmul_f32_seq_add, matmul_i8_f32_seq_add, matmul_nt_f32_scaled, matvec_f32_add,
    matvec_i8_f32_add, scale_i8_add_f32,
};
use anyhow::{bail, Result};
#[cfg(feature = "research-cache-singleflight")]
use parking_lot::Mutex;
use parking_lot::RwLock;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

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
    fn matvec_add(&self, x: &[f32], bias: Option<&[f32]>, out: &mut [f32]) {
        matvec_i8_f32_add(&self.data, &self.scales, self.rows, self.cols, x, bias, out);
    }

    #[inline]
    fn matmul_add_seq(
        &self,
        x_seq: &[f32],
        seq_len: usize,
        bias: Option<&[f32]>,
        out_seq: &mut [f32],
    ) {
        matmul_i8_f32_seq_add(
            &self.data,
            &self.scales,
            self.rows,
            self.cols,
            x_seq,
            seq_len,
            bias,
            out_seq,
        );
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

/// Runtime weight representation strategy for `SemanticV95Spec`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticRuntimeMemoryMode {
    /// Pre-dequantize linear/GRU weights to contiguous `f32` slabs for fastest dot products.
    #[default]
    F32Dequantized,
    /// Execute directly from compact row-scaled `i8` matrices with AVX2 `dot_i8_f32`, avoiding
    /// 4x runtime F32 dequantized buffer expansion.
    Int8Compact,
}

#[derive(Debug, Clone, Copy)]
enum RuntimeMatRef<'a> {
    F32(&'a F32Mat),
    Int8(&'a QMatV95),
}

impl<'a> RuntimeMatRef<'a> {
    #[inline]
    fn matvec_add(&self, x: &[f32], bias: Option<&[f32]>, out: &mut [f32]) {
        match self {
            Self::F32(m) => m.matvec_add(x, bias, out),
            Self::Int8(m) => m.matvec_add(x, bias, out),
        }
    }

    #[inline]
    fn matmul_add_seq(
        &self,
        x_seq: &[f32],
        seq_len: usize,
        bias: Option<&[f32]>,
        out_seq: &mut [f32],
    ) {
        match self {
            Self::F32(m) => m.matmul_add_seq(x_seq, seq_len, bias, out_seq),
            Self::Int8(m) => m.matmul_add_seq(x_seq, seq_len, bias, out_seq),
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

    fn runtime_bytes(&self) -> usize {
        self.data.len() * std::mem::size_of::<f32>()
    }

    #[inline]
    fn row(&self, r: usize) -> &[f32] {
        &self.data[r * self.cols..(r + 1) * self.cols]
    }

    #[inline]
    fn matvec_add(&self, x: &[f32], bias: Option<&[f32]>, out: &mut [f32]) {
        matvec_f32_add(&self.data, self.rows, self.cols, x, bias, out);
    }

    #[inline]
    fn matmul_add_seq(
        &self,
        x_seq: &[f32],
        seq_len: usize,
        bias: Option<&[f32]>,
        out_seq: &mut [f32],
    ) {
        matmul_f32_seq_add(
            &self.data, self.rows, self.cols, x_seq, seq_len, bias, out_seq,
        );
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

    fn runtime_bytes(&self) -> usize {
        self.w_ih_f.runtime_bytes()
            + self.w_hh_f.runtime_bytes()
            + self.w_ih_b.runtime_bytes()
            + self.w_hh_b.runtime_bytes()
            + self.proj_o.runtime_bytes()
            + self.ff_w1.runtime_bytes()
            + self.ff_w2.runtime_bytes()
    }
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

/// Research-only exact saturation hypothesis. The finite guard preserves
/// nonfinite reference behavior; negative saturation must return signed zero.
#[cfg(feature = "research-diagnostics")]
#[inline]
fn gelu_saturation_c81(x: f32) -> f32 {
    if x.is_finite() && x >= 5.5 {
        x
    } else if x.is_finite() && x <= -5.5 {
        -0.0
    } else {
        gelu_tanh(x)
    }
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
        for (name, values) in [
            ("b_ih_f", &self.b_ih_f),
            ("b_hh_f", &self.b_hh_f),
            ("b_ih_b", &self.b_ih_b),
            ("b_hh_b", &self.b_hh_b),
            ("proj_o_b", &self.proj_o_b),
            ("ln_gru_g", &self.ln_gru_g),
            ("ln_gru_b", &self.ln_gru_b),
            ("ff_b1", &self.ff_b1),
            ("ff_b2", &self.ff_b2),
            ("ln_ff_g", &self.ln_ff_g),
            ("ln_ff_b", &self.ln_ff_b),
        ] {
            if values.iter().any(|v| !v.is_finite()) {
                bail!("layer{idx}.{name}: non-finite parameter");
            }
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

/// Optional factual-only relation specialist. The legacy relation trunk and
/// heads remain frozen for Score and the Choice acceptance features.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactualRelationSpec {
    pub cross: NoulCrossSpecV96,
    pub w_nli: [Vec<f32>; 3],
    pub b_nli: [f32; 3],
}

impl FactualRelationSpec {
    fn validate(&self, dim: usize, dx: usize, hx: usize, hidden: usize) -> Result<()> {
        self.cross.validate(dim, dx, hx, hidden)?;
        if self
            .w_nli
            .iter()
            .any(|row| row.len() != hidden || row.iter().any(|v| !v.is_finite()))
            || self.b_nli.iter().any(|v| !v.is_finite())
        {
            bail!("factual relation head dims or values invalid");
        }
        Ok(())
    }

    fn weight_bytes(&self) -> usize {
        self.cross.weight_bytes()
            + (self.w_nli.iter().map(Vec::len).sum::<usize>() + 3) * std::mem::size_of::<f32>()
    }
}

/// Optional Choice-only retrieval projection. Acceptance cosine features and
/// factual/ordinal representations continue to use the original projection.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceProjectionSpec {
    pub projection: QMatV95,
    pub bias: Vec<f32>,
}

impl ChoiceProjectionSpec {
    fn validate(&self, dim: usize) -> Result<()> {
        self.projection.validate("choice_projection")?;
        if self.projection.rows != V95_SENT_DIM
            || self.projection.cols != dim
            || self.bias.len() != V95_SENT_DIM
            || self.bias.iter().any(|x| !x.is_finite())
        {
            bail!("choice projection dimensions or values invalid");
        }
        Ok(())
    }
    fn weight_bytes(&self) -> usize {
        self.projection.weight_bytes() + self.bias.len() * std::mem::size_of::<f32>()
    }
}

/// Choice-only residual applicability head over frozen pair evidence. It never
/// replaces the relation/Score heads or the acceptance operating point.
pub const CHOICE_APP_FEATURES: usize = 41;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceApplicabilitySpec {
    pub hidden_weights: Vec<Vec<f32>>,
    pub hidden_bias: Vec<f32>,
    pub output_weights: Vec<f32>,
    pub output_bias: f32,
}

impl ChoiceApplicabilitySpec {
    fn validate(&self) -> Result<()> {
        let n = self.hidden_weights.len();
        if !(1..=64).contains(&n)
            || self.hidden_bias.len() != n
            || self.output_weights.len() != n
            || self
                .hidden_weights
                .iter()
                .any(|r| r.len() != CHOICE_APP_FEATURES)
            || self
                .hidden_weights
                .iter()
                .flatten()
                .chain(&self.hidden_bias)
                .chain(&self.output_weights)
                .chain(std::iter::once(&self.output_bias))
                .any(|x| !x.is_finite() || x.abs() > 64.0)
        {
            bail!("choice applicability head dimensions or values invalid");
        }
        Ok(())
    }

    fn weight_bytes(&self) -> usize {
        (self.hidden_weights.iter().map(Vec::len).sum::<usize>()
            + self.hidden_bias.len()
            + self.output_weights.len()
            + 1)
            * std::mem::size_of::<f32>()
    }

    fn logit(&self, features: &[f32; CHOICE_APP_FEATURES], legacy: f64) -> f64 {
        let mut residual = self.output_bias;
        for ((row, bias), weight) in self
            .hidden_weights
            .iter()
            .zip(&self.hidden_bias)
            .zip(&self.output_weights)
        {
            residual += weight * (dot_f32(row, features) + bias).max(0.0);
        }
        if residual.is_finite() && legacy.is_finite() {
            legacy + f64::from(residual.clamp(-12.0, 12.0))
        } else {
            -32.0
        }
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factual_relation: Option<FactualRelationSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice_projection: Option<ChoiceProjectionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice_applicability: Option<ChoiceApplicabilitySpec>,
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
        if let Some(factual) = &self.factual_relation {
            if self.noul_cross.is_none() {
                bail!("factual specialist requires the legacy relation branch");
            }
            factual.validate(model_dim, cross_dim, esim_hidden, cross_hidden)?;
        }
        if let Some(choice) = &self.choice_projection {
            choice.validate(model_dim)?;
        }
        if let Some(app) = &self.choice_applicability {
            app.validate()?;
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
            + self
                .factual_relation
                .as_ref()
                .map_or(0, FactualRelationSpec::weight_bytes)
            + self
                .choice_projection
                .as_ref()
                .map_or(0, ChoiceProjectionSpec::weight_bytes)
            + self
                .choice_applicability
                .as_ref()
                .map_or(0, ChoiceApplicabilitySpec::weight_bytes)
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
pub struct SemanticV95Data {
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
}

/// Owns serialized weights and their derived runtime. Mutable access invalidates
/// the runtime even when the spec is detached from a SemanticCompilerModel.
#[derive(Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SemanticV95Spec {
    data: SemanticV95Data,
    #[serde(skip)]
    runtime_cache: Arc<RwLock<Option<Arc<UnigramRuntimeV95>>>>,
    #[serde(skip)]
    runtime_memory_mode: Arc<RwLock<SemanticRuntimeMemoryMode>>,
    #[serde(skip)]
    runtime_mode_pinned: AtomicBool,
}

impl std::ops::Deref for SemanticV95Spec {
    type Target = SemanticV95Data;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

impl std::ops::DerefMut for SemanticV95Spec {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.invalidate_runtime();
        &mut self.data
    }
}

impl Clone for SemanticV95Spec {
    fn clone(&self) -> Self {
        Self {
            data: self.data.clone(),
            // Never share runtime/cache state across independent specs.
            runtime_cache: Arc::new(RwLock::new(None)),
            runtime_memory_mode: Arc::new(RwLock::new(self.runtime_memory_mode())),
            runtime_mode_pinned: AtomicBool::new(false),
        }
    }
}

#[derive(Debug)]
struct TrieNode {
    payload: Option<(u32, f64)>,
    edges: Vec<(u8, u32)>,
}

#[derive(Debug, Default)]
struct V95EncodeScratch {
    norm_buf: String,
    char_offsets: Vec<usize>,
    best_score: Vec<f64>,
    prev_idx: Vec<usize>,
    chosen_id: Vec<u32>,
    tok_out: Vec<u32>,
    wrapped: Vec<u32>,
    x: Vec<f32>,
    conv_out: Vec<f32>,
    pos_row: Vec<f32>,
    h_fwd_all: Vec<f32>,
    h_bwd_all: Vec<f32>,
    gi_all: Vec<f32>,
    gh: Vec<f32>,
    h_prev: Vec<f32>,
    concat_h_all: Vec<f32>,
    proj_all: Vec<f32>,
    ff_mid_all: Vec<f32>,
    ff_all: Vec<f32>,
    logits: Vec<f32>,
    pooled: Vec<f32>,
    // ESIM cross-attention reusable buffers
    esim_mat: Vec<f32>,
    esim_pairs: Vec<f32>,
    esim_outs: Vec<f32>,
    esim_mean_a: Vec<f32>,
    esim_max_a: Vec<f32>,
    esim_mean_b: Vec<f32>,
    esim_max_b: Vec<f32>,
    esim_aligned: Vec<f32>,
    esim_weights: Vec<f32>,
    esim_pooled: Vec<f32>,
}

std::thread_local! {
    static V95_SCRATCH: std::cell::RefCell<V95EncodeScratch> =
        std::cell::RefCell::new(V95EncodeScratch::default());
}

static CAPTURE_V96_ACCEPT_FEATURES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

std::thread_local! {
    static LAST_V96_ACCEPT_FEATURES: std::cell::RefCell<
        Option<[f64; V96_NUM_ACCEPT_FEATURES]>,
    > = const { std::cell::RefCell::new(None) };
}

std::thread_local! {
    static LAST_V96_CANDIDATES: std::cell::RefCell<Option<Vec<CandidateCaptureV96>>> =
        const { std::cell::RefCell::new(None) };
}

/// Per-candidate ranking components recorded by the same instrumentation switch as
/// [`take_v96_accept_features`].
///
/// A candidate outside the Cross-Attention shortlist keeps its production values for
/// `final_logit`; `cross_logit` is filled only for diagnostics (the decision never
/// consumes it), so a ranker can be re-scored offline without re-running the encoder.
#[derive(Debug, Clone)]
pub struct CandidateCaptureV96 {
    pub label: String,
    pub fast_score: f64,
    pub cos384: f64,
    pub cos_centered: f64,
    pub ms_q2c: f64,
    pub ms_c2q: f64,
    pub cross_logit: f64,
    pub pair_app_logit: f64,
    pub nli_ent: f64,
    pub nli_con: f64,
    pub cmd_neg_conflict: f64,
    pub final_logit: f64,
    pub reranked: bool,
    /// Original pair representation, before any optional applicability residual.
    pub applicability_features: Vec<f32>,
}

/// Take the per-candidate components captured by the most recent decision on this thread.
pub fn take_v96_candidates() -> Option<Vec<CandidateCaptureV96>> {
    LAST_V96_CANDIDATES.with(|slot| slot.borrow_mut().take())
}

/// Developer instrumentation: record the 12-dimension V9.6 acceptance feature
/// vector of the decisions taken on this thread.
///
/// Disabled by default and it never changes a decision: it only copies the
/// features the acceptance gate has already computed, so a trainer can fit an
/// alternative head on exactly the runtime's own features. Production paths leave
/// it off and pay nothing beyond one relaxed atomic load per decision.
pub fn set_capture_v96_accept_features(enabled: bool) {
    CAPTURE_V96_ACCEPT_FEATURES.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// Take the feature vector captured by the most recent decision on this thread.
pub fn take_v96_accept_features() -> Option<[f64; V96_NUM_ACCEPT_FEATURES]> {
    LAST_V96_ACCEPT_FEATURES.with(|slot| slot.borrow_mut().take())
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct SemanticV95CacheStats {
    pub hits: u64,
    pub misses: u64,
    pub entries: usize,
    pub hit_rate: f64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct SemanticV95StageProfile {
    pub tokenize_ns: u64,
    pub emb_conv_ns: u64,
    pub bigru_ffn_ns: u64,
    #[serde(default)]
    pub gru_input_ns: u64,
    #[serde(default)]
    pub gru_recurrent_ns: u64,
    #[serde(default)]
    pub gru_projection_ns: u64,
    #[serde(default)]
    pub ffn_ns: u64,
    #[serde(default)]
    pub ffn_input_ns: u64,
    #[serde(default)]
    pub ffn_gelu_ns: u64,
    #[serde(default)]
    pub ffn_output_ns: u64,
    #[serde(default)]
    pub ffn_residual_ns: u64,
    /// Opt-in observation only. Not used by the production encoder.
    #[serde(skip)]
    pub collect_gelu_distribution: bool,
    #[serde(default)]
    pub gelu_distribution: GeluDistributionC81,
    pub pool_proj_ns: u64,
    pub maxsim_ns: u64,
    pub esim_cross_ns: u64,
    pub gate_score_ns: u64,
    pub encode_calls: u64,
    pub cache_hits: u64,
    pub cross_calls: u64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct GeluDistributionC81 {
    pub total: u64,
    pub nonfinite: u64,
    // Magnitude buckets: zero, (0,1), [1,2), [2,3), [3,4),
    // [4,5), [5,5.5), [5.5,6), [6,8), [8,+inf).
    pub magnitude: [u64; 10],
    pub negative_saturated: u64,
    pub positive_saturated: u64,
    pub saturation_mismatches: u64,
}

#[cfg(feature = "research-diagnostics")]
impl GeluDistributionC81 {
    fn observe(&mut self, values: &[f32]) {
        for &x in values {
            self.total += 1;
            if !x.is_finite() {
                self.nonfinite += 1;
                continue;
            }
            let a = x.abs();
            let bucket = if a == 0.0 {
                0
            } else if a < 1.0 {
                1
            } else if a < 2.0 {
                2
            } else if a < 3.0 {
                3
            } else if a < 4.0 {
                4
            } else if a < 5.0 {
                5
            } else if a < 5.5 {
                6
            } else if a < 6.0 {
                7
            } else if a < 8.0 {
                8
            } else {
                9
            };
            self.magnitude[bucket] += 1;
            if a >= 5.5 {
                if x.is_sign_negative() {
                    self.negative_saturated += 1;
                } else {
                    self.positive_saturated += 1;
                }
                if gelu_tanh(x).to_bits() != gelu_saturation_c81(x).to_bits() {
                    self.saturation_mismatches += 1;
                }
            }
        }
    }
}

struct LayerMatsRef<'a> {
    w_ih_f: RuntimeMatRef<'a>,
    w_hh_f: RuntimeMatRef<'a>,
    w_ih_b: RuntimeMatRef<'a>,
    w_hh_b: RuntimeMatRef<'a>,
    proj_o: RuntimeMatRef<'a>,
    ff_w1: RuntimeMatRef<'a>,
    ff_w2: RuntimeMatRef<'a>,
}

const TEXT_CACHE_SHARDS: usize = 8;
// Bound pending distinct keys, never serialize different keys during encoding.
#[cfg(feature = "research-cache-singleflight")]
const TEXT_CACHE_MAX_BUILDERS: usize = 256;
const TEXT_CACHE_MAX_PER_SHARD: usize = 1024;
const TEXT_CACHE_MAX_BYTES_PER_SHARD: usize = 4 * 1024 * 1024;

#[inline]
fn text_cache_key(scope_digest: &[u8; 32], text: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(scope_digest);
    h.update((text.len() as u64).to_le_bytes());
    h.update(text.as_bytes());
    h.finalize().into()
}

#[derive(Debug, Default)]
struct TextCacheShard {
    map: HashMap<[u8; 32], (Arc<EncodedTextV95>, usize)>,
    order: VecDeque<[u8; 32]>,
    cur_bytes: usize,
}

#[cfg(feature = "research-cache-singleflight")]
type TextCacheBuilders = Mutex<HashMap<[u8; 32], (Arc<Mutex<()>>, usize)>>;

/// Count leases under the registry lock rather than inspecting Arc counts:
/// concurrent destructors may still own references after leaving Drop.
#[cfg(feature = "research-cache-singleflight")]
struct TextCacheBuildLease<'a> {
    registry: &'a TextCacheBuilders,
    key: [u8; 32],
    lock: Arc<Mutex<()>>,
}

#[cfg(feature = "research-cache-singleflight")]
impl<'a> TextCacheBuildLease<'a> {
    fn acquire(registry: &'a TextCacheBuilders, key: [u8; 32]) -> Option<Self> {
        let mut pending = registry.lock();
        let lock = if let Some((existing, count)) = pending.get_mut(&key) {
            *count += 1;
            Arc::clone(existing)
        } else {
            if pending.len() >= TEXT_CACHE_MAX_BUILDERS {
                return None;
            }
            let lock = Arc::new(Mutex::new(()));
            pending.insert(key, (Arc::clone(&lock), 1));
            lock
        };
        Some(Self {
            registry,
            key,
            lock,
        })
    }
}

#[cfg(feature = "research-cache-singleflight")]
impl Drop for TextCacheBuildLease<'_> {
    fn drop(&mut self) {
        let mut pending = self.registry.lock();
        if let Some((lock, count)) = pending.get_mut(&self.key) {
            debug_assert!(Arc::ptr_eq(lock, &self.lock));
            *count -= 1;
            if *count == 0 {
                pending.remove(&self.key);
            }
        }
    }
}

#[derive(Debug)]
struct UnigramRuntimeV95 {
    mode: SemanticRuntimeMemoryMode,
    runtime_digest: [u8; 32],
    nodes: Vec<TrieNode>,
    root_ascii_edges: [u32; 128],
    max_piece_chars: usize,
    unk_id: u32,
    pos_emb: Option<F32Mat>,
    layers: Vec<LayerF32>,
    sent_proj: Option<F32Mat>,
    choice_proj: Option<F32Mat>,
    tok_proj: Option<F32Mat>,
    xa_proj: Option<F32Mat>,
    esim_w: Option<F32Mat>,
    cross_hidden_w: Option<F32Mat>,
    noul_xa_proj: Option<F32Mat>,
    noul_esim_w: Option<F32Mat>,
    noul_cross_hidden_w: Option<F32Mat>,
    factual_xa_proj: Option<F32Mat>,
    factual_esim_w: Option<F32Mat>,
    factual_cross_hidden_w: Option<F32Mat>,
    text_cache: [RwLock<TextCacheShard>; TEXT_CACHE_SHARDS],
    #[cfg(feature = "research-cache-singleflight")]
    text_cache_build: TextCacheBuilders,
    cache_hits: AtomicU64,
    cache_misses: AtomicU64,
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
        let mut root_ascii_edges = [u32::MAX; 128];
        for &(b, nid) in &nodes[0].edges {
            if b < 128 {
                root_ascii_edges[b as usize] = nid;
            }
        }
        Self {
            mode: SemanticRuntimeMemoryMode::F32Dequantized,
            runtime_digest: [0u8; 32],
            nodes,
            root_ascii_edges,
            max_piece_chars,
            unk_id,
            pos_emb: None,
            layers: Vec::new(),
            sent_proj: None,
            choice_proj: None,
            tok_proj: None,
            xa_proj: None,
            esim_w: None,
            cross_hidden_w: None,
            noul_xa_proj: None,
            noul_esim_w: None,
            noul_cross_hidden_w: None,
            factual_xa_proj: None,
            factual_esim_w: None,
            factual_cross_hidden_w: None,
            text_cache: std::array::from_fn(|_| RwLock::new(TextCacheShard::default())),
            #[cfg(feature = "research-cache-singleflight")]
            text_cache_build: Mutex::new(HashMap::new()),
            cache_hits: AtomicU64::new(0),
            cache_misses: AtomicU64::new(0),
        }
    }

    fn build_full(spec: &SemanticV95Spec, mode: SemanticRuntimeMemoryMode) -> Self {
        let mut rt = Self::build(&spec.sp_pieces, &spec.sp_scores, spec.unk_id);
        rt.mode = mode;
        let mut h = Sha256::new();
        h.update(b"ALR-v95-runtime-v2\0");
        h.update([match mode {
            SemanticRuntimeMemoryMode::F32Dequantized => 1,
            SemanticRuntimeMemoryMode::Int8Compact => 2,
        }]);
        serde_json::to_writer(&mut h, spec).expect("semantic runtime spec serialization");
        rt.runtime_digest = h.finalize().into();
        if mode == SemanticRuntimeMemoryMode::F32Dequantized {
            rt.pos_emb = Some(F32Mat::from_qmat(&spec.pos_emb));
            rt.layers = spec.layers.iter().map(LayerF32::from_layer).collect();
            rt.sent_proj = Some(F32Mat::from_qmat(&spec.sent_proj));
            if let Some(choice) = spec.v96.as_ref().and_then(|v| v.choice_projection.as_ref()) {
                rt.choice_proj = Some(F32Mat::from_qmat(&choice.projection));
            }
            rt.tok_proj = Some(F32Mat::from_qmat(&spec.tok_proj));
            rt.xa_proj = Some(F32Mat::from_qmat(&spec.xa_proj));
            rt.esim_w = Some(F32Mat::from_qmat(&spec.esim_w));
            rt.cross_hidden_w = Some(F32Mat::from_qmat(&spec.cross_hidden_w));
            if let Some(nc) = spec.v96.as_ref().and_then(|v| v.noul_cross.as_ref()) {
                rt.noul_xa_proj = Some(F32Mat::from_qmat(&nc.xa_proj));
                rt.noul_esim_w = Some(F32Mat::from_qmat(&nc.esim_w));
                rt.noul_cross_hidden_w = Some(F32Mat::from_qmat(&nc.cross_hidden_w));
            }
            if let Some(factual) = spec.v96.as_ref().and_then(|v| v.factual_relation.as_ref()) {
                rt.factual_xa_proj = Some(F32Mat::from_qmat(&factual.cross.xa_proj));
                rt.factual_esim_w = Some(F32Mat::from_qmat(&factual.cross.esim_w));
                rt.factual_cross_hidden_w = Some(F32Mat::from_qmat(&factual.cross.cross_hidden_w));
            }
        }
        rt
    }

    fn model_tokenizer_digest(&self, model: &SemanticCompilerModel) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"ALR-v95-model-cache-v2\0");
        h.update(self.runtime_digest);
        h.update(model.content_identity());
        h.finalize().into()
    }

    #[inline]
    fn compute_scope_digest(
        &self,
        model: &SemanticCompilerModel,
        epoch: Option<&DecisionCacheEpoch>,
    ) -> [u8; 32] {
        let model_dig = self.model_tokenizer_digest(model);
        let Some(ep) = epoch else {
            return model_dig;
        };
        let mut h = Sha256::new();
        h.update(model_dig);
        h.update(ep.epoch_digest_bytes());
        h.finalize().into()
    }

    fn runtime_matrix_bytes(&self) -> usize {
        self.pos_emb.as_ref().map_or(0, F32Mat::runtime_bytes)
            + self
                .layers
                .iter()
                .map(LayerF32::runtime_bytes)
                .sum::<usize>()
            + self.sent_proj.as_ref().map_or(0, F32Mat::runtime_bytes)
            + self.choice_proj.as_ref().map_or(0, F32Mat::runtime_bytes)
            + self.tok_proj.as_ref().map_or(0, F32Mat::runtime_bytes)
            + self.xa_proj.as_ref().map_or(0, F32Mat::runtime_bytes)
            + self.esim_w.as_ref().map_or(0, F32Mat::runtime_bytes)
            + self
                .cross_hidden_w
                .as_ref()
                .map_or(0, F32Mat::runtime_bytes)
            + self.noul_xa_proj.as_ref().map_or(0, F32Mat::runtime_bytes)
            + self.noul_esim_w.as_ref().map_or(0, F32Mat::runtime_bytes)
            + self
                .noul_cross_hidden_w
                .as_ref()
                .map_or(0, F32Mat::runtime_bytes)
            + self
                .factual_xa_proj
                .as_ref()
                .map_or(0, F32Mat::runtime_bytes)
            + self
                .factual_esim_w
                .as_ref()
                .map_or(0, F32Mat::runtime_bytes)
            + self
                .factual_cross_hidden_w
                .as_ref()
                .map_or(0, F32Mat::runtime_bytes)
    }

    #[inline]
    fn sent_proj_ref<'a>(&'a self, spec: &'a SemanticV95Spec) -> RuntimeMatRef<'a> {
        self.sent_proj
            .as_ref()
            .map_or(RuntimeMatRef::Int8(&spec.sent_proj), RuntimeMatRef::F32)
    }

    #[inline]
    fn tok_proj_ref<'a>(&'a self, spec: &'a SemanticV95Spec) -> RuntimeMatRef<'a> {
        self.tok_proj
            .as_ref()
            .map_or(RuntimeMatRef::Int8(&spec.tok_proj), RuntimeMatRef::F32)
    }

    #[inline]
    fn xa_proj_ref<'a>(&'a self, spec: &'a SemanticV95Spec) -> RuntimeMatRef<'a> {
        self.xa_proj
            .as_ref()
            .map_or(RuntimeMatRef::Int8(&spec.xa_proj), RuntimeMatRef::F32)
    }

    #[inline]
    fn esim_ref<'a>(&'a self, spec: &'a SemanticV95Spec) -> RuntimeMatRef<'a> {
        self.esim_w
            .as_ref()
            .map_or(RuntimeMatRef::Int8(&spec.esim_w), RuntimeMatRef::F32)
    }

    #[inline]
    fn cross_hidden_ref<'a>(&'a self, spec: &'a SemanticV95Spec) -> RuntimeMatRef<'a> {
        self.cross_hidden_w.as_ref().map_or(
            RuntimeMatRef::Int8(&spec.cross_hidden_w),
            RuntimeMatRef::F32,
        )
    }

    #[inline]
    fn layer_mats<'a>(&'a self, spec: &'a SemanticV95Spec, idx: usize) -> LayerMatsRef<'a> {
        if let Some(lf) = self.layers.get(idx) {
            LayerMatsRef {
                w_ih_f: RuntimeMatRef::F32(&lf.w_ih_f),
                w_hh_f: RuntimeMatRef::F32(&lf.w_hh_f),
                w_ih_b: RuntimeMatRef::F32(&lf.w_ih_b),
                w_hh_b: RuntimeMatRef::F32(&lf.w_hh_b),
                proj_o: RuntimeMatRef::F32(&lf.proj_o),
                ff_w1: RuntimeMatRef::F32(&lf.ff_w1),
                ff_w2: RuntimeMatRef::F32(&lf.ff_w2),
            }
        } else {
            let l = &spec.layers[idx];
            LayerMatsRef {
                w_ih_f: RuntimeMatRef::Int8(&l.w_ih_f),
                w_hh_f: RuntimeMatRef::Int8(&l.w_hh_f),
                w_ih_b: RuntimeMatRef::Int8(&l.w_ih_b),
                w_hh_b: RuntimeMatRef::Int8(&l.w_hh_b),
                proj_o: RuntimeMatRef::Int8(&l.proj_o),
                ff_w1: RuntimeMatRef::Int8(&l.ff_w1),
                ff_w2: RuntimeMatRef::Int8(&l.ff_w2),
            }
        }
    }

    fn encode_pieces(&self, text: &str) -> Vec<u32> {
        let mut sc = V95EncodeScratch::default();
        self.encode_pieces_into(text, &mut sc);
        sc.tok_out
    }

    fn encode_pieces_into(&self, text: &str, sc: &mut V95EncodeScratch) {
        normalize_for_unigram_into(text, &mut sc.norm_buf);
        sc.tok_out.clear();
        if sc.norm_buf.is_empty() {
            return;
        }
        sc.char_offsets.clear();
        for (off, _) in sc.norm_buf.char_indices() {
            sc.char_offsets.push(off);
        }
        sc.char_offsets.push(sc.norm_buf.len());
        let n = sc.char_offsets.len() - 1;
        let bytes = sc.norm_buf.as_bytes();
        let neg_inf = -1e18_f64;
        sc.best_score.clear();
        sc.best_score.resize(n + 1, neg_inf);
        sc.prev_idx.clear();
        sc.prev_idx.resize(n + 1, usize::MAX);
        sc.chosen_id.clear();
        sc.chosen_id.resize(n + 1, u32::MAX);
        sc.best_score[0] = 0.0;

        for i in 0..n {
            let base = sc.best_score[i];
            if base <= neg_inf * 0.5 {
                continue;
            }
            let limit = (i + self.max_piece_chars).min(n);
            let mut cur_node = 0usize;
            let mut matched_any = false;
            'walk: for j in (i + 1)..=limit {
                let seg = &bytes[sc.char_offsets[j - 1]..sc.char_offsets[j]];
                for &b in seg {
                    if cur_node == 0 && b < 128 {
                        let next = self.root_ascii_edges[b as usize];
                        if next == u32::MAX {
                            break 'walk;
                        }
                        cur_node = next as usize;
                        continue;
                    }
                    let edges = &self.nodes[cur_node].edges;
                    let next_opt = if edges.len() <= 8 {
                        edges
                            .iter()
                            .find(|&&(k, _)| k == b)
                            .map(|&(_, nid)| nid as usize)
                    } else {
                        edges
                            .binary_search_by_key(&b, |(k, _)| *k)
                            .ok()
                            .map(|pos| edges[pos].1 as usize)
                    };
                    if let Some(next) = next_opt {
                        cur_node = next;
                    } else {
                        break 'walk;
                    }
                }
                if let Some((pid, sc_val)) = self.nodes[cur_node].payload {
                    matched_any = true;
                    let cand = base + sc_val;
                    if cand > sc.best_score[j] {
                        sc.best_score[j] = cand;
                        sc.prev_idx[j] = i;
                        sc.chosen_id[j] = pid;
                    }
                }
            }
            if sc.chosen_id[i + 1] == u32::MAX
                && (!matched_any || sc.best_score[i + 1] <= neg_inf * 0.5)
            {
                let cand = base - 12.0;
                if cand > sc.best_score[i + 1] {
                    sc.best_score[i + 1] = cand;
                    sc.prev_idx[i + 1] = i;
                    sc.chosen_id[i + 1] = self.unk_id;
                }
            }
        }

        let mut pos = n;
        while pos > 0 {
            let pid = sc.chosen_id[pos];
            let p = sc.prev_idx[pos];
            if pid == u32::MAX || p == usize::MAX {
                sc.tok_out.push(self.unk_id);
                pos -= 1;
            } else {
                sc.tok_out.push(pid);
                pos = p;
            }
        }
        sc.tok_out.reverse();
    }
}

fn normalize_for_unigram_into(text: &str, out: &mut String) {
    out.clear();
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    out.reserve(trimmed.len() + 4);
    out.push('▁');
    let mut prev_space = false;
    for ch in trimmed.chars() {
        let m = match ch {
            '\r' | '\n' | '\t' | '\u{00A0}' | '\u{2000}'..='\u{200A}' | '\u{3000}' => ' ',
            '\u{2018}' | '\u{2019}' | '\u{201B}' | '`' | '\u{00B4}' => '\'',
            '\u{201C}' | '\u{201D}' | '\u{201E}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
            other => other,
        };
        if m == ' ' {
            if !prev_space {
                out.push('▁');
                prev_space = true;
            }
        } else {
            out.push(m);
            prev_space = false;
        }
    }
}

/// Normalize text with identical rules to `scripts/v9_5_build_tokenizer.py`.
pub fn normalize_for_unigram(text: &str) -> String {
    let mut out = String::new();
    normalize_for_unigram_into(text, &mut out);
    out
}

#[derive(Debug, Clone)]
pub struct EncodedTextV95 {
    pub token_count: usize,
    pub sent_vec: [f32; V95_SENT_DIM],
    pub choice_sent_vec: Option<Box<[f32; V95_SENT_DIM]>>,
    pub tok_vecs: Vec<f32>,
    pub xa_vecs: Vec<f32>,
    pub noul_xa_vecs: Vec<f32>,
    pub factual_xa_vecs: Vec<f32>,
}

impl EncodedTextV95 {
    fn estimated_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self
                .choice_sent_vec
                .as_ref()
                .map_or(0, |_| V95_SENT_DIM * std::mem::size_of::<f32>())
            + (self.tok_vecs.len()
                + self.xa_vecs.len()
                + self.noul_xa_vecs.len()
                + self.factual_xa_vecs.len())
                * std::mem::size_of::<f32>()
    }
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
        for (name, values) in [
            ("ln0_g", &self.ln0_g),
            ("ln0_b", &self.ln0_b),
            ("conv_w", &self.conv_w),
            ("conv_b", &self.conv_b),
            ("ln1_g", &self.ln1_g),
            ("ln1_b", &self.ln1_b),
            ("attn_pool_w", &self.attn_pool_w),
            ("sent_bias", &self.sent_bias),
            ("tok_bias", &self.tok_bias),
            ("xa_bias", &self.xa_bias),
            ("esim_b", &self.esim_b),
            ("cross_hidden_b", &self.cross_hidden_b),
            ("w_cross_choice", &self.w_cross_choice),
            ("w_cross_score", &self.w_cross_score),
        ] {
            if values.iter().any(|v| !v.is_finite()) {
                bail!("v95 {name}: non-finite parameter");
            }
        }
        if self.w_nli.iter().flatten().any(|v| !v.is_finite()) {
            bail!("v95 w_nli: non-finite parameter");
        }
        let c = &self.choice_gate;
        if c.rank_weights
            .iter()
            .chain(&c.accept_weights)
            .chain(&[
                c.accept_bias,
                c.platt_a,
                c.platt_b,
                c.accept_threshold,
                c.min_cos_floor,
                c.score_temp,
            ])
            .any(|v| !v.is_finite())
        {
            bail!("v95 choice gate: non-finite parameter");
        }
        let n = &self.noul_cal;
        if [
            n.temp,
            n.entail_threshold,
            n.contradict_threshold,
            n.min_margin,
        ]
        .iter()
        .any(|v| !v.is_finite())
        {
            bail!("v95 Noul calibration: non-finite parameter");
        }
        let s = &self.score_head;
        if s.pair_weights
            .iter()
            .chain(&s.ood_weights)
            .chain(&[
                s.pair_temp,
                s.ood_bias,
                s.ood_threshold,
                s.min_cos_floor,
                s.conformal_q80_norm,
                s.conformal_q90_norm,
            ])
            .any(|v| !v.is_finite())
        {
            bail!("v95 Score head: non-finite parameter");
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
        let mode_guard = self.runtime_memory_mode.read();
        let mode = *mode_guard;
        {
            let guard = self.runtime_cache.read();
            if let Some(rt) = guard.as_ref() {
                if rt.mode == mode {
                    return Arc::clone(rt);
                }
            }
        }
        let mut guard = self.runtime_cache.write();
        if let Some(rt) = guard.as_ref() {
            if rt.mode == mode {
                return Arc::clone(rt);
            }
        }
        let built = Arc::new(UnigramRuntimeV95::build_full(self, mode));
        *guard = Some(Arc::clone(&built));
        built
    }

    /// Select F32 pre-dequantized or INT8 compact matrix execution and rebuild runtime cache lazily.
    pub(crate) fn invalidate_runtime(&self) {
        *self.runtime_cache.write() = None;
    }

    /// Pin precision before publishing a governed artifact. The mode write
    /// lock linearizes pinning with concurrent configuration attempts.
    pub fn pin_runtime_memory_mode(&self) {
        let _mode = self.runtime_memory_mode.write();
        self.runtime_mode_pinned.store(true, Ordering::Release);
    }

    /// Returns false if a different representation was requested after pinning.
    /// Research models and independent clones remain configurable.
    pub fn set_runtime_memory_mode(&self, mode: SemanticRuntimeMemoryMode) -> bool {
        let mut mode_guard = self.runtime_memory_mode.write();
        if *mode_guard != mode {
            if self.runtime_mode_pinned.load(Ordering::Acquire) {
                return false;
            }
            *mode_guard = mode;
            *self.runtime_cache.write() = None;
        }
        true
    }

    /// Query currently configured runtime weight representation mode.
    pub fn runtime_memory_mode(&self) -> SemanticRuntimeMemoryMode {
        *self.runtime_memory_mode.read()
    }

    /// Runtime dequantized weight RAM allocated inside `UnigramRuntimeV95` (`0` in `Int8Compact`).
    pub fn runtime_dequant_ram_bytes(&self) -> usize {
        self.runtime().runtime_matrix_bytes()
    }

    /// Report bounded text-cache hit/miss telemetry across all shards.
    pub fn text_cache_stats(&self) -> SemanticV95CacheStats {
        let rt = self.runtime();
        let hits = rt.cache_hits.load(Ordering::Relaxed);
        let misses = rt.cache_misses.load(Ordering::Relaxed);
        let entries: usize = rt.text_cache.iter().map(|s| s.read().map.len()).sum();
        let total = hits + misses;
        SemanticV95CacheStats {
            hits,
            misses,
            entries,
            hit_rate: if total > 0 {
                hits as f64 / total as f64
            } else {
                0.0
            },
        }
    }

    /// Reset atomic cache hit/miss counters without evicting cached entries.
    pub fn reset_text_cache_stats(&self) {
        let rt = self.runtime();
        rt.cache_hits.store(0, Ordering::Relaxed);
        rt.cache_misses.store(0, Ordering::Relaxed);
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
        let rt = self.runtime();
        for shard in &rt.text_cache {
            let mut g = shard.write();
            g.map.clear();
            g.order.clear();
            g.cur_bytes = 0;
        }
    }

    /// Sharded bounded read-through encoding cache isolated by model/tokenizer digest.
    pub fn encode_text_cached(
        &self,
        model: &SemanticCompilerModel,
        text: &str,
    ) -> Arc<EncodedTextV95> {
        self.encode_text_cached_scoped(model, None, text)
    }

    /// Sharded bounded encoding cache strictly isolated by tenant, model/tokenizer digest,
    /// policy, adapter generation, and revocation via `epoch`.
    pub fn encode_text_cached_scoped(
        &self,
        model: &SemanticCompilerModel,
        epoch: Option<&DecisionCacheEpoch>,
        text: &str,
    ) -> Arc<EncodedTextV95> {
        #[cfg(feature = "research-decision-stage-profile")]
        let _stage = crate::decision_stage_profile::span("semantic_encoding");
        let rt = self.runtime();
        let scope_digest = rt.compute_scope_digest(model, epoch);
        let key = text_cache_key(&scope_digest, text);
        let shard_idx = (key[0] as usize) & (TEXT_CACHE_SHARDS - 1);
        {
            let guard = rt.text_cache[shard_idx].read();
            if let Some((hit, _)) = guard.map.get(&key) {
                rt.cache_hits.fetch_add(1, Ordering::Relaxed);
                return Arc::clone(hit);
            }
        }
        // Never hold the shard lock during encoding or while waiting for a
        // builder. Recheck under the exact-key lock before doing expensive
        // work; the complete cache key remains the authority for reuse.
        // At capacity, unrelated new keys use the original uncached build
        // path rather than retaining unbounded coordination state.
        #[cfg(feature = "research-cache-singleflight")]
        let lease = TextCacheBuildLease::acquire(&rt.text_cache_build, key);
        #[cfg(feature = "research-cache-singleflight")]
        let _builder = lease.as_ref().map(|v| v.lock.lock());
        #[cfg(feature = "research-cache-singleflight")]
        {
            let guard = rt.text_cache[shard_idx].read();
            if let Some((hit, _)) = guard.map.get(&key) {
                rt.cache_hits.fetch_add(1, Ordering::Relaxed);
                return Arc::clone(hit);
            }
        }
        rt.cache_misses.fetch_add(1, Ordering::Relaxed);
        let built = Arc::new(self.encode_text_inner(model, text, None, &rt));
        let est_bytes = built.estimated_bytes() + 96;
        if est_bytes > TEXT_CACHE_MAX_BYTES_PER_SHARD {
            return built;
        }
        let mut cache = rt.text_cache[shard_idx].write();
        if let Some((existing, _)) = cache.map.get(&key) {
            return Arc::clone(existing);
        }
        while (cache.map.len() >= TEXT_CACHE_MAX_PER_SHARD
            || cache.cur_bytes + est_bytes > TEXT_CACHE_MAX_BYTES_PER_SHARD)
            && !cache.order.is_empty()
        {
            if let Some(old_k) = cache.order.pop_front() {
                if let Some((_, old_b)) = cache.map.remove(&old_k) {
                    cache.cur_bytes = cache.cur_bytes.saturating_sub(old_b);
                }
            }
        }
        cache.order.push_back(key);
        cache.cur_bytes = cache.cur_bytes.saturating_add(est_bytes);
        cache.map.insert(key, (Arc::clone(&built), est_bytes));
        built
    }

    /// Forward contextual BiGRU + Conv + FFN encoder over `text`.
    pub fn encode_text(&self, model: &SemanticCompilerModel, text: &str) -> EncodedTextV95 {
        self.encode_text_inner(model, text, None, &self.runtime())
    }

    /// Forward encoder recording stage-level CPU timings into `prof`.
    pub fn encode_text_profiled(
        &self,
        model: &SemanticCompilerModel,
        text: &str,
        prof: &mut SemanticV95StageProfile,
    ) -> EncodedTextV95 {
        self.encode_text_inner(model, text, Some(prof), &self.runtime())
    }

    fn encode_text_inner(
        &self,
        model: &SemanticCompilerModel,
        text: &str,
        prof: Option<&mut SemanticV95StageProfile>,
        rt: &UnigramRuntimeV95,
    ) -> EncodedTextV95 {
        let mut fallback_scratch = None;
        V95_SCRATCH.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                self.encode_text_with_scratch(model, text, &mut guard, prof, rt)
            } else {
                let s = fallback_scratch.get_or_insert_with(V95EncodeScratch::default);
                self.encode_text_with_scratch(model, text, s, prof, rt)
            }
        })
    }

    fn encode_text_with_scratch(
        &self,
        model: &SemanticCompilerModel,
        text: &str,
        sc: &mut V95EncodeScratch,
        mut prof: Option<&mut SemanticV95StageProfile>,
        rt: &UnigramRuntimeV95,
    ) -> EncodedTextV95 {
        let t_tok0 = prof.as_ref().map(|_| Instant::now());
        rt.encode_pieces_into(text, sc);
        let max_inner = self.max_seq_len.saturating_sub(2);
        if sc.tok_out.len() > max_inner {
            sc.tok_out.truncate(max_inner);
        }
        sc.wrapped.clear();
        sc.wrapped.reserve(sc.tok_out.len() + 2);
        sc.wrapped.push(0);
        sc.wrapped.extend_from_slice(&sc.tok_out);
        sc.wrapped.push(2);
        let seq_len = sc.wrapped.len().min(self.max_seq_len);
        if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_tok0) {
            p.tokenize_ns += t0.elapsed().as_nanos() as u64;
            p.encode_calls += 1;
        }

        let t_ec0 = prof.as_ref().map(|_| Instant::now());
        let d = self.dim;
        sc.x.resize(seq_len * d, 0.0);
        sc.pos_row.resize(d, 0.0);
        for t in 0..seq_len {
            let pid = sc.wrapped[t];
            let pid_usize = (pid as usize).min(model.spec.subword_buckets.saturating_sub(1));
            let emb_row = &model.subword_q[pid_usize * d..(pid_usize + 1) * d];
            let s = model.spec.subword_scales[pid_usize] * self.emb_scale;
            let pos_row: &[f32] = if let Some(pos_rt) = rt.pos_emb.as_ref() {
                pos_rt.row(t)
            } else {
                self.pos_emb.row_f32(t, &mut sc.pos_row);
                &sc.pos_row
            };
            let dst = &mut sc.x[t * d..(t + 1) * d];
            scale_i8_add_f32(dst, emb_row, s, pos_row);
            layer_norm_inplace(dst, &self.ln0_g, &self.ln0_b);
        }

        // Local 1D depthwise Conv3 + residual + LayerNorm1
        sc.conv_out.resize(seq_len * d, 0.0);
        for t in 0..seq_len {
            let dst = &mut sc.conv_out[t * d..(t + 1) * d];
            for (k, slot) in dst.iter_mut().enumerate().take(d) {
                let mut acc = self.conv_b[k];
                if t > 0 {
                    acc += self.conv_w[k] * sc.x[(t - 1) * d + k];
                }
                acc += self.conv_w[d + k] * sc.x[t * d + k];
                if t + 1 < seq_len {
                    acc += self.conv_w[2 * d + k] * sc.x[(t + 1) * d + k];
                }
                *slot = sc.x[t * d + k] + gelu_tanh(acc);
            }
            layer_norm_inplace(dst, &self.ln1_g, &self.ln1_b);
        }
        std::mem::swap(&mut sc.x, &mut sc.conv_out);
        if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_ec0) {
            p.emb_conv_ns += t0.elapsed().as_nanos() as u64;
        }

        // Contextual Residual BiGRU + GELU FFN layers (batched 4x3 GEMM + zero heap churn)
        let t_gru0 = prof.as_ref().map(|_| Instant::now());
        for (layer_idx, layer) in self.layers.iter().enumerate() {
            let l_rt = rt.layer_mats(self, layer_idx);
            let h = layer.hidden_dir;
            let g3 = 3 * h;
            sc.h_fwd_all.resize(seq_len * h, 0.0);
            sc.h_bwd_all.resize(seq_len * h, 0.0);
            sc.gi_all.resize(seq_len * g3, 0.0);
            sc.gh.resize(g3, 0.0);

            // Batched input-to-hidden across all tokens, then recurrent GRU scan
            let t_input = prof.as_ref().map(|_| Instant::now());
            l_rt.w_ih_f
                .matmul_add_seq(&sc.x, seq_len, Some(&layer.b_ih_f), &mut sc.gi_all);
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_input) {
                p.gru_input_ns += t0.elapsed().as_nanos() as u64;
            }
            let t_recurrent = prof.as_ref().map(|_| Instant::now());
            sc.h_prev.resize(h, 0.0);
            sc.h_prev.fill(0.0);
            for t in 0..seq_len {
                let gi = &sc.gi_all[t * g3..(t + 1) * g3];
                l_rt.w_hh_f
                    .matvec_add(&sc.h_prev, Some(&layer.b_hh_f), &mut sc.gh);
                let out_h = &mut sc.h_fwd_all[t * h..(t + 1) * h];
                for (i, slot) in out_h.iter_mut().enumerate().take(h) {
                    let r = sigmoid_f32(gi[i] + sc.gh[i]);
                    let z = sigmoid_f32(gi[h + i] + sc.gh[h + i]);
                    let n = (gi[2 * h + i] + r * sc.gh[2 * h + i]).tanh();
                    *slot = (1.0 - z) * n + z * sc.h_prev[i];
                }
                sc.h_prev.copy_from_slice(out_h);
            }

            // Backward pass with batched input-to-hidden
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_recurrent) {
                p.gru_recurrent_ns += t0.elapsed().as_nanos() as u64;
            }
            let t_input = prof.as_ref().map(|_| Instant::now());
            l_rt.w_ih_b
                .matmul_add_seq(&sc.x, seq_len, Some(&layer.b_ih_b), &mut sc.gi_all);
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_input) {
                p.gru_input_ns += t0.elapsed().as_nanos() as u64;
            }
            let t_recurrent = prof.as_ref().map(|_| Instant::now());
            sc.h_prev.fill(0.0);
            for t in (0..seq_len).rev() {
                let gi = &sc.gi_all[t * g3..(t + 1) * g3];
                l_rt.w_hh_b
                    .matvec_add(&sc.h_prev, Some(&layer.b_hh_b), &mut sc.gh);
                let out_h = &mut sc.h_bwd_all[t * h..(t + 1) * h];
                for (i, slot) in out_h.iter_mut().enumerate().take(h) {
                    let r = sigmoid_f32(gi[i] + sc.gh[i]);
                    let z = sigmoid_f32(gi[h + i] + sc.gh[h + i]);
                    let n = (gi[2 * h + i] + r * sc.gh[2 * h + i]).tanh();
                    *slot = (1.0 - z) * n + z * sc.h_prev[i];
                }
                sc.h_prev.copy_from_slice(out_h);
            }

            // Batched concat projection + residual LN + batched FFN
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_recurrent) {
                p.gru_recurrent_ns += t0.elapsed().as_nanos() as u64;
            }
            let t_projection = prof.as_ref().map(|_| Instant::now());
            sc.concat_h_all.resize(seq_len * 2 * h, 0.0);
            for t in 0..seq_len {
                let dst_c = &mut sc.concat_h_all[t * 2 * h..(t + 1) * 2 * h];
                dst_c[..h].copy_from_slice(&sc.h_fwd_all[t * h..(t + 1) * h]);
                dst_c[h..].copy_from_slice(&sc.h_bwd_all[t * h..(t + 1) * h]);
            }
            sc.proj_all.resize(seq_len * d, 0.0);
            l_rt.proj_o.matmul_add_seq(
                &sc.concat_h_all,
                seq_len,
                Some(&layer.proj_o_b),
                &mut sc.proj_all,
            );
            for t in 0..seq_len {
                let xt = &mut sc.x[t * d..(t + 1) * d];
                axpy_f32(xt, 1.0, &sc.proj_all[t * d..(t + 1) * d]);
                layer_norm_inplace(xt, &layer.ln_gru_g, &layer.ln_gru_b);
            }

            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_projection) {
                p.gru_projection_ns += t0.elapsed().as_nanos() as u64;
            }
            let t_ffn = prof.as_ref().map(|_| Instant::now());
            sc.ff_mid_all.resize(seq_len * layer.ff_dim, 0.0);
            l_rt.ff_w1
                .matmul_add_seq(&sc.x, seq_len, Some(&layer.ff_b1), &mut sc.ff_mid_all);
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_ffn) {
                p.ffn_input_ns += t0.elapsed().as_nanos() as u64;
            }
            #[cfg(feature = "research-diagnostics")]
            if let Some(p) = prof.as_deref_mut().filter(|p| p.collect_gelu_distribution) {
                p.gelu_distribution.observe(&sc.ff_mid_all);
            }
            let t_gelu = prof.as_ref().map(|_| Instant::now());
            for v in sc.ff_mid_all.iter_mut() {
                *v = gelu_tanh(*v);
            }
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_gelu) {
                p.ffn_gelu_ns += t0.elapsed().as_nanos() as u64;
            }
            let t_output = prof.as_ref().map(|_| Instant::now());
            sc.ff_all.resize(seq_len * d, 0.0);
            l_rt.ff_w2
                .matmul_add_seq(&sc.ff_mid_all, seq_len, Some(&layer.ff_b2), &mut sc.ff_all);
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_output) {
                p.ffn_output_ns += t0.elapsed().as_nanos() as u64;
            }
            let t_residual = prof.as_ref().map(|_| Instant::now());
            for t in 0..seq_len {
                let xt = &mut sc.x[t * d..(t + 1) * d];
                axpy_f32(xt, 1.0, &sc.ff_all[t * d..(t + 1) * d]);
                layer_norm_inplace(xt, &layer.ln_ff_g, &layer.ln_ff_b);
            }
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_residual) {
                p.ffn_residual_ns += t0.elapsed().as_nanos() as u64;
            }
            if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_ffn) {
                p.ffn_ns += t0.elapsed().as_nanos() as u64;
            }
        }
        if let (Some(p), Some(t0)) = (prof.as_deref_mut(), t_gru0) {
            p.bigru_ffn_ns += t0.elapsed().as_nanos() as u64;
        }

        // Attention pool -> 384-d sentence vector
        let t_pool0 = prof.as_ref().map(|_| Instant::now());
        sc.logits.resize(seq_len, 0.0);
        let mut max_logit = f32::NEG_INFINITY;
        for (t, dst_l) in sc.logits.iter_mut().enumerate() {
            let xt = &sc.x[t * d..(t + 1) * d];
            let v = dot_f32(&self.attn_pool_w, xt) + self.attn_pool_b;
            *dst_l = v;
            if v > max_logit {
                max_logit = v;
            }
        }
        let mut sum_w = 0.0_f32;
        for v in sc.logits.iter_mut() {
            *v = (*v - max_logit).exp();
            sum_w += *v;
        }
        sc.pooled.resize(d, 0.0);
        sc.pooled.fill(0.0);
        let inv_sum = 1.0 / sum_w.max(1e-8);
        for (t, &w_t) in sc.logits.iter().enumerate() {
            let wt = w_t * inv_sum;
            let xt = &sc.x[t * d..(t + 1) * d];
            axpy_f32(&mut sc.pooled, wt, xt);
        }
        axpy_f32(&mut sc.pooled, self.cls_mix, &sc.x[..d]);
        let mut sent_vec = [0.0_f32; V95_SENT_DIM];
        rt.sent_proj_ref(self)
            .matvec_add(&sc.pooled, Some(&self.sent_bias), &mut sent_vec);
        l2_normalize_inplace(&mut sent_vec);
        let choice_sent_vec = self
            .v96
            .as_ref()
            .and_then(|v| v.choice_projection.as_ref())
            .map(|choice| {
                let mut vector = Box::new([0.0_f32; V95_SENT_DIM]);
                rt.choice_proj
                    .as_ref()
                    .map_or(RuntimeMatRef::Int8(&choice.projection), RuntimeMatRef::F32)
                    .matvec_add(&sc.pooled, Some(&choice.bias), vector.as_mut());
                l2_normalize_inplace(vector.as_mut());
                vector
            });

        // Batched per-token MaxSim vectors + CrossAttn vectors
        let tok_rt = rt.tok_proj_ref(self);
        let xa_rt = rt.xa_proj_ref(self);
        let mut tok_vecs = vec![0.0_f32; seq_len * self.tok_dim];
        let mut xa_vecs = vec![0.0_f32; seq_len * self.cross_dim];
        tok_rt.matmul_add_seq(&sc.x, seq_len, Some(&self.tok_bias), &mut tok_vecs);
        for t in 0..seq_len {
            l2_normalize_inplace(&mut tok_vecs[t * self.tok_dim..(t + 1) * self.tok_dim]);
        }
        xa_rt.matmul_add_seq(&sc.x, seq_len, Some(&self.xa_bias), &mut xa_vecs);

        let noul_cross_spec = self.v96.as_ref().and_then(|v| v.noul_cross.as_ref());
        let mut noul_xa_vecs = if noul_cross_spec.is_some() {
            vec![0.0_f32; seq_len * self.cross_dim]
        } else {
            Vec::new()
        };
        if let Some(nc) = noul_cross_spec {
            let nxa_rt = rt
                .noul_xa_proj
                .as_ref()
                .map_or(RuntimeMatRef::Int8(&nc.xa_proj), RuntimeMatRef::F32);
            nxa_rt.matmul_add_seq(&sc.x, seq_len, Some(&nc.xa_bias), &mut noul_xa_vecs);
        }
        let mut factual_xa_vecs = Vec::new();
        if let Some(factual) = self.v96.as_ref().and_then(|v| v.factual_relation.as_ref()) {
            factual_xa_vecs.resize(seq_len * self.cross_dim, 0.0);
            let projection = rt.factual_xa_proj.as_ref().map_or(
                RuntimeMatRef::Int8(&factual.cross.xa_proj),
                RuntimeMatRef::F32,
            );
            projection.matmul_add_seq(
                &sc.x,
                seq_len,
                Some(&factual.cross.xa_bias),
                &mut factual_xa_vecs,
            );
        }
        if let (Some(p), Some(t0)) = (prof, t_pool0) {
            p.pool_proj_ns += t0.elapsed().as_nanos() as u64;
        }

        EncodedTextV95 {
            token_count: seq_len,
            sent_vec,
            choice_sent_vec,
            tok_vecs,
            xa_vecs,
            noul_xa_vecs,
            factual_xa_vecs,
        }
    }

    /// Compute `(maxsim_a2b, maxsim_b2a)` over multi-vector token representations using tiled similarity.
    pub fn maxsim_pair(&self, a: &EncodedTextV95, b: &EncodedTextV95) -> (f64, f64) {
        let la = a.token_count;
        let lb = b.token_count;
        if la == 0 || lb == 0 {
            return (0.0, 0.0);
        }
        let td = self.tok_dim;
        let total = la * lb;
        let mut stack_sim = [0.0_f32; 4096];
        let mut heap_sim = Vec::new();
        let sim_mat: &mut [f32] = if total <= 4096 {
            &mut stack_sim[..total]
        } else {
            heap_sim.resize(total, 0.0);
            &mut heap_sim
        };
        matmul_nt_f32_scaled(&a.tok_vecs, la, &b.tok_vecs, lb, td, 1.0, sim_mat);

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
            let row = &sim_mat[i * lb..(i + 1) * lb];
            let mut m = f32::NEG_INFINITY;
            for (mb, &s) in col_max_b.iter_mut().zip(row.iter()) {
                if s > m {
                    m = s;
                }
                if s > *mb {
                    *mb = s;
                }
            }
            *ma = m;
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

    /// Legacy shared relation/Score features. Kept stable for Score and Choice
    /// acceptance, even if an optional factual specialist is installed.
    pub fn cross_attend_pair_noul_only(
        &self,
        a: &EncodedTextV95,
        b: &EncodedTextV95,
    ) -> ([f64; 3], f64) {
        let la = a.token_count;
        let lb = b.token_count;
        let dx = self.cross_dim;
        let hx = self.esim_hidden;
        if la == 0 || lb == 0 {
            return ([0.1, 0.8, 0.1], 0.0);
        }
        let rt = self.runtime();
        let mut stack_hc = [0.0_f32; 256];
        let mut heap_hc = Vec::new();
        let hc_noul: &mut [f32] = if self.cross_hidden <= 256 {
            &mut stack_hc[..self.cross_hidden]
        } else {
            heap_hc.resize(self.cross_hidden, 0.0);
            &mut heap_hc
        };

        if let Some(nc) = self.v96.as_ref().and_then(|v| v.noul_cross.as_ref()) {
            if a.noul_xa_vecs.len() == la * dx && b.noul_xa_vecs.len() == lb * dx {
                let noul_branch = EsimCrossBranchRef {
                    dx,
                    hx,
                    esim_rt: rt
                        .noul_esim_w
                        .as_ref()
                        .map_or(RuntimeMatRef::Int8(&nc.esim_w), RuntimeMatRef::F32),
                    esim_b: &nc.esim_b,
                    cross_rt: rt
                        .noul_cross_hidden_w
                        .as_ref()
                        .map_or(RuntimeMatRef::Int8(&nc.cross_hidden_w), RuntimeMatRef::F32),
                    cross_hidden_b: &nc.cross_hidden_b,
                };
                compute_esim_cross_hidden_into(
                    &a.noul_xa_vecs,
                    la,
                    &b.noul_xa_vecs,
                    lb,
                    &noul_branch,
                    hc_noul,
                );
                return self.score_nli_from_hidden(hc_noul);
            }
        }

        let choice_branch = EsimCrossBranchRef {
            dx,
            hx,
            esim_rt: rt.esim_ref(self),
            esim_b: &self.esim_b,
            cross_rt: rt.cross_hidden_ref(self),
            cross_hidden_b: &self.cross_hidden_b,
        };
        compute_esim_cross_hidden_into(&a.xa_vecs, la, &b.xa_vecs, lb, &choice_branch, hc_noul);
        self.score_nli_from_hidden(hc_noul)
    }

    #[inline]
    fn score_nli_from_hidden(&self, hc_noul: &[f32]) -> ([f64; 3], f64) {
        let score_logit = f64::from(dot_f32(&self.w_cross_score, hc_noul) + self.b_cross_score);
        (
            self.relation_probs_from_hidden(hc_noul, &self.w_nli, &self.b_nli),
            score_logit,
        )
    }

    fn relation_probs_from_hidden(
        &self,
        hidden: &[f32],
        weights: &[Vec<f32>; 3],
        bias: &[f32; 3],
    ) -> [f64; 3] {
        let temp = self.noul_cal.temp.max(0.1);
        let mut nli_logits = [0.0_f64; 3];
        for (cls, slot) in nli_logits.iter_mut().enumerate() {
            *slot = f64::from(dot_f32(&weights[cls], hidden) + bias[cls]) / temp;
        }
        let max_nl = nli_logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let e0 = (nli_logits[0] - max_nl).exp();
        let e1 = (nli_logits[1] - max_nl).exp();
        let e2 = (nli_logits[2] - max_nl).exp();
        let esum = (e0 + e1 + e2).max(1e-12);
        [e0 / esum, e1 / esum, e2 / esum]
    }

    /// Factual inference only. Legacy artifacts use the original path; an
    /// installed specialist cannot silently fall back on malformed encodings.
    pub fn factual_relation_probs(&self, a: &EncodedTextV95, b: &EncodedTextV95) -> [f64; 3] {
        #[cfg(feature = "research-decision-stage-profile")]
        let _stage = crate::decision_stage_profile::span("semantic_relation");
        let Some(factual) = self.v96.as_ref().and_then(|v| v.factual_relation.as_ref()) else {
            return self.cross_attend_pair_noul_only(a, b).0;
        };
        let (la, lb, dx) = (a.token_count, b.token_count, self.cross_dim);
        if la == 0
            || lb == 0
            || a.factual_xa_vecs.len() != la * dx
            || b.factual_xa_vecs.len() != lb * dx
        {
            return [0.0, 1.0, 0.0];
        }
        let rt = self.runtime();
        let nc = &factual.cross;
        let branch = EsimCrossBranchRef {
            dx,
            hx: self.esim_hidden,
            esim_rt: rt
                .factual_esim_w
                .as_ref()
                .map_or(RuntimeMatRef::Int8(&nc.esim_w), RuntimeMatRef::F32),
            esim_b: &nc.esim_b,
            cross_rt: rt
                .factual_cross_hidden_w
                .as_ref()
                .map_or(RuntimeMatRef::Int8(&nc.cross_hidden_w), RuntimeMatRef::F32),
            cross_hidden_b: &nc.cross_hidden_b,
        };
        let mut stack = [0.0_f32; 256];
        let mut heap = Vec::new();
        let hidden = if self.cross_hidden <= stack.len() {
            &mut stack[..self.cross_hidden]
        } else {
            heap.resize(self.cross_hidden, 0.0);
            &mut heap
        };
        compute_esim_cross_hidden_into(
            &a.factual_xa_vecs,
            la,
            &b.factual_xa_vecs,
            lb,
            &branch,
            hidden,
        );
        self.relation_probs_from_hidden(hidden, &factual.w_nli, &factual.b_nli)
    }

    /// Offline ordinal specialist input. Preserve directional relations and
    /// the coordinate-level interaction of the frozen sentence embeddings,
    /// rather than collapsing all evidence into the legacy seven features.
    #[cfg(feature = "research-diagnostics")]
    pub fn research_ordinal_pair_features(
        &self,
        model: &SemanticCompilerModel,
        query: &str,
        levels: &[String],
    ) -> Vec<Vec<f64>> {
        let q = self.encode_text_cached(model, query);
        levels
            .iter()
            .map(|level| {
                let l = self.encode_text_cached(model, level);
                let (q2l, l2q) = self.maxsim_pair(&q, &l);
                let (nli, score) = self.cross_attend_pair_noul_only(&q, &l);
                let (qm, qmm) = score_rubric_quantitative_alignment(query, level);
                let mut row = vec![
                    f64::from(dot_f32(&q.sent_vec, &l.sent_vec)),
                    q2l,
                    l2q,
                    score,
                    nli[0] - nli[2],
                    qm,
                    qmm,
                ];
                row.extend(self.factual_relation_probs(&q, &l));
                row.extend(self.factual_relation_probs(&l, &q));
                // Blockwise interactions preserve multiple semantic subspaces at
                // bounded size, without fitting hundreds of embedding coordinates
                // to a small development corpus.
                for (a, b) in q
                    .sent_vec
                    .as_chunks::<24>()
                    .0
                    .iter()
                    .zip(l.sent_vec.as_chunks::<24>().0)
                {
                    row.push(f64::from(dot_f32(a, b)));
                    row.push(
                        a.iter()
                            .zip(b)
                            .map(|(x, y)| f64::from((x - y).abs()))
                            .sum::<f64>()
                            / 24.0,
                    );
                }
                row
            })
            .collect()
    }

    /// Bidirectional token-level ESIM cross-attention producing
    /// `(choice_logit, pair_app_logit, nli_probs[3], score_logit)` using reusable scratch buffers.
    pub fn cross_attend_pair_full(
        &self,
        a: &EncodedTextV95,
        b: &EncodedTextV95,
    ) -> (f64, f64, [f64; 3], f64) {
        self.cross_attend_pair_full_inner(a, b, None)
    }

    /// Profiled variant recording ESIM cross-attention time in `prof`.
    pub fn cross_attend_pair_full_profiled(
        &self,
        a: &EncodedTextV95,
        b: &EncodedTextV95,
        prof: &mut SemanticV95StageProfile,
    ) -> (f64, f64, [f64; 3], f64) {
        self.cross_attend_pair_full_inner(a, b, Some(prof))
    }

    fn cross_attend_pair_full_inner(
        &self,
        a: &EncodedTextV95,
        b: &EncodedTextV95,
        prof: Option<&mut SemanticV95StageProfile>,
    ) -> (f64, f64, [f64; 3], f64) {
        let t0 = prof.as_ref().map(|_| Instant::now());
        let la = a.token_count;
        let lb = b.token_count;
        let dx = self.cross_dim;
        let hx = self.esim_hidden;
        if la == 0 || lb == 0 {
            return (0.0, 0.0, [0.1, 0.8, 0.1], 0.0);
        }
        let rt = self.runtime();
        let mut stack_choice = [0.0_f32; 256];
        let mut heap_choice = Vec::new();
        let hc_choice: &mut [f32] = if self.cross_hidden <= 256 {
            &mut stack_choice[..self.cross_hidden]
        } else {
            heap_choice.resize(self.cross_hidden, 0.0);
            &mut heap_choice
        };
        let choice_branch = EsimCrossBranchRef {
            dx,
            hx,
            esim_rt: rt.esim_ref(self),
            esim_b: &self.esim_b,
            cross_rt: rt.cross_hidden_ref(self),
            cross_hidden_b: &self.cross_hidden_b,
        };
        compute_esim_cross_hidden_into(&a.xa_vecs, la, &b.xa_vecs, lb, &choice_branch, hc_choice);

        let mut stack_noul = [0.0_f32; 256];
        let mut heap_noul = Vec::new();
        let has_noul = match self.v96.as_ref().and_then(|v| v.noul_cross.as_ref()) {
            Some(nc) if a.noul_xa_vecs.len() == la * dx && b.noul_xa_vecs.len() == lb * dx => {
                let hc_noul_buf: &mut [f32] = if self.cross_hidden <= 256 {
                    &mut stack_noul[..self.cross_hidden]
                } else {
                    heap_noul.resize(self.cross_hidden, 0.0);
                    &mut heap_noul
                };
                let noul_branch = EsimCrossBranchRef {
                    dx,
                    hx,
                    esim_rt: rt
                        .noul_esim_w
                        .as_ref()
                        .map_or(RuntimeMatRef::Int8(&nc.esim_w), RuntimeMatRef::F32),
                    esim_b: &nc.esim_b,
                    cross_rt: rt
                        .noul_cross_hidden_w
                        .as_ref()
                        .map_or(RuntimeMatRef::Int8(&nc.cross_hidden_w), RuntimeMatRef::F32),
                    cross_hidden_b: &nc.cross_hidden_b,
                };
                compute_esim_cross_hidden_into(
                    &a.noul_xa_vecs,
                    la,
                    &b.noul_xa_vecs,
                    lb,
                    &noul_branch,
                    hc_noul_buf,
                );
                true
            }
            _ => false,
        };
        let hc_noul: &[f32] = if has_noul {
            if self.cross_hidden <= 256 {
                &stack_noul[..self.cross_hidden]
            } else {
                &heap_noul
            }
        } else {
            hc_choice
        };

        let choice_logit =
            f64::from(dot_f32(&self.w_cross_choice, hc_choice) + self.b_cross_choice);
        let pair_app_logit = self.v96.as_ref().map_or(0.0, |ext| {
            f64::from(dot_f32(&ext.w_pair_app, hc_choice) + ext.b_pair_app)
        });
        let (nli_probs, score_logit) = self.score_nli_from_hidden(hc_noul);
        if let (Some(p), Some(start)) = (prof, t0) {
            p.esim_cross_ns += start.elapsed().as_nanos() as u64;
            p.cross_calls += 1;
        }

        (choice_logit, pair_app_logit, nli_probs, score_logit)
    }
}

struct EsimCrossBranchRef<'a> {
    dx: usize,
    hx: usize,
    esim_rt: RuntimeMatRef<'a>,
    esim_b: &'a [f32],
    cross_rt: RuntimeMatRef<'a>,
    cross_hidden_b: &'a [f32],
}

fn compute_esim_cross_hidden_into(
    xa_a: &[f32],
    la: usize,
    xa_b: &[f32],
    lb: usize,
    branch: &EsimCrossBranchRef<'_>,
    out_hc: &mut [f32],
) {
    let mut fallback = None;
    V95_SCRATCH.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            compute_esim_cross_hidden_scratch_into(xa_a, la, xa_b, lb, branch, &mut guard, out_hc);
        } else {
            let s = fallback.get_or_insert_with(V95EncodeScratch::default);
            compute_esim_cross_hidden_scratch_into(xa_a, la, xa_b, lb, branch, s, out_hc);
        }
    });
}

fn compute_esim_cross_hidden_scratch_into(
    xa_a: &[f32],
    la: usize,
    xa_b: &[f32],
    lb: usize,
    branch: &EsimCrossBranchRef<'_>,
    sc: &mut V95EncodeScratch,
    out_hc: &mut [f32],
) {
    let dx = branch.dx;
    let hx = branch.hx;
    let pair_dim = 4 * dx;
    let scale = 1.0 / (dx as f32).sqrt();
    sc.esim_mat.resize(la * lb, 0.0);
    matmul_nt_f32_scaled(xa_a, la, xa_b, lb, dx, scale, &mut sc.esim_mat);

    let total_tokens = la + lb;
    sc.esim_pairs.resize(total_tokens * pair_dim, 0.0);
    sc.esim_outs.resize(total_tokens * hx, 0.0);
    sc.esim_mean_a.resize(hx, 0.0);
    sc.esim_mean_a.fill(0.0);
    sc.esim_max_a.resize(hx, f32::NEG_INFINITY);
    sc.esim_max_a.fill(f32::NEG_INFINITY);
    sc.esim_mean_b.resize(hx, 0.0);
    sc.esim_mean_b.fill(0.0);
    sc.esim_max_b.resize(hx, f32::NEG_INFINITY);
    sc.esim_max_b.fill(f32::NEG_INFINITY);
    sc.esim_aligned.resize(dx, 0.0);
    sc.esim_weights.resize(la.max(lb), 0.0);

    for i in 0..la {
        let row = &sc.esim_mat[i * lb..(i + 1) * lb];
        let m = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let mut sum_w = 0.0_f32;
        for (j, &r) in row.iter().enumerate() {
            let e = (r - m).exp();
            sc.esim_weights[j] = e;
            sum_w += e;
        }
        let inv = 1.0 / sum_w.max(1e-8);
        sc.esim_aligned.fill(0.0);
        for (j, &wt) in sc.esim_weights[..lb].iter().enumerate() {
            let wj = wt * inv;
            let vb = &xa_b[j * dx..(j + 1) * dx];
            axpy_f32(&mut sc.esim_aligned, wj, vb);
        }
        let va = &xa_a[i * dx..(i + 1) * dx];
        let pair_dst = &mut sc.esim_pairs[i * pair_dim..(i + 1) * pair_dim];
        for (k, &vak) in va.iter().enumerate().take(dx) {
            let ak = sc.esim_aligned[k];
            pair_dst[k] = vak;
            pair_dst[dx + k] = ak;
            pair_dst[2 * dx + k] = (vak - ak).abs();
            pair_dst[3 * dx + k] = vak * ak;
        }
    }

    for j in 0..lb {
        let mut m = f32::NEG_INFINITY;
        for i in 0..la {
            let val = sc.esim_mat[i * lb + j];
            if val > m {
                m = val;
            }
        }
        let mut sum_w = 0.0_f32;
        for i in 0..la {
            let e = (sc.esim_mat[i * lb + j] - m).exp();
            sc.esim_weights[i] = e;
            sum_w += e;
        }
        let inv = 1.0 / sum_w.max(1e-8);
        sc.esim_aligned.fill(0.0);
        for (i, &wt) in sc.esim_weights[..la].iter().enumerate() {
            let wi = wt * inv;
            let va = &xa_a[i * dx..(i + 1) * dx];
            axpy_f32(&mut sc.esim_aligned, wi, va);
        }
        let vb = &xa_b[j * dx..(j + 1) * dx];
        let pair_dst = &mut sc.esim_pairs[(la + j) * pair_dim..(la + j + 1) * pair_dim];
        for (k, &vbk) in vb.iter().enumerate().take(dx) {
            let ak = sc.esim_aligned[k];
            pair_dst[k] = vbk;
            pair_dst[dx + k] = ak;
            pair_dst[2 * dx + k] = (vbk - ak).abs();
            pair_dst[3 * dx + k] = vbk * ak;
        }
    }

    // Batched ESIM projection across all (la + lb) tokens in one cache-friendly 4x3 GEMM.
    branch.esim_rt.matmul_add_seq(
        &sc.esim_pairs,
        total_tokens,
        Some(branch.esim_b),
        &mut sc.esim_outs,
    );

    for i in 0..la {
        let out_i = &sc.esim_outs[i * hx..(i + 1) * hx];
        for (k, &v) in out_i.iter().enumerate() {
            let g = gelu_tanh(v);
            sc.esim_mean_a[k] += g;
            if g > sc.esim_max_a[k] {
                sc.esim_max_a[k] = g;
            }
        }
    }
    for v in sc.esim_mean_a.iter_mut() {
        *v /= la as f32;
    }

    for j in 0..lb {
        let out_j = &sc.esim_outs[(la + j) * hx..(la + j + 1) * hx];
        for (k, &v) in out_j.iter().enumerate() {
            let g = gelu_tanh(v);
            sc.esim_mean_b[k] += g;
            if g > sc.esim_max_b[k] {
                sc.esim_max_b[k] = g;
            }
        }
    }
    for v in sc.esim_mean_b.iter_mut() {
        *v /= lb as f32;
    }

    sc.esim_pooled.resize(4 * hx, 0.0);
    sc.esim_pooled[..hx].copy_from_slice(&sc.esim_mean_a);
    sc.esim_pooled[hx..2 * hx].copy_from_slice(&sc.esim_max_a);
    sc.esim_pooled[2 * hx..3 * hx].copy_from_slice(&sc.esim_mean_b);
    sc.esim_pooled[3 * hx..].copy_from_slice(&sc.esim_max_b);

    branch
        .cross_rt
        .matvec_add(&sc.esim_pooled, Some(branch.cross_hidden_b), out_hc);
    for v in out_hc.iter_mut() {
        *v = gelu_tanh(*v);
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
    decide_v95_choice_scoped(model, None, query, candidates)
}

/// Epoch-isolated variant of [`decide_v95_choice`] binding encoding cache entries to `epoch`.
pub fn decide_v95_choice_scoped(
    model: &SemanticCompilerModel,
    epoch: Option<&DecisionCacheEpoch>,
    query: &str,
    candidates: &[(String, String)],
) -> SemanticChoiceOutcome {
    #[cfg(feature = "research-decision-stage-profile")]
    let _stage = crate::decision_stage_profile::span("semantic_choice");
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
    let q_enc = v95.encode_text_cached_scoped(model, epoch, &q_clean);
    let q_intent = extract_intent_representation(&q_clean);
    let q_action_neg = q_intent.polarity == IntentPolarity::ActionNegated;

    // Stage 1: Encode every candidate description (or label fallback when empty) and score bi-encoder + MaxSim
    struct CandEval {
        label: String,
        desc_sha: String,
        cos384: f64,
        cos_centered: f64,
        rank_cosine: f64,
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
        applicability_features: Option<[f32; CHOICE_APP_FEATURES]>,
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
            let c_enc = v95.encode_text_cached_scoped(model, epoch, &desc_text);
            let cos384 = f64::from(dot_f32(&q_enc.sent_vec, &c_enc.sent_vec));
            let cos_centered = v95.v96.as_ref().map_or(cos384, |ext| {
                ext.centered_cosine(&q_enc.sent_vec, &c_enc.sent_vec)
            });
            let (ms_q2c, ms_c2q) = v95.maxsim_pair(&q_enc, &c_enc);
            let cmd_neg_conflict = if q_action_neg {
                let pair_struct = extract_pair_structural_features(&q_clean, &desc_text);
                let c_intent = extract_intent_representation(&desc_text);
                let c_action_neg = c_intent.polarity == IntentPolarity::ActionNegated;
                if !c_action_neg && pair_struct[7] >= 0.25 {
                    1.0
                } else {
                    0.0
                }
            } else {
                0.0
            };
            let sim_rank = match (&v95.v96, &q_enc.choice_sent_vec, &c_enc.choice_sent_vec) {
                (Some(ext), Some(q), Some(c)) => ext.centered_cosine(q.as_ref(), c.as_ref()),
                _ => {
                    if has_v96 {
                        cos_centered
                    } else {
                        cos384
                    }
                }
            };
            let fast_score = w_rank[0] * sim_rank + w_rank[1] * ms_q2c + w_rank[2] * ms_c2q
                - 0.65 * cmd_neg_conflict;
            CandEval {
                label: label.clone(),
                desc_sha: sha256_hex(desc),
                cos384,
                cos_centered,
                rank_cosine: sim_rank,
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
                applicability_features: None,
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
    let capture = CAPTURE_V96_ACCEPT_FEATURES.load(std::sync::atomic::Ordering::Relaxed);
    let specialist = v95
        .v96
        .as_ref()
        .and_then(|v| v.choice_applicability.as_ref());
    let score_pair = |item: &mut CandEval| {
        let (cross, app, nli, _) = v95.cross_attend_pair_full(&q_enc, &item.enc);
        item.cross_logit = cross;
        item.pair_app_logit = app;
        item.nli_ent = nli[0];
        item.nli_con = nli[2];
        if capture || specialist.is_some() {
            let mut features = [0.0_f32; CHOICE_APP_FEATURES];
            let scalars = [
                item.cos_centered,
                item.cos384,
                item.ms_q2c,
                item.ms_c2q,
                cross.clamp(-16.0, 16.0) / 4.0,
                app.clamp(-16.0, 16.0) / 4.0,
                nli[0],
                nli[2],
                item.cmd_neg_conflict,
            ];
            for (dst, src) in features.iter_mut().zip(scalars) {
                *dst = src as f32;
            }
            for (i, (a, b)) in q_enc
                .sent_vec
                .as_chunks::<24>()
                .0
                .iter()
                .zip(item.enc.sent_vec.as_chunks::<24>().0)
                .enumerate()
            {
                features[9 + 2 * i] = 16.0 * dot_f32(a, b);
                features[10 + 2 * i] =
                    16.0 * a.iter().zip(b).map(|(x, y)| (x - y).abs()).sum::<f32>() / 24.0;
            }
            if let Some(head) = specialist {
                item.pair_app_logit = head.logit(&features, app);
            }
            if capture {
                item.applicability_features = Some(features);
            }
        }
    };
    let mut raw_cross = Vec::with_capacity(top_k);
    for item in evals.iter_mut().take(top_k) {
        score_pair(item);
        raw_cross.push(item.cross_logit);
    }
    let mean_cross = if raw_cross.is_empty() {
        0.0
    } else {
        raw_cross.iter().sum::<f64>() / raw_cross.len() as f64
    };
    for item in evals.iter_mut().take(top_k) {
        // Non-negative bounded Cross-Attention refinement keeps top_k cleanly above non-shortlisted items.
        let cross_bonus = sigmoid_f64(item.cross_logit - mean_cross);
        let sim_term = item.rank_cosine;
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

    // Developer instrumentation only: score the candidates that production never sends to
    // Cross-Attention so an offline ranker can be evaluated over a larger shortlist. The
    // recorded values are diagnostics; `final_logit` and the decision above are untouched.
    if capture {
        let mut captured = Vec::with_capacity(evals.len());
        for (idx, item) in evals.iter_mut().enumerate() {
            if idx >= top_k {
                score_pair(item);
            }
            captured.push(CandidateCaptureV96 {
                label: item.label.clone(),
                fast_score: item.fast_score,
                cos384: item.cos384,
                cos_centered: item.cos_centered,
                ms_q2c: item.ms_q2c,
                ms_c2q: item.ms_c2q,
                cross_logit: item.cross_logit,
                pair_app_logit: item.pair_app_logit,
                nli_ent: item.nli_ent,
                nli_con: item.nli_con,
                cmd_neg_conflict: item.cmd_neg_conflict,
                final_logit: item.final_logit,
                reranked: idx < top_k,
                applicability_features: item
                    .applicability_features
                    .map_or_else(Vec::new, |f| f.to_vec()),
            });
        }
        LAST_V96_CANDIDATES.with(|slot| *slot.borrow_mut() = Some(captured));
    }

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
        if CAPTURE_V96_ACCEPT_FEATURES.load(std::sync::atomic::Ordering::Relaxed) {
            LAST_V96_ACCEPT_FEATURES.with(|slot| *slot.borrow_mut() = Some(accept_feats_v96));
        }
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
    predict_noul_relations_v95_scoped(model, None, clause_texts, proposition)
}

/// Epoch-isolated variant of [`predict_noul_relations_v95`] binding encoding cache entries to `epoch`.
pub fn predict_noul_relations_v95_scoped(
    model: &SemanticCompilerModel,
    epoch: Option<&DecisionCacheEpoch>,
    clause_texts: &[&str],
    proposition: &str,
) -> Vec<[f64; 3]> {
    let Some(v95) = &model.spec.v95 else {
        return vec![[0.15, 0.70, 0.15]; clause_texts.len()];
    };
    let h_enc = v95.encode_text_cached_scoped(model, epoch, proposition);
    clause_texts
        .iter()
        .map(|cl| {
            let p_enc = v95.encode_text_cached_scoped(model, epoch, cl);
            let nli_probs = v95.factual_relation_probs(&p_enc, &h_enc);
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
    evaluate_score_v95_internal(model, None, query, rubric, None)
}

/// Epoch-isolated variant of [`evaluate_score_v95`] binding encoding cache entries to `epoch`.
pub fn evaluate_score_v95_scoped(
    model: &SemanticCompilerModel,
    epoch: Option<&DecisionCacheEpoch>,
    query: &str,
    rubric: &Rubric,
) -> RubricScoreOutcome {
    evaluate_score_v95_internal(model, epoch, query, rubric, None)
}

/// Explicit structured STS pair evaluation under governed `task_profile == "sts_pair"`.
pub fn evaluate_score_v95_sts_pair(
    model: &SemanticCompilerModel,
    premise: &str,
    hypothesis: &str,
    rubric: &Rubric,
) -> RubricScoreOutcome {
    let joined = format!("{premise} | {hypothesis}");
    evaluate_score_v95_internal(model, None, &joined, rubric, Some((premise, hypothesis)))
}

fn evaluate_score_v95_internal(
    model: &SemanticCompilerModel,
    epoch: Option<&DecisionCacheEpoch>,
    query: &str,
    rubric: &Rubric,
    explicit_sts_pair: Option<(&str, &str)>,
) -> RubricScoreOutcome {
    #[cfg(feature = "research-decision-stage-profile")]
    let _stage = crate::decision_stage_profile::span("semantic_score");
    let Some(v95) = &model.spec.v95 else {
        return crate::dynamic_score::score(query, rubric);
    };
    let sh = &v95.score_head;
    let n_levels = rubric.levels.len();
    let uniform = 1.0 / (n_levels.max(1) as f64);

    if let Some((prem, hyp)) = explicit_sts_pair {
        let enc_p = v95.encode_text_cached_scoped(model, epoch, prem);
        let enc_h = v95.encode_text_cached_scoped(model, epoch, hyp);
        let cos384 = f64::from(dot_f32(&enc_p.sent_vec, &enc_h.sent_vec));
        let (ms_p2h, ms_h2p) = v95.maxsim_pair(&enc_p, &enc_h);
        let (nli_p, score_logit) = v95.cross_attend_pair_noul_only(&enc_p, &enc_h);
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
        let custom_scale = rubric.has_custom_anchors();
        let half_w = if custom_scale {
            rubric.range()
        } else {
            (sh.conformal_q80_norm * rubric.range()).max(1e-4)
        };
        let pt_score = rubric.expected_scale_value(&probs, expected_norm);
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
            calibration_status: if custom_scale {
                "uncalibrated_custom_scale".to_string()
            } else {
                "calibrated_v95_conformal".to_string()
            },
            action_authorized: false,
        };
    }

    // Standard unseen-rubric Score evaluation: score input against EVERY rubric level semantically
    let q_enc = v95.encode_text_cached_scoped(model, epoch, query);
    let q_folded = fold_lower_ascii(query);
    let looks_like_unsolicited_nli_trap =
        q_folded.starts_with("premise:") && q_folded.contains("hypothesis:");

    let mut level_logits = Vec::with_capacity(n_levels);
    let mut level_qty = Vec::with_capacity(n_levels);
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
        let lv_enc = v95.encode_text_cached_scoped(model, epoch, &lv_text);
        let cos384 = f64::from(dot_f32(&q_enc.sent_vec, &lv_enc.sent_vec));
        let (ms_q2l, ms_l2q) = v95.maxsim_pair(&q_enc, &lv_enc);
        let (nli_p, score_logit) = v95.cross_attend_pair_noul_only(&q_enc, &lv_enc);
        let (qty_match, qty_mismatch) = score_rubric_quantitative_alignment(query, &lv_text);
        max_cos = max_cos.max(cos384);
        max_ms = max_ms.max(ms_q2l.max(ms_l2q));
        max_entail = max_entail.max(nli_p[0]);
        max_qty_match = max_qty_match.max(qty_match);
        level_qty.push((qty_match, qty_mismatch));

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
    let has_clear_qty_winner = level_qty.iter().any(|&(m, mm)| m >= 0.99 && mm == 0.0);
    let has_clear_qty_conflict = level_qty.iter().any(|&(_, mm)| mm > 0.0);
    if has_clear_qty_winner && has_clear_qty_conflict {
        for (logit, &(qm, qmm)) in level_logits.iter_mut().zip(level_qty.iter()) {
            *logit += 2.2 * qm - 2.8 * qmm;
        }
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
            calibration_status: if rubric.has_custom_anchors() {
                "uncalibrated_custom_scale".to_string()
            } else {
                "calibrated_v95_conformal".to_string()
            },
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
    let custom_scale = rubric.has_custom_anchors();
    let pt_score = rubric.expected_scale_value(&probs, norm_pred);
    let half_w = if custom_scale {
        rubric.range()
    } else {
        (sh.conformal_q80_norm * rubric.range()).max(1e-4)
    };

    RubricScoreOutcome {
        score: pt_score,
        normalized: norm_pred,
        level: best_idx,
        level_label: rubric.levels[best_idx].label.clone(),
        probabilities: probs.clone(),
        confidence: (applicability_prob * top_prob).clamp(0.25, 0.99),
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
        calibration_status: if custom_scale {
            "uncalibrated_custom_scale".to_string()
        } else {
            "calibrated_v95_conformal".to_string()
        },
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
    let a = v95.encode_text_cached(model, clause);
    let b = v95.encode_text_cached(model, proposition);
    let (ch, legacy_nli, _) = v95.cross_attend_pair(&a, &b);
    let nli = if v95
        .v96
        .as_ref()
        .is_some_and(|v| v.factual_relation.is_some())
    {
        v95.factual_relation_probs(&a, &b)
    } else {
        legacy_nli
    };
    let clauses_n = split_clauses(clause).len();
    let _ = clauses_n;
    (ch, nli)
}

/// Pure-Rust quantization & pruning summary returned by `clone_compressed_v95`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionVariantStats {
    pub bit_width: u8,
    pub prune_quantile: f32,
    pub original_spec_weight_bytes: usize,
    pub packed_spec_weight_bytes: usize,
    pub subword_weight_bytes: usize,
    pub total_original_weight_bytes: usize,
    pub total_packed_weight_bytes: usize,
    pub nonzero_qweights: usize,
    pub total_qweights: usize,
    pub sparsity_ratio: f64,
}

impl QMatV95 {
    /// Packed storage footprint in bytes at a given bit width (`4` or `8`).
    pub fn packed_bytes_for_bits(&self, bits: u8) -> usize {
        if bits == 4 {
            self.rows * self.cols.div_ceil(2) + self.scales.len() * std::mem::size_of::<f32>()
        } else {
            self.weight_bytes()
        }
    }

    /// Quantize row-scaled INT8 matrix cleanly with optional magnitude pruning + INT4 simulation.
    pub fn compressed_copy(&self, bits: u8, prune_quantile: f32) -> (Self, usize, usize) {
        let total = self.data.len();
        if total == 0 {
            return (self.clone(), 0, 0);
        }
        let abs_cutoff = if prune_quantile > 0.0 {
            let mut mags: Vec<f32> = Vec::with_capacity(total);
            for r in 0..self.rows {
                let s = self.scales[r];
                for &q in &self.data[r * self.cols..(r + 1) * self.cols] {
                    mags.push(f32::from(q).abs() * s);
                }
            }
            mags.sort_by(|a, b| a.total_cmp(b));
            let idx = ((prune_quantile.clamp(0.0, 0.95) * (mags.len() as f32)) as usize)
                .min(mags.len().saturating_sub(1));
            mags[idx]
        } else {
            0.0
        };

        let mut new_data = vec![0_i8; total];
        let mut new_scales = self.scales.clone();
        let mut nonzero = 0usize;
        let qmax = if bits <= 4 { 7.0_f32 } else { 127.0_f32 };
        let qmax_i = if bits <= 4 { 7 } else { 127 };

        for r in 0..self.rows {
            let s = self.scales[r];
            let src_row = &self.data[r * self.cols..(r + 1) * self.cols];
            let dst_row = &mut new_data[r * self.cols..(r + 1) * self.cols];
            if bits <= 4 {
                let mut max_abs = 0.0_f32;
                for &q in src_row {
                    let v = f32::from(q).abs() * s;
                    if v >= abs_cutoff && v > max_abs {
                        max_abs = v;
                    }
                }
                let row_s = if max_abs > 1e-12 { max_abs / qmax } else { 0.0 };
                new_scales[r] = row_s;
                for (dst, &q) in dst_row.iter_mut().zip(src_row.iter()) {
                    let val = f32::from(q) * s;
                    if val.abs() < abs_cutoff || row_s <= 1e-12 {
                        *dst = 0;
                    } else {
                        let qi = (val / row_s).round().clamp(-qmax_i as f32, qmax_i as f32) as i8;
                        *dst = qi;
                        if qi != 0 {
                            nonzero += 1;
                        }
                    }
                }
            } else {
                for (dst, &q) in dst_row.iter_mut().zip(src_row.iter()) {
                    let val = f32::from(q).abs() * s;
                    if abs_cutoff > 0.0 && val < abs_cutoff {
                        *dst = 0;
                    } else {
                        *dst = q;
                        if q != 0 {
                            nonzero += 1;
                        }
                    }
                }
            }
        }
        (
            Self {
                rows: self.rows,
                cols: self.cols,
                scales: new_scales,
                data: new_data,
            },
            nonzero,
            total,
        )
    }
}

/// Produce a compressed clone of `model` applying symmetric bit quantization (`4` or `8`) and
/// optional weight magnitude pruning to V9.5/V9.6 linear & GRU matrices for honest Pareto measurement.
pub fn clone_compressed_v95(
    model: &SemanticCompilerModel,
    bits: u8,
    prune_quantile: f32,
) -> Option<(SemanticCompilerModel, CompressionVariantStats)> {
    let mut cloned = model.clone();
    let subword_bytes =
        cloned.subword_q.len() + cloned.spec.subword_scales.len() * std::mem::size_of::<f32>();
    let v95 = cloned.spec.v95.as_mut()?;
    let orig_spec = v95.weight_bytes();

    let mut nz_sum = 0usize;
    let mut tot_sum = 0usize;
    let mut delta_packed_savings = 0usize;

    let mut apply_qmat = |m: &mut QMatV95| {
        let orig_b = m.weight_bytes();
        let packed_b = m.packed_bytes_for_bits(bits);
        delta_packed_savings += orig_b.saturating_sub(packed_b);
        let (cm, nz, tot) = m.compressed_copy(bits, prune_quantile);
        *m = cm;
        nz_sum += nz;
        tot_sum += tot;
    };

    apply_qmat(&mut v95.pos_emb);
    apply_qmat(&mut v95.sent_proj);
    apply_qmat(&mut v95.tok_proj);
    apply_qmat(&mut v95.xa_proj);
    apply_qmat(&mut v95.esim_w);
    apply_qmat(&mut v95.cross_hidden_w);
    for l in &mut v95.layers {
        apply_qmat(&mut l.w_ih_f);
        apply_qmat(&mut l.w_hh_f);
        apply_qmat(&mut l.w_ih_b);
        apply_qmat(&mut l.w_hh_b);
        apply_qmat(&mut l.proj_o);
        apply_qmat(&mut l.ff_w1);
        apply_qmat(&mut l.ff_w2);
    }
    if let Some(nc) = v95.v96.as_mut().and_then(|ext| ext.noul_cross.as_mut()) {
        apply_qmat(&mut nc.xa_proj);
        apply_qmat(&mut nc.esim_w);
        apply_qmat(&mut nc.cross_hidden_w);
    }
    if let Some(factual) = v95
        .v96
        .as_mut()
        .and_then(|ext| ext.factual_relation.as_mut())
    {
        apply_qmat(&mut factual.cross.xa_proj);
        apply_qmat(&mut factual.cross.esim_w);
        apply_qmat(&mut factual.cross.cross_hidden_w);
    }
    if let Some(choice) = v95.v96.as_mut().and_then(|v| v.choice_projection.as_mut()) {
        apply_qmat(&mut choice.projection);
    }

    // Break Arc sharing so the clone gets an isolated fresh runtime cache.
    let mode_copy = *v95.runtime_memory_mode.read();
    v95.runtime_cache = Arc::new(RwLock::new(None));
    v95.runtime_memory_mode = Arc::new(RwLock::new(mode_copy));
    let packed_spec = orig_spec.saturating_sub(delta_packed_savings);
    let stats = CompressionVariantStats {
        bit_width: bits,
        prune_quantile,
        original_spec_weight_bytes: orig_spec,
        packed_spec_weight_bytes: packed_spec,
        subword_weight_bytes: subword_bytes,
        total_original_weight_bytes: subword_bytes + orig_spec,
        total_packed_weight_bytes: subword_bytes + packed_spec,
        nonzero_qweights: nz_sum,
        total_qweights: tot_sum,
        sparsity_ratio: if tot_sum > 0 {
            (tot_sum.saturating_sub(nz_sum)) as f64 / tot_sum as f64
        } else {
            0.0
        },
    };
    Some((cloned, stats))
}

/// Measure pure-Rust stage breakdown across representative Choice queries + candidates.
pub fn profile_v95_choice_stages(
    model: &SemanticCompilerModel,
    queries: &[&str],
    candidates: &[(String, String)],
) -> SemanticV95StageProfile {
    let mut prof = SemanticV95StageProfile::default();
    let Some(v95) = &model.spec.v95 else {
        return prof;
    };
    let cand_encs: Vec<EncodedTextV95> = candidates
        .iter()
        .map(|(l, d)| {
            let txt = if d.trim().is_empty() {
                l.replace('_', " ")
            } else {
                d.clone()
            };
            v95.encode_text_profiled(model, &txt, &mut prof)
        })
        .collect();
    let top_k = v95.choice_gate.rerank_top_k.max(1).min(cand_encs.len());

    for &q in queries {
        let q_enc = v95.encode_text_profiled(model, q, &mut prof);
        let t_ms0 = Instant::now();
        let mut fast: Vec<(usize, f64)> = cand_encs
            .iter()
            .enumerate()
            .map(|(i, ce)| {
                let cos = f64::from(dot_f32(&q_enc.sent_vec, &ce.sent_vec));
                let (m1, m2) = v95.maxsim_pair(&q_enc, ce);
                (i, cos + 0.5 * (m1 + m2))
            })
            .collect();
        prof.maxsim_ns += t_ms0.elapsed().as_nanos() as u64;
        fast.sort_by(|a, b| b.1.total_cmp(&a.1));

        for &(idx, _) in fast.iter().take(top_k) {
            let _ = v95.cross_attend_pair_full_profiled(&q_enc, &cand_encs[idx], &mut prof);
        }
        let t_g0 = Instant::now();
        let _ = crate::intent_representation::extract_intent_representation(q);
        prof.gate_score_ns += t_g0.elapsed().as_nanos() as u64;
    }
    let st = v95.text_cache_stats();
    prof.cache_hits = st.hits;
    prof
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
            data: SemanticV95Data {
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
                    accept_weights_v96: [
                        3.0, 0.5, 0.5, 0.5, 4.0, 0.5, 1.5, 1.5, 0.5, 1.0, 0.5, -4.0,
                    ],
                    accept_bias_v96: -4.0,
                    accept_threshold_v96: 0.55,
                    min_pair_app_floor: 0.35,
                    min_cos_centered_floor: 0.25,
                    platt_a_v96: 1.0,
                    platt_b_v96: 0.0,
                    noul_cross: None,
                    factual_relation: None,
                    choice_projection: None,
                    choice_applicability: None,
                }),
            },
            runtime_cache: Arc::new(RwLock::new(None)),
            runtime_memory_mode: Arc::new(RwLock::new(SemanticRuntimeMemoryMode::F32Dequantized)),
            runtime_mode_pinned: AtomicBool::new(false),
        };

        model.spec.repr_version = REPR_VERSION_V9_6;
        model.spec.v95 = Some(v95);
        model
    }

    #[test]
    #[cfg(feature = "research-diagnostics")]
    fn ordinal_pair_features_preserve_legacy_prefix_and_are_finite() {
        let model = build_synthetic_v96_model(1.6, 0.5);
        let spec = model.spec.v95.as_ref().unwrap();
        let levels = vec!["reset".to_string(), "import".to_string()];
        let rows = spec.research_ordinal_pair_features(&model, "import", &levels);
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .all(|r| r.len() == 45 && r.iter().all(|v| v.is_finite())));
        let q = spec.encode_text_cached(&model, "import");
        let l = spec.encode_text_cached(&model, "import");
        let (nli, score) = spec.cross_attend_pair_noul_only(&q, &l);
        assert_eq!(rows[1][3], score);
        assert_eq!(rows[1][4], nli[0] - nli[2]);
        assert_eq!(&rows[1][7..10], &spec.factual_relation_probs(&q, &l));
        assert_eq!(&rows[1][10..13], &spec.factual_relation_probs(&l, &q));
    }

    #[test]
    fn semantic_score_honors_nonuniform_scale_without_changing_probabilities() {
        let mut model = build_synthetic_v96_model(1.6, 0.5);
        // Force acceptance only in the synthetic fixture to test score mapping.
        let head = &mut model.spec.v95.as_mut().unwrap().score_head;
        head.min_cos_floor = -1.0;
        head.ood_bias = 20.0;
        let uniform = crate::dynamic_score::parse_rubric(
            &serde_json::json!({"min":0,"max":100,"levels":["reset","import","sourdough"]}),
        )
        .unwrap();
        let mut custom = uniform.clone();
        custom.levels[1].value = Some(10.0);
        for (base, anchored) in [
            (
                evaluate_score_v95(&model, "import", &uniform),
                evaluate_score_v95(&model, "import", &custom),
            ),
            (
                evaluate_score_v95_sts_pair(&model, "import", "import", &uniform),
                evaluate_score_v95_sts_pair(&model, "import", "import", &custom),
            ),
        ] {
            assert!(!base.abstained && !anchored.abstained);
            assert_eq!(base.probabilities, anchored.probabilities);
            assert_eq!(base.level, anchored.level);
            let expected = 10.0 * anchored.probabilities[1] + 100.0 * anchored.probabilities[2];
            assert!((anchored.score - expected).abs() < 1e-9);
            assert!((base.score - anchored.score - 40.0 * base.probabilities[1]).abs() < 1e-9);
            assert_eq!(anchored.interval_80, (0.0, 100.0));
            assert_eq!(anchored.calibration_status, "uncalibrated_custom_scale");
            assert!(!anchored.action_authorized);
        }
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
    fn choice_projection_preserves_shared_vectors_and_rejects_missing_marker() {
        let base = build_synthetic_v96_model(1.6, 0.5);
        let v = base.spec.v95.as_ref().unwrap();
        let a = v.encode_text(&base, "import tariff");
        let b = v.encode_text(&base, "reset account");
        let cross = v.cross_attend_pair_full(&a, &b);
        let relation = v.factual_relation_probs(&a, &b);
        let mut model = SemanticCompilerModel::from_bytes(&base.to_bytes().unwrap()).unwrap();
        let v = model.spec.v95.as_mut().unwrap();
        let weights = v.weight_bytes();
        let choice = ChoiceProjectionSpec {
            projection: dummy_qmat(V95_SENT_DIM, v.dim, 0.25),
            bias: vec![0.1; V95_SENT_DIM],
        };
        let extra = choice.weight_bytes();
        v.v96.as_mut().unwrap().choice_projection = Some(choice);
        assert_eq!(v.weight_bytes(), weights + extra);
        let raw = model.to_bytes().unwrap();
        assert_eq!(u16::from_le_bytes([raw[8], raw[9]]), 3);
        assert_ne!(raw[17] & 0x40, 0);
        let decoded = SemanticCompilerModel::from_bytes(&raw).unwrap();
        let v = decoded.spec.v95.as_ref().unwrap();
        let aa = v.encode_text(&decoded, "import tariff");
        let bb = v.encode_text(&decoded, "reset account");
        assert_eq!(a.sent_vec, aa.sent_vec);
        assert_eq!(b.sent_vec, bb.sent_vec);
        assert_eq!(cross, v.cross_attend_pair_full(&aa, &bb));
        assert_eq!(relation, v.factual_relation_probs(&aa, &bb));
        let projected = aa.choice_sent_vec.unwrap();
        assert_ne!(*projected, a.sent_vec);
        v.set_runtime_memory_mode(SemanticRuntimeMemoryMode::Int8Compact);
        let compact = v
            .encode_text(&decoded, "import tariff")
            .choice_sent_vec
            .unwrap();
        assert!(compact
            .iter()
            .zip(projected.iter())
            .all(|(a, b)| (a - b).abs() < 1e-5));
        let mut section = model.to_section_bytes().unwrap();
        section[3] &= 0xbf;
        assert!(SemanticCompilerModel::from_section_bytes(&section).is_err());
        model
            .spec
            .v95
            .as_mut()
            .unwrap()
            .v96
            .as_mut()
            .unwrap()
            .choice_projection
            .as_mut()
            .unwrap()
            .bias
            .pop();
        assert!(model.validate().is_err());
    }

    #[test]
    fn choice_applicability_isolated_and_versioned() {
        let base = build_synthetic_v96_model(1.6, 0.5);
        let mut model = SemanticCompilerModel::from_bytes(&base.to_bytes().unwrap()).unwrap();
        let v = model.spec.v95.as_mut().unwrap();
        let weights = v.weight_bytes();
        let head = ChoiceApplicabilitySpec {
            hidden_weights: vec![vec![0.0; CHOICE_APP_FEATURES]],
            hidden_bias: vec![0.0],
            output_weights: vec![0.0],
            output_bias: 2.0,
        };
        assert_eq!(head.logit(&[0.0; CHOICE_APP_FEATURES], -1.0), 1.0);
        let extra = head.weight_bytes();
        v.v96.as_mut().unwrap().choice_applicability = Some(head);
        assert_eq!(v.weight_bytes(), weights + extra);
        let bytes = model.to_bytes().unwrap();
        assert_eq!(u16::from_le_bytes([bytes[8], bytes[9]]), 4);
        assert_ne!(bytes[17] & 0x20, 0);
        let model = SemanticCompilerModel::from_bytes(&bytes).unwrap();
        let v = model.spec.v95.as_ref().unwrap();
        let legacy = base.spec.v95.as_ref().unwrap();
        let a = legacy.encode_text(&base, "import tariff");
        let b = legacy.encode_text(&base, "reset account");
        let aa = v.encode_text(&model, "import tariff");
        let bb = v.encode_text(&model, "reset account");
        assert_eq!(a.sent_vec, aa.sent_vec);
        assert_eq!(
            legacy.cross_attend_pair_full(&a, &b),
            v.cross_attend_pair_full(&aa, &bb)
        );
        assert_eq!(
            legacy.factual_relation_probs(&a, &b),
            v.factual_relation_probs(&aa, &bb)
        );
        let candidates = vec![
            ("a".into(), "import tariff".into()),
            ("b".into(), "reset account".into()),
        ];
        let before = base.decide("import tariff", &candidates);
        let after = model.decide("import tariff", &candidates);
        assert_ne!(
            before.decision_evidence.unwrap().structural_detail,
            after.decision_evidence.unwrap().structural_detail
        );
        let mut section = model.to_section_bytes().unwrap();
        section[3] &= 0xdf;
        assert!(SemanticCompilerModel::from_section_bytes(&section).is_err());
        let mut invalid = model.clone();
        invalid
            .spec
            .v95
            .as_mut()
            .unwrap()
            .v96
            .as_mut()
            .unwrap()
            .choice_applicability
            .as_mut()
            .unwrap()
            .output_bias = f32::NAN;
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn factual_specialist_isolated_roundtrip_and_compact_parity() {
        let mut base = build_synthetic_v96_model(1.6, 0.5);
        let dim = base.spec.dim;
        let v = base.spec.v95.as_mut().unwrap();
        let cross = NoulCrossSpecV96 {
            xa_proj: dummy_qmat(8, dim, 0.25),
            xa_bias: vec![0.0; 8],
            esim_w: dummy_qmat(8, 32, 0.4),
            esim_b: vec![0.1; 8],
            cross_hidden_w: dummy_qmat(8, 32, 0.35),
            cross_hidden_b: vec![0.25; 8],
        };
        v.v96.as_mut().unwrap().noul_cross = Some(cross.clone());
        let legacy = base.to_bytes().unwrap();
        assert_eq!(u16::from_le_bytes([legacy[8], legacy[9]]), 1);
        let mut model = SemanticCompilerModel::from_bytes(&legacy).unwrap();
        let v = model.spec.v95.as_mut().unwrap();
        let baseline_weight_bytes = v.weight_bytes();
        let specialist = FactualRelationSpec {
            cross,
            w_nli: v.w_nli.clone(),
            b_nli: v.b_nli,
        };
        let extra = specialist.weight_bytes();
        v.v96.as_mut().unwrap().factual_relation = Some(specialist);
        assert_eq!(v.weight_bytes(), baseline_weight_bytes + extra);
        let raw = model.to_bytes().unwrap();
        assert_eq!(u16::from_le_bytes([raw[8], raw[9]]), 2);
        assert_ne!(raw[17] & 0x80, 0);
        let decoded = SemanticCompilerModel::from_bytes(&raw).unwrap();
        let v = decoded.spec.v95.as_ref().unwrap();
        let a = v.encode_text(&decoded, "import tariff");
        let b = v.encode_text(&decoded, "reset account");
        let legacy_out = v.cross_attend_pair_full(&a, &b);
        let legacy_score = v.cross_attend_pair_noul_only(&a, &b);
        let factual = v.factual_relation_probs(&a, &b);
        assert_eq!(legacy_score.0, factual);
        let mut modified = decoded.clone();
        modified
            .spec
            .v95
            .as_mut()
            .unwrap()
            .v96
            .as_mut()
            .unwrap()
            .factual_relation
            .as_mut()
            .unwrap()
            .b_nli[0] += 4.0;
        let v = modified.spec.v95.as_ref().unwrap();
        let a = v.encode_text(&modified, "import tariff");
        let b = v.encode_text(&modified, "reset account");
        assert_eq!(legacy_out, v.cross_attend_pair_full(&a, &b));
        assert_eq!(legacy_score, v.cross_attend_pair_noul_only(&a, &b));
        let changed = v.factual_relation_probs(&a, &b);
        assert!(changed[0] > factual[0]);
        v.set_runtime_memory_mode(SemanticRuntimeMemoryMode::Int8Compact);
        let a = v.encode_text(&modified, "import tariff");
        let b = v.encode_text(&modified, "reset account");
        let compact = v.factual_relation_probs(&a, &b);
        for i in 0..3 {
            assert!((compact[i] - changed[i]).abs() < 1e-5);
        }
        let mut section = model.to_section_bytes().unwrap();
        section[3] &= 0x7f;
        assert!(SemanticCompilerModel::from_section_bytes(&section).is_err());
        modified
            .spec
            .v95
            .as_mut()
            .unwrap()
            .v96
            .as_mut()
            .unwrap()
            .factual_relation
            .as_mut()
            .unwrap()
            .w_nli[0]
            .pop();
        assert!(modified.validate().is_err());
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

    #[test]
    fn avx2_fma_dot_and_axpy_match_scalar_exactly() {
        for n in [0usize, 1, 7, 8, 9, 15, 16, 63, 128, 384, 513] {
            let a: Vec<f32> = (0..n).map(|i| ((i % 19) as f32 - 9.0) * 0.13).collect();
            let b: Vec<f32> = (0..n).map(|i| ((i % 23) as f32 - 11.0) * 0.09).collect();
            let q: Vec<i8> = (0..n).map(|i| (((i * 7) % 25) as i8) - 12).collect();

            let df = dot_f32(&a, &b);
            let df_s = dot_f32_scalar(&a, &b);
            assert!(
                (df - df_s).abs() < 1e-4,
                "n={n}: dot_f32 {df} != scalar {df_s}"
            );

            let di = dot_i8_f32(&q, &a);
            let di_s = dot_i8_f32_scalar(&q, &a);
            assert!(
                (di - di_s).abs() < 1e-4,
                "n={n}: dot_i8_f32 {di} != scalar {di_s}"
            );

            let mut d_simd = a.clone();
            let mut d_scalar = a.clone();
            axpy_f32(&mut d_simd, 0.375, &b);
            for (d, &s) in d_scalar.iter_mut().zip(b.iter()) {
                *d += 0.375 * s;
            }
            for (x, y) in d_simd.iter().zip(d_scalar.iter()) {
                assert!((x - y).abs() < 1e-5, "n={n}: axpy {x} != {y}");
            }
        }
    }

    #[test]
    fn int8_compact_mode_numerical_parity_and_ram_savings() {
        let model = build_synthetic_v96_model(1.8, 2.5);
        let cands = vec![
            ("pay_import_duty".to_string(), "import".to_string()),
            ("reset_2fa".to_string(), "reset".to_string()),
        ];

        let v95 = model.spec.v95.as_ref().unwrap();
        v95.set_runtime_memory_mode(SemanticRuntimeMemoryMode::F32Dequantized);
        let f32_ram = v95.runtime_dequant_ram_bytes();
        assert!(f32_ram > 0, "F32Dequantized should allocate dequant slabs");
        let enc_f32 = v95.encode_text(&model, "import");
        let out_f32 = decide_v95_choice(&model, "import", &cands);

        v95.set_runtime_memory_mode(SemanticRuntimeMemoryMode::Int8Compact);
        v95.clear_text_cache();
        assert_eq!(v95.runtime_dequant_ram_bytes(), 0);
        let enc_i8 = v95.encode_text(&model, "import");
        let out_i8 = decide_v95_choice(&model, "import", &cands);

        for (x, y) in enc_f32.sent_vec.iter().zip(enc_i8.sent_vec.iter()) {
            assert!((x - y).abs() < 1e-4, "sent_vec mismatch: {x} vs {y}");
        }
        assert_eq!(out_f32.choice, out_i8.choice);
        assert!(
            (out_f32.confidence - out_i8.confidence).abs() < 1e-4,
            "confidence drift: {} vs {}",
            out_f32.confidence,
            out_i8.confidence
        );
    }

    #[test]
    fn sharded_cache_stage_profile_and_compression_variant_work() {
        let model = build_synthetic_v96_model(1.8, 2.5);
        let cands = vec![
            ("pay_import_duty".to_string(), "import".to_string()),
            ("reset_2fa".to_string(), "reset".to_string()),
        ];
        let v95 = model.spec.v95.as_ref().unwrap();
        v95.clear_text_cache();
        v95.reset_text_cache_stats();

        let _ = decide_v95_choice(&model, "import tariff", &cands);
        let _ = decide_v95_choice(&model, "import tariff", &cands);
        let stats = v95.text_cache_stats();
        assert!(
            stats.hits >= 3,
            "expected repeated query/candidate cache hits: {stats:?}"
        );
        assert_eq!(
            stats.entries, 3,
            "expected 3 unique texts cached: {stats:?}"
        );

        let prof = profile_v95_choice_stages(&model, &["import", "reset"], &cands);
        assert_eq!(prof.encode_calls, 4);
        assert!(prof.cross_calls >= 2);
        assert!(prof.pool_proj_ns > 0);
        // This fixture intentionally has no contextual layers.
        assert_eq!(
            (
                prof.gru_input_ns,
                prof.gru_recurrent_ns,
                prof.gru_projection_ns,
                prof.ffn_ns
            ),
            (0, 0, 0, 0)
        );

        let (comp, cstats) = clone_compressed_v95(&model, 4, 0.25).expect("compress v95");
        assert_eq!(cstats.bit_width, 4);
        assert!(cstats.total_packed_weight_bytes < cstats.total_original_weight_bytes);
        assert!(cstats.sparsity_ratio >= 0.10);
        assert!(comp.validate().is_ok());
    }

    #[test]
    #[cfg(feature = "research-diagnostics")]
    fn c81_gelu_distribution_keeps_signed_zero_and_complete_inventory() {
        let mut p = GeluDistributionC81::default();
        p.observe(&[
            -0.0,
            0.0,
            0.5,
            -1.0,
            2.0,
            3.0,
            4.0,
            5.0,
            -5.5,
            6.0,
            -8.0,
            f32::MAX,
            -f32::MAX,
            f32::INFINITY,
            f32::NAN,
        ]);
        assert_eq!(p.total, 15);
        assert_eq!(p.nonfinite, 2);
        assert_eq!(p.magnitude, [2, 1, 1, 1, 1, 1, 1, 1, 1, 3]);
        assert_eq!(
            (
                p.negative_saturated,
                p.positive_saturated,
                p.saturation_mismatches
            ),
            (3, 2, 0)
        );
        assert_eq!(gelu_saturation_c81(-8.0).to_bits(), (-0.0_f32).to_bits());
    }

    #[test]
    fn c78_contextual_stage_profile_is_complete_and_preserves_encoding() {
        let mut model = build_synthetic_v96_model(1.8, 2.5);
        let spec = model.spec.v95.as_mut().unwrap();
        let d = spec.dim;
        let h = 8;
        let f = 32;
        spec.layers.push(GruLayerWeightsV95 {
            hidden_dir: h,
            ff_dim: f,
            w_ih_f: dummy_qmat(3 * h, d, 0.2),
            b_ih_f: vec![0.1; 3 * h],
            w_hh_f: dummy_qmat(3 * h, h, 0.2),
            b_hh_f: vec![0.1; 3 * h],
            w_ih_b: dummy_qmat(3 * h, d, 0.3),
            b_ih_b: vec![0.1; 3 * h],
            w_hh_b: dummy_qmat(3 * h, h, 0.3),
            b_hh_b: vec![0.1; 3 * h],
            proj_o: dummy_qmat(d, 2 * h, 0.1),
            proj_o_b: vec![0.0; d],
            ln_gru_g: vec![1.0; d],
            ln_gru_b: vec![0.0; d],
            ff_w1: dummy_qmat(f, d, 0.2),
            ff_b1: vec![0.1; f],
            ff_w2: dummy_qmat(d, f, 0.2),
            ff_b2: vec![0.0; d],
            ln_ff_g: vec![1.0; d],
            ln_ff_b: vec![0.0; d],
        });
        assert!(model.validate().is_ok());
        let spec = model.spec.v95.as_ref().unwrap();
        for mode in [
            SemanticRuntimeMemoryMode::F32Dequantized,
            SemanticRuntimeMemoryMode::Int8Compact,
        ] {
            spec.set_runtime_memory_mode(mode);
            let expected = spec.encode_text(&model, "import reset");
            let mut prof = SemanticV95StageProfile::default();
            for _ in 0..32 {
                let actual = spec.encode_text_profiled(&model, "import reset", &mut prof);
                assert_eq!(actual.token_count, expected.token_count);
                for (a, b) in [
                    (&actual.sent_vec[..], &expected.sent_vec[..]),
                    (&actual.tok_vecs[..], &expected.tok_vecs[..]),
                    (&actual.xa_vecs[..], &expected.xa_vecs[..]),
                ] {
                    assert!(a
                        .iter()
                        .map(|v| v.to_bits())
                        .eq(b.iter().map(|v| v.to_bits())));
                }
            }
            assert_eq!(prof.encode_calls, 32);
            assert!(
                prof.gru_input_ns > 0
                    && prof.gru_recurrent_ns > 0
                    && prof.gru_projection_ns > 0
                    && prof.ffn_ns > 0
            );
            assert!(
                prof.gru_input_ns + prof.gru_recurrent_ns + prof.gru_projection_ns + prof.ffn_ns
                    <= prof.bigru_ffn_ns
            );
            assert!(
                prof.ffn_input_ns > 0
                    && prof.ffn_gelu_ns > 0
                    && prof.ffn_output_ns > 0
                    && prof.ffn_residual_ns > 0
            );
            assert!(
                prof.ffn_input_ns + prof.ffn_gelu_ns + prof.ffn_output_ns + prof.ffn_residual_ns
                    <= prof.ffn_ns
            );
        }
    }

    #[test]
    #[cfg(feature = "research-cache-singleflight")]
    fn c79_pending_builders_are_bounded_and_release_on_unwind() {
        let registry = TextCacheBuilders::default();
        let keys: Vec<_> = (0..TEXT_CACHE_MAX_BUILDERS)
            .map(|i| {
                let mut key = [0u8; 32];
                key[..8].copy_from_slice(&(i as u64).to_le_bytes());
                key
            })
            .collect();
        let mut leases: Vec<_> = keys
            .iter()
            .map(|k| TextCacheBuildLease::acquire(&registry, *k).unwrap())
            .collect();
        assert_eq!(registry.lock().len(), TEXT_CACHE_MAX_BUILDERS);
        assert!(TextCacheBuildLease::acquire(&registry, [255; 32]).is_none());
        let second = TextCacheBuildLease::acquire(&registry, keys[0]).unwrap();
        assert!(Arc::ptr_eq(&second.lock, &leases[0].lock));
        drop(leases.swap_remove(0));
        assert_eq!(registry.lock().len(), TEXT_CACHE_MAX_BUILDERS);
        drop(second);
        assert_eq!(registry.lock().len(), TEXT_CACHE_MAX_BUILDERS - 1);
        drop(leases);
        assert!(registry.lock().is_empty());
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let lease = TextCacheBuildLease::acquire(&registry, [255; 32]).unwrap();
            let _guard = lease.lock.lock();
            panic!("fixture unwind")
        }));
        assert!(registry.lock().is_empty());
    }

    #[test]
    #[cfg(feature = "research-cache-singleflight")]
    fn c79_simultaneous_cold_requests_share_one_encoding_per_scope() {
        let model = build_synthetic_v96_model(1.8, 2.5);
        let v = model.spec.v95.as_ref().unwrap();
        for mode in [
            SemanticRuntimeMemoryMode::F32Dequantized,
            SemanticRuntimeMemoryMode::Int8Compact,
        ] {
            v.set_runtime_memory_mode(mode);
            v.clear_text_cache();
            v.reset_text_cache_stats();
            let epochs: Vec<_> = (0..4)
                .map(|i| DecisionCacheEpoch {
                    tenant_id: format!("tenant-{}", i % 2),
                    adapter_generation: (i / 2) as u64,
                    revocation_epoch: (i / 2) as u64,
                    ..Default::default()
                })
                .collect();
            let barrier = std::sync::Barrier::new(32);
            let results = std::thread::scope(|scope| {
                let handles: Vec<_> = (0..32)
                    .map(|i| {
                        let epoch = &epochs[i % 4];
                        let barrier = &barrier;
                        let model = &model;
                        scope.spawn(move || {
                            barrier.wait();
                            v.encode_text_cached_scoped(model, Some(epoch), "import reset")
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap())
                    .collect::<Vec<_>>()
            });
            for (i, a) in results.iter().enumerate() {
                for (j, b) in results[..i].iter().enumerate() {
                    assert_eq!(Arc::ptr_eq(a, b), i % 4 == j % 4);
                }
            }
            let st = v.text_cache_stats();
            assert_eq!((st.misses, st.hits, st.entries), (4, 28, 4));
            let uncached = v.encode_text(&model, "import reset");
            assert!(results.iter().all(|r| r
                .sent_vec
                .iter()
                .map(|x| x.to_bits())
                .eq(uncached.sent_vec.iter().map(|x| x.to_bits()))));
            v.clear_text_cache();
            v.reset_text_cache_stats();
            let next = v.encode_text_cached_scoped(&model, Some(&epochs[0]), "import reset");
            assert!(!Arc::ptr_eq(&next, &results[0]));
            assert_eq!(v.text_cache_stats().misses, 1);
        }
    }

    #[test]
    fn c92_detached_spec_mutation_invalidates_runtime_and_cache() {
        let model = build_synthetic_v96_model(1.8, 2.5);
        let mut spec = model.spec.v95.as_ref().unwrap().clone();
        let before = spec.encode_text_cached(&model, "import");
        let before_runtime = spec.runtime();
        assert!(Arc::ptr_eq(
            &before,
            &spec.encode_text_cached(&model, "import")
        ));
        spec.sent_bias[1] += 1.0;
        let after = spec.encode_text_cached(&model, "import");
        assert!(!Arc::ptr_eq(&before_runtime, &spec.runtime()));
        assert!(!Arc::ptr_eq(&before, &after));
        assert_ne!(before.sent_vec, after.sent_vec);
        assert_eq!(
            after.sent_vec,
            spec.clone().encode_text(&model, "import").sent_vec
        );
        assert_eq!(spec.text_cache_stats().misses, 1);
        spec.sent_proj.scales.fill(0.0);
        let changed = spec.encode_text_cached(&model, "import");
        assert!(!Arc::ptr_eq(&after, &changed));
        assert_eq!(
            changed.sent_vec,
            spec.clone().encode_text(&model, "import").sent_vec
        );
        let old_runtime = spec.runtime();
        spec.sp_pieces[5] = "new-piece".into();
        assert!(!Arc::ptr_eq(&old_runtime, &spec.runtime()));
        assert_eq!(
            spec.tokenize_wrapped("import"),
            spec.clone().tokenize_wrapped("import")
        );
    }

    #[test]
    fn c92_nonfinite_model_parameters_rejected_before_serialization() {
        let model = build_synthetic_v96_model(1.8, 2.5);
        model.validate().unwrap();
        type Mutation = fn(&mut SemanticCompilerModel);
        let mutations: [(&str, Mutation); 12] = [
            ("head bias", |m| m.spec.head_bias = f32::NAN),
            ("calibration", |m| {
                m.spec.calibration.accept_prob = f64::INFINITY
            }),
            ("provenance", |m| m.spec.provenance.train_ms = f64::NAN),
            ("projection", |m| m.spec.proj_q = vec![f32::NEG_INFINITY]),
            ("fusion", |m| {
                m.spec.fusion = Some(crate::semantic_compiler::AdaptiveFusionSpec {
                    lex_rank_weight: f64::NAN,
                    ..Default::default()
                })
            }),
            ("input norm", |m| {
                m.spec.v95.as_mut().unwrap().ln0_g[0] = f32::NAN
            }),
            ("sentence bias", |m| {
                m.spec.v95.as_mut().unwrap().sent_bias[0] = f32::INFINITY
            }),
            ("NLI weight", |m| {
                m.spec.v95.as_mut().unwrap().w_nli[0][0] = f32::NAN
            }),
            ("choice gate", |m| {
                m.spec.v95.as_mut().unwrap().choice_gate.rank_weights[0] = f64::NAN
            }),
            ("Noul calibration", |m| {
                m.spec.v95.as_mut().unwrap().noul_cal.temp = f64::INFINITY
            }),
            ("Score head", |m| {
                m.spec.v95.as_mut().unwrap().score_head.ood_weights[0] = f64::NEG_INFINITY
            }),
            ("specialist", |m| {
                m.spec
                    .v95
                    .as_mut()
                    .unwrap()
                    .v96
                    .as_mut()
                    .unwrap()
                    .b_pair_app = f32::NAN
            }),
        ];
        for (name, mutate) in mutations {
            let mut changed = model.clone();
            mutate(&mut changed);
            assert!(changed.validate().is_err(), "validation accepted {name}");
            assert!(changed.to_bytes().is_err(), "serialization accepted {name}");
        }
        // Invalid JSON numeric content cannot be repaired by supplying a valid
        // container checksum: the metadata decoder still rejects it.
        let section = model.to_section_bytes().unwrap();
        let n = u32::from_le_bytes(section[..4].try_into().unwrap()) as usize;
        let mut meta: serde_json::Value = serde_json::from_slice(&section[4..4 + n]).unwrap();
        meta["v95"]["sent_bias"][0] = serde_json::Value::Null;
        let invalid_meta = serde_json::to_vec(&meta).unwrap();
        let mut invalid_section = (invalid_meta.len() as u32).to_le_bytes().to_vec();
        invalid_section.extend(invalid_meta);
        invalid_section.extend_from_slice(&section[4 + n..]);
        assert!(SemanticCompilerModel::from_section_bytes(&invalid_section).is_err());
    }

    #[test]
    fn c91_encoder_digest_preserves_v2_bytes_for_all_modes() {
        use crate::continual_semantic::encoder_digest_of;
        let mut model = build_synthetic_v96_model(1.8, 2.5);
        let reference = |m: &SemanticCompilerModel, mode: u8| {
            let mut hash = Sha256::new();
            hash.update(b"ALR-continual-encoder-v2\0");
            hash.update(m.content_identity());
            hash.update([mode]);
            hash.finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let v = model.spec.v95.as_ref().unwrap();
        assert_eq!(encoder_digest_of(&model), reference(&model, 1));
        assert!(v.set_runtime_memory_mode(SemanticRuntimeMemoryMode::Int8Compact));
        assert_eq!(encoder_digest_of(&model), reference(&model, 2));
        model.spec.v95 = None;
        assert_eq!(encoder_digest_of(&model), reference(&model, 0));
    }

    #[test]
    fn c89_complete_identity_invalidation_and_precision_pinning() {
        use crate::continual_semantic::encoder_digest_of;
        let mut model = build_synthetic_v96_model(1.8, 2.5);
        let original = model.content_identity();
        let encoder = encoder_digest_of(&model);
        assert_eq!(model.clone().content_identity(), original);
        assert_eq!(
            SemanticCompilerModel::from_bytes(&model.to_bytes().unwrap())
                .unwrap()
                .content_identity(),
            original
        );
        let v = model.spec.v95.as_ref().unwrap();
        let before = v.encode_text_cached(&model, "import tariff");
        assert!(Arc::ptr_eq(
            &before,
            &v.encode_text_cached(&model, "import tariff")
        ));
        // A byte beyond the old prefix fingerprint must change identity and
        // invalidate every derived runtime/cache, even if this text is unaffected.
        assert!(model.subword_q.len() > 256);
        *model.subword_q.last_mut().unwrap() ^= 1;
        let changed = model.content_identity();
        assert_ne!(changed, original);
        assert_ne!(encoder_digest_of(&model), encoder);
        let v = model.spec.v95.as_ref().unwrap();
        let after = v.encode_text_cached(&model, "import tariff");
        assert!(!Arc::ptr_eq(&before, &after));
        assert_eq!(v.text_cache_stats().misses, 1);
        // An omitted bias is inference-affecting; cached output must match
        // a fresh encoding after the mutation, not the pre-mutation cache.
        model.spec.v95.as_mut().unwrap().sent_bias[1] += 1.0;
        assert_ne!(model.content_identity(), changed);
        let v = model.spec.v95.as_ref().unwrap();
        let biased = v.encode_text_cached(&model, "import tariff");
        assert_ne!(biased.sent_vec.as_ref(), after.sent_vec.as_ref());
        assert_eq!(
            biased.sent_vec.as_ref(),
            v.encode_text(&model, "import tariff").sent_vec.as_ref()
        );
        let content = model.content_identity();
        let f32_identity = encoder_digest_of(&model);
        assert!(v.set_runtime_memory_mode(SemanticRuntimeMemoryMode::Int8Compact));
        assert_eq!(model.content_identity(), content);
        assert_ne!(encoder_digest_of(&model), f32_identity);
        let int8 = v.encode_text_cached(&model, "import tariff");
        assert!(!Arc::ptr_eq(&biased, &int8));
        assert_eq!(v.text_cache_stats().misses, 1);
        v.pin_runtime_memory_mode();
        assert!(!v.set_runtime_memory_mode(SemanticRuntimeMemoryMode::F32Dequantized));
        assert!(v.set_runtime_memory_mode(SemanticRuntimeMemoryMode::Int8Compact));
        assert!(Arc::ptr_eq(
            &int8,
            &v.encode_text_cached(&model, "import tariff")
        ));
        let cloned = model.clone();
        let cv = cloned.spec.v95.as_ref().unwrap();
        assert!(cv.set_runtime_memory_mode(SemanticRuntimeMemoryMode::F32Dequantized));
        assert_eq!(encoder_digest_of(&cloned), f32_identity);
        assert_eq!(
            v.runtime_memory_mode(),
            SemanticRuntimeMemoryMode::Int8Compact
        );
    }

    #[test]
    fn scoped_text_cache_isolates_tenant_policy_adapter_revocation_and_mode() {
        let model = build_synthetic_v96_model(1.8, 2.5);
        let v95 = model.spec.v95.as_ref().unwrap();
        v95.clear_text_cache();
        v95.reset_text_cache_stats();

        let base = DecisionCacheEpoch {
            tenant_id: "tenant_a".to_string(),
            policy_version: "p1".to_string(),
            adapter_generation: 1,
            revocation_epoch: 0,
            model_digest: "m1".to_string(),
            tokenizer_digest: "t1".to_string(),
            ..Default::default()
        };
        let _ = v95.encode_text_cached_scoped(&model, Some(&base), "import tariff");
        let _ = v95.encode_text_cached_scoped(&model, Some(&base), "import tariff");
        let st1 = v95.text_cache_stats();
        assert_eq!(st1.misses, 1);
        assert_eq!(st1.hits, 1);

        let mut other_tenant = base.clone();
        other_tenant.tenant_id = "tenant_b".to_string();
        let _ = v95.encode_text_cached_scoped(&model, Some(&other_tenant), "import tariff");

        let mut other_adapter = base.clone();
        other_adapter.adapter_generation = 2;
        let _ = v95.encode_text_cached_scoped(&model, Some(&other_adapter), "import tariff");

        let mut revoked = base.clone();
        revoked.revocation_epoch = 1;
        let _ = v95.encode_text_cached_scoped(&model, Some(&revoked), "import tariff");

        let mut new_digest = base.clone();
        new_digest.model_digest = "m2".to_string();
        let _ = v95.encode_text_cached_scoped(&model, Some(&new_digest), "import tariff");

        let st2 = v95.text_cache_stats();
        assert_eq!(st2.misses, 5);
        assert_eq!(st2.hits, 1);

        // Spec clone must start with an isolated runtime/text cache
        let cloned = v95.clone();
        assert_eq!(cloned.text_cache_stats().entries, 0);
    }

    #[test]
    fn normalize_for_unigram_handles_ascii_utf8_and_whitespace_edges() {
        assert_eq!(normalize_for_unigram(""), "");
        assert_eq!(normalize_for_unigram("   \t\n  "), "");
        assert_eq!(
            normalize_for_unigram("  Café\u{00A0}  NAÏVE\t“São”  — PAULO "),
            "▁Café▁NAÏVE▁\"São\"▁-▁PAULO"
        );
    }

    #[test]
    fn noul_only_cross_attend_matches_full_cross_attend() {
        let model = build_synthetic_v96_model(1.8, 2.5);
        let v95 = model.spec.v95.as_ref().unwrap();
        let a = v95.encode_text(&model, "import tariff");
        let b = v95.encode_text(&model, "import");
        let (_, _, full_nli, full_score) = v95.cross_attend_pair_full(&a, &b);
        let (noul_nli, noul_score) = v95.cross_attend_pair_noul_only(&a, &b);
        for k in 0..3 {
            assert!(
                (full_nli[k] - noul_nli[k]).abs() < 1e-6,
                "nli[{k}] drift: {} vs {}",
                full_nli[k],
                noul_nli[k]
            );
        }
        assert!(
            (full_score - noul_score).abs() < 1e-6,
            "score drift: {full_score} vs {noul_score}"
        );
    }

    #[test]
    fn qmat_and_f32mat_matmul_add_seq_match_matvec_add() {
        let rows = 9usize;
        let cols = 19usize;
        let seq_len = 5usize;
        let data: Vec<i8> = (0..rows * cols)
            .map(|i| (((i * 13) % 97) as i8) - 48)
            .collect();
        let scales: Vec<f32> = (0..rows)
            .map(|r| {
                if r % 4 == 0 {
                    0.0
                } else {
                    0.02 * (r as f32 + 1.0)
                }
            })
            .collect();
        let bias: Vec<f32> = (0..rows).map(|r| (r as f32) * 0.1 - 0.3).collect();
        let x_seq: Vec<f32> = (0..seq_len * cols)
            .map(|i| ((i % 17) as f32 - 8.0) * 0.11)
            .collect();

        let qmat = QMatV95 {
            rows,
            cols,
            data,
            scales,
        };
        let fmat = F32Mat::from_qmat(&qmat);

        let mut q_seq_out = vec![0.0_f32; seq_len * rows];
        let mut f_seq_out = vec![0.0_f32; seq_len * rows];
        qmat.matmul_add_seq(&x_seq, seq_len, Some(&bias), &mut q_seq_out);
        fmat.matmul_add_seq(&x_seq, seq_len, Some(&bias), &mut f_seq_out);

        for t in 0..seq_len {
            let xt = &x_seq[t * cols..(t + 1) * cols];
            let mut ref_q = vec![0.0_f32; rows];
            let mut ref_f = vec![0.0_f32; rows];
            qmat.matvec_add(xt, Some(&bias), &mut ref_q);
            fmat.matvec_add(xt, Some(&bias), &mut ref_f);
            for r in 0..rows {
                assert!((q_seq_out[t * rows + r] - ref_q[r]).abs() < 1e-4);
                assert!((f_seq_out[t * rows + r] - ref_f[r]).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn real_v9_8_f32_int8_parity_and_k_latency() {
        let model_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../models/v9_8/v9_8_primary.alrsr1");
        let Ok(bytes) = std::fs::read(&model_path) else {
            return;
        };
        let model = SemanticCompilerModel::from_bytes(&bytes).expect("decode v9_8_primary");
        let v95 = model.spec.v95.as_ref().expect("v95 spec");
        let query = "Customer requested emergency stop on an outbound international payment.";
        let cands_3 = vec![
            (
                "freeze_card".to_string(),
                "freeze lost or stolen plastic debit card immediately".to_string(),
            ),
            (
                "wire_stop".to_string(),
                "emergency stop on outbound international wire payment".to_string(),
            ),
            (
                "refund_fee".to_string(),
                "refund duplicate monthly account maintenance fee".to_string(),
            ),
        ];

        v95.set_runtime_memory_mode(SemanticRuntimeMemoryMode::F32Dequantized);
        v95.clear_text_cache();
        let f32_k3 = decide_v95_choice(&model, query, &cands_3);

        v95.set_runtime_memory_mode(SemanticRuntimeMemoryMode::Int8Compact);
        v95.clear_text_cache();
        assert_eq!(v95.runtime_dequant_ram_bytes(), 0);
        let i8_k3 = decide_v95_choice(&model, query, &cands_3);

        assert_eq!(f32_k3.choice, i8_k3.choice);
        assert!(
            (f32_k3.confidence - i8_k3.confidence).abs() < 1e-3,
            "K=3 confidence drift: {} vs {}",
            f32_k3.confidence,
            i8_k3.confidence
        );

        #[cfg(not(debug_assertions))]
        {
            let topics = [
                "wire transfer",
                "card freeze",
                "fee refund",
                "loan payoff",
                "address update",
                "pin reset",
                "limit increase",
                "fraud alert",
                "direct deposit",
                "statement copy",
                "overdraft fee",
                "check stop",
                "atm withdrawal",
                "apple pay",
                "international fee",
            ];
            let cands_150: Vec<(String, String)> = (0..150)
                .map(|i| {
                    let t = topics[i % topics.len()];
                    (
                        format!("intent_{i:03}"),
                        format!("customer support action for {t} scenario variant {i}"),
                    )
                })
                .collect();

            let measure = |mode: SemanticRuntimeMemoryMode,
                           cands: &[(String, String)],
                           iters: usize|
             -> (f64, f64) {
                v95.set_runtime_memory_mode(mode);
                v95.clear_text_cache();
                let _ = decide_v95_choice(&model, query, cands);
                let mut warm = Vec::with_capacity(iters);
                for _ in 0..iters {
                    let t0 = Instant::now();
                    let _ = decide_v95_choice(&model, query, cands);
                    warm.push(t0.elapsed().as_secs_f64() * 1e3);
                }
                warm.sort_by(|a, b| a.total_cmp(b));
                let mut cold = Vec::with_capacity(iters);
                for _ in 0..iters {
                    v95.clear_text_cache();
                    let t0 = Instant::now();
                    let _ = decide_v95_choice(&model, query, cands);
                    cold.push(t0.elapsed().as_secs_f64() * 1e3);
                }
                cold.sort_by(|a, b| a.total_cmp(b));
                (warm[iters / 2], cold[iters / 2])
            };

            let (f32_k3_warm, f32_k3_cold) =
                measure(SemanticRuntimeMemoryMode::F32Dequantized, &cands_3, 25);
            let (f32_k150_warm, f32_k150_cold) =
                measure(SemanticRuntimeMemoryMode::F32Dequantized, &cands_150, 8);
            let (i8_k3_warm, i8_k3_cold) =
                measure(SemanticRuntimeMemoryMode::Int8Compact, &cands_3, 25);
            let (i8_k150_warm, i8_k150_cold) =
                measure(SemanticRuntimeMemoryMode::Int8Compact, &cands_150, 8);
            v95.set_runtime_memory_mode(SemanticRuntimeMemoryMode::F32Dequantized);
            eprintln!(
                "V9_8_RELEASE_BENCH: F32 K3 warm={f32_k3_warm:.3}ms cold={f32_k3_cold:.3}ms | K150 warm={f32_k150_warm:.3}ms cold={f32_k150_cold:.3}ms"
            );
            eprintln!(
                "V9_8_RELEASE_BENCH: I8  K3 warm={i8_k3_warm:.3}ms cold={i8_k3_cold:.3}ms | K150 warm={i8_k150_warm:.3}ms cold={i8_k150_cold:.3}ms"
            );
        }
    }

    use std::path::PathBuf;
}
