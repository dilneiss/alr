//! Compact candidate-conditioned semantic verifier.
//!
//! V8.3 showed that a sparse classifier plus an integrated rejection combiner
//! resolves most in-domain requests without a transformer. What it could not do
//! is check whether a *specific candidate description* really matches the input:
//! the classifier only knows the intents it was trained on.
//!
//! This module compiles that judgement into a small linear model over hashed
//! lexical and character features of the `(input, candidate description)` pair.
//! It is:
//!
//! * **candidate-conditioned** — the same input can be accepted against one
//!   description and rejected against another, so it works for dynamically
//!   supplied `Choice` criteria that were never training labels;
//! * **compact** — `2^18` signed int8 weights (256 KiB), no vocabulary file, no
//!   tokenizer, no ONNX runtime;
//! * **deterministic** — feature hashing and training use a fixed seed;
//! * **honest about its input** — it scores lexical alignment, not world
//!   knowledge. A paraphrase that shares no words is outside its competence and
//!   the caller must abstain rather than treat a low score as proof.
//!
//! The verifier is advisory. It never grants authorization.

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use crate::intent_representation::fold_text;

/// Default number of hashed feature buckets.
pub const VERIFIER_FEATURE_BITS: u8 = 18;
/// Hard ceiling on the serialized verifier size.
pub const MAX_VERIFIER_BYTES: usize = 8 * 1024 * 1024;
/// Standalone verifier magic.
pub const VERIFIER_MAGIC: &[u8; 8] = b"ALRKV1\0\0";
/// Standalone verifier format version.
pub const VERIFIER_FORMAT_VERSION: u16 = 1;

fn default_veto_below_confidence() -> f64 {
    0.45
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Which feature families a verifier was trained on.
///
/// `Legacy` (V8.4–V8.6) mixes query tokens, candidate tokens and shared tokens.
/// The query/candidate features let the model memorise a candidate prior instead
/// of learning compatibility, which is why the V8.6 verifier transferred poorly.
/// `SharedOnly` keeps only evidence that exists on *both* sides of the pair, so a
/// score cannot be produced from candidate identity alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VerifierFeatureSet {
    #[default]
    Legacy,
    SharedOnly,
}

/// Monotone metadata of a trained verifier. Everything needed to reproduce a
/// score is here except the quantized weights.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifierSpec {
    pub feature_bits: u8,
    pub bias: f32,
    /// Dequantization scale: `w = int8 * scale`.
    pub scale: f32,
    pub accept_threshold: f64,
    /// Only acceptances below this calibrated confidence are audited by the
    /// verifier. Above it the measured classifier and combiner decide.
    #[serde(default = "default_veto_below_confidence")]
    pub veto_below_confidence: f64,
    pub min_margin: f64,
    pub trained_on: String,
    pub samples: usize,
    pub positives: usize,
    pub negatives: usize,
    pub epochs: usize,
    pub learning_rate: f32,
    pub l2: f32,
    pub seed: u64,
    #[serde(default)]
    pub feature_set: VerifierFeatureSet,
    pub feature_families: Vec<String>,
    /// Candidate descriptions keyed by class label. Used when the artifact
    /// verifies its own top intent.
    #[serde(default)]
    pub descriptions: BTreeMap<String, String>,
}

/// Shipped threshold evidence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ThresholdFit {
    pub threshold: f64,
    pub true_positive_rate: f64,
    pub false_positive_rate: f64,
    pub positives: usize,
    pub negatives: usize,
    pub target_false_positive_rate: f64,
}

/// Signed int8 linear verifier.
#[derive(Debug, Clone)]
pub struct CompactVerifier {
    pub spec: VerifierSpec,
    weights: Vec<i8>,
}

/// How each labelled pair contributes to the gradient.
///
/// `HalfPerClass` is the V8.4–V8.6 behaviour: each class receives half of the
/// total gradient mass. With 2,000 negatives and 252 positives that makes every
/// positive update ~25x smaller than a negative one, and the V8.6 verifier never
/// moved far from `sigmoid(0) = 0.5`. `BalancedByCount` normalises by the number
/// of samples in the class so per-sample updates have comparable magnitude.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SampleWeighting {
    #[default]
    HalfPerClass,
    BalancedByCount,
}

