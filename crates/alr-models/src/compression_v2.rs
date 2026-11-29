//! V7 Compression V2 (`ALRCS2`): Discrimination-weighted vocab selection, zero-overhead
//! row-quantized Dense Int8 / packed Dense Int4 / CSC Int8 storage, single-allocation FNV-1a
//! vocab hash lookup (32-bit hash + 32-bit slot), SHA-256 verified binary serialization,
//! and live OS Peak RSS telemetry.

use crate::classifiers::{
    extract_sparse_tokens, prediction_from_logits, ClassifierPrediction, SparseFeatureConfig,
    SparseLinearClassifier,
};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAGIC_V2: &[u8; 8] = b"ALRCS2\0\0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuantModeV2 {
    SparseCscInt8,
    DenseRowInt8,
    DenseRowInt4,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionV2Spec {
    pub quant_mode: QuantModeV2,
    pub vocab_keep_fraction: f32,
    pub max_nnz_per_feature: usize,
    pub row_rel_prune: f32,
    pub weight_abs_prune: f32,
}

impl Default for CompressionV2Spec {
    fn default() -> Self {
        Self {
            quant_mode: QuantModeV2::DenseRowInt8,
            vocab_keep_fraction: 0.75,
            max_nnz_per_feature: usize::MAX,
            row_rel_prune: 0.01,
            weight_abs_prune: 1e-5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryBreakdown {
    pub weights_bytes: usize,
    pub vocab_and_idf_bytes: usize,
    pub hash_index_bytes: usize,
    pub meta_bytes: usize,
    pub total_ram_bytes: usize,
    pub disk_bytes: usize,
    pub ram_mib: f64,
    pub ram_mb_decimal: f64,
    pub disk_mib: f64,
    pub disk_mb_decimal: f64,
}

#[derive(Debug, Clone)]
enum StoredWeights {
    SparseCscInt8 {
        row_ptr: Vec<u32>,
        col_classes: Vec<u16>,
        col_vals: Vec<i8>,
    },
    DenseRowInt8 {
        num_classes: usize,
        data: Vec<i8>,
    },
    DenseRowInt4 {
        num_classes: usize,
        packed_stride: usize,
        data: Vec<u8>,
    },
}

/// Compact quantized sparse-input linear classifier with contiguous byte-packed vocabulary
/// and open-addressed FNV-1a index lookup (zero per-token `String` heap allocations).
#[derive(Debug, Clone)]
pub struct CompressedSparseV2 {
    pub quant_mode: QuantModeV2,
    pub config: SparseFeatureConfig,
    pub classes: Vec<String>,
    pub bias: Vec<f32>,
    pub idf: Vec<f32>,
    pub vocab_blob: Vec<u8>,
    pub vocab_offsets: Vec<u32>,
    pub row_scales: Vec<f32>,
    weights: StoredWeights,
    hash_hashes: Vec<u32>,
    hash_slots: Vec<u32>,
}

#[inline]
fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut h = 0x811c_9dc5u32;
    for &b in bytes {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

fn build_hash_index(blob: &[u8], offsets: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let n = offsets.len().saturating_sub(1);
    let min_cap = ((n * 10) / 7).max(16);
    let cap = min_cap.next_power_of_two();
    let mask = cap - 1;
    let mut hashes = vec![0u32; cap];
    let mut slots = vec![u32::MAX; cap];
    for id in 0..n {
        let s = offsets[id] as usize;
        let e = offsets[id + 1] as usize;
        let h = fnv1a_32(&blob[s..e]);
        let mut pos = (h as usize) & mask;
        while slots[pos] != u32::MAX {
            pos = (pos + 1) & mask;
        }
        hashes[pos] = h;
        slots[pos] = id as u32;
    }
    (hashes, slots)
}

impl CompressedSparseV2 {
    pub fn from_sparse_linear(src: &SparseLinearClassifier, spec: &CompressionV2Spec) -> Self {
        let num_c = src.classes.len();
        let num_f = src.vectorizer.vocab.len();
        let keep_f = ((num_f as f32 * spec.vocab_keep_fraction.clamp(0.01, 1.0)).round() as usize)
            .clamp(1.min(num_f), num_f.max(1));

        let mut old_tokens: Vec<(&str, usize)> = src
            .vectorizer
            .vocab
            .iter()
            .map(|(k, &v)| (k.as_str(), v))
            .collect();
        old_tokens.sort_by_key(|x| x.1);

        // Rank vocabulary features by class-separating discrimination energy + IDF weighting.
        let mut scored: Vec<(usize, f32)> = Vec::with_capacity(num_f);
        for (_, old_col) in &old_tokens {
            let off = *old_col * num_c;
            let row = &src.weights[off..off + num_c];
            let mut max_pos = 0.0f32;
            let mut second_pos = 0.0f32;
            let mut max_abs = 0.0f32;
            let mut l2_sq = 0.0f32;
            for &w in row {
                max_abs = max_abs.max(w.abs());
                l2_sq += w * w;
                if w > max_pos {
                    second_pos = max_pos;
                    max_pos = w;
                } else if w > second_pos {
                    second_pos = w;
                }
            }
            let margin_bonus = (max_pos - second_pos).max(0.0);
            let l2 = l2_sq.sqrt();
            let idf_w = 1.0 + 0.25 * src.vectorizer.idf[*old_col];
            let score = (l2 + 0.8 * max_abs + 0.6 * margin_bonus) * idf_w;
            scored.push((*old_col, score));
        }
        scored.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        scored.truncate(keep_f);
        scored.sort_by_key(|x| x.0);

        let mut vocab_blob = Vec::with_capacity(keep_f * 8);
        let mut vocab_offsets = Vec::with_capacity(keep_f + 1);
        vocab_offsets.push(0u32);
        let mut idf = Vec::with_capacity(keep_f);
        let mut row_scales = Vec::with_capacity(keep_f);

        for &(old_col, _) in &scored {
            let (tok, _) = old_tokens[old_col];
            vocab_blob.extend_from_slice(tok.as_bytes());
            vocab_offsets.push(vocab_blob.len() as u32);
            idf.push(src.vectorizer.idf[old_col]);
        }

        let weights = match spec.quant_mode {
            QuantModeV2::DenseRowInt8 => {
                let mut data = Vec::with_capacity(keep_f * num_c);
                for &(old_col, _) in &scored {
                    let row = &src.weights[old_col * num_c..(old_col + 1) * num_c];
                    let row_max = row.iter().map(|w| w.abs()).fold(0.0f32, f32::max);
                    let scale = if row_max > 1e-12 {
                        row_max / 127.0
                    } else {
                        1.0
                    };
                    row_scales.push(scale);
                    let thr = spec.weight_abs_prune.max(row_max * spec.row_rel_prune);
                    for &w in row {
                        let q = if w.abs() < thr {
                            0i8
                        } else {
                            (w / scale).round().clamp(-127.0, 127.0) as i8
                        };
                        data.push(q);
                    }
                }
                StoredWeights::DenseRowInt8 {
                    num_classes: num_c,
                    data,
                }
            }
            QuantModeV2::DenseRowInt4 => {
                let stride = num_c.div_ceil(2);
                let mut data = vec![0u8; keep_f * stride];
                for (r_idx, &(old_col, _)) in scored.iter().enumerate() {
                    let row = &src.weights[old_col * num_c..(old_col + 1) * num_c];
                    let row_max = row.iter().map(|w| w.abs()).fold(0.0f32, f32::max);
                    let scale = if row_max > 1e-12 { row_max / 7.0 } else { 1.0 };
                    row_scales.push(scale);
                    let base = r_idx * stride;
                    for (c, &w) in row.iter().enumerate().take(num_c) {
                        let q = ((w / scale).round().clamp(-7.0, 7.0) as i8) + 8; // 1..=15
                        let byte_idx = base + (c >> 1);
                        if (c & 1) == 0 {
                            data[byte_idx] |= (q as u8) & 0x0F;
                        } else {
                            data[byte_idx] |= ((q as u8) & 0x0F) << 4;
                        }
                    }
                }
                StoredWeights::DenseRowInt4 {
                    num_classes: num_c,
                    packed_stride: stride,
                    data,
                }
            }
            QuantModeV2::SparseCscInt8 => {
                let mut row_ptr = Vec::with_capacity(keep_f + 1);
                row_ptr.push(0u32);
                let mut col_classes = Vec::new();
                let mut col_vals = Vec::new();
                let mut tmp: Vec<(usize, f32)> = Vec::with_capacity(num_c);
                let max_k = spec.max_nnz_per_feature.max(1).min(num_c.max(1));
                for &(old_col, _) in &scored {
                    let row = &src.weights[old_col * num_c..(old_col + 1) * num_c];
                    let row_max = row.iter().map(|w| w.abs()).fold(0.0f32, f32::max);
                    let thr = spec.weight_abs_prune.max(row_max * spec.row_rel_prune);
                    tmp.clear();
                    for (c, &w) in row.iter().enumerate() {
                        if w.abs() >= thr {
                            tmp.push((c, w));
                        }
                    }
                    if tmp.len() > max_k {
                        tmp.sort_by(|a, b| {
                            b.1.abs()
                                .partial_cmp(&a.1.abs())
                                .unwrap_or(std::cmp::Ordering::Equal)
                                .then_with(|| a.0.cmp(&b.0))
                        });
                        tmp.truncate(max_k);
                        tmp.sort_by_key(|x| x.0);
                    }
                    let scale = if row_max > 1e-12 {
                        row_max / 127.0
                    } else {
                        1.0
                    };
                    row_scales.push(scale);
                    for &(c, w) in &tmp {
                        let q = (w / scale).round().clamp(-127.0, 127.0) as i8;
                        if q != 0 {
                            col_classes.push(c as u16);
                            col_vals.push(q);
                        }
                    }
                    row_ptr.push(col_classes.len() as u32);
                }
                StoredWeights::SparseCscInt8 {
                    row_ptr,
                    col_classes,
                    col_vals,
                }
            }
        };

        let (hash_hashes, hash_slots) = build_hash_index(&vocab_blob, &vocab_offsets);
        Self {
            quant_mode: spec.quant_mode,
            config: src.vectorizer.config.clone(),
            classes: src.classes.clone(),
            bias: src.bias.clone(),
            idf,
            vocab_blob,
            vocab_offsets,
            row_scales,
            weights,
            hash_hashes,
            hash_slots,
        }
    }

    pub fn num_features(&self) -> usize {
        self.idf.len()
    }

    /// Vocabulary tokens in feature order.
    pub fn vocab_tokens(&self) -> Vec<String> {
        let n = self.vocab_offsets.len().saturating_sub(1);
        (0..n)
            .map(|i| {
                let start = self.vocab_offsets[i] as usize;
                let end = self.vocab_offsets[i + 1] as usize;
                String::from_utf8_lossy(&self.vocab_blob[start..end]).into_owned()
            })
            .collect()
    }

    pub fn idf_values(&self) -> &[f32] {
        &self.idf
    }

    /// Expand dense int8/int4 storage into feature-major signed rows so the data
    /// can be migrated into a unified artifact. CSC storage is not expandable.
    pub fn export_dense_rows(&self) -> Option<(Vec<String>, Vec<f32>, Vec<i8>)> {
        let tokens = self.vocab_tokens();
        let classes = self.classes.len();
        let features = tokens.len();
        match &self.weights {
            StoredWeights::DenseRowInt8 { data, .. } => {
                if data.len() != features.saturating_mul(classes) {
                    return None;
                }
                Some((tokens, self.row_scales.clone(), data.clone()))
            }
            StoredWeights::DenseRowInt4 {
                packed_stride,
                data,
                ..
            } => {
                if data.len() != features.saturating_mul(*packed_stride) {
                    return None;
                }
                let mut rows = Vec::with_capacity(features.saturating_mul(classes));
                for feature in 0..features {
                    let base = feature * packed_stride;
                    for class in 0..classes {
                        let byte = data[base + (class >> 1)];
                        let nibble = if class & 1 == 0 {
                            byte & 0x0F
                        } else {
                            byte >> 4
                        };
                        rows.push((nibble as i32 - 8) as i8);
                    }
                }
                Some((tokens, self.row_scales.clone(), rows))
            }
            StoredWeights::SparseCscInt8 { .. } => None,
        }
    }

    pub fn nnz(&self) -> usize {
        match &self.weights {
            StoredWeights::SparseCscInt8 { col_vals, .. } => col_vals.len(),
            StoredWeights::DenseRowInt8 { data, .. } => data.iter().filter(|&&v| v != 0).count(),
            StoredWeights::DenseRowInt4 { num_classes, .. } => self.idf.len() * (*num_classes),
        }
    }

    #[inline]
    fn lookup(&self, token: &[u8]) -> Option<usize> {
        let mask = self.hash_slots.len().checked_sub(1)?;
        let h = fnv1a_32(token);
        let mut pos = (h as usize) & mask;
        loop {
            let slot = self.hash_slots[pos];
            if slot == u32::MAX {
                return None;
            }
            if self.hash_hashes[pos] == h {
                let id = slot as usize;
                let s = self.vocab_offsets[id] as usize;
                let e = self.vocab_offsets[id + 1] as usize;
                if &self.vocab_blob[s..e] == token {
                    return Some(id);
                }
            }
            pos = (pos + 1) & mask;
        }
    }

    pub fn predict(&self, text: &str) -> ClassifierPrediction {
        let num_c = self.classes.len();
        if num_c == 0 || self.idf.is_empty() {
            return ClassifierPrediction {
                label: String::new(),
                confidence: 0.0,
                margin: 0.0,
                novelty: 1.0,
                abstained: true,
                probabilities: std::collections::BTreeMap::new(),
            };
        }
        let tokens = extract_sparse_tokens(text, &self.config);
        let mut feat_tf: Vec<(usize, f32)> = Vec::with_capacity(tokens.len());
        for tok in &tokens {
            if let Some(id) = self.lookup(tok.as_bytes()) {
                if let Some(existing) = feat_tf.iter_mut().find(|(k, _)| *k == id) {
                    existing.1 += 1.0;
                } else {
                    feat_tf.push((id, 1.0));
                }
            }
        }

        let mut sq = 0.0f32;
        for &mut (id, ref mut w) in &mut feat_tf {
            let tf_w = if self.config.sublinear_tf && *w > 0.0 {
                1.0 + w.ln()
            } else {
                *w
            };
            let v = tf_w * self.idf[id];
            *w = v;
            sq += v * v;
        }
        let inv_n = if sq > 1e-12 { 1.0 / sq.sqrt() } else { 1.0 };

        let mut logits: Vec<f64> = self.bias.iter().map(|&b| b as f64).collect();
        match &self.weights {
            StoredWeights::DenseRowInt8 { num_classes, data } => {
                let k = *num_classes;
                for &(col, raw_val) in &feat_tf {
                    let x_scaled = (raw_val * inv_n * self.row_scales[col]) as f64;
                    let row = &data[col * k..(col + 1) * k];
                    for (slot, &q) in logits.iter_mut().zip(row.iter()) {
                        *slot += (q as f64) * x_scaled;
                    }
                }
            }
            StoredWeights::DenseRowInt4 {
                num_classes,
                packed_stride,
                data,
            } => {
                let k = *num_classes;
                let s = *packed_stride;
                for &(col, raw_val) in &feat_tf {
                    let x_scaled = (raw_val * inv_n * self.row_scales[col]) as f64;
                    let row = &data[col * s..(col + 1) * s];
                    let pairs = k / 2;
                    for p in 0..pairs {
                        let b = row[p];
                        let q0 = ((b & 0x0F) as i8) - 8;
                        let q1 = (((b >> 4) & 0x0F) as i8) - 8;
                        logits[p * 2] += (q0 as f64) * x_scaled;
                        logits[p * 2 + 1] += (q1 as f64) * x_scaled;
                    }
                    if (k & 1) == 1 {
                        let q_last = ((row[pairs] & 0x0F) as i8) - 8;
                        logits[k - 1] += (q_last as f64) * x_scaled;
                    }
                }
            }
            StoredWeights::SparseCscInt8 {
                row_ptr,
                col_classes,
                col_vals,
            } => {
                for &(col, raw_val) in &feat_tf {
                    let x_scaled = (raw_val * inv_n * self.row_scales[col]) as f64;
                    let s = row_ptr[col] as usize;
                    let e = row_ptr[col + 1] as usize;
                    for idx in s..e {
                        let c = col_classes[idx] as usize;
                        logits[c] += (col_vals[idx] as f64) * x_scaled;
                    }
                }
            }
        }

        prediction_from_logits(
            &self.classes,
            &logits,
            0.0,
            if feat_tf.is_empty() { 1.0 } else { 0.0 },
        )
    }

    pub fn memory_breakdown(&self, disk_bytes: usize) -> MemoryBreakdown {
        let w_core = match &self.weights {
            StoredWeights::SparseCscInt8 {
                row_ptr,
                col_classes,
                col_vals,
            } => {
                row_ptr.len() * std::mem::size_of::<u32>()
                    + col_classes.len() * std::mem::size_of::<u16>()
                    + col_vals.len()
            }
            StoredWeights::DenseRowInt8 { data, .. } => data.len(),
            StoredWeights::DenseRowInt4 { data, .. } => data.len(),
        };
        let weights_bytes = w_core
            + self.row_scales.len() * std::mem::size_of::<f32>()
            + self.bias.len() * std::mem::size_of::<f32>();
        let vocab_and_idf_bytes = self.vocab_blob.len()
            + self.vocab_offsets.len() * std::mem::size_of::<u32>()
            + self.idf.len() * std::mem::size_of::<f32>();
        let hash_index_bytes = self.hash_hashes.len() * std::mem::size_of::<u32>()
            + self.hash_slots.len() * std::mem::size_of::<u32>();
        let meta_bytes: usize = self.classes.iter().map(|c| c.len() + 24).sum();
        let total_ram_bytes = weights_bytes + vocab_and_idf_bytes + hash_index_bytes + meta_bytes;
        MemoryBreakdown {
            weights_bytes,
            vocab_and_idf_bytes,
            hash_index_bytes,
            meta_bytes,
            total_ram_bytes,
            disk_bytes,
            ram_mib: total_ram_bytes as f64 / 1_048_576.0,
            ram_mb_decimal: total_ram_bytes as f64 / 1_000_000.0,
            disk_mib: disk_bytes as f64 / 1_048_576.0,
            disk_mb_decimal: disk_bytes as f64 / 1_000_000.0,
        }
    }

    pub fn to_binary_bytes(&self) -> Result<Vec<u8>> {
        let cfg_bytes = serde_json::to_vec(&self.config)?;
        let cls_bytes = serde_json::to_vec(&self.classes)?;
        let mut out = Vec::with_capacity(
            64 + cfg_bytes.len()
                + cls_bytes.len()
                + self.vocab_blob.len()
                + self.vocab_offsets.len() * 4
                + self.idf.len() * 8,
        );
        out.extend_from_slice(MAGIC_V2);
        out.extend_from_slice(&3u32.to_le_bytes());
        let mode_id: u32 = match self.quant_mode {
            QuantModeV2::SparseCscInt8 => 0,
            QuantModeV2::DenseRowInt8 => 1,
            QuantModeV2::DenseRowInt4 => 2,
        };
        out.extend_from_slice(&mode_id.to_le_bytes());
        out.extend_from_slice(&(cfg_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&cfg_bytes);
        out.extend_from_slice(&(cls_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&cls_bytes);
        out.extend_from_slice(&(self.bias.len() as u32).to_le_bytes());
        for &b in &self.bias {
            out.extend_from_slice(&b.to_le_bytes());
        }
        out.extend_from_slice(&(self.idf.len() as u32).to_le_bytes());
        for &v in &self.idf {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(self.vocab_blob.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.vocab_blob);
        for &o in &self.vocab_offsets {
            out.extend_from_slice(&o.to_le_bytes());
        }
        for &s in &self.row_scales {
            out.extend_from_slice(&s.to_le_bytes());
        }
        match &self.weights {
            StoredWeights::SparseCscInt8 {
                row_ptr,
                col_classes,
                col_vals,
            } => {
                for &p in row_ptr {
                    out.extend_from_slice(&p.to_le_bytes());
                }
                out.extend_from_slice(&(col_vals.len() as u32).to_le_bytes());
                for &c in col_classes {
                    out.extend_from_slice(&c.to_le_bytes());
                }
                for &v in col_vals {
                    out.push(v as u8);
                }
            }
            StoredWeights::DenseRowInt8 { num_classes, data } => {
                out.extend_from_slice(&(*num_classes as u32).to_le_bytes());
                out.extend_from_slice(&(data.len() as u32).to_le_bytes());
                for &v in data {
                    out.push(v as u8);
                }
            }
            StoredWeights::DenseRowInt4 {
                num_classes,
                packed_stride,
                data,
            } => {
                out.extend_from_slice(&(*num_classes as u32).to_le_bytes());
                out.extend_from_slice(&(*packed_stride as u32).to_le_bytes());
                out.extend_from_slice(&(data.len() as u32).to_le_bytes());
                out.extend_from_slice(data);
            }
        }
        let digest = Sha256::digest(&out);
        out.extend_from_slice(&digest);
        Ok(out)
    }

    pub fn from_binary_bytes(raw: &[u8]) -> Result<Self> {
        if raw.len() < 48 || &raw[..8] != MAGIC_V2 {
            bail!("invalid ALRCS2 artifact header");
        }
        let payload_len = raw.len() - 32;
        if Sha256::digest(&raw[..payload_len]).as_slice() != &raw[payload_len..] {
            bail!("ALRCS2 artifact SHA-256 verification failed");
        }
        let p = &raw[..payload_len];
        let mut cur = 8usize;
        let read_u32 = |buf: &[u8], off: &mut usize| -> Result<u32> {
            if *off + 4 > buf.len() {
                bail!("unexpected EOF reading u32");
            }
            let v = u32::from_le_bytes(buf[*off..*off + 4].try_into()?);
            *off += 4;
            Ok(v)
        };
        let ver = read_u32(p, &mut cur)?;
        if ver != 3 {
            bail!("unsupported ALRCS2 version {ver}");
        }
        let mode_id = read_u32(p, &mut cur)?;
        let quant_mode = match mode_id {
            0 => QuantModeV2::SparseCscInt8,
            1 => QuantModeV2::DenseRowInt8,
            2 => QuantModeV2::DenseRowInt4,
            _ => bail!("invalid quant mode {mode_id}"),
        };
        fn take_slice<'a>(buf: &'a [u8], off: &mut usize, len: usize) -> Result<&'a [u8]> {
            if len > buf.len().saturating_sub(*off) {
                bail!("unexpected EOF reading {len}-byte slice");
            }
            let s = &buf[*off..*off + len];
            *off += len;
            Ok(s)
        }

        let cfg_len = read_u32(p, &mut cur)? as usize;
        let config: SparseFeatureConfig =
            serde_json::from_slice(take_slice(p, &mut cur, cfg_len)?)?;
        let cls_len = read_u32(p, &mut cur)? as usize;
        let classes: Vec<String> = serde_json::from_slice(take_slice(p, &mut cur, cls_len)?)?;

        let bias_n = read_u32(p, &mut cur)? as usize;
        if bias_n > p.len().saturating_sub(cur) / 4 {
            bail!("ALRCS2 bias count exceeds remaining buffer");
        }
        let mut bias = Vec::with_capacity(bias_n);
        for _ in 0..bias_n {
            let b = f32::from_le_bytes(take_slice(p, &mut cur, 4)?.try_into()?);
            bias.push(b);
        }
        let feat_n = read_u32(p, &mut cur)? as usize;
        if feat_n > p.len().saturating_sub(cur) / 4 {
            bail!("ALRCS2 feature count exceeds remaining buffer");
        }
        let mut idf = Vec::with_capacity(feat_n);
        for _ in 0..feat_n {
            let v = f32::from_le_bytes(take_slice(p, &mut cur, 4)?.try_into()?);
            idf.push(v);
        }
        let blob_len = read_u32(p, &mut cur)? as usize;
        let vocab_blob = take_slice(p, &mut cur, blob_len)?.to_vec();
        if feat_n.saturating_add(1) > p.len().saturating_sub(cur) / 4 {
            bail!("ALRCS2 vocab_offsets exceed remaining buffer");
        }
        let mut vocab_offsets = Vec::with_capacity(feat_n + 1);
        for _ in 0..=feat_n {
            vocab_offsets.push(read_u32(p, &mut cur)?);
        }
        if feat_n > p.len().saturating_sub(cur) / 4 {
            bail!("ALRCS2 row_scales exceed remaining buffer");
        }
        let mut row_scales = Vec::with_capacity(feat_n);
        for _ in 0..feat_n {
            let s = f32::from_le_bytes(take_slice(p, &mut cur, 4)?.try_into()?);
            row_scales.push(s);
        }

        let weights = match quant_mode {
            QuantModeV2::SparseCscInt8 => {
                if feat_n.saturating_add(1) > p.len().saturating_sub(cur) / 4 {
                    bail!("ALRCS2 row_ptr exceeds remaining buffer");
                }
                let mut row_ptr = Vec::with_capacity(feat_n + 1);
                for _ in 0..=feat_n {
                    row_ptr.push(read_u32(p, &mut cur)?);
                }
                let nnz = read_u32(p, &mut cur)? as usize;
                if nnz > p.len().saturating_sub(cur) / 3 {
                    bail!("ALRCS2 nnz exceeds remaining buffer");
                }
                let mut col_classes = Vec::with_capacity(nnz);
                for _ in 0..nnz {
                    let c = u16::from_le_bytes(take_slice(p, &mut cur, 2)?.try_into()?);
                    col_classes.push(c);
                }
                let col_vals: Vec<i8> = take_slice(p, &mut cur, nnz)?
                    .iter()
                    .map(|&b| b as i8)
                    .collect();
                StoredWeights::SparseCscInt8 {
                    row_ptr,
                    col_classes,
                    col_vals,
                }
            }
            QuantModeV2::DenseRowInt8 => {
                let num_classes = read_u32(p, &mut cur)? as usize;
                let nbytes = read_u32(p, &mut cur)? as usize;
                let data: Vec<i8> = take_slice(p, &mut cur, nbytes)?
                    .iter()
                    .map(|&b| b as i8)
                    .collect();
                StoredWeights::DenseRowInt8 { num_classes, data }
            }
            QuantModeV2::DenseRowInt4 => {
                let num_classes = read_u32(p, &mut cur)? as usize;
                let packed_stride = read_u32(p, &mut cur)? as usize;
                let nbytes = read_u32(p, &mut cur)? as usize;
                let data = take_slice(p, &mut cur, nbytes)?.to_vec();
                StoredWeights::DenseRowInt4 {
                    num_classes,
                    packed_stride,
                    data,
                }
            }
        };

        let (hash_hashes, hash_slots) = build_hash_index(&vocab_blob, &vocab_offsets);
        Ok(Self {
            quant_mode,
            config,
            classes,
            bias,
            idf,
            vocab_blob,
            vocab_offsets,
            row_scales,
            weights,
            hash_hashes,
            hash_slots,
        })
    }
}

/// Read actual process Peak Working Set / High-Water Mark RSS in bytes from OS telemetry.
#[cfg(target_os = "windows")]
pub fn process_peak_rss_bytes() -> usize {
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    extern "system" {
        fn GetCurrentProcess() -> *mut std::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut std::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }
    unsafe {
        let mut counters = std::mem::zeroed::<ProcessMemoryCounters>();
        counters.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
        if K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) != 0 {
            counters.peak_working_set_size
        } else {
            0
        }
    }
}

#[cfg(target_os = "linux")]
pub fn process_peak_rss_bytes() -> usize {
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmHWM:") {
                if let Some(kb) = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    return kb * 1024;
                }
            }
        }
    }
    0
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn process_peak_rss_bytes() -> usize {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifiers::LinearTrainConfig;

    #[test]
    fn alrcs2_roundtrip_dense_int8_int4_and_tamper_detection() {
        let texts = [
            "my card has not arrived yet",
            "waiting for card delivery in the mail",
            "forgot my pin number need reset",
            "cannot login forgot account password",
        ];
        let labels = ["card_arrival", "card_arrival", "pin_reset", "pin_reset"];
        let base = SparseLinearClassifier::fit(
            &texts,
            &labels,
            SparseFeatureConfig::word_and_char_student(),
            &LinearTrainConfig {
                c_reg: 4.0,
                epochs: 40,
                learning_rate: 0.15,
                batch_size: 4,
                seed: 11,
            },
        );
        for spec in [
            CompressionV2Spec::default(),
            CompressionV2Spec {
                quant_mode: QuantModeV2::DenseRowInt4,
                ..CompressionV2Spec::default()
            },
            CompressionV2Spec {
                quant_mode: QuantModeV2::SparseCscInt8,
                max_nnz_per_feature: 2,
                ..CompressionV2Spec::default()
            },
        ] {
            let comp = CompressedSparseV2::from_sparse_linear(&base, &spec);
            let bytes = comp.to_binary_bytes().expect("encode ALRCS2");
            let loaded = CompressedSparseV2::from_binary_bytes(&bytes).expect("decode ALRCS2");
            assert_eq!(
                loaded.predict("card delivery delayed").label,
                "card_arrival"
            );
            assert_eq!(loaded.predict("forgot login password").label, "pin_reset");

            let mut corrupted = bytes.clone();
            corrupted[40] ^= 0xAA;
            assert!(CompressedSparseV2::from_binary_bytes(&corrupted).is_err());
        }
        assert!(
            process_peak_rss_bytes() > 0
                || cfg!(not(any(target_os = "windows", target_os = "linux")))
        );
    }
}
