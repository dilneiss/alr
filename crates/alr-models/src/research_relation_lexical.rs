//! Bounded lexical feature extraction for the frozen normalized-text baseline.
use crate::research_quantized_head::HeadError;
use crate::research_relation_features::{
    structural_features_with_scratch, StructuralScaler, StructuralScratch, STRUCTURAL_DIM,
};
use sha2::{Digest, Sha256};
use std::collections::hash_map::RandomState;
use std::collections::HashMap;
use std::hash::BuildHasher;
use std::io::Read;

const MAGIC: &[u8; 8] = b"ALRTFI01";
const COMPACT_MAGIC: &[u8; 8] = b"ALRTFI02";
const MAX_BYTES: usize = 4 * 1024 * 1024;
type Sparse = Vec<(usize, f64)>;
pub type RelationFeatureView<'a> = ([(usize, f64); STRUCTURAL_DIM], &'a [(usize, f64)]);

/// Research-only lookup choices. No profile changes model weights or policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LookupProfile {
    /// Packed arrays and the standard randomized hash; conservative default.
    #[default]
    Compact,
    /// Packed arrays with the experimental short-key mixer.
    ShortHash,
    /// Conventional hash map, trading resident memory for lookup speed.
    Performance,
}

impl std::str::FromStr for LookupProfile {
    type Err = HeadError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "compact" => Ok(Self::Compact),
            "short-hash" => Ok(Self::ShortHash),
            "performance" => Ok(Self::Performance),
            _ => Err(HeadError::Invalid("unknown relation lookup profile")),
        }
    }
}

/// Caller-owned, reusable working storage. No model or decision state is
/// cached. Contents are overwritten logically on each extraction; this is
/// not a secure-memory/zeroization facility.
#[derive(Default)]
pub struct LexicalScratch {
    structural: StructuralScratch,
    hits: Sparse,
    offsets: Vec<usize>,
    bigram: String,
    premise: Sparse,
    hypothesis: Sparse,
    pairs: Vec<(usize, f64, f64)>,
    output: Sparse,
}

/// Role-independent, model-local vectors. Never serialized or exposed to
/// callers who could associate them with a different model.
pub(crate) struct PreparedLexicalText {
    word: Box<[(usize, f64)]>,
    character: Box<[(usize, f64)]>,
}

impl PreparedLexicalText {
    pub(crate) fn payload_bytes(&self) -> usize {
        std::mem::size_of_val(self.word.as_ref()) + std::mem::size_of_val(self.character.as_ref())
    }
}

#[derive(Debug)]
struct PackedVocabulary {
    arena: Box<[u8]>,
    offsets: Box<[u32]>,
    idf_indices: Box<[u16]>,
    idfs: Box<[f64]>,
    // Zero is empty; every occupied slot contains the original index + 1.
    slots: Box<[u16]>,
    hash: RandomState,
    short_seed: u64,
    max_probe: usize,
    short_hash: bool,
}

impl PackedVocabulary {
    fn len(&self) -> usize {
        self.idf_indices.len()
    }

    fn term(&self, index: usize) -> &[u8] {
        &self.arena[self.offsets[index] as usize..self.offsets[index + 1] as usize]
    }

    // Most character n-grams fit into a single machine word. Keep the full
    // byte comparison as the authority; the hash is only a lookup accelerator.
    fn term_hash(&self, term: &[u8]) -> u64 {
        if self.short_hash && term.len() <= 8 {
            let mut bytes = [0_u8; 8];
            bytes[..term.len()].copy_from_slice(term);
            let mut x = u64::from_le_bytes(bytes)
                ^ self.short_seed
                ^ (term.len() as u64).wrapping_mul(0x9e3779b97f4a7c15);
            x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
            x ^ (x >> 31)
        } else {
            self.hash.hash_one(term)
        }
    }