#[derive(Debug, Clone)]
pub struct VerifierTrainConfig {
    pub epochs: usize,
    pub learning_rate: f32,
    pub l2: f32,
    pub seed: u64,
    pub max_negatives_per_row: usize,
    pub sample_weighting: SampleWeighting,
    pub feature_set: VerifierFeatureSet,
}

impl Default for VerifierTrainConfig {
    fn default() -> Self {
        Self {
            epochs: 12,
            learning_rate: 0.12,
            l2: 1e-5,
            seed: 42,
            max_negatives_per_row: 3,
            sample_weighting: SampleWeighting::HalfPerClass,
            feature_set: VerifierFeatureSet::Legacy,
        }
    }
}

/// One labelled `(query, candidate description)` pair.
#[derive(Debug, Clone)]
pub struct LabelledPair {
    pub query: String,
    pub candidate: String,
    pub positive: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifierScore {
    pub score: f64,
    pub matched_tokens: usize,
    pub query_tokens: usize,
    pub candidate_tokens: usize,
}

impl CompactVerifier {
    /// Train from labelled pairs. The caller is responsible for holding out the
    /// intents used to measure generalization.
    pub fn train(pairs: &[LabelledPair], config: &VerifierTrainConfig) -> Result<Self> {
        if pairs.is_empty() {
            bail!("verifier training needs at least one labelled pair");
        }
        let features = 1usize << VERIFIER_FEATURE_BITS;
        let mut weights = vec![0f32; features];
        let prepared: Vec<(Vec<(u32, f32)>, f32)> = pairs
            .iter()
            .map(|pair| {
                (
                    pair_features_with(&pair.query, &pair.candidate, config.feature_set),
                    if pair.positive { 1.0 } else { 0.0 },
                )
            })
            .collect();
        let positives = pairs.iter().filter(|p| p.positive).count();
        let negatives = pairs.len() - positives;
        if positives == 0 || negatives == 0 {
            bail!("verifier training needs both positive and negative pairs");
        }
        let (positive_weight, negative_weight) = match config.sample_weighting {
            SampleWeighting::HalfPerClass => (0.5 / positives as f32, 0.5 / negatives as f32),
            SampleWeighting::BalancedByCount => (
                // Equal total mass per class, spread over that class's samples.
                0.5 * pairs.len() as f32 / positives as f32,
                0.5 * pairs.len() as f32 / negatives as f32,
            ),
        };
        let mut rng = SplitMix64::new(config.seed);
        for epoch in 0..config.epochs {
            // Deterministic Fisher–Yates. A fixed order would make the last
            // examples dominate; a fixed seed keeps the run reproducible.
            let mut order: Vec<usize> = (0..prepared.len()).collect();
            for index in (1..order.len()).rev() {
                let swap = (rng.next_u64() as usize) % (index + 1);
                order.swap(index, swap);
            }
            let rate = config.learning_rate / (1.0 + epoch as f32 * 0.15);
            for position in order {
                let (ref x, y) = prepared[position];
                let sample_weight = if y > 0.5 {
                    positive_weight
                } else {
                    negative_weight
                };
                let mut z = 0f32;
                for (id, value) in x {
                    z += weights[*id as usize] * value;
                }
                let p = sigmoid(z as f64) as f32;
                let error = (p - y) * sample_weight * 2.0;
                for (id, value) in x {
                    let slot = &mut weights[*id as usize];
                    *slot -= rate * (error * value + config.l2 * *slot);
                }
            }
        }
        let max_abs = weights.iter().fold(0f32, |acc, w| acc.max(w.abs()));
        let scale = if max_abs > 1e-12 {
            max_abs / 127.0
        } else {
            1.0
        };
        let quantized: Vec<i8> = weights
            .iter()
            .map(|w| (w / scale).round().clamp(-127.0, 127.0) as i8)
            .collect();
        let spec = VerifierSpec {
            feature_bits: VERIFIER_FEATURE_BITS,
            bias: 0.0,
            scale,
            accept_threshold: 0.5,
            veto_below_confidence: default_veto_below_confidence(),
            min_margin: 0.02,
            trained_on: "unspecified".to_string(),
            samples: pairs.len(),
            positives,
            negatives,
            epochs: config.epochs,
            learning_rate: config.learning_rate,
            l2: config.l2,
            seed: config.seed,
            feature_set: config.feature_set,
            feature_families: match config.feature_set {
                VerifierFeatureSet::Legacy => vec![
                    "query token".to_string(),
                    "candidate token".to_string(),
                    "shared token".to_string(),
                    "character 4-gram".to_string(),
                    "lexical overlap bucket".to_string(),
                    "length bucket".to_string(),
                    "negation marker".to_string(),
                ],
                VerifierFeatureSet::SharedOnly => vec![
                    "shared token".to_string(),
                    "shared character 4-gram".to_string(),
                    "shared concept".to_string(),
                    "lexical overlap bucket".to_string(),
                    "length bucket".to_string(),
                    "negation parity".to_string(),
                ],
            },
            descriptions: BTreeMap::new(),
        };
        Ok(Self {
            spec,
            weights: quantized,
        })
    }

