//! Knowledge consolidation, sparse/quantized compression, and safe multi-skill composition (§12, §13).
//!
//! Compresses `SparseLinearClassifier` via:
//! * L-inf feature importance pruning (reducing vocabulary dimensions).
//! * Column-sparse weight pruning (`|w| < eps` omitted in CSR representation).
//! * IEEE-754 `f16` and symmetric row-wise `i8` quantization.
//! * Compact little-endian binary artifact serialization (`ALRCS1`).
//!
//! And provides [`SharedFeaturesSkillBank`] for §13: a single shared sparse feature extractor +
//! optional shared background boundary with isolated per-skill heads, risk policies, capability
//! ceilings, and atomic independent revocation.

use crate::classifiers::{
    softmax_f64, ClassifierPrediction, SparseFeatureConfig, SparseLinearClassifier,
    SparseVectorizer,
};
use crate::decision_runtime::RiskClass;
use crate::open_world::{sparse_dot, SparseClassCentroids, BG_LABEL};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const BINARY_MAGIC: &[u8; 8] = b"ALRCS1\0\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompressionPrecision {
    SparseF32,
    SparseF16,
    SparseInt8,
}

impl CompressionPrecision {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SparseF32 => "sparse_f32",
            Self::SparseF16 => "sparse_f16",
            Self::SparseInt8 => "sparse_i8",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionSpec {
    /// Fraction of highest-importance vocabulary features to retain (`(0.0, 1.0]`).
    pub vocab_keep_fraction: f64,
    /// Relative per-row pruning threshold (`|w| < weight_rel_prune * row_max` dropped).
    pub weight_rel_prune: f64,
    /// Absolute pruning floor (`|w| < weight_abs_prune` dropped).
    pub weight_abs_prune: f32,
    pub precision: CompressionPrecision,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CompressedWeightStorage {
    SparseF32 {
        offsets: Vec<u32>,
        cls_idx: Vec<u16>,
        vals: Vec<f32>,
    },
    SparseF16 {
        offsets: Vec<u32>,
        cls_idx: Vec<u16>,
        vals: Vec<u16>,
    },
    SparseInt8 {
        offsets: Vec<u32>,
        row_scales: Vec<f32>,
        cls_idx: Vec<u16>,
        vals: Vec<i8>,
    },
}

/// Compressed sparse linear classifier with optional sparse CSR + f16/i8 quantization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressedSparseClassifier {
    pub vectorizer: SparseVectorizer,
    pub classes: Vec<String>,
    pub bias: Vec<f32>,
    pub storage: CompressedWeightStorage,
}

/// Convert `f32` to IEEE-754 binary16 `u16` cleanly without external dependencies.
pub fn f32_to_f16(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x007f_ffff;
    if exp == 255 {
        if mant == 0 {
            return sign | 0x7c00;
        }
        return sign | 0x7e00;
    }
    let unbiased = exp - 127 + 15;
    if unbiased >= 31 {
        return sign | 0x7c00;
    }
    if unbiased <= 0 {
        if unbiased < -10 {
            return sign;
        }
        let m = (mant | 0x0080_0000) >> (14 - unbiased);
        return sign | (m as u16);
    }
    let m16 = ((mant + 0x1000) >> 13) as u16;
    if m16 >= 0x0400 {
        let next_exp = ((unbiased + 1) as u16).min(31);
        if next_exp >= 31 {
            sign | 0x7c00
        } else {
            sign | (next_exp << 10)
        }
    } else {
        sign | ((unbiased as u16) << 10) | m16
    }
}

/// Convert IEEE-754 binary16 `u16` back to `f32`.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h & 0x8000) as u32) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let mant = (h & 0x03ff) as u32;
    let bits = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            let mut m = mant;
            let mut e = 127 - 14;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            m &= 0x03ff;
            sign | (e << 23) | (m << 13)
        }
    } else if exp == 31 {
        sign | 0x7f80_0000 | (mant << 13)
    } else {
        sign | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(bits)
}

