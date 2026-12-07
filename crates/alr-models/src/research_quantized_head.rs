//! Research-only portable quantized linear head. No authorization semantics.
use sha2::{Digest, Sha256};
use std::io::Read;

const MAGIC: &[u8; 8] = b"ALRQCF01";
const MAX_COEFFICIENTS: usize = 1_000_000;
const MAX_BYTES: usize = 6 * MAX_COEFFICIENTS + 28;

#[derive(Debug, thiserror::Error)]
pub enum HeadError {
    #[error("invalid quantized head: {0}")]
    Invalid(&'static str),
    #[error("quantized head digest mismatch")]
    Digest,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug)]
enum Codes {
    Int8(Vec<i8>),
    Int16(Vec<i16>),
}

#[derive(Debug)]
pub struct QuantizedHead {
    codes: Codes,
    scales: Vec<f32>,
    block_size: usize,
    count: usize,
    bias: f64,
}

impl QuantizedHead {
    /// Read a bounded snapshot and verify its externally pinned SHA-256.
    pub fn load(reader: impl Read, expected_sha256: [u8; 32]) -> Result<Self, HeadError> {
        let mut bytes = Vec::new();
        reader
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BYTES {
            return Err(HeadError::Invalid("size limit"));
        }
        if <[u8; 32]>::from(Sha256::digest(&bytes)) != expected_sha256 {
            return Err(HeadError::Digest);
        }
        Self::parse(&bytes)
    }

    fn parse(bytes: &[u8]) -> Result<Self, HeadError> {
        if bytes.len() < 28 || &bytes[..8] != MAGIC {
            return Err(HeadError::Invalid("header"));
        }
        let u32_at =
            |i| u32::from_le_bytes(bytes[i..i + 4].try_into().expect("header length checked"));
        let bits = u32_at(8);
        let count = u32_at(12) as usize;
        let block_size = u32_at(16) as usize;
        let bias = f64::from_le_bytes(bytes[20..28].try_into().expect("header length checked"));
        if !matches!(bits, 8 | 16)
            || !(1..=MAX_COEFFICIENTS).contains(&count)
            || !(1..=4096).contains(&block_size)
            || !bias.is_finite()
        {
            return Err(HeadError::Invalid("dimensions, bit width or bias"));
        }
        let scale_count = count.div_ceil(block_size);
        let offset = 28 + 4 * scale_count;
        if bytes.len() != offset + count * (bits as usize / 8) {
            return Err(HeadError::Invalid("payload length"));
        }
        let scales: Vec<_> = bytes[28..offset]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&x| f32::from_le_bytes(x))
            .collect();
        if scales.iter().any(|s| !s.is_finite() || *s <= 0.0) {
            return Err(HeadError::Invalid("scale"));
        }
        let codes = if bits == 8 {
            let codes: Vec<_> = bytes[offset..].iter().map(|&x| x as i8).collect();
            if codes.contains(&i8::MIN) {
                return Err(HeadError::Invalid("noncanonical code"));
            }
            Codes::Int8(codes)
        } else {
            let codes: Vec<_> = bytes[offset..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&x| i16::from_le_bytes(x))
                .collect();
            if codes.contains(&i16::MIN) {
                return Err(HeadError::Invalid("noncanonical code"));
            }
            Codes::Int16(codes)
        };
        Ok(Self {
            codes,
            scales,
            block_size,
            count,
            bias,
        })
    }

    pub fn coefficient_count(&self) -> usize {
        self.count
    }

    /// Score sorted unique sparse features without materializing float weights.
    pub fn probability(&self, features: &[(usize, f64)]) -> Result<f64, HeadError> {
        if features.len() > self.count {
            return Err(HeadError::Invalid("feature count"));
        }
        let mut last = None;
        let mut logit = self.bias;
        for &(index, value) in features {
            if index >= self.count || last.is_some_and(|p| index <= p) || !value.is_finite() {
                return Err(HeadError::Invalid("sparse feature index or value"));
            }
            last = Some(index);
            let code = match &self.codes {
                Codes::Int8(v) => f64::from(v[index]),
                Codes::Int16(v) => f64::from(v[index]),
            };
            logit += value * (code * f64::from(self.scales[index / self.block_size]));
        }
        if !logit.is_finite() {
            return Err(HeadError::Invalid("logit overflow"));
        }
        Ok(if logit >= 0.0 {
            1.0 / (1.0 + (-logit).exp())
        } else {
            let e = logit.exp();
            e / (1.0 + e)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(bits: u32) -> Vec<u8> {
        let mut b = MAGIC.to_vec();
        for v in [bits, 3, 2] {
            b.extend(v.to_le_bytes());
        }
        b.extend(0.5_f64.to_le_bytes());
        for v in [0.25_f32, 0.5] {
            b.extend(v.to_le_bytes());
        }
        if bits == 8 {
            b.extend([4, 252, 2]);
        } else {
            for v in [4_i16, -4, 2] {
                b.extend(v.to_le_bytes());
            }
        }
        b
    }

    #[test]
    fn scores_both_widths_and_partial_block() {
        for bits in [8, 16] {
            let b = fixture(bits);
            let head = QuantizedHead::load(b.as_slice(), Sha256::digest(&b).into()).unwrap();
            assert_eq!(head.coefficient_count(), 3);
            let p = head.probability(&[(0, 2.0), (1, 1.0), (2, 0.5)]).unwrap();
            assert!((p - 1.0 / (1.0 + (-2.0_f64).exp())).abs() < 1e-15);
        }
    }

    #[test]
    fn rejects_malformed_headers_and_payloads() {
        let valid = fixture(8);
        for len in 0..valid.len() {
            assert!(QuantizedHead::parse(&valid[..len]).is_err());
        }
        let mut extra = valid.clone();
        extra.push(0);
        assert!(QuantizedHead::parse(&extra).is_err());
        for (offset, value) in [
            (8, 7_u32),
            (12, u32::MAX),
            (16, 0),
            (28, f32::NAN.to_bits()),
            (28, 0),
        ] {
            let mut b = valid.clone();
            b[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            assert!(QuantizedHead::parse(&b).is_err());
        }
        let mut b = valid.clone();
        b[36] = 128;
        assert!(QuantizedHead::parse(&b).is_err());
        assert!(matches!(
            QuantizedHead::load(valid.as_slice(), [0; 32]),
            Err(HeadError::Digest)
        ));
    }

    #[test]
    fn rejects_invalid_sparse_inputs() {
        let h = QuantizedHead::parse(&fixture(16)).unwrap();
        for features in [
            vec![(3, 1.0)],
            vec![(0, 1.0), (0, 2.0)],
            vec![(1, 1.0), (0, 2.0)],
            vec![(0, f64::NAN)],
        ] {
            assert!(h.probability(&features).is_err());
        }
        assert!(h.probability(&[]).unwrap().is_finite());
    }
}