    fn find_slot(&self, term: &[u8], limit: usize) -> Option<(usize, Option<usize>, usize)> {
        let mask = self.slots.len() - 1;
        let mut slot = self.term_hash(term) as usize & mask;
        for probe in 0..limit {
            let stored = self.slots[slot];
            if stored == 0 {
                return Some((slot, None, probe));
            }
            let index = usize::from(stored) - 1;
            if self.term(index) == term {
                return Some((slot, Some(index), probe));
            }
            slot = (slot + 1) & mask;
        }
        None
    }

    fn get(&self, term: &str) -> Option<(usize, f64)> {
        let (_, index, _) = self.find_slot(term.as_bytes(), self.max_probe + 1)?;
        let index = index?;
        Some((index, self.idfs[usize::from(self.idf_indices[index])]))
    }

    fn from_parts(
        arena: Vec<u8>,
        offsets: Vec<u32>,
        weights: Vec<f64>,
        short_hash: bool,
    ) -> Result<Self, HeadError> {
        let count = weights.len();
        let mut idfs = weights.clone();
        idfs.sort_unstable_by(f64::total_cmp);
        idfs.dedup();
        let idf_indices = weights
            .iter()
            .map(|v| {
                idfs.binary_search_by(|a| a.total_cmp(v))
                    .expect("IDF present") as u16
            })
            .collect::<Vec<_>>();
        let hash = RandomState::new();
        let short_seed = hash.hash_one(0x414c525446493032_u64);
        let mut vocab = Self {
            arena: arena.into_boxed_slice(),
            offsets: offsets.into_boxed_slice(),
            idf_indices: idf_indices.into_boxed_slice(),
            idfs: idfs.into_boxed_slice(),
            slots: vec![0; (count * 2).next_power_of_two()].into_boxed_slice(),
            hash,
            short_seed,
            max_probe: 0,
            short_hash,
        };
        for index in 0..count {
            let (slot, existing, probe) = vocab
                .find_slot(vocab.term(index), vocab.slots.len())
                .ok_or(HeadError::Invalid("vocabulary hash table full"))?;
            if existing.is_some() {
                return Err(HeadError::Invalid("duplicate vocabulary term"));
            }
            vocab.slots[slot] = (index + 1) as u16;
            vocab.max_probe = vocab.max_probe.max(probe);
        }
        Ok(vocab)
    }

    fn storage(&self) -> VocabularyStorage {
        VocabularyStorage {
            terms: self.len(),
            term_bytes: self.arena.len(),
            offset_bytes: std::mem::size_of_val(&*self.offsets),
            idf_index_bytes: std::mem::size_of_val(&*self.idf_indices),
            idf_table_bytes: std::mem::size_of_val(&*self.idfs),
            slot_bytes: std::mem::size_of_val(&*self.slots),
            previous_payload_lower_bound: self.arena.len()
                + self.len() * std::mem::size_of::<(String, (usize, f64))>(),
            hashmap_payload_lower_bound: None,
        }
    }
}

#[derive(Debug)]
enum Vocabulary {
    Packed(PackedVocabulary),
    Performance {
        terms: HashMap<String, (usize, f64)>,
        term_bytes: usize,
    },
}

impl Vocabulary {
    fn from_parts(
        arena: Vec<u8>,
        offsets: Vec<u32>,
        weights: Vec<f64>,
        profile: LookupProfile,
    ) -> Result<Self, HeadError> {
        if profile != LookupProfile::Performance {
            return Ok(Self::Packed(PackedVocabulary::from_parts(
                arena,
                offsets,
                weights,
                profile == LookupProfile::ShortHash,
            )?));
        }
        let mut terms = HashMap::with_capacity(weights.len());
        for (index, (span, weight)) in offsets.windows(2).zip(weights).enumerate() {
            let term = std::str::from_utf8(&arena[span[0] as usize..span[1] as usize])
                .map_err(|_| HeadError::Invalid("invalid vocabulary UTF-8"))?;
            if terms.insert(term.to_owned(), (index, weight)).is_some() {
                return Err(HeadError::Invalid("duplicate vocabulary term"));
            }
        }
        Ok(Self::Performance {
            terms,
            term_bytes: arena.len(),
        })
    }