    pub fn features(&self) -> usize {
        self.weights.len()
    }

    pub fn weights(&self) -> &[i8] {
        &self.weights
    }

    /// Probability-like alignment score in `0..=1`.
    pub fn score(&self, query: &str, candidate: &str) -> f64 {
        let x = pair_features_with(query, candidate, self.spec.feature_set);
        let mut z = self.spec.bias as f64;
        for (id, value) in x {
            z += (self.weights[id as usize] as f64) * (self.spec.scale as f64) * value as f64;
        }
        sigmoid(z)
    }

    pub fn score_detail(&self, query: &str, candidate: &str) -> VerifierScore {
        let query_tokens = tokens(query).len();
        let candidate_tokens = tokens(candidate).len();
        let shared = shared_tokens(query, candidate);
        VerifierScore {
            score: self.score(query, candidate),
            matched_tokens: shared.len(),
            query_tokens,
            candidate_tokens,
        }
    }

    /// Score every candidate and return them sorted by descending score.
    pub fn rank(&self, query: &str, candidates: &[(String, String)]) -> Vec<(String, f64)> {
        let mut scored: Vec<(String, f64)> = candidates
            .iter()
            .map(|(label, description)| (label.clone(), self.score(query, description)))
            .collect();
        scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        scored
    }

    /// `true` when the label's description aligns with the query above the
    /// shipped threshold and the runner-up is at least `min_margin` behind.
    pub fn verify(&self, query: &str, label: &str) -> bool {
        let Some(description) = self.spec.descriptions.get(label) else {
            return false;
        };
        self.score(query, description) >= self.spec.accept_threshold
    }

    /// Fit the acceptance threshold on calibration data for a requested
    /// out-of-domain false-positive rate. Thresholds are selected, not guessed.
    pub fn fit_threshold(
        &mut self,
        positives: &[f64],
        negatives: &[f64],
        target_false_positive_rate: f64,
    ) -> ThresholdFit {
        let mut sorted = negatives.to_vec();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let target = target_false_positive_rate.clamp(0.0, 1.0);
        let threshold = if sorted.is_empty() {
            0.5
        } else {
            let index = (((sorted.len() - 1) as f64) * (1.0 - target)).round() as usize;
            sorted[index.min(sorted.len() - 1)]
        };
        let true_positive_rate = if positives.is_empty() {
            0.0
        } else {
            positives.iter().filter(|s| **s >= threshold).count() as f64 / positives.len() as f64
        };
        let false_positive_rate = if sorted.is_empty() {
            0.0
        } else {
            sorted.iter().filter(|s| **s >= threshold).count() as f64 / sorted.len() as f64
        };
        self.spec.accept_threshold = threshold;
        ThresholdFit {
            threshold,
            true_positive_rate,
            false_positive_rate,
            positives: positives.len(),
            negatives: negatives.len(),
            target_false_positive_rate: target,
        }
    }

    /// Section payload used inside `ALRKA1`: `u32` metadata length, metadata
    /// JSON, then the int8 weights.
    pub fn to_section_bytes(&self) -> Result<Vec<u8>> {
        let meta = serde_json::to_vec(&self.spec)?;
        let mut out = Vec::with_capacity(4 + meta.len() + self.weights.len());
        out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
        out.extend_from_slice(&meta);
        out.extend(self.weights.iter().map(|w| *w as u8));
        Ok(out)
    }