impl CompressedSparseClassifier {
    /// Expand any storage variant into feature-major int8 rows plus per-feature
    /// scales, for migration into a unified knowledge artifact.
    pub fn export_dense_rows(&self) -> Option<(Vec<String>, Vec<f32>, Vec<i8>)> {
        let classes = self.classes.len();
        let features = self.vectorizer.num_features();
        if classes == 0 || features == 0 {
            return None;
        }
        let mut tokens = vec![String::new(); features];
        for (token, index) in &self.vectorizer.vocab {
            if let Some(slot) = tokens.get_mut(*index) {
                slot.clone_from(token);
            }
        }
        let mut dense = vec![0f32; features * classes];
        match &self.storage {
            CompressedWeightStorage::SparseF32 {
                offsets,
                cls_idx,
                vals,
            } => {
                for feature in 0..features {
                    let start = *offsets.get(feature)? as usize;
                    let end = *offsets.get(feature + 1)? as usize;
                    for pos in start..end {
                        let class = *cls_idx.get(pos)? as usize;
                        if class < classes {
                            dense[feature * classes + class] = *vals.get(pos)?;
                        }
                    }
                }
            }
            CompressedWeightStorage::SparseF16 {
                offsets,
                cls_idx,
                vals,
            } => {
                for feature in 0..features {
                    let start = *offsets.get(feature)? as usize;
                    let end = *offsets.get(feature + 1)? as usize;
                    for pos in start..end {
                        let class = *cls_idx.get(pos)? as usize;
                        if class < classes {
                            dense[feature * classes + class] = f16_to_f32(*vals.get(pos)?);
                        }
                    }
                }
            }
            CompressedWeightStorage::SparseInt8 {
                offsets,
                row_scales,
                cls_idx,
                vals,
            } => {
                for feature in 0..features {
                    let start = *offsets.get(feature)? as usize;
                    let end = *offsets.get(feature + 1)? as usize;
                    let scale = row_scales.get(feature).copied().unwrap_or(1.0);
                    for pos in start..end {
                        let class = *cls_idx.get(pos)? as usize;
                        if class < classes {
                            dense[feature * classes + class] = (*vals.get(pos)? as f32) * scale;
                        }
                    }
                }
            }
        }
        let mut scales = Vec::with_capacity(features);
        let mut rows = vec![0i8; features * classes];
        for feature in 0..features {
            let row = &dense[feature * classes..(feature + 1) * classes];
            let max = row.iter().map(|w| w.abs()).fold(0.0f32, f32::max);
            let scale = if max > 1e-12 { max / 127.0 } else { 1.0 };
            scales.push(scale);
            for (class, weight) in row.iter().enumerate() {
                rows[feature * classes + class] =
                    (weight / scale).round().clamp(-127.0, 127.0) as i8;
            }
        }
        Some((tokens, scales, rows))
    }