    fn len(&self) -> usize {
        match self {
            Self::Packed(v) => v.len(),
            Self::Performance { terms, .. } => terms.len(),
        }
    }

    fn get(&self, term: &str) -> Option<(usize, f64)> {
        match self {
            Self::Packed(v) => v.get(term),
            Self::Performance { terms, .. } => terms.get(term).copied(),
        }
    }

    fn storage(&self) -> VocabularyStorage {
        match self {
            Self::Packed(v) => v.storage(),
            Self::Performance { terms, term_bytes } => {
                let lower =
                    term_bytes + terms.len() * std::mem::size_of::<(String, (usize, f64))>();
                VocabularyStorage {
                    terms: terms.len(),
                    term_bytes: *term_bytes,
                    offset_bytes: 0,
                    idf_index_bytes: 0,
                    idf_table_bytes: 0,
                    slot_bytes: 0,
                    previous_payload_lower_bound: lower,
                    hashmap_payload_lower_bound: Some(lower),
                }
            }
        }
    }

    #[cfg(test)]
    fn vector(&self, text: &str, character: bool) -> Sparse {
        let mut scratch = LexicalScratch::default();
        self.vector_into(
            text,
            character,
            &mut scratch.hits,
            &mut scratch.offsets,
            &mut scratch.bigram,
            &mut scratch.premise,
        );
        scratch.premise
    }

    fn vector_into(
        &self,
        text: &str,
        character: bool,
        hits: &mut Sparse,
        offsets: &mut Vec<usize>,
        bigram: &mut String,
        out: &mut Sparse,
    ) {
        // Append hits contiguously, then reduce runs in coefficient order.
        // This avoids one tree lookup/allocation per distinct feature.
        hits.clear();
        hits.reserve(text.len());
        out.clear();
        offsets.clear();
        bigram.clear();
        let mut add = |term: &str| {
            if let Some((index, idf)) = self.get(term) {
                hits.push((index, idf));
            }
        };
        if character {
            // The caller already enforces single ASCII spaces and a scoped
            // lowercase alphabet. Slice by Unicode scalar boundaries.
            offsets.extend(text.char_indices().map(|(i, _)| i));
            offsets.push(text.len());
            for n in 3..=5 {
                for pair in offsets.windows(n + 1) {
                    add(&text[pair[0]..pair[n]]);
                }
            }
        } else {
            let words = text
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .filter(|s| s.chars().take(2).count() == 2);
            let mut previous = None;
            for word in words {
                add(word);
                if let Some(prev) = previous {
                    bigram.clear();
                    bigram.push_str(prev);
                    bigram.push(' ');
                    bigram.push_str(word);
                    add(bigram);
                }
                previous = Some(word);
            }
        }
        hits.sort_unstable_by_key(|&(index, _)| index);
        out.reserve(hits.len());
        let mut start = 0;
        while start < hits.len() {
            let (index, idf) = hits[start];
            let mut end = start + 1;
            while end < hits.len() && hits[end].0 == index {
                end += 1;
            }
            out.push((index, (1.0 + ((end - start) as f64).ln()) * idf));
            start = end;
        }
        let norm = out.iter().map(|(_, v)| v * v).sum::<f64>().sqrt();
        if norm > 0.0 {
            for (_, v) in out.iter_mut() {
                *v /= norm;
            }
        }
    }
}

/// Linear union of sorted unique vectors. Retain index order for reproducible
/// floating-point accumulation in both the old and new inference paths.
fn merge_pairs_into(a: &[(usize, f64)], b: &[(usize, f64)], pairs: &mut Vec<(usize, f64, f64)>) {
    pairs.clear();
    pairs.reserve(a.len() + b.len());
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        match (a.get(i), b.get(j)) {
            (Some(&(ai, av)), Some(&(bi, bv))) if ai == bi => {
                pairs.push((ai, av, bv));
                i += 1;
                j += 1;
            }
            (Some(&(ai, av)), other) if other.is_none_or(|&(bi, _)| ai < bi) => {
                pairs.push((ai, av, 0.0));
                i += 1;
            }
            (_, Some(&(bi, bv))) => {
                pairs.push((bi, 0.0, bv));
                j += 1;
            }
            _ => unreachable!("loop requires a remaining entry"),
        }
    }
}