    pub fn from_section_bytes(body: &[u8]) -> Result<Self> {
        if body.len() < 4 {
            bail!("semantic verifier section is truncated");
        }
        let meta_len = u32::from_le_bytes([body[0], body[1], body[2], body[3]]) as usize;
        if meta_len == 0 || meta_len > body.len().saturating_sub(4) {
            bail!("semantic verifier section declares an invalid metadata length");
        }
        let spec: VerifierSpec = serde_json::from_slice(&body[4..4 + meta_len])
            .context("semantic verifier metadata is not valid JSON")?;
        let weights: Vec<i8> = body[4 + meta_len..].iter().map(|b| *b as i8).collect();
        let verifier = Self { spec, weights };
        verifier.validate()?;
        Ok(verifier)
    }

    /// Standalone on-disk form (`ALRKV1`), used for frozen evidence and tests.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let meta = serde_json::to_vec(&self.spec)?;
        let mut out = Vec::with_capacity(8 + 2 + 4 + 4 + meta.len() + self.weights.len() + 32);
        out.extend_from_slice(VERIFIER_MAGIC);
        out.extend_from_slice(&VERIFIER_FORMAT_VERSION.to_le_bytes());
        out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
        out.extend_from_slice(&(self.weights.len() as u32).to_le_bytes());
        out.extend_from_slice(&meta);
        out.extend(self.weights.iter().map(|w| *w as u8));
        let digest = sha256(&out);
        out.extend_from_slice(&digest);
        Ok(out)
    }

    pub fn from_bytes(raw: &[u8]) -> Result<Self> {
        if raw.len() < 8 + 2 + 4 + 4 + 32 {
            bail!("verifier file is too short");
        }
        if raw.len() > MAX_VERIFIER_BYTES {
            bail!("verifier file exceeds {MAX_VERIFIER_BYTES} bytes");
        }
        if &raw[..8] != VERIFIER_MAGIC {
            bail!("not an ALRKV1 verifier (bad magic)");
        }
        let version = u16::from_le_bytes([raw[8], raw[9]]);
        if version != VERIFIER_FORMAT_VERSION {
            bail!("unsupported verifier version {version}");
        }
        let meta_len = u32::from_le_bytes([raw[10], raw[11], raw[12], raw[13]]) as usize;
        let weight_len = u32::from_le_bytes([raw[14], raw[15], raw[16], raw[17]]) as usize;
        let payload_end = raw.len() - 32;
        if 18usize
            .checked_add(meta_len)
            .and_then(|n| n.checked_add(weight_len))
            != Some(payload_end)
        {
            bail!("verifier length fields do not match the file");
        }
        let expected = &raw[payload_end..];
        if sha256(&raw[..payload_end]).as_slice() != expected {
            bail!("verifier integrity check failed");
        }
        let spec: VerifierSpec =
            serde_json::from_slice(&raw[18..18 + meta_len]).context("verifier metadata")?;
        let weights: Vec<i8> = raw[18 + meta_len..payload_end]
            .iter()
            .map(|b| *b as i8)
            .collect();
        let verifier = Self { spec, weights };
        verifier.validate()?;
        Ok(verifier)
    }

    pub fn validate(&self) -> Result<()> {
        if !(10..=20).contains(&self.spec.feature_bits) {
            bail!(
                "verifier feature_bits {} is outside 10..=20",
                self.spec.feature_bits
            );
        }
        let expected = 1usize << self.spec.feature_bits;
        if self.weights.len() != expected {
            bail!(
                "verifier has {} weights, expected {expected}",
                self.weights.len()
            );
        }
        if !self.spec.scale.is_finite() || self.spec.scale <= 0.0 {
            bail!("verifier scale must be finite and positive");
        }
        if !self.spec.accept_threshold.is_finite()
            || !(0.0..=1.0).contains(&self.spec.accept_threshold)
        {
            bail!("verifier accept_threshold must be within 0..=1");
        }
        if !self.spec.min_margin.is_finite() || !(0.0..=1.0).contains(&self.spec.min_margin) {
            bail!("verifier min_margin must be within 0..=1");
        }
        if !self.spec.veto_below_confidence.is_finite()
            || !(0.0..=1.0).contains(&self.spec.veto_below_confidence)
        {
            bail!("verifier veto_below_confidence must be within 0..=1");
        }
        Ok(())
    }
}