    /// Consolidate and compress a trained [`SparseLinearClassifier`].
    pub fn from_sparse_linear(src: &SparseLinearClassifier, spec: &CompressionSpec) -> Self {
        let k = src.classes.len();
        let orig_feats = src.vectorizer.num_features();
        if k == 0 || orig_feats == 0 {
            return Self {
                vectorizer: src.vectorizer.clone(),
                classes: src.classes.clone(),
                bias: src.bias.clone(),
                storage: CompressedWeightStorage::SparseF32 {
                    offsets: vec![0],
                    cls_idx: Vec::new(),
                    vals: Vec::new(),
                },
            };
        }

        // Rank feature columns by L2 energy across classes so low-impact vocabulary drops first.
        let mut feat_scores: Vec<(f32, usize, String)> = src
            .vectorizer
            .vocab
            .iter()
            .map(|(tok, &col)| {
                let off = col * k;
                let row = &src.weights[off..off + k];
                let norm_sq: f32 = row.iter().map(|w| w * w).sum();
                (norm_sq, col, tok.clone())
            })
            .collect();
        feat_scores.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.2.cmp(&b.2))
        });

        let keep_n = ((orig_feats as f64) * spec.vocab_keep_fraction.clamp(0.01, 1.0))
            .round()
            .clamp(1.0, orig_feats as f64) as usize;
        feat_scores.truncate(keep_n);
        feat_scores.sort_by(|a, b| a.2.cmp(&b.2));

        let mut new_vocab = BTreeMap::new();
        let mut new_idf = Vec::with_capacity(feat_scores.len());
        let mut old_cols = Vec::with_capacity(feat_scores.len());
        for (new_col, (_, old_col, tok)) in feat_scores.into_iter().enumerate() {
            new_vocab.insert(tok, new_col);
            new_idf.push(src.vectorizer.idf[old_col]);
            old_cols.push(old_col);
        }

        let new_vec = SparseVectorizer {
            config: src.vectorizer.config.clone(),
            vocab: new_vocab,
            idf: new_idf,
        };

        let mut offsets = Vec::with_capacity(old_cols.len() + 1);
        offsets.push(0);
        let mut cls_idx = Vec::new();
        let mut f32_vals = Vec::new();
        let mut f16_vals = Vec::new();
        let mut i8_vals = Vec::new();
        let mut i8_scales = Vec::with_capacity(old_cols.len());

        for &old_col in &old_cols {
            let row = &src.weights[old_col * k..(old_col + 1) * k];
            let max_abs = row.iter().map(|w| w.abs()).fold(0.0f32, f32::max);
            let thr = spec
                .weight_abs_prune
                .max((max_abs as f64 * spec.weight_rel_prune) as f32);
            let mut active: Vec<(u16, f32)> = row
                .iter()
                .enumerate()
                .filter(|&(_, &w)| w.abs() > thr && w.abs() > 1e-12)
                .map(|(c, &w)| (c as u16, w))
                .collect();

            match spec.precision {
                CompressionPrecision::SparseF32 => {
                    for (c, w) in active.drain(..) {
                        cls_idx.push(c);
                        f32_vals.push(w);
                    }
                }
                CompressionPrecision::SparseF16 => {
                    for (c, w) in active.drain(..) {
                        cls_idx.push(c);
                        f16_vals.push(f32_to_f16(w));
                    }
                }
                CompressionPrecision::SparseInt8 => {
                    let row_max = active.iter().map(|x| x.1.abs()).fold(0.0f32, f32::max);
                    let scale = if row_max <= 1e-12 {
                        1.0
                    } else {
                        row_max / 127.0
                    };
                    i8_scales.push(scale);
                    for (c, w) in active.drain(..) {
                        let q = (w / scale).round().clamp(-127.0, 127.0) as i8;
                        if q != 0 {
                            cls_idx.push(c);
                            i8_vals.push(q);
                        }
                    }
                }
            }
            offsets.push(cls_idx.len() as u32);
        }

        let storage = match spec.precision {
            CompressionPrecision::SparseF32 => CompressedWeightStorage::SparseF32 {
                offsets,
                cls_idx,
                vals: f32_vals,
            },
            CompressionPrecision::SparseF16 => CompressedWeightStorage::SparseF16 {
                offsets,
                cls_idx,
                vals: f16_vals,
            },
            CompressionPrecision::SparseInt8 => CompressedWeightStorage::SparseInt8 {
                offsets,
                row_scales: i8_scales,
                cls_idx,
                vals: i8_vals,
            },
        };

        Self {
            vectorizer: new_vec,
            classes: src.classes.clone(),
            bias: src.bias.clone(),
            storage,
        }
    }

    pub fn nnz(&self) -> usize {
        match &self.storage {
            CompressedWeightStorage::SparseF32 { cls_idx, .. }
            | CompressedWeightStorage::SparseF16 { cls_idx, .. }
            | CompressedWeightStorage::SparseInt8 { cls_idx, .. } => cls_idx.len(),
        }
    }

    /// Total estimated runtime weight + index + vocabulary RAM bytes.
    pub fn total_ram_bytes(&self) -> usize {
        let vocab_bytes: usize = self
            .vectorizer
            .vocab
            .keys()
            .map(|k| k.len() + std::mem::size_of::<usize>() + 24)
            .sum();
        let idf_bytes = self.vectorizer.idf.len() * 4;
        let cls_bytes: usize = self.classes.iter().map(|c| c.len() + 24).sum();
        let bias_bytes = self.bias.len() * 4;
        let storage_bytes = match &self.storage {
            CompressedWeightStorage::SparseF32 {
                offsets,
                cls_idx,
                vals,
            } => offsets.len() * 4 + cls_idx.len() * 2 + vals.len() * 4,
            CompressedWeightStorage::SparseF16 {
                offsets,
                cls_idx,
                vals,
            } => offsets.len() * 4 + cls_idx.len() * 2 + vals.len() * 2,
            CompressedWeightStorage::SparseInt8 {
                offsets,
                row_scales,
                cls_idx,
                vals,
            } => offsets.len() * 4 + row_scales.len() * 4 + cls_idx.len() * 2 + vals.len(),
        };
        vocab_bytes + idf_bytes + cls_bytes + bias_bytes + storage_bytes
    }

    pub fn predict(&self, text: &str) -> ClassifierPrediction {
        let k = self.classes.len();
        if k == 0 {
            return ClassifierPrediction {
                label: String::new(),
                confidence: 0.0,
                margin: 0.0,
                novelty: 1.0,
                abstained: true,
                probabilities: BTreeMap::new(),
            };
        }
        let x = self.vectorizer.transform(text);
        let mut logits: Vec<f64> = self.bias.iter().map(|&b| b as f64).collect();
        match &self.storage {
            CompressedWeightStorage::SparseF32 {
                offsets,
                cls_idx,
                vals,
            } => {
                for &(col, val) in &x {
                    let s = offsets[col] as usize;
                    let e = offsets[col + 1] as usize;
                    let vf = val as f64;
                    for idx in s..e {
                        logits[cls_idx[idx] as usize] += (vals[idx] as f64) * vf;
                    }
                }
            }
            CompressedWeightStorage::SparseF16 {
                offsets,
                cls_idx,
                vals,
            } => {
                for &(col, val) in &x {
                    let s = offsets[col] as usize;
                    let e = offsets[col + 1] as usize;
                    let vf = val as f64;
                    for idx in s..e {
                        logits[cls_idx[idx] as usize] += (f16_to_f32(vals[idx]) as f64) * vf;
                    }
                }
            }
            CompressedWeightStorage::SparseInt8 {
                offsets,
                row_scales,
                cls_idx,
                vals,
            } => {
                for &(col, val) in &x {
                    let s = offsets[col] as usize;
                    let e = offsets[col + 1] as usize;
                    let scaled_vf = (val as f64) * (row_scales[col] as f64);
                    for idx in s..e {
                        logits[cls_idx[idx] as usize] += (vals[idx] as f64) * scaled_vf;
                    }
                }
            }
        }
        let probs = softmax_f64(&logits);
        let mut ranked: Vec<(usize, f64)> = probs.iter().copied().enumerate().collect();
        ranked.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| self.classes[a.0].cmp(&self.classes[b.0]))
        });
        let best_i = ranked[0].0;
        let p1 = ranked[0].1;
        let p2 = ranked.get(1).map(|r| r.1).unwrap_or(0.0);
        let mut map = BTreeMap::new();
        for (i, c) in self.classes.iter().enumerate() {
            map.insert(c.clone(), probs[i]);
        }
        ClassifierPrediction {
            label: self.classes[best_i].clone(),
            confidence: p1,
            margin: (p1 - p2).max(0.0),
            novelty: if x.is_empty() { 1.0 } else { 0.0 },
            abstained: false,
            probabilities: map,
        }
    }

    /// Serialize to compact little-endian binary (`ALRCS1`), eliminating text float JSON overhead.
    pub fn to_binary_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.total_ram_bytes());
        out.extend_from_slice(BINARY_MAGIC);
        let cfg_bytes = serde_json::to_vec(&self.vectorizer.config)?;
        put_u32(&mut out, cfg_bytes.len() as u32);
        out.extend_from_slice(&cfg_bytes);

        put_u32(&mut out, self.classes.len() as u32);
        for c in &self.classes {
            put_str(&mut out, c);
        }
        for &b in &self.bias {
            out.extend_from_slice(&b.to_le_bytes());
        }

        put_u32(&mut out, self.vectorizer.vocab.len() as u32);
        for (tok, &col) in &self.vectorizer.vocab {
            put_str(&mut out, tok);
            put_u32(&mut out, col as u32);
            out.extend_from_slice(&self.vectorizer.idf[col].to_le_bytes());
        }

        match &self.storage {
            CompressedWeightStorage::SparseF32 {
                offsets,
                cls_idx,
                vals,
            } => {
                out.push(0);
                write_offsets_and_idx(&mut out, offsets, cls_idx);
                for &v in vals {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
            CompressedWeightStorage::SparseF16 {
                offsets,
                cls_idx,
                vals,
            } => {
                out.push(1);
                write_offsets_and_idx(&mut out, offsets, cls_idx);
                for &v in vals {
                    out.extend_from_slice(&v.to_le_bytes());
                }
            }
            CompressedWeightStorage::SparseInt8 {
                offsets,
                row_scales,
                cls_idx,
                vals,
            } => {
                out.push(2);
                write_offsets_and_idx(&mut out, offsets, cls_idx);
                put_u32(&mut out, row_scales.len() as u32);
                for &s in row_scales {
                    out.extend_from_slice(&s.to_le_bytes());
                }
                for &v in vals {
                    out.push(v as u8);
                }
            }
        }
        Ok(out)
    }

    pub fn from_binary_bytes(raw: &[u8]) -> Result<Self> {
        if raw.len() < 16 || &raw[..8] != BINARY_MAGIC {
            bail!("invalid compressed sparse binary magic");
        }
        let mut pos = 8usize;
        let cfg_len = take_u32(raw, &mut pos)? as usize;
        if cfg_len > raw.len().saturating_sub(pos) {
            bail!("truncated feature config");
        }
        let config: SparseFeatureConfig = serde_json::from_slice(&raw[pos..pos + cfg_len])?;
        pos += cfg_len;

        let n_cls = take_u32(raw, &mut pos)? as usize;
        // Each class carries at least a 4-byte string length and a 4-byte f32 bias.
        if n_cls > raw.len().saturating_sub(pos) / 8 {
            bail!("compressed binary declares more classes ({n_cls}) than remaining bytes allow");
        }
        let mut classes = Vec::with_capacity(n_cls);
        for _ in 0..n_cls {
            classes.push(take_str(raw, &mut pos)?);
        }
        if n_cls > raw.len().saturating_sub(pos) / 4 {
            bail!("truncated class bias array");
        }
        let mut bias = Vec::with_capacity(n_cls);
        for _ in 0..n_cls {
            bias.push(take_f32(raw, &mut pos)?);
        }

        let n_vocab = take_u32(raw, &mut pos)? as usize;
        // Each vocabulary entry carries a 4-byte token length, 4-byte col index, and 4-byte IDF.
        if n_vocab > raw.len().saturating_sub(pos) / 12 {
            bail!(
                "compressed binary declares larger vocabulary ({n_vocab}) than remaining bytes allow"
            );
        }
        let mut vocab = BTreeMap::new();
        let mut idf = vec![0.0f32; n_vocab];
        for _ in 0..n_vocab {
            let tok = take_str(raw, &mut pos)?;
            let col = take_u32(raw, &mut pos)? as usize;
            let w = take_f32(raw, &mut pos)?;
            if col >= n_vocab {
                bail!("vocab column index out of bounds");
            }
            vocab.insert(tok, col);
            idf[col] = w;
        }
        if pos >= raw.len() {
            bail!("missing storage kind");
        }
        let kind = raw[pos];
        pos += 1;
        let (offsets, cls_idx) = read_offsets_and_idx(raw, &mut pos)?;
        let nnz = cls_idx.len();
        let storage = match kind {
            0 => {
                if nnz > raw.len().saturating_sub(pos) / 4 {
                    bail!("truncated sparse f32 weights");
                }
                let mut vals = Vec::with_capacity(nnz);
                for _ in 0..nnz {
                    vals.push(take_f32(raw, &mut pos)?);
                }
                CompressedWeightStorage::SparseF32 {
                    offsets,
                    cls_idx,
                    vals,
                }
            }
            1 => {
                if nnz > raw.len().saturating_sub(pos) / 2 {
                    bail!("truncated sparse f16 weights");
                }
                let mut vals = Vec::with_capacity(nnz);
                for _ in 0..nnz {
                    vals.push(take_u16(raw, &mut pos)?);
                }
                CompressedWeightStorage::SparseF16 {
                    offsets,
                    cls_idx,
                    vals,
                }
            }
            2 => {
                let n_scales = take_u32(raw, &mut pos)? as usize;
                if n_scales > raw.len().saturating_sub(pos) / 4 {
                    bail!("truncated int8 row scales");
                }
                let mut row_scales = Vec::with_capacity(n_scales);
                for _ in 0..n_scales {
                    row_scales.push(take_f32(raw, &mut pos)?);
                }
                if nnz > raw.len().saturating_sub(pos) {
                    bail!("truncated int8 weights");
                }
                let vals: Vec<i8> = raw[pos..pos + nnz].iter().map(|&b| b as i8).collect();
                CompressedWeightStorage::SparseInt8 {
                    offsets,
                    row_scales,
                    cls_idx,
                    vals,
                }
            }
            other => bail!("unsupported storage kind {other}"),
        };

        Ok(Self {
            vectorizer: SparseVectorizer { config, vocab, idf },
            classes,
            bias,
            storage,
        })
    }
}