#[cfg(test)]
fn merge_pairs(a: &[(usize, f64)], b: &[(usize, f64)]) -> Vec<(usize, f64, f64)> {
    let mut pairs = Vec::new();
    merge_pairs_into(a, b, &mut pairs);
    pairs
}

#[derive(Debug)]
pub struct LexicalFeatures {
    word: Vocabulary,
    character: Vocabulary,
}

/// Exact retained array payload lengths, excluding allocator metadata and RSS.
#[derive(Debug, serde::Serialize)]
pub struct VocabularyStorage {
    pub terms: usize,
    pub term_bytes: usize,
    pub offset_bytes: usize,
    pub idf_index_bytes: usize,
    pub idf_table_bytes: usize,
    pub slot_bytes: usize,
    pub previous_payload_lower_bound: usize,
    /// Present only for the conventional hash map; excludes unused buckets,
    /// control bytes and allocator overhead. Array fields are zero in this mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hashmap_payload_lower_bound: Option<usize>,
}

impl LexicalFeatures {
    pub fn load(reader: impl Read, expected: [u8; 32]) -> Result<Self, HeadError> {
        Self::load_with_profile(reader, expected, LookupProfile::default())
    }

    pub fn load_with_profile(
        reader: impl Read,
        expected: [u8; 32],
        profile: LookupProfile,
    ) -> Result<Self, HeadError> {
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
        Self::parse_with_profile(&bytes, profile)
    }

    #[cfg(test)]
    fn parse(bytes: &[u8]) -> Result<Self, HeadError> {
        Self::parse_with_profile(bytes, LookupProfile::default())
    }