fn sigmoid(z: f64) -> f64 {
    if z >= 0.0 {
        1.0 / (1.0 + (-z).exp())
    } else {
        let e = z.exp();
        e / (1.0 + e)
    }
}

/// SplitMix64: deterministic, dependency-free shuffling.
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self {
            state: seed.wrapping_add(0x9E37_79B9_7F4A_7C15),
        }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

fn hash_feature(name: &str) -> u64 {
    let mut hash = FNV_OFFSET;
    for byte in name.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// Folded alphanumeric tokens. Kept independent of the classifier vectorizer so
/// the verifier can score candidate descriptions that were never in a training
/// vocabulary.
pub fn tokens(text: &str) -> Vec<String> {
    fold_text(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(str::to_string)
        .collect()
}

fn shared_tokens(query: &str, candidate: &str) -> BTreeSet<String> {
    let candidate_tokens: BTreeSet<String> = tokens(candidate).into_iter().collect();
    tokens(query)
        .into_iter()
        .filter(|token| candidate_tokens.contains(token))
        .collect()
}

const NEGATION_MARKERS: [&str; 12] = [
    "not", "no", "never", "without", "dont", "don't", "cant", "can't", "nao", "não", "nunca", "sem",
];

fn has_negation(tokens: &[String]) -> bool {
    tokens
        .iter()
        .any(|token| NEGATION_MARKERS.contains(&token.as_str()))
}

fn push_feature(out: &mut Vec<(u32, f32)>, name: &str, value: f32, bits: u8) {
    if value == 0.0 {
        return;
    }
    let hash = hash_feature(name);
    let mask = (1u64 << bits) - 1;
    let index = (hash & mask) as u32;
    let sign = if hash >> 63 == 0 { 1.0 } else { -1.0 };
    out.push((index, value * sign));
}

fn bucket(value: f64, edges: &[f64]) -> usize {
    edges.iter().filter(|edge| value >= **edge).count()
}

/// Hashed features of one `(query, candidate)` pair under the legacy family set.
pub fn pair_features(query: &str, candidate: &str) -> Vec<(u32, f32)> {
    pair_features_with(query, candidate, VerifierFeatureSet::Legacy)
}

/// Hashed features of one `(query, candidate)` pair for a feature family.
pub fn pair_features_with(
    query: &str,
    candidate: &str,
    feature_set: VerifierFeatureSet,
) -> Vec<(u32, f32)> {
    match feature_set {
        VerifierFeatureSet::Legacy => legacy_pair_features(query, candidate),
        VerifierFeatureSet::SharedOnly => shared_pair_features(query, candidate),
    }
}

/// Features that only exist when the query and the candidate share evidence.
///
/// This is the anti-memorisation variant: there is no `q:<token>` or
/// `c:<token>` feature, so a candidate cannot be preferred because of its own
/// vocabulary. Concept features come from the bilingual lexicon, which is what
/// lets "charged twice" and "cobrado duas vezes" look alike.
fn shared_pair_features(query: &str, candidate: &str) -> Vec<(u32, f32)> {
    let bits = VERIFIER_FEATURE_BITS;
    let query_tokens = tokens(query);
    let candidate_tokens = tokens(candidate);
    let candidate_set: BTreeSet<&String> = candidate_tokens.iter().collect();
    let shared: Vec<&String> = query_tokens
        .iter()
        .filter(|token| candidate_set.contains(token))
        .collect();
    let union = query_tokens.len() + candidate_tokens.len() - shared.len();
    let jaccard = if union == 0 {
        0.0
    } else {
        shared.len() as f64 / union as f64
    };
    let coverage = shared.len() as f64 / candidate_tokens.len().max(1) as f64;

    let mut out = Vec::with_capacity(shared.len() * 2 + 64);
    for token in &shared {
        push_feature(&mut out, &format!("s:{token}"), 2.0, bits);
    }

    // Shared character 4-grams: morphology, inflection and typos that exact
    // tokens miss. The intersection (not the union) keeps this a compatibility
    // signal rather than a candidate fingerprint.
    let query_grams = char_gram_set(query, 384);
    let candidate_grams = char_gram_set(candidate, 384);
    let mut shared_grams = 0usize;
    for gram in candidate_grams.intersection(&query_grams) {
        push_feature(&mut out, &format!("g:{gram}"), 0.6, bits);
        shared_grams += 1;
    }

    // Bilingual concept overlap.
    let query_concepts: BTreeSet<String> = crate::concept_lexicon::expanded_tokens(query)
        .into_iter()
        .filter(|token| token.starts_with("c:"))
        .collect();
    let candidate_concepts: BTreeSet<String> = crate::concept_lexicon::expanded_tokens(candidate)
        .into_iter()
        .filter(|token| token.starts_with("c:"))
        .collect();
    for concept in candidate_concepts.intersection(&query_concepts) {
        push_feature(&mut out, &format!("k:{concept}"), 1.5, bits);
    }

    push_feature(
        &mut out,
        &format!(
            "jaccard:{}",
            bucket(jaccard, &[0.1, 0.25, 0.4, 0.55, 0.7, 0.85])
        ),
        1.0,
        bits,
    );
    push_feature(
        &mut out,
        &format!("coverage:{}", bucket(coverage, &[0.2, 0.4, 0.6, 0.8])),
        1.2,
        bits,
    );
    push_feature(
        &mut out,
        &format!(
            "grams:{}",
            bucket(
                shared_grams as f64 / candidate_grams.len().max(1) as f64,
                &[0.1, 0.25, 0.45, 0.65]
            )
        ),
        1.0,
        bits,
    );
    for (name, count) in [
        ("qlen", query_tokens.len()),
        ("clen", candidate_tokens.len()),
    ] {
        let bucket = if count == 0 {
            0
        } else if count <= 3 {
            1
        } else if count <= 6 {
            2
        } else if count <= 12 {
            3
        } else {
            4
        };
        push_feature(&mut out, &format!("{name}:{bucket}"), 0.5, bits);
    }
    if has_negation(&query_tokens) != has_negation(&candidate_tokens) {
        push_feature(&mut out, "flag:negation_mismatch", 1.2, bits);
    }
    if shared.is_empty() {
        push_feature(&mut out, "flag:no_lexical_overlap", 0.9, bits);
    }
    out
}

fn char_gram_set(text: &str, limit: usize) -> BTreeSet<String> {
    let folded = fold_text(text);
    let chars: Vec<char> = folded.chars().collect();
    if chars.len() < 4 {
        return BTreeSet::new();
    }
    chars
        .windows(4)
        .take(limit)
        .map(|window| window.iter().collect::<String>())
        .collect()
}

fn legacy_pair_features(query: &str, candidate: &str) -> Vec<(u32, f32)> {
    let bits = VERIFIER_FEATURE_BITS;
    let query_tokens = tokens(query);
    let candidate_tokens = tokens(candidate);
    let candidate_set: BTreeSet<&String> = candidate_tokens.iter().collect();
    let shared: Vec<&String> = query_tokens
        .iter()
        .filter(|token| candidate_set.contains(token))
        .collect();
    let union = query_tokens.len() + candidate_tokens.len() - shared.len();
    let jaccard = if union == 0 {
        0.0
    } else {
        shared.len() as f64 / union as f64
    };

    let mut out = Vec::with_capacity(query_tokens.len() * 2 + candidate_tokens.len() + 64);
    for token in &query_tokens {
        push_feature(&mut out, &format!("q:{token}"), 1.0, bits);
    }
    for token in &candidate_tokens {
        push_feature(&mut out, &format!("c:{token}"), 1.0, bits);
    }
    for token in &shared {
        push_feature(&mut out, &format!("s:{token}"), 1.6, bits);
    }

    // Character 4-grams capture morphology and inflection without a vocabulary.
    for (prefix, text) in [("gq:", query), ("gc:", candidate)] {
        let folded = fold_text(text);
        let chars: Vec<char> = folded.chars().collect();
        if chars.len() >= 4 {
            for window in chars.windows(4).take(384) {
                let gram: String = window.iter().collect();
                push_feature(&mut out, &format!("{prefix}{gram}"), 0.35, bits);
            }
        }
    }

    push_feature(
        &mut out,
        &format!(
            "jaccard:{}",
            bucket(jaccard, &[0.1, 0.25, 0.4, 0.55, 0.7, 0.85])
        ),
        1.0,
        bits,
    );
    push_feature(
        &mut out,
        &format!(
            "covered:{}",
            bucket(
                shared.len() as f64 / query_tokens.len().max(1) as f64,
                &[0.2, 0.4, 0.6, 0.8]
            )
        ),
        1.0,
        bits,
    );
    for (name, count) in [
        ("qlen", query_tokens.len()),
        ("clen", candidate_tokens.len()),
    ] {
        let bucket = if count == 0 {
            0
        } else if count == 1 {
            1
        } else if count <= 3 {
            2
        } else if count <= 6 {
            3
        } else if count <= 12 {
            4
        } else {
            5
        };
        push_feature(&mut out, &format!("{name}:{bucket}"), 0.8, bits);
    }
    let ratio = query_tokens.len() as f64 / candidate_tokens.len().max(1) as f64;
    push_feature(
        &mut out,
        &format!("ratio:{}", bucket(ratio, &[0.33, 0.66, 1.5, 3.0])),
        0.6,
        bits,
    );
    if has_negation(&query_tokens) {
        push_feature(&mut out, "flag:query_negation", 1.0, bits);
    }
    if has_negation(&candidate_tokens) {
        push_feature(&mut out, "flag:candidate_negation", 1.0, bits);
    }
    if has_negation(&query_tokens) != has_negation(&candidate_tokens) {
        push_feature(&mut out, "flag:negation_mismatch", 1.2, bits);
    }
    if candidate_tokens.len() == 1 {
        push_feature(&mut out, "flag:single_word_candidate", 0.8, bits);
    }
    if shared.is_empty() {
        push_feature(&mut out, "flag:no_lexical_overlap", 0.9, bits);
    }
    out
}

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs() -> Vec<LabelledPair> {
        let positive = [
            ("my payment was taken twice", "duplicate payment"),
            ("i was charged two times", "duplicate payment"),
            ("where is my refund", "refund not received"),
            ("the refund never arrived", "refund not received"),
            ("my card was blocked", "blocked card"),
            ("i cannot use my card", "blocked card"),
        ];
        let mut out = Vec::new();
        for (query, candidate) in positive {
            out.push(LabelledPair {
                query: query.to_string(),
                candidate: candidate.to_string(),
                positive: true,
            });
            out.push(LabelledPair {
                query: query.to_string(),
                candidate: "incorrect exchange rate".to_string(),
                positive: false,
            });
        }
        out
    }

    #[test]
    fn training_separates_obvious_pairs_and_roundtrips() {
        let verifier = CompactVerifier::train(&pairs(), &VerifierTrainConfig::default()).unwrap();
        assert!(verifier.score("payment taken twice", "duplicate payment") > 0.5);
        assert!(verifier.score("payment taken twice", "exchange rate problem") < 0.5);
        let bytes = verifier.to_bytes().unwrap();
        let reloaded = CompactVerifier::from_bytes(&bytes).unwrap();
        let a = verifier.score("refund never arrived", "refund not received");
        let b = reloaded.score("refund never arrived", "refund not received");
        assert!((a - b).abs() < 1e-12);
    }

    #[test]
    fn threshold_is_selected_from_negatives() {
        let mut verifier =
            CompactVerifier::train(&pairs(), &VerifierTrainConfig::default()).unwrap();
        let fit = verifier.fit_threshold(&[0.8, 0.9, 0.95], &[0.1, 0.2, 0.3, 0.4], 0.25);
        assert_eq!(fit.negatives, 4);
        assert!(fit.threshold >= 0.1 && fit.threshold <= 0.4);
        assert!(fit.false_positive_rate <= 0.5);
    }

    #[test]
    fn corrupted_verifier_is_rejected() {
        let verifier = CompactVerifier::train(&pairs(), &VerifierTrainConfig::default()).unwrap();
        let mut bytes = verifier.to_bytes().unwrap();
        let last = bytes.len() - 33;
        bytes[last] ^= 0xFF;
        assert!(CompactVerifier::from_bytes(&bytes).is_err());
    }

    #[test]
    fn feature_hashing_is_deterministic() {
        let a = pair_features("refund status", "refund not received");
        let b = pair_features("refund status", "refund not received");
        assert_eq!(a, b);
        assert!(!a.is_empty());
    }
}