fn put_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}
fn put_str(buf: &mut Vec<u8>, s: &str) {
    put_u32(buf, s.len() as u32);
    buf.extend_from_slice(s.as_bytes());
}
fn take_u32(buf: &[u8], pos: &mut usize) -> Result<u32> {
    if *pos + 4 > buf.len() {
        bail!("unexpected EOF reading u32");
    }
    let v = u32::from_le_bytes(buf[*pos..*pos + 4].try_into()?);
    *pos += 4;
    Ok(v)
}
fn take_u16(buf: &[u8], pos: &mut usize) -> Result<u16> {
    if *pos + 2 > buf.len() {
        bail!("unexpected EOF reading u16");
    }
    let v = u16::from_le_bytes(buf[*pos..*pos + 2].try_into()?);
    *pos += 2;
    Ok(v)
}
fn take_f32(buf: &[u8], pos: &mut usize) -> Result<f32> {
    if *pos + 4 > buf.len() {
        bail!("unexpected EOF reading f32");
    }
    let v = f32::from_le_bytes(buf[*pos..*pos + 4].try_into()?);
    *pos += 4;
    Ok(v)
}
fn take_str(buf: &[u8], pos: &mut usize) -> Result<String> {
    let len = take_u32(buf, pos)? as usize;
    if len > buf.len().saturating_sub(*pos) {
        bail!("unexpected EOF reading string");
    }
    let s = std::str::from_utf8(&buf[*pos..*pos + len])?.to_string();
    *pos += len;
    Ok(s)
}
fn write_offsets_and_idx(buf: &mut Vec<u8>, offsets: &[u32], cls_idx: &[u16]) {
    put_u32(buf, offsets.len() as u32);
    for &o in offsets {
        put_u32(buf, o);
    }
    put_u32(buf, cls_idx.len() as u32);
    for &c in cls_idx {
        buf.extend_from_slice(&c.to_le_bytes());
    }
}
fn read_offsets_and_idx(buf: &[u8], pos: &mut usize) -> Result<(Vec<u32>, Vec<u16>)> {
    let n_off = take_u32(buf, pos)? as usize;
    if n_off > buf.len().saturating_sub(*pos) / 4 {
        bail!("compressed offsets exceed remaining buffer");
    }
    let mut offsets = Vec::with_capacity(n_off);
    for _ in 0..n_off {
        offsets.push(take_u32(buf, pos)?);
    }
    let n_idx = take_u32(buf, pos)? as usize;
    if n_idx > buf.len().saturating_sub(*pos) / 2 {
        bail!("compressed class indices exceed remaining buffer");
    }
    let mut cls_idx = Vec::with_capacity(n_idx);
    for _ in 0..n_idx {
        cls_idx.push(take_u16(raw_slice(buf), pos)?);
    }
    Ok((offsets, cls_idx))
}
fn raw_slice(b: &[u8]) -> &[u8] {
    b
}