    fn parse_with_profile(mut bytes: &[u8], profile: LookupProfile) -> Result<Self, HeadError> {
        fn take<'a>(bytes: &mut &'a [u8], n: usize) -> Result<&'a [u8], HeadError> {
            let (a, b) = bytes
                .split_at_checked(n)
                .ok_or(HeadError::Invalid("truncated vocabulary"))?;
            *bytes = b;
            Ok(a)
        }
        fn u16_value(bytes: &mut &[u8]) -> Result<usize, HeadError> {
            Ok(u16::from_le_bytes(take(bytes, 2)?.try_into().expect("fixed size")) as usize)
        }
        fn idf_value(bytes: &mut &[u8]) -> Result<f64, HeadError> {
            let idf = f64::from_le_bytes(take(bytes, 8)?.try_into().expect("fixed size"));
            if !idf.is_finite() || !(1.0..=100.0).contains(&idf) {
                return Err(HeadError::Invalid("invalid vocabulary IDF"));
            }
            Ok(idf)
        }
        fn vocab(
            bytes: &mut &[u8],
            max: usize,
            compact: bool,
            profile: LookupProfile,
        ) -> Result<Vocabulary, HeadError> {
            let count =
                u32::from_le_bytes(take(bytes, 4)?.try_into().expect("fixed size")) as usize;
            if !(1..=max).contains(&count) || count > bytes.len() / if compact { 6 } else { 11 } {
                return Err(HeadError::Invalid("vocabulary dimensions"));
            }
            let mut idfs = Vec::new();
            if compact {
                let n = u16_value(bytes)?;
                if !(1..=count).contains(&n) || n > bytes.len() / 8 {
                    return Err(HeadError::Invalid("invalid IDF table dimensions"));
                }
                for _ in 0..n {
                    let idf = idf_value(bytes)?;
                    if idfs.last().is_some_and(|&last| last >= idf) {
                        return Err(HeadError::Invalid("noncanonical IDF table"));
                    }
                    idfs.push(idf);
                }
            }
            let mut arena = Vec::new();
            let mut offsets = Vec::with_capacity(count + 1);
            offsets.push(0);
            let mut weights = Vec::with_capacity(count);
            let mut previous = Vec::<u8>::new();
            let mut used = vec![false; idfs.len()];
            for _ in 0..count {
                let (raw, idf) = if compact {
                    let prefix = u16_value(bytes)?;
                    let suffix = u16_value(bytes)?;
                    let id = u16_value(bytes)?;
                    if prefix > previous.len()
                        || suffix == 0
                        || prefix + suffix > 1024
                        || id >= idfs.len()
                    {
                        return Err(HeadError::Invalid("invalid compact vocabulary entry"));
                    }
                    let tail = take(bytes, suffix)?;
                    // Strictly increasing byte order and maximal shared prefix.
                    if prefix < previous.len() && tail[0] <= previous[prefix] {
                        return Err(HeadError::Invalid("noncanonical compact vocabulary order"));
                    }
                    previous.truncate(prefix);
                    previous.extend_from_slice(tail);
                    used[id] = true;
                    (previous.as_slice(), idfs[id])
                } else {
                    let n = u16_value(bytes)?;
                    let idf = idf_value(bytes)?;
                    if !(1..=1024).contains(&n) {
                        return Err(HeadError::Invalid("invalid vocabulary entry"));
                    }
                    (take(bytes, n)?, idf)
                };
                std::str::from_utf8(raw)
                    .map_err(|_| HeadError::Invalid("invalid vocabulary UTF-8"))?;
                arena.extend_from_slice(raw);
                offsets.push(arena.len() as u32);
                weights.push(idf);
            }
            if used.iter().any(|&value| !value) {
                return Err(HeadError::Invalid("unused compact IDF entry"));
            }
            Vocabulary::from_parts(arena, offsets, weights, profile)
        }
        let compact = match take(&mut bytes, 8)? {
            magic if magic == MAGIC => false,
            magic if magic == COMPACT_MAGIC => true,
            _ => return Err(HeadError::Invalid("vocabulary magic")),
        };
        let word = vocab(&mut bytes, 20000, compact, profile)?;
        let character = vocab(&mut bytes, 30000, compact, profile)?;
        if !bytes.is_empty() {
            return Err(HeadError::Invalid("trailing vocabulary bytes"));
        }
        Ok(Self { word, character })
    }

    pub fn coefficient_count(&self) -> usize {
        STRUCTURAL_DIM + 5 * (self.word.len() + self.character.len())
    }

    pub fn storage(&self) -> [VocabularyStorage; 2] {
        [self.word.storage(), self.character.storage()]
    }

    /// Return sorted, unique structural and complete lexical feature vectors.
    pub fn features(
        &self,
        premise: &str,
        hypothesis: &str,
        scaler: &StructuralScaler,
    ) -> Result<([(usize, f64); STRUCTURAL_DIM], Sparse), HeadError> {
        let mut scratch = LexicalScratch::default();
        let (structural, _) =
            self.features_with_scratch(premise, hypothesis, scaler, &mut scratch)?;
        Ok((structural, scratch.output))
    }

    /// Reuse caller-owned buffers; returned features borrow the scratch.
    pub fn features_with_scratch<'a>(
        &self,
        premise: &str,
        hypothesis: &str,
        scaler: &StructuralScaler,
        scratch: &'a mut LexicalScratch,
    ) -> Result<RelationFeatureView<'a>, HeadError> {
        self.features_with_prepared(premise, hypothesis, scaler, scratch, None, None)
    }

    pub(crate) fn prepare_text(
        &self,
        text: &str,
        scratch: &mut LexicalScratch,
    ) -> PreparedLexicalText {
        self.word.vector_into(
            text,
            false,
            &mut scratch.hits,
            &mut scratch.offsets,
            &mut scratch.bigram,
            &mut scratch.premise,
        );
        let word = scratch.premise.clone().into_boxed_slice();
        self.character.vector_into(
            text,
            true,
            &mut scratch.hits,
            &mut scratch.offsets,
            &mut scratch.bigram,
            &mut scratch.premise,
        );
        PreparedLexicalText {
            word,
            character: scratch.premise.clone().into_boxed_slice(),
        }
    }

    pub(crate) fn features_with_prepared<'a>(
        &self,
        premise: &str,
        hypothesis: &str,
        scaler: &StructuralScaler,
        scratch: &'a mut LexicalScratch,
        prepared_premise: Option<&PreparedLexicalText>,
        prepared_hypothesis: Option<&PreparedLexicalText>,
    ) -> Result<RelationFeatureView<'a>, HeadError> {
        scratch.output.clear();
        let structural = scaler.transform(structural_features_with_scratch(
            premise,
            hypothesis,
            &mut scratch.structural,
        )?)?;
        let out = &mut scratch.output;
        out.extend_from_slice(&structural);
        let mut offset = STRUCTURAL_DIM;
        for (vocab, character) in [(&self.word, false), (&self.character, true)] {
            let n = vocab.len();
            if prepared_premise.is_none() {
                vocab.vector_into(
                    premise,
                    character,
                    &mut scratch.hits,
                    &mut scratch.offsets,
                    &mut scratch.bigram,
                    &mut scratch.premise,
                );
            }
            if prepared_hypothesis.is_none() {
                vocab.vector_into(
                    hypothesis,
                    character,
                    &mut scratch.hits,
                    &mut scratch.offsets,
                    &mut scratch.bigram,
                    &mut scratch.hypothesis,
                );
            }
            let a = prepared_premise.map_or(scratch.premise.as_slice(), |p| {
                if character {
                    p.character.as_ref()
                } else {
                    p.word.as_ref()
                }
            });
            let b = prepared_hypothesis.map_or(scratch.hypothesis.as_slice(), |p| {
                if character {
                    p.character.as_ref()
                } else {
                    p.word.as_ref()
                }
            });
            merge_pairs_into(a, b, &mut scratch.pairs);
            let pairs = &scratch.pairs;
            out.reserve(5 * pairs.len());
            for block in 0..5 {
                for &(i, a, b) in pairs {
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

    #[test]
    fn lookup_profiles_preserve_feature_order_and_reject_duplicate_terms() {
        let scaler: StructuralScaler =
            serde_json::from_value(serde_json::json!({"mean":vec![0.;13],"scale":vec![1.;13]}))
                .unwrap();
        let profiles = [
            LookupProfile::Compact,
            LookupProfile::ShortHash,
            LookupProfile::Performance,
        ];
        for bytes in [fixture(), compact_fixture()] {
            let reference = LexicalFeatures::parse(&bytes).unwrap();
            for profile in profiles {
                let model = LexicalFeatures::load_with_profile(
                    bytes.as_slice(),
                    Sha256::digest(&bytes).into(),
                    profile,
                )
                .unwrap();
                for (a, b) in [
                    ("aa aa bb", "aa bb"),
                    ("zz", "yy"),
                    ("a b", "aa bb"),
                    ("aa bb", "aa aa bb"),
                ] {
                    assert_eq!(
                        model.features(a, b, &scaler).unwrap(),
                        reference.features(a, b, &scaler).unwrap()
                    );
                }
                let storage = model.storage();
                assert_eq!(
                    storage[0].hashmap_payload_lower_bound.is_some(),
                    profile == LookupProfile::Performance
                );
                assert!(
                    LexicalFeatures::load_with_profile(bytes.as_slice(), [0; 32], profile).is_err()
                );
            }
        }
        for profile in profiles {
            assert!(
                Vocabulary::from_parts(b"aaaa".to_vec(), vec![0, 2, 4], vec![1., 2.], profile)
                    .is_err()
            );
        }
        assert!("unknown".parse::<LookupProfile>().is_err());
        assert_eq!(LookupProfile::default(), LookupProfile::Compact);
    }

    #[test]
    fn short_hash_and_bounded_probe_preserve_exact_lookup() {
        let terms = (0..4096)
            .map(|i| format!("{i:04x}"))
            .chain([
                "ação".to_owned(),
                "não".to_owned(),
                "abcdefgh".to_owned(),
                "abcdefghi".to_owned(),
                "palavra longa".to_owned(),
            ])
            .collect::<Vec<_>>();
        let mut arena = Vec::new();
        let mut offsets = vec![0];
        let weights = (0..terms.len())
            .map(|i| 1.0 + (i % 23) as f64)
            .collect::<Vec<_>>();
        for term in &terms {
            arena.extend_from_slice(term.as_bytes());
            offsets.push(arena.len() as u32);
        }
        let v = PackedVocabulary::from_parts(arena, offsets, weights.clone(), true).unwrap();
        assert!(v.max_probe < v.slots.len());
        for (index, term) in terms.iter().enumerate() {
            assert_eq!(v.get(term), Some((index, weights[index])));
        }
        for i in 0..8192 {
            assert_eq!(v.get(&format!("z{i:04x}")), None);
        }
        for term in [
            "",
            "a",
            "aa",
            "a\0",
            "aaaaaaa",
            "aaaaaaaa",
            "aaaaaaaaa",
            "açao",
            "nao",
        ] {
            assert_eq!(v.get(term), None);
        }
        // Find an actual collision in the populated table and verify that
        // a missing key cannot be accepted solely on its initial slot.
        let mut collision = false;
        for i in 0..8192 {
            let key = format!("x{i:04x}");
            let slot = v.term_hash(key.as_bytes()) as usize & (v.slots.len() - 1);
            if v.slots[slot] != 0 {
                assert_eq!(v.get(&key), None);
                collision = true;
                break;
            }
        }
        assert!(collision);
    }

    #[test]
    fn packed_vocabulary_preserves_original_indices_and_exact_collision_checks() {
        let terms = ["zz", "ação", "aa", "ab", "ac", "ad", "ae", "af"];
        let weights = [1.5, 2.0, 1.5, 3.0, 2.0, 1.0, 1.0, 2.0];
        let mut arena = Vec::new();
        let mut offsets = vec![0];
        for term in terms {
            arena.extend_from_slice(term.as_bytes());
            offsets.push(arena.len() as u32);
        }
        let v = PackedVocabulary::from_parts(arena, offsets, weights.to_vec(), false).unwrap();
        for (index, term) in terms.iter().enumerate() {
            assert_eq!(v.get(term), Some((index, weights[index])));
        }
        for i in 0..1000 {
            assert_eq!(v.get(&format!("missing{i}")), None);
        }
        let stats = v.storage();
        assert_eq!(stats.idf_table_bytes, 4 * 8);
        assert_eq!(stats.slot_bytes, 16 * 2);
        assert!(
            PackedVocabulary::from_parts(b"aaaa".to_vec(), vec![0, 2, 4], vec![1., 2.], false)
                .is_err()
        );
    }

    fn compact_fixture() -> Vec<u8> {
        let mut out = COMPACT_MAGIC.to_vec();
        for terms in [["aa", "aa bb"], ["aa ", " bb"]] {
            let mut terms = terms;
            terms.sort_unstable();
            out.extend(2_u32.to_le_bytes());
            out.extend(1_u16.to_le_bytes());
            out.extend(1_f64.to_le_bytes());
            let mut prev: &[u8] = b"";
            for term in terms {
                let bytes = term.as_bytes();
                let n = prev.iter().zip(bytes).take_while(|(a, b)| a == b).count();
                out.extend((n as u16).to_le_bytes());
                out.extend(((bytes.len() - n) as u16).to_le_bytes());
                out.extend(0_u16.to_le_bytes());
                out.extend(&bytes[n..]);
                prev = bytes;
            }
        }
        out
    }

    #[test]
    fn compact_vocabulary_reconstructs_terms_and_rejects_malformed_entries() {
        let bytes = compact_fixture();
        let v = LexicalFeatures::load(bytes.as_slice(), Sha256::digest(&bytes).into()).unwrap();
        assert_eq!(v.coefficient_count(), 33);
        assert_eq!(v.word.get("aa bb"), Some((1, 1.0)));
        assert_eq!(v.character.get(" bb"), Some((0, 1.0)));
        assert_eq!(
            v.word.vector("aa aa bb", false),
            LexicalFeatures::parse(&fixture())
                .unwrap()
                .word
                .vector("aa aa bb", false)
        );
        for n in 0..bytes.len() {
            assert!(LexicalFeatures::parse(&bytes[..n]).is_err());
        }
        let mut broken = bytes.clone();
        broken[22..24].copy_from_slice(&1_u16.to_le_bytes());
        assert!(LexicalFeatures::parse(&broken).is_err());
        let mut broken = bytes.clone();
        broken[26..28].copy_from_slice(&1_u16.to_le_bytes());
        assert!(LexicalFeatures::parse(&broken).is_err());
        let mut broken = bytes.clone();
        broken.push(0);
        assert!(LexicalFeatures::parse(&broken).is_err());
    }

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

    #[test]
    fn linear_merge_handles_disjoint_overlap_and_empty_vectors() {
        let a = [(1, 0.2), (3, 0.4), (8, 0.6)];
        let b = [(0, 0.1), (3, 0.5), (9, 0.8)];
        assert_eq!(
            merge_pairs(&a, &b),
            vec![
                (0, 0., 0.1),
                (1, 0.2, 0.),
                (3, 0.4, 0.5),
                (8, 0.6, 0.),
                (9, 0., 0.8)
            ]
        );
        assert_eq!(
            merge_pairs(&a, &[]),
            vec![(1, 0.2, 0.), (3, 0.4, 0.), (8, 0.6, 0.)]
        );
        assert_eq!(
            merge_pairs(&[], &b),
            vec![(0, 0., 0.1), (3, 0., 0.5), (9, 0., 0.8)]
        );
        assert!(merge_pairs(&[], &[]).is_empty());
    }

    #[test]
    fn repeated_hits_preserve_exact_tfidf_order() {
        let bytes = fixture();
        let v = LexicalFeatures::parse(&bytes).unwrap();
        let raw = 1.0 + 3_f64.ln();
        let norm = (raw * raw + 1.).sqrt();
        assert_eq!(
            v.word.vector("aa aa aa bb", false),
            vec![(0, raw / norm), (1, 1. / norm)]
        );
    }

    #[test]
    fn reused_scratch_has_no_stale_features_after_long_short_or_invalid_input() {
        let v = LexicalFeatures::parse(&fixture()).unwrap();
        let scaler: StructuralScaler =
            serde_json::from_value(serde_json::json!({"mean":vec![0.;13],"scale":vec![1.;13]}))
                .unwrap();
        let mut scratch = LexicalScratch::default();
        let long = "aa bb ".repeat(100) + "aa";
        for (a, b) in [
            (long.as_str(), "aa bb"),
            ("zz", "yy"),
            ("aa bb", "aa bb"),
            ("aa", "bb"),
        ] {
            let expected = v.features(a, b, &scaler).unwrap();
            let (s, l) = v
                .features_with_scratch(a, b, &scaler, &mut scratch)
                .unwrap();
            assert_eq!(s, expected.0);
            assert_eq!(l, expected.1);
            assert!(l.windows(2).all(|w| w[0].0 < w[1].0));
        }
        assert!(v
            .features_with_scratch("", "aa", &scaler, &mut scratch)
            .is_err());
        let expected = v.features("zz", "yy", &scaler).unwrap();
        let (s, l) = v
            .features_with_scratch("zz", "yy", &scaler, &mut scratch)
            .unwrap();
        assert_eq!(s, expected.0);
        assert_eq!(l, expected.1);
        assert_eq!(l.len(), STRUCTURAL_DIM);
    }
}
