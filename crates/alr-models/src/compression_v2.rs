//! V7 Compression V2: Discrimination-weighted vocab selection, per-feature top-K
//! row sparsification, zero-padding CSC Int8 storage, single-allocation FNV-1a vocab
//! hash lookup, SHA-256 verified ALRCS2 binary serialization, and real process RSS telemetry.

use crate::classifiers::{
    extract_sparse_tokens, prediction_from_logits, ClassifierPrediction, SparseFeatureConfig,
    SparseLinearClassifier,
};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAGIC_V2: &[u8; 8] = b"ALRCS2\0\0";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompressionV2Spec {
    pub vocab_keep_fraction: f32,
    pub max_nnz_per_feature: usize,
    pub row_rel_prune: f32,
    pub weight_abs_prune: f32,
}

impl Default for CompressionV2Spec {
    fn default() -> Self {
        Self {
            vocab_keep_fraction: 0.70,
            max_nnz_per_feature: 16,
            row_rel_prune: 0.06,
            weight_abs_prune: 1e-4,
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

/// Compact CSC Int8 sparse linear classifier with contiguous byte-packed vocabulary
/// and open-addressed FNV-1a index lookup (zero per-token String heap allocations).
#[derive(Debug, Clone)]
pub struct CompressedSparseV2 {
    pub config: SparseFeatureConfig,
    pub classes: Vec<String>,
    pub bias: Vec<f32>,
    pub idf: Vec<f32>,
    pub vocab_blob: Vec<u8>,
    pub vocab_offsets: Vec<u32>,
    pub row_scales: Vec<f32>,
    pub row_ptr: Vec<u32>,
    pub col_classes: Vec<u16>,
    pub col_vals: Vec<i8>,
    hash_hashes: Vec<u64>,
    hash_slots: Vec<u32>,
}

fn fnv1a_bytes(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn build_hash_index(blob: &[u8], offsets: &[u32]) -> (Vec<u64>, Vec<u32>) {
    let n = offsets.len().saturating_sub(1);
    let cap = (n * 2).max(16).next_power_of_two();
    let mask = cap - 1;
    let mut hashes = vec![0u64; cap];
    let mut slots = vec![u32::MAX; cap];
    for id in 0..n {
        let s = offsets[id] as usize;
        let e = offsets[id + 1] as usize;
        let h = fnv1a_bytes(&blob[s..e]);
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

        // Score every feature by margin-weighted class discrimination rather than naive L2 norm.
        let mut scored: Vec<(usize, f32)> = Vec::with_capacity(num_f);
        for (_, old_col) in &old_tokens {
            let off = *old_col * num_c;
            let row = &src.weights[off..off + num_c];
            let mut max_pos = 0.0f32;
            let mut second_pos = 0.0f32;
            let mut max_abs = 0.0f32;
            let mut min_v = 0.0f32;
            for &w in row {
                max_abs = max_abs.max(w.abs());
                min_v = min_v.min(w);
                if w > max_pos {
                    second_pos = max_pos;
                    max_pos = w;
                } else if w > second_pos {
                    second_pos = w;
                }
            }
            let margin_bonus = (max_pos - second_pos).max(0.0);
            let span = (max_pos - min_v).max(0.0);
            let idf_w = 1.0 + 0.25 * src.vectorizer.idf[*old_col];
            let score = (max_abs + 0.8 * margin_bonus + 0.5 * span) * idf_w;
            scored.push((*old_col, score));
        }
        scored.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        scored.truncate(keep_f);
        // Sort back deterministically by original column index (lexicographic vocab order).
        scored.sort_by_key(|x| x.0);

        let mut vocab_blob = Vec::with_capacity(keep_f * 8);
        let mut vocab_offsets = Vec::with_capacity(keep_f + 1);
        vocab_offsets.push(0u32);
        let mut idf = Vec::with_capacity(keep_f);
        let mut row_scales = Vec::with_capacity(keep_f);
        let mut row_ptr = Vec::with_capacity(keep_f + 1);
        row_ptr.push(0u32);
        let mut col_classes: Vec<u16> = Vec::new();
        let mut col_vals: Vec<i8> = Vec::new();
        let mut selected_tmp: Vec<(usize, f32)> = Vec::with_capacity(num_c);

        let max_k = spec.max_nnz_per_feature.max(1).min(num_c.max(1));
        for (old_col, _) in scored {
            let (tok, _) = old_tokens[old_col];
            vocab_blob.extend_from_slice(tok.as_bytes());
            vocab_offsets.push(vocab_blob.len() as u32);
            idf.push(src.vectorizer.idf[old_col]);

            let off = old_col * num_c;
            let row = &src.weights[off..off + num_c];
            let row_max = row.iter().map(|w| w.abs()).fold(0.0f32, f32::max);
            let thr = spec.weight_abs_prune.max(row_max * spec.row_rel_prune);
            selected_tmp.clear();
            for (c, &w) in row.iter().enumerate() {
                if w.abs() >= thr {
                    selected_tmp.push((c, w));
                }
            }
            if selected_tmp.len() > max_k {
                selected_tmp.sort_by(|a, b| {
                    b.1.abs()
                        .partial_cmp(&a.1.abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.0.cmp(&b.0))
                });
                selected_tmp.truncate(max_k);
                selected_tmp.sort_by_key(|x| x.0);
            }
            let scale = if row_max > 1e-12 {
                row_max / 127.0
            } else {
                1.0
            };
            row_scales.push(scale);
            for &(c, w) in &selected_tmp {
                let q = (w / scale).round().clamp(-127.0, 127.0) as i8;
                if q != 0 {
                    col_classes.push(c as u16);
                    col_vals.push(q);
                }
            }
            row_ptr.push(col_classes.len() as u32);
        }

        let (hash_hashes, hash_slots) = build_hash_index(&vocab_blob, &vocab_offsets);
        Self {
            config: src.config_clone_or_vectorizer(),
            classes: src.classes.clone(),
            bias: src.bias.clone(),
            idf,
            vocab_blob,
            vocab_offsets,
            row_scales,
            row_ptr,
            col_classes,
            col_vals,
            hash_hashes,
            hash_slots,
        }
    }

    pub fn num_features(&self) -> usize {
        self.idf.len()
    }

    pub fn nnz(&self) -> usize {
        self.col_vals.len()
    }

    #[inline]
    fn lookup(&self, token: &[u8]) -> Option<usize> {
        let mask = self.hash_slots.len().checked_sub(1)?;
        let h = fnv1a_bytes(token);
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
        if self.classes.is_empty() || self.idf.is_empty() {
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
        let inv_n = if sq > 1e-12 {
            1.0 / sq.sqrt()
        } else {
            1.0
        };

        let mut logits: Vec<f64> = self.bias.iter().map(|&b| b as f64).collect();
        for &(col, raw_val) in &feat_tf {
            let x_val = (raw_val * inv_n) as f64;
            let scale = self.row_scales[col] as f64;
            let s = self.row_ptr[col] as usize;
            let e = self.row_ptr[col + 1] as usize;
            for k in s..e {
                let c = self.col_classes[k] as usize;
                let w = (self.col_vals[k] as f64) * scale;
                logits[c] += w * x_val;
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
        let weights_bytes = self.col_classes.len() * std::mem::size_of::<u16>()
            + self.col_vals.len() * std::mem::size_of::<i8>()
            + self.row_ptr.len() * std::mem::size_of::<u32>()
            + self.row_scales.len() * std::mem::size_of::<f32>()
            + self.bias.len() * std::mem::size_of::<f32>();
        let vocab_and_idf_bytes = self.vocab_blob.len()
            + self.vocab_offsets.len() * std::mem::size_of::<u32>()
            + self.idf.len() * std::mem::size_of::<f32>();
        let hash_index_bytes = self.hash_hashes.len() * std::mem::size_of::<u64>()
            + self.hash_slots.len() * std::mem::size_of::<u32>();
        let meta_bytes: usize = self.classes.iter().map(|c| c.len() + 24).sum();
        let total_ram_bytes =
            weights_bytes + vocab_and_idf_bytes + hash_index_bytes + meta_bytes;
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
                + self.idf.len() * 8
                + self.row_ptr.len() * 4
                + self.col_classes.len() * 3,
        );
        out.extend_from_slice(MAGIC_V2);
        out.extend_from_slice(&2u32.to_le_bytes());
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
        for &p in &self.row_ptr {
            out.extend_from_slice(&p.to_le_bytes());
        }
        out.extend_from_slice(&(self.col_vals.len() as u32).to_le_bytes());
        for &c in &self.col_classes {
            out.extend_from_slice(&c.to_le_bytes());
        }
        for &v in &self.col_vals {
            out.push(v as u8);
        }
        let digest = Sha256::digest(&out);
        out.extend_from_slice(&digest);
        Ok(out)
    }

    pub fn from_binary_bytes(raw: &[u8]) -> Result<Self> {
        if raw.len() < 44 || &raw[..8] != MAGIC_V2 {
            bail!("invalid ALRCS2 artifact header");
        }
        let payload_len = raw.len() - 32;
        let expected_hash = Sha256::digest(&raw[..payload_len]);
        if expected_hash.as_slice() != &raw[payload_len..] {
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
        if ver != 2 {
            bail!("unsupported ALRCS version {ver}");
        }
        let cfg_len = read_u32(p, &mut cur)? as usize;
        let config: SparseFeatureConfig = serde_json::from_slice(&p[cur..cur + cfg_len])?;
        cur += cfg_len;
        let cls_len = read_u32(p, &mut cur)? as usize;
        let classes: Vec<String> = serde_json::from_slice(&p[cur..cur + cls_len])?;
        cur += cls_len;

        let bias_n = read_u32(p, &mut cur)? as usize;
        let mut bias = Vec::with_capacity(bias_n);
        for _ in 0..bias_n {
            let b = f32::from_le_bytes(p[cur..cur + 4].try_into()?);
            cur += 4;
            bias.push(b);
        }

        let feat_n = read_u32(p, &mut cur)? as usize;
        let mut idf = Vec::with_capacity(feat_n);
        for _ in 0..feat_n {
            let v = f32::from_le_bytes(p[cur..cur + 4].try_into()?);
            cur += 4;
            idf.push(v);
        }
        let blob_len = read_u32(p, &mut cur)? as usize;
        let vocab_blob = p[cur..cur + blob_len].to_vec();
        cur += blob_len;
        let mut vocab_offsets = Vec::with_capacity(feat_n + 1);
        for _ in 0..=feat_n {
            vocab_offsets.push(read_u32(p, &mut cur)?);
        }
        let mut row_scales = Vec::with_capacity(feat_n);
        for _ in 0..feat_n {
            let s = f32::from_le_bytes(p[cur..cur + 4].try_into()?);
            cur += 4;
            row_scales.push(s);
        }
        let mut row_ptr = Vec::with_capacity(feat_n + 1);
        for _ in 0..=feat_n {
            row_ptr.push(read_u32(p, &mut cur)?);
        }
        let nnz = read_u32(p, &mut cur)? as usize;
        let mut col_classes = Vec::with_capacity(nnz);
        for _ in 0..nnz {
            let c = u16::from_le_bytes(p[cur..cur + 2].try_into()?);
            cur += 2;
            col_classes.push(c);
        }
        let col_vals: Vec<i8> = p[cur..cur + nnz].iter().map(|&b| b as i8).collect();
        let (hash_hashes, hash_slots) = build_hash_index(&vocab_blob, &vocab_offsets);
        Ok(Self {
            config,
            classes,
            bias,
            idf,
            vocab_blob,
            vocab_offsets,
            row_scales,
            row_ptr,
            col_classes,
            col_vals,
            hash_hashes,
            hash_slots,
        })
    }
}

trait VectorizerConfigAccess {
    fn config_clone_or_vectorizer(&self) -> SparseFeatureConfig;
}

impl VectorizerConfigAccess for SparseLinearClassifier {
    fn config_clone_or_vectorizer(&self) -> SparseFeatureConfig {
        self.vectorizer.config.clone()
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
    fn alrcs2_roundtrip_and_tamper_detection() {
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
        let comp = CompressedSparseV2::from_sparse_linear(&base, &CompressionV2Spec::default());
        let bytes = comp.to_binary_bytes().expect("encode ALRCS2");
        let loaded = CompressedSparseV2::from_binary_bytes(&bytes).expect("decode ALRCS2");
        assert_eq!(loaded.predict("card delivery delayed").label, "card_arrival");
        assert_eq!(loaded.predict("forgot login password").label, "pin_reset");

        let mut corrupted = bytes.clone();
        corrupted[30] ^= 0xAA;
        assert!(CompressedSparseV2::from_binary_bytes(&corrupted).is_err());
        assert!(process_peak_rss_bytes() > 0 || cfg!(not(any(target_os = "windows", target_os = "linux"))));
    }
}