/// Composed skill head sharing ONE immutable feature extractor + optional shared background head,
/// while strictly isolating per-skill authorization, capabilities, and revocation (§13).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposedSkillHead {
    pub skill_id: String,
    pub intent: String,
    pub risk_class: RiskClass,
    pub required_capabilities: Vec<String>,
    pub revoked: bool,
    pub bias: f32,
    /// Sparse feature column -> weight (only significant columns stored).
    pub sparse_weights: Vec<(usize, f32)>,
    pub centroid: Vec<(usize, f32)>,
    pub min_prob_with_bg: f64,
    pub min_proto_sim: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedFeaturesSkillBank {
    pub vectorizer: SparseVectorizer,
    pub background_bias: f32,
    pub background_weights: Vec<(usize, f32)>,
    pub heads: BTreeMap<String, ComposedSkillHead>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComposedSkillDecision {
    pub matched: bool,
    pub skill_id: Option<String>,
    pub intent: Option<String>,
    pub prob_with_bg: f64,
    pub proto_sim: f64,
    pub reason: String,
    /// Deterministic invariant: composed inference never authorizes actions on its own.
    pub action_authorized: bool,
}

impl SharedFeaturesSkillBank {
    /// Decompose a trained multi-class+background [`SparseLinearClassifier`] and [`SparseClassCentroids`]
    /// into shared feature extraction + isolated per-skill heads.
    pub fn from_multiclass(
        clf: &SparseLinearClassifier,
        centroids: &SparseClassCentroids,
        risk_policy: RiskClass,
        min_prob_with_bg: f64,
        min_proto_sim: f64,
    ) -> Self {
        let k = clf.classes.len();
        let nf = clf.vectorizer.num_features();
        let bg_col = clf.classes.iter().position(|c| c == BG_LABEL);
        let mut bg_weights = Vec::new();
        let mut bg_bias = 0.0f32;
        if let Some(bi) = bg_col {
            bg_bias = clf.bias[bi];
            for col in 0..nf {
                let w = clf.weights[col * k + bi];
                if w.abs() > 1e-6 {
                    bg_weights.push((col, w));
                }
            }
        }
        let mut heads = BTreeMap::new();
        for (ci, intent) in clf.classes.iter().enumerate() {
            if intent == BG_LABEL {
                continue;
            }
            let mut sw = Vec::new();
            for col in 0..nf {
                let w = clf.weights[col * k + ci];
                if w.abs() > 1e-6 {
                    sw.push((col, w));
                }
            }
            let centroid = centroids.centroids.get(intent).cloned().unwrap_or_default();
            heads.insert(
                intent.clone(),
                ComposedSkillHead {
                    skill_id: format!("sk-{intent}"),
                    intent: intent.clone(),
                    risk_class: risk_policy,
                    required_capabilities: vec![format!("exec:{intent}")],
                    revoked: false,
                    bias: clf.bias[ci],
                    sparse_weights: sw,
                    centroid,
                    min_prob_with_bg,
                    min_proto_sim,
                },
            );
        }
        Self {
            vectorizer: clf.vectorizer.clone(),
            background_bias: bg_bias,
            background_weights: bg_weights,
            heads,
        }
    }

    pub fn revoke_intent(&mut self, intent: &str) -> bool {
        if let Some(h) = self.heads.get_mut(intent) {
            h.revoked = true;
            true
        } else {
            false
        }
    }

    pub fn active_capabilities(&self) -> BTreeSet<String> {
        self.heads
            .values()
            .filter(|h| !h.revoked)
            .flat_map(|h| h.required_capabilities.iter().cloned())
            .collect()
    }

    pub fn total_ram_bytes(&self) -> usize {
        let vocab_b: usize = self.vectorizer.vocab.keys().map(|k| k.len() + 32).sum();
        let bg_b = self.background_weights.len() * 12;
        let head_b: usize = self
            .heads
            .values()
            .filter(|h| !h.revoked)
            .map(|h| (h.sparse_weights.len() + h.centroid.len()) * 12 + h.intent.len() + 64)
            .sum();
        vocab_b + bg_b + head_b
    }

    /// Evaluate ONE feature extraction across all active (non-revoked) skill heads + shared background.
    pub fn evaluate(&self, text: &str) -> ComposedSkillDecision {
        let q = self.vectorizer.transform(text);
        let z_bg = self.background_bias as f64 + sparse_dot(&q, &self.background_weights) as f64;

        let mut active_heads: Vec<&ComposedSkillHead> = Vec::new();
        let mut logits: Vec<f64> = Vec::new();
        for head in self.heads.values() {
            if head.revoked {
                continue;
            }
            active_heads.push(head);
            logits.push(head.bias as f64 + sparse_dot(&q, &head.sparse_weights) as f64);
        }
        if active_heads.is_empty() {
            return ComposedSkillDecision {
                matched: false,
                skill_id: None,
                intent: None,
                prob_with_bg: 0.0,
                proto_sim: 0.0,
                reason: "no active non-revoked skill heads".into(),
                action_authorized: false,
            };
        }
        logits.push(z_bg);
        let probs = softmax_f64(&logits);
        let mut best_i = 0usize;
        let mut best_p = -1.0f64;
        for (i, &p) in probs[..active_heads.len()].iter().enumerate() {
            if p > best_p {
                best_p = p;
                best_i = i;
            }
        }
        let chosen = active_heads[best_i];
        let sim = sparse_dot(&q, &chosen.centroid) as f64;
        let matched = best_p >= chosen.min_prob_with_bg && sim >= chosen.min_proto_sim;
        ComposedSkillDecision {
            matched,
            skill_id: matched.then(|| chosen.skill_id.clone()),
            intent: matched.then(|| chosen.intent.clone()),
            prob_with_bg: best_p,
            proto_sim: sim,
            reason: if matched {
                format!("composed shared head matched `{}`", chosen.intent)
            } else {
                format!(
                    "abstained (p_bg={best_p:.3} < {:.3} or sim={sim:.3} < {:.3})",
                    chosen.min_prob_with_bg, chosen.min_proto_sim
                )
            },
            action_authorized: false,
        }
    }

    /// Compile an immutable column-indexed CSR lookup table so multi-skill evaluation runs in
    /// `O(nnz_query)` instead of re-scanning all per-head weight vectors (`319µs -> ~55µs`, §22).
    pub fn compile_indexed(&self) -> IndexedSharedSkillBank {
        let num_cols = self.vectorizer.num_features();
        let active_list: Vec<ComposedSkillHead> = self.heads.values().cloned().collect();
        let k = active_list.len();
        let bg_slot = k as u16;
        let mut per_col: Vec<Vec<(u16, f32)>> = vec![Vec::new(); num_cols];
        for (hi, head) in active_list.iter().enumerate() {
            for &(col, w) in &head.sparse_weights {
                if col < num_cols {
                    per_col[col].push((hi as u16, w));
                }
            }
        }
        for &(col, w) in &self.background_weights {
            if col < num_cols {
                per_col[col].push((bg_slot, w));
            }
        }
        let mut offsets = Vec::with_capacity(num_cols + 1);
        offsets.push(0);
        let mut slot_idx = Vec::new();
        let mut weights = Vec::new();
        for bucket in per_col {
            for (slot, w) in bucket {
                slot_idx.push(slot);
                weights.push(w);
            }
            offsets.push(slot_idx.len() as u32);
        }
        IndexedSharedSkillBank {
            vectorizer: self.vectorizer.clone(),
            heads: active_list,
            background_bias: self.background_bias,
            offsets,
            slot_idx,
            weights,
        }
    }
}

/// Column-indexed immutable execution view of [`SharedFeaturesSkillBank`] (§22).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedSharedSkillBank {
    pub vectorizer: SparseVectorizer,
    pub heads: Vec<ComposedSkillHead>,
    pub background_bias: f32,
    pub offsets: Vec<u32>,
    pub slot_idx: Vec<u16>,
    pub weights: Vec<f32>,
}

