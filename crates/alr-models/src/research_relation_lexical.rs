//! Bounded lexical feature extraction for the frozen normalized-text baseline.
use crate::research_quantized_head::HeadError;
use crate::research_relation_features::{structural_features, StructuralScaler, STRUCTURAL_DIM};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::io::Read;

const MAGIC: &[u8; 8] = b"ALRTFI01";
const MAX_BYTES: usize = 4 * 1024 * 1024;
type Sparse = Vec<(usize, f64)>;

#[derive(Debug)]
struct Vocabulary {
    terms: HashMap<String, (usize, f64)>,
}

impl Vocabulary {
    fn vector(&self, text: &str, character: bool) -> Sparse {
        let mut counts = BTreeMap::<usize, (usize, f64)>::new();
        let mut add = |term: &str| {
            if let Some(&(index, idf)) = self.terms.get(term) {
                let item = counts.entry(index).or_insert((0, idf));
                item.0 += 1;
            }
        };
        if character {
            // The caller already enforces single ASCII spaces and a scoped
            // lowercase alphabet. Slice by Unicode scalar boundaries.
            let mut offsets: Vec<_> = text.char_indices().map(|(i, _)| i).collect();
            offsets.push(text.len());
            for n in 3..=5 {
                for pair in offsets.windows(n + 1) {
                    add(&text[pair[0]..pair[n]]);
                }
            }
        } else {
            let words: Vec<_> = text
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .filter(|s| s.chars().take(2).count() == 2)
                .collect();
            for word in &words {
                add(word);
            }
            for pair in words.windows(2) {
                add(&format!("{} {}", pair[0], pair[1]));
            }
        }
        let mut out: Sparse = counts
            .into_iter()
            .map(|(i, (count, idf))| (i, (1.0 + (count as f64).ln()) * idf))
            .collect();
        let norm = out.iter().map(|(_, v)| v * v).sum::<f64>().sqrt();
        if norm > 0.0 {
            for (_, v) in &mut out {
                *v /= norm;
            }
        }
        out
    }
}

#[derive(Debug)]
pub struct LexicalFeatures {
    word: Vocabulary,
    character: Vocabulary,
}

impl LexicalFeatures {
    pub fn load(reader: impl Read, expected: [u8; 32]) -> Result<Self, HeadError> {
        let mut bytes = Vec::new();
        reader
            .take((MAX_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BYTES {
            return Err(HeadError::Invalid("vocabulary size limit"));
        }
        if <[u8; 32]>::from(Sha256::digest(&bytes)) != expected {
            return Err(HeadError::Digest);
        }
        Self::parse(&bytes)
    }

    fn parse(mut bytes: &[u8]) -> Result<Self, HeadError> {
        fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8], HeadError> {
            let (a, b) = bytes
                .split_at_checked(n)
                .ok_or(HeadError::Invalid("truncated vocabulary"))?;
            *bytes = b;
            Ok(a)
        }
        fn vocab(bytes: &mut &[u8], max: usize) -> Result<Vocabulary, HeadError> {
            let count =
                u32::from_le_bytes(take(bytes, 4)?.try_into().expect("fixed size")) as usize;
            if !(1..=max).contains(&count) || count > bytes.len() / 11 {
                return Err(HeadError::Invalid("vocabulary dimensions"));
            }
            let mut terms = HashMap::with_capacity(count);
            for index in 0..count {
                let n =
                    u16::from_le_bytes(take(bytes, 2)?.try_into().expect("fixed size")) as usize;
                let idf = f64::from_le_bytes(take(bytes, 8)?.try_into().expect("fixed size"));
                if !(1..=1024).contains(&n) || !idf.is_finite() || !(1.0..=100.0).contains(&idf) {
                    return Err(HeadError::Invalid("invalid vocabulary entry"));
                }
                let term = std::str::from_utf8(take(bytes, n)?)
                    .map_err(|_| HeadError::Invalid("invalid vocabulary UTF-8"))?;
                if terms.insert(term.to_owned(), (index, idf)).is_some() {
                    return Err(HeadError::Invalid("duplicate vocabulary term"));
                }
            }
            Ok(Vocabulary { terms })
        }
        if take(&mut bytes, 8)? != MAGIC {
            return Err(HeadError::Invalid("vocabulary magic"));
        }
        let word = vocab(&mut bytes, 20000)?;
        let character = vocab(&mut bytes, 30000)?;
        if !bytes.is_empty() {
            return Err(HeadError::Invalid("trailing vocabulary bytes"));
        }
        Ok(Self { word, character })
    }

    pub fn coefficient_count(&self) -> usize {
        STRUCTURAL_DIM + 5 * (self.word.terms.len() + self.character.terms.len())
    }

    /// Return sorted, unique structural and complete lexical feature vectors.
    pub fn features(
        &self,
        premise: &str,
        hypothesis: &str,
        scaler: &StructuralScaler,
    ) -> Result<([(usize, f64); STRUCTURAL_DIM], Sparse), HeadError> {
        let structural = scaler.transform(structural_features(premise, hypothesis)?)?;
        let mut out = structural.to_vec();
        let mut offset = STRUCTURAL_DIM;
        for (vocab, character) in [(&self.word, false), (&self.character, true)] {
            let n = vocab.terms.len();
            let a = vocab.vector(premise, character);
            let b = vocab.vector(hypothesis, character);
            let mut pairs = BTreeMap::<usize, (f64, f64)>::new();
            for &(i, v) in &a {
                pairs.entry(i).or_default().0 = v;
            }
            for &(i, v) in &b {
                pairs.entry(i).or_default().1 = v;
            }
            for block in 0..5 {
                for (&i, &(a, b)) in &pairs {
                    let value = match block {
                        0 => a,
                        1 => b,
                        2 => (a - b).abs(),
                        3 => a * b,
                        _ => a - b,
                    };
                    if value != 0.0 {
                        out.push((offset + block * n + i, value));
                    }
                }
            }
            offset += 5 * n;
        }
        Ok((structural, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for terms in [["aa", "aa bb"], ["aa ", " bb"]] {
            out.extend(2_u32.to_le_bytes());
            for term in terms {
                out.extend((term.len() as u16).to_le_bytes());
                out.extend(1_f64.to_le_bytes());
                out.extend(term.as_bytes());
            }
        }
        out
    }

    #[test]
    fn vocabulary_and_sublinear_normalization() {
        let bytes = fixture();
        let v = LexicalFeatures::load(bytes.as_slice(), Sha256::digest(&bytes).into()).unwrap();
        assert_eq!(v.coefficient_count(), 33);
        let a = v.word.vector("aa x bb", false);
        assert_eq!(a.len(), 2);
        assert!((a[0].1 - 2_f64.sqrt().recip()).abs() < 1e-15);
        let b = v.word.vector("aa aa bb", false);
        assert!(b[0].1 > b[1].1);
        assert!(v.word.vector("x y", false).is_empty());
        assert_eq!(v.character.vector("aa bb", true).len(), 2);
    }

    #[test]
    fn malformed_vocabulary_is_rejected() {
        let bytes = fixture();
        for i in 0..bytes.len() {
            assert!(LexicalFeatures::parse(&bytes[..i]).is_err());
        }
        let mut extra = bytes.clone();
        extra.push(0);
        assert!(LexicalFeatures::parse(&extra).is_err());
        let mut corrupt = bytes.clone();
        corrupt[14..22].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(LexicalFeatures::parse(&corrupt).is_err());
        assert!(matches!(
            LexicalFeatures::load(bytes.as_slice(), [0; 32]),
            Err(HeadError::Digest)
        ));
    }
}