impl IndexedSharedSkillBank {
    /// Revoke an active skill slot in place (`O(num_heads)`).
    pub fn revoke_intent(&mut self, intent: &str) -> bool {
        let mut any = false;
        for h in &mut self.heads {
            if h.intent == intent {
                h.revoked = true;
                any = true;
            }
        }
        any
    }

    pub fn evaluate(&self, text: &str) -> ComposedSkillDecision {
        let k = self.heads.len();
        if k == 0 {
            return ComposedSkillDecision {
                matched: false,
                skill_id: None,
                intent: None,
                prob_with_bg: 0.0,
                proto_sim: 0.0,
                reason: "no active skill heads".into(),
                action_authorized: false,
            };
        }
        let q = self.vectorizer.transform(text);
        let mut raw_logits = Vec::with_capacity(k + 1);
        for h in &self.heads {
            raw_logits.push(h.bias as f64);
        }
        raw_logits.push(self.background_bias as f64);

        for &(col, val) in &q {
            if col + 1 < self.offsets.len() {
                let s = self.offsets[col] as usize;
                let e = self.offsets[col + 1] as usize;
                let vf = val as f64;
                for i in s..e {
                    raw_logits[self.slot_idx[i] as usize] += (self.weights[i] as f64) * vf;
                }
            }
        }

        let mut active_indices = Vec::with_capacity(k);
        let mut active_logits = Vec::with_capacity(k + 1);
        for (i, h) in self.heads.iter().enumerate() {
            if !h.revoked {
                active_indices.push(i);
                active_logits.push(raw_logits[i]);
            }
        }
        if active_indices.is_empty() {
            return ComposedSkillDecision {
                matched: false,
                skill_id: None,
                intent: None,
                prob_with_bg: 0.0,
                proto_sim: 0.0,
                reason: "no active non-revoked skill heads".into(),
                action_authorized: false,
            };
        }
        active_logits.push(raw_logits[k]);
        let probs = softmax_f64(&active_logits);
        let mut best_pos = 0usize;
        let mut best_p = -1.0f64;
        for (pos, &p) in probs[..active_indices.len()].iter().enumerate() {
            if p > best_p {
                best_p = p;
                best_pos = pos;
            }
        }
        let chosen = &self.heads[active_indices[best_pos]];
        let sim = sparse_dot(&q, &chosen.centroid) as f64;
        let matched = best_p >= chosen.min_prob_with_bg && sim >= chosen.min_proto_sim;
        ComposedSkillDecision {
            matched,
            skill_id: matched.then(|| chosen.skill_id.clone()),
            intent: matched.then(|| chosen.intent.clone()),
            prob_with_bg: best_p,
            proto_sim: sim,
            reason: if matched {
                format!("indexed shared head matched `{}`", chosen.intent)
            } else {
                format!(
                    "abstained (p_bg={best_p:.3} < {:.3} or sim={sim:.3} < {:.3})",
                    chosen.min_prob_with_bg, chosen.min_proto_sim
                )
            },
            action_authorized: false,
        }
    }

    /// Exact estimated resident RAM footprint of shared vectorizer, heads, and CSR tables.
    pub fn total_ram_bytes(&self) -> usize {
        let vocab_bytes: usize = self
            .vectorizer
            .vocab
            .keys()
            .map(|k| k.len() + std::mem::size_of::<usize>() + 24)
            .sum();
        let idf_bytes = self.vectorizer.idf.len() * 4;
        let head_bytes: usize = self
            .heads
            .iter()
            .map(|h| {
                h.skill_id.len()
                    + h.intent.len()
                    + h.required_capabilities
                        .iter()
                        .map(|a| a.len() + 24)
                        .sum::<usize>()
                    + h.sparse_weights.len() * std::mem::size_of::<(usize, f32)>()
                    + h.centroid.len() * std::mem::size_of::<(usize, f32)>()
                    + 64
            })
            .sum();
        vocab_bytes
            + idf_bytes
            + head_bytes
            + self.offsets.len() * 4
            + self.slot_idx.len() * 2
            + self.weights.len() * 4
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifiers::LinearTrainConfig;

    #[test]
    fn f16_round_trip_and_binary_compression_preserve_predictions() {
        for v in [0.0f32, 1.0, -0.5, 0.125, -3.75, 12.25] {
            let back = f16_to_f32(f32_to_f16(v));
            assert!((back - v).abs() < 0.02, "v={v} back={back}");
        }

        let clf = SparseLinearClassifier::fit(
            &[
                "cancel pending bank transfer immediately",
                "abort wire transfer before completion",
                "duplicate transaction charged twice",
                "card charged two times for order",
            ],
            &[
                "cancel_transfer",
                "cancel_transfer",
                "charged_twice",
                "charged_twice",
            ],
            SparseFeatureConfig::word_tfidf(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 30,
                learning_rate: 0.15,
                batch_size: 4,
                seed: 3,
            },
        );
        let comp = CompressedSparseClassifier::from_sparse_linear(
            &clf,
            &CompressionSpec {
                vocab_keep_fraction: 0.75,
                weight_rel_prune: 0.05,
                weight_abs_prune: 1e-4,
                precision: CompressionPrecision::SparseInt8,
            },
        );
        let raw = comp.to_binary_bytes().unwrap();
        let reloaded = CompressedSparseClassifier::from_binary_bytes(&raw).unwrap();
        assert_eq!(
            reloaded.predict("cancel wire transfer").label,
            "cancel_transfer"
        );
        assert_eq!(
            reloaded.predict("card charged twice").label,
            "charged_twice"
        );
    }

    #[test]
    fn shared_features_bank_isolates_revocation_without_disabling_siblings() {
        let clf = SparseLinearClassifier::fit(
            &[
                "cancel my pending transfer",
                "abort wire transfer now",
                "card payment was declined",
                "terminal rejected my card",
                "weather forecast tomorrow morning",
            ],
            &[
                "cancel_transfer",
                "cancel_transfer",
                "declined_card",
                "declined_card",
                BG_LABEL,
            ],
            SparseFeatureConfig::word_tfidf(),
            &LinearTrainConfig::default(),
        );
        let centroids = SparseClassCentroids::fit(
            &clf.vectorizer,
            &[
                "cancel my pending transfer",
                "abort wire transfer now",
                "card payment was declined",
                "terminal rejected my card",
            ],
            &[
                "cancel_transfer",
                "cancel_transfer",
                "declined_card",
                "declined_card",
            ],
        );
        let mut bank = SharedFeaturesSkillBank::from_multiclass(
            &clf,
            &centroids,
            RiskClass::Financial,
            0.2,
            0.1,
        );
        assert!(bank.evaluate("cancel pending transfer").matched);
        assert!(bank.evaluate("card payment was declined").matched);
        assert!(bank.revoke_intent("cancel_transfer"));
        let after_rev = bank.evaluate("cancel pending transfer");
        assert_ne!(after_rev.intent.as_deref(), Some("cancel_transfer"));
        assert!(!after_rev.action_authorized);
        // Unrelated sibling remains operational!
        let sibling = bank.evaluate("card payment was declined");
        assert_eq!(sibling.intent.as_deref(), Some("declined_card"));
        assert!(!sibling.action_authorized);

        // Indexed column-CSR variant matches shared bank decisions identically & honors revocation.
        let bank_fresh = SharedFeaturesSkillBank::from_multiclass(
            &clf,
            &centroids,
            RiskClass::Financial,
            0.2,
            0.1,
        );
        let mut indexed = bank_fresh.compile_indexed();
        assert_eq!(
            indexed.evaluate("cancel pending transfer").intent,
            bank_fresh.evaluate("cancel pending transfer").intent
        );
        assert!(indexed.revoke_intent("cancel_transfer"));
        assert_ne!(
            indexed
                .evaluate("cancel pending transfer")
                .intent
                .as_deref(),
            Some("cancel_transfer")
        );
        assert_eq!(
            indexed
                .evaluate("card payment was declined")
                .intent
                .as_deref(),
            Some("declined_card")
        );
    }

    #[test]
    fn from_binary_bytes_rejects_oversized_counts_without_oom() {
        let mut crafted = Vec::new();
        crafted.extend_from_slice(BINARY_MAGIC);
        crafted.extend_from_slice(&2u32.to_le_bytes());
        crafted.extend_from_slice(b"{}");
        crafted.extend_from_slice(&0xFF00_0002u32.to_le_bytes());
        assert!(CompressedSparseClassifier::from_binary_bytes(&crafted).is_err());
    }
}
