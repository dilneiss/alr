//! Local few-shot learner and validated skill lifecycle.
//!
//! This is the smallest honest implementation of the ALR thesis:
//! * examples are turned into TF-IDF token prototypes per intent (CPU only, no
//!   external calls, no weights to download);
//! * predictions carry a confidence and a novelty distance so the runtime can
//!   abstain on out-of-distribution input;
//! * a proposed skill is never promoted before it is measured on examples that
//!   were *not* used to build it, and it can be revoked without touching the
//!   rest of the runtime.
//!
//! The learner is deliberately simple. It is not a language model, and its
//! accuracy on a handful of templates does not imply language understanding.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// A labeled example used to build or validate a prototype.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LabeledExample {
    pub text: String,
    pub label: String,
}

impl LabeledExample {
    pub fn new(text: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            label: label.into(),
        }
    }
}

/// A single local prediction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearnerPrediction {
    pub label: String,
    /// Cosine similarity of the best prototype, clamped to [0, 1].
    pub confidence: f32,
    /// `1 - confidence`: how far the text is from every known prototype.
    pub novelty: f32,
    pub scores: BTreeMap<String, f32>,
    /// Cosine similarity of the winning prototype, before the coverage blend.
    pub cosine: f32,
    /// Share of the query weight explained by the winning prototype.
    pub coverage: f32,
    pub abstained: bool,
    pub reason: String,
}

/// Feature masking mode controlling entity normalization vs raw token retention (§19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum FeatureMaskMode {
    /// Original V4 behavior: `mask_entities(text)` before tokenizing/prefixing.
    #[default]
    FullMask,
    /// Masks identifiers, emails/URLs, dates, >=5-digit numbers, and non-initial
    /// proper nouns while preserving sentence-initial content words and currency/quantities.
    SelectiveMask,
    /// Pre-masking baseline: raw `tokenize(text)` without `mask_entities`.
    NoneRaw,
    /// Preserves both masked structural placeholders and `raw:` unmasked tokens.
    DualChannel,
}

/// TF-IDF prototype classifier.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PrototypeLearner {
    idf: BTreeMap<String, f32>,
    centroids: BTreeMap<String, BTreeMap<String, f32>>,
    examples_seen: usize,
    /// Below this similarity the learner abstains instead of guessing.
    min_similarity: f32,
    #[serde(default)]
    mask_mode: FeatureMaskMode,
}

impl PrototypeLearner {
    pub fn new() -> Self {
        Self {
            idf: BTreeMap::new(),
            centroids: BTreeMap::new(),
            examples_seen: 0,
            // Chosen from the measured separation on the learning benchmark: related
            // paraphrases score 0.25-0.55, unrelated text scores 0.00-0.20.
            min_similarity: 0.22,
            mask_mode: FeatureMaskMode::FullMask,
        }
    }

    pub fn with_mask_mode(mut self, mode: FeatureMaskMode) -> Self {
        self.mask_mode = mode;
        self
    }

    pub fn mask_mode(&self) -> FeatureMaskMode {
        self.mask_mode
    }

    pub fn with_min_similarity(mut self, min_similarity: f32) -> Self {
        self.min_similarity = min_similarity.clamp(0.0, 1.0);
        self
    }

    pub fn min_similarity(&self) -> f32 {
        self.min_similarity
    }

    pub fn labels(&self) -> Vec<String> {
        self.centroids.keys().cloned().collect()
    }

    /// Read-only view of the learned prototypes, ordered by label.
    ///
    /// Used by the knowledge compiler to emit a skill artifact that can be
    /// inspected and diffed without exposing the learner's internals.
    pub fn prototypes(&self) -> Vec<(String, Vec<(String, f32)>)> {
        self.centroids
            .iter()
            .map(|(label, centroid)| {
                let mut pairs: Vec<(String, f32)> = centroid
                    .iter()
                    .map(|(token, weight)| (token.clone(), *weight))
                    .collect();
                pairs.sort_by(|a, b| {
                    b.1.partial_cmp(&a.1)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.0.cmp(&b.0))
                });
                (label.clone(), pairs)
            })
            .collect()
    }

    pub fn examples_seen(&self) -> usize {
        self.examples_seen
    }

    pub fn is_empty(&self) -> bool {
        self.centroids.is_empty()
    }

    /// Adds examples incrementally and rebuilds the prototypes.
    ///
    /// Rebuilding (instead of online averaging) keeps the result independent of
    /// insertion order, which the determinism tests rely on.
    pub fn fit(&mut self, examples: &[LabeledExample]) {
        if examples.is_empty() {
            return;
        }
        // Start from the existing corpus so incremental learning keeps old intents.
        let mut corpus: Vec<LabeledExample> = self.corpus();
        corpus.extend_from_slice(examples);
        self.rebuild(&corpus);
    }

    /// Fits a new learner from scratch.
    pub fn fit_fresh(&mut self, examples: &[LabeledExample]) {
        self.centroids.clear();
        self.idf.clear();
        self.examples_seen = 0;
        let corpus: Vec<LabeledExample> = examples.to_vec();
        self.rebuild(&corpus);
    }

    fn corpus(&self) -> Vec<LabeledExample> {
        // Centroids keep the accumulated token profile; the idf table records the
        // document frequency of every token, so re-adding centroids as documents
        // preserves relative weighting closely enough for incremental updates.
        let mut out = Vec::new();
        for (label, centroid) in &self.centroids {
            let text = centroid.keys().cloned().collect::<Vec<_>>().join(" ");
            out.push(LabeledExample::new(text, label.clone()));
        }
        out
    }

    fn rebuild(&mut self, corpus: &[LabeledExample]) {
        let mode = self.mask_mode;
        let docs: Vec<BTreeSet<String>> = corpus
            .iter()
            .map(|e| feature_set_with_mode(&e.text, mode))
            .collect();
        let mut df: BTreeMap<String, usize> = BTreeMap::new();
        for doc in &docs {
            for token in doc {
                *df.entry(token.clone()).or_default() += 1;
            }
        }
        let n = docs.len().max(1) as f32;
        self.idf = df
            .into_iter()
            .map(|(token, count)| (token, ((1.0 + n) / (1.0 + count as f32)).ln() + 1.0))
            .collect();

        let mut sums: BTreeMap<String, BTreeMap<String, f32>> = BTreeMap::new();
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for example in corpus {
            let vector = self.vectorize(&example.text);
            let slot = sums.entry(example.label.clone()).or_default();
            for (token, weight) in vector {
                *slot.entry(token).or_default() += weight;
            }
            *counts.entry(example.label.clone()).or_default() += 1;
        }

        let mut centroids = BTreeMap::new();
        for (label, sum) in sums {
            let count = counts.get(&label).copied().unwrap_or(1) as f32;
            let mut centroid: BTreeMap<String, f32> =
                sum.into_iter().map(|(k, v)| (k, v / count)).collect();
            l2_normalize(&mut centroid);
            centroids.insert(label, centroid);
        }
        self.centroids = centroids;
        self.examples_seen = corpus.len();
    }

    fn vectorize(&self, text: &str) -> BTreeMap<String, f32> {
        let mut vector: BTreeMap<String, f32> = BTreeMap::new();
        for token in feature_set_with_mode(text, self.mask_mode) {
            // Binary weights on purpose. With a handful of examples per intent the
            // document frequency is too noisy: a single filler word seen once gets
            // the highest idf and dominates the prototype. Equal weights keep the
            // decision driven by how much of the query the prototype explains.
            let weight = if token.starts_with('#') { 0.6 } else { 1.0 };
            *vector.entry(token).or_default() += weight;
        }
        l2_normalize(&mut vector);
        vector
    }

    /// Predicts a label, or abstains when the state is too far from every prototype.
    pub fn predict(&self, text: &str) -> LearnerPrediction {
        if self.centroids.is_empty() {
            return LearnerPrediction {
                label: String::new(),
                confidence: 0.0,
                novelty: 1.0,
                scores: BTreeMap::new(),
                cosine: 0.0,
                coverage: 0.0,
                abstained: true,
                reason: "no prototypes learned".to_string(),
            };
        }
        let vector = self.vectorize(text);
        let mut scores: BTreeMap<String, f32> = BTreeMap::new();
        let mut components: BTreeMap<String, (f32, f32)> = BTreeMap::new();
        for (label, centroid) in &self.centroids {
            let (cos, coverage) = prototype_similarity(&vector, centroid);
            components.insert(label.clone(), (cos, coverage));
            scores.insert(
                label.clone(),
                (0.55 * cos + 0.45 * coverage).clamp(0.0, 1.0),
            );
        }
        // Ordered map + name tie-break keeps the result deterministic.
        let mut best_label = String::new();
        let mut best = -1.0f32;
        for (label, score) in &scores {
            if *score > best || (*score == best && label < &best_label) {
                best = *score;
                best_label = label.clone();
            }
        }
        let confidence = best.clamp(0.0, 1.0);
        let (best_cosine, best_coverage) =
            components.get(&best_label).copied().unwrap_or((0.0, 0.0));
        let abstained = confidence < self.min_similarity;
        LearnerPrediction {
            novelty: (1.0 - confidence).clamp(0.0, 1.0),
            reason: if abstained {
                format!(
                    "best similarity {:.3} (cos {:.3}, coverage {:.3}) below abstention threshold {:.3}",
                    confidence, best_cosine, best_coverage, self.min_similarity
                )
            } else {
                format!(
                    "best prototype '{best_label}' with similarity {confidence:.3} (cos {best_cosine:.3}, coverage {best_coverage:.3})"
                )
            },
            cosine: best_cosine,
            coverage: best_coverage,
            abstained,
            label: if abstained { String::new() } else { best_label },
            confidence,
            scores,
        }
    }
}

/// Skill lifecycle. A proposal is only promoted after independent validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillState {
    /// Received from a teacher or an operator, not executed.
    Proposed,
    /// Ran in shadow mode; measured but not authoritative.
    Experimental,
    /// Passed the validation gate on unseen examples.
    Validated,
    /// Served decisions.
    Active,
    /// Accuracy dropped below the gate during monitoring.
    Degraded,
    /// Invalidated; kept for audit only.
    Revoked,
}

impl SkillState {
    pub fn may_decide(&self) -> bool {
        matches!(self, SkillState::Validated | SkillState::Active)
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            SkillState::Proposed => "proposed",
            SkillState::Experimental => "experimental",
            SkillState::Validated => "validated",
            SkillState::Active => "active",
            SkillState::Degraded => "degraded",
            SkillState::Revoked => "revoked",
        }
    }
}

/// Result of validating a proposal on examples not used to build it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ValidationReport {
    pub positives_seen: usize,
    pub positives_passed: usize,
    pub negatives_seen: usize,
    pub negatives_passed: usize,
    pub min_accuracy: f32,
    pub accepted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkillEvent {
    pub from: Option<SkillState>,
    pub to: SkillState,
    pub reason: String,
}

/// A learned, versioned unit of knowledge with provenance and rollback.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LearnedSkill {
    pub id: String,
    pub version: u32,
    pub domain: String,
    pub intent: String,
    pub state: SkillState,
    pub origin: String,
    pub learner: PrototypeLearner,
    pub validation: Option<ValidationReport>,
    pub uses: u64,
    pub correct_uses: u64,
    pub history: Vec<SkillEvent>,
}

/// Minimum accuracy a proposal must reach on unseen positives *and* negatives.
pub const DEFAULT_VALIDATION_GATE: f32 = 0.80;

impl LearnedSkill {
    pub fn propose(
        id: impl Into<String>,
        domain: impl Into<String>,
        intent: impl Into<String>,
        origin: impl Into<String>,
        examples: &[LabeledExample],
    ) -> Self {
        let mut learner = PrototypeLearner::new();
        learner.fit_fresh(examples);
        Self {
            id: id.into(),
            version: 1,
            domain: domain.into(),
            intent: intent.into(),
            state: SkillState::Proposed,
            origin: origin.into(),
            learner,
            validation: None,
            uses: 0,
            correct_uses: 0,
            history: vec![SkillEvent {
                from: None,
                to: SkillState::Proposed,
                reason: "proposal created".to_string(),
            }],
        }
    }

    /// Validates the proposal on held-out positives and negatives.
    ///
    /// A teacher answer is never trusted on its own: the skill must reproduce the
    /// expected label on examples it did not see.
    pub fn validate(
        &mut self,
        positives: &[String],
        negatives: &[String],
        min_accuracy: f32,
    ) -> ValidationReport {
        let positives_passed = positives
            .iter()
            .filter(|text| {
                let p = self.learner.predict(text);
                !p.abstained && p.label == self.intent
            })
            .count();
        // Abstaining on a negative example is a safe outcome, not a miss: the
        // skill must not claim the intent, and it did not.
        let negatives_passed = negatives
            .iter()
            .filter(|text| {
                let p = self.learner.predict(text);
                p.abstained || p.label != self.intent
            })
            .count();

        let positive_rate = if positives.is_empty() {
            0.0
        } else {
            positives_passed as f32 / positives.len() as f32
        };
        let negative_rate = if negatives.is_empty() {
            0.0
        } else {
            negatives_passed as f32 / negatives.len() as f32
        };
        let accepted = !positives.is_empty()
            && !negatives.is_empty()
            && positive_rate >= min_accuracy
            && negative_rate >= min_accuracy;

        let report = ValidationReport {
            positives_seen: positives.len(),
            positives_passed,
            negatives_seen: negatives.len(),
            negatives_passed,
            min_accuracy,
            accepted,
        };
        self.transition(SkillState::Experimental, "validation started");
        if accepted {
            self.transition(
                SkillState::Validated,
                format!(
                    "passed gate {:.2} on {}/{} positives and {}/{} negatives",
                    min_accuracy,
                    positives_passed,
                    positives.len(),
                    negatives_passed,
                    negatives.len()
                ),
            );
        } else {
            self.transition(
                SkillState::Proposed,
                format!(
                    "failed gate {:.2}: {}/{} positives, {}/{} negatives",
                    min_accuracy,
                    positives_passed,
                    positives.len(),
                    negatives_passed,
                    negatives.len()
                ),
            );
        }
        self.validation = Some(report.clone());
        report
    }

    pub fn activate(&mut self) -> bool {
        if self.state != SkillState::Validated {
            return false;
        }
        self.transition(SkillState::Active, "promoted after validation");
        true
    }

    /// Records a served decision. Repeated failures degrade the skill.
    pub fn record_outcome(&mut self, correct: bool) {
        if !self.state.may_decide() {
            return;
        }
        self.uses += 1;
        if correct {
            self.correct_uses += 1;
        } else if self.uses >= 10 && self.accuracy() < 0.5 {
            self.transition(SkillState::Degraded, "monitored accuracy below 0.50");
        }
    }

    pub fn accuracy(&self) -> f32 {
        if self.uses == 0 {
            0.0
        } else {
            self.correct_uses as f32 / self.uses as f32
        }
    }

    /// Revokes the skill and bumps the version, keeping the audit trail.
    pub fn revoke(&mut self, reason: impl Into<String>) {
        self.transition(SkillState::Revoked, reason);
        self.version += 1;
    }

    fn transition(&mut self, to: SkillState, reason: impl Into<String>) {
        let from = self.state;
        if from == to {
            return;
        }
        self.state = to;
        self.history.push(SkillEvent {
            from: Some(from),
            to,
            reason: reason.into(),
        });
    }
}

fn l2_normalize(vector: &mut BTreeMap<String, f32>) {
    let norm: f32 = vector.values().map(|v| v * v).sum::<f32>().sqrt();
    if norm > 1e-12 {
        for value in vector.values_mut() {
            *value /= norm;
        }
    }
}

fn cosine(a: &BTreeMap<String, f32>, b: &BTreeMap<String, f32>) -> f32 {
    // Both sides are L2-normalized, so the dot product is the cosine.
    let (small, large) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    small
        .iter()
        .map(|(token, weight)| weight * large.get(token).copied().unwrap_or(0.0))
        .sum::<f32>()
        .clamp(0.0, 1.0)
}

/// Blend of cosine similarity and query coverage.
///
/// Cosine punishes short paraphrases that introduce an unseen word, because the
/// unknown word dilutes the normalized vector. Coverage (the share of the query's
/// weight that the prototype explains) recovers those cases while still ignoring
/// extra prototype words. Both terms are in [0, 1].
fn prototype_similarity(
    query: &BTreeMap<String, f32>,
    centroid: &BTreeMap<String, f32>,
) -> (f32, f32) {
    let cos = cosine(query, centroid);
    let total: f32 = query.values().sum();
    let shared: f32 = query
        .iter()
        .filter(|(token, _)| centroid.contains_key(*token))
        .map(|(_, weight)| weight)
        .sum();
    let coverage = if total <= 1e-12 { 0.0 } else { shared / total };
    (cos, coverage.clamp(0.0, 1.0))
}

/// Eviction policy for a capacity-limited example store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvictionPolicy {
    /// Drop the oldest example.
    Fifo,
    /// Drop the example whose label was consulted least recently.
    Lru,
    /// Random replacement with a fixed seed. This approximates reservoir sampling
    /// over the stream; it is not an exact reservoir (the insert order still
    /// matters slightly), and it is documented that way on purpose.
    Reservoir,
    /// On insert, drop the stored example most similar to the incoming one, so the
    /// set keeps its coverage instead of filling with near-duplicates.
    Diversity,
    /// Evict from the most-represented class (respecting optional floor) using
    /// deterministic reservoir selection so later domains cannot overwrite rare classes.
    ClassBalancedReservoir,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct StoredExample {
    example: LabeledExample,
    added: u64,
    last_used: u64,
}

/// A hard capacity limit over learned examples (count and/or byte budget), with real evictions.
///
/// Without this, an incremental `fit` keeps every example forever and any
/// "retention" measurement is vacuous. The store is what the bounded-memory
/// experiment measures: once the budget is exceeded, an example is genuinely
/// dropped and the prototypes are rebuilt from what is left.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoundedExampleStore {
    capacity: usize,
    #[serde(default)]
    max_bytes: Option<usize>,
    #[serde(default)]
    min_per_label_floor: usize,
    policy: EvictionPolicy,
    items: Vec<StoredExample>,
    next_seq: u64,
    evictions: usize,
    seen: usize,
    rng: u64,
}

impl BoundedExampleStore {
    pub fn new(capacity: usize, policy: EvictionPolicy) -> Self {
        Self {
            capacity,
            max_bytes: None,
            min_per_label_floor: 1,
            policy,
            items: Vec::new(),
            next_seq: 1,
            evictions: 0,
            seen: 0,
            // Fixed seed: the experiment must be reproducible run to run.
            rng: 0x9E37_79B9_7F4A_7C15,
        }
    }

    pub fn with_max_bytes(mut self, max_bytes: usize) -> Self {
        self.max_bytes = Some(max_bytes);
        self
    }

    pub fn with_min_per_label_floor(mut self, floor: usize) -> Self {
        self.min_per_label_floor = floor;
        self
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn max_bytes(&self) -> Option<usize> {
        self.max_bytes
    }

    /// Estimated heap + structural byte footprint of retained examples.
    pub fn estimated_bytes(&self) -> usize {
        self.items.iter().map(stored_example_bytes).sum()
    }

    pub fn policy(&self) -> EvictionPolicy {
        self.policy
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn evictions(&self) -> usize {
        self.evictions
    }

    pub fn seen(&self) -> usize {
        self.seen
    }

    /// Share of the capacity actually in use.
    pub fn utilization(&self) -> f32 {
        if self.capacity == 0 {
            return 0.0;
        }
        self.items.len() as f32 / self.capacity as f32
    }

    pub fn examples(&self) -> Vec<LabeledExample> {
        self.items.iter().map(|s| s.example.clone()).collect()
    }

    pub fn labels(&self) -> Vec<String> {
        let set: BTreeSet<String> = self.items.iter().map(|s| s.example.label.clone()).collect();
        set.into_iter().collect()
    }

    /// Marks every stored example of `label` as recently used (LRU signal).
    ///
    /// Approximate by design: the learner does not track which stored example a
    /// prediction consulted, so the label is the granularity of use.
    pub fn touch_label(&mut self, label: &str) {
        let seq = self.next_seq;
        self.next_seq += 1;
        for item in self.items.iter_mut().filter(|s| s.example.label == label) {
            item.last_used = seq;
        }
    }

    pub fn insert(&mut self, example: LabeledExample) {
        self.seen += 1;
        if self.capacity == 0 {
            self.evictions += 1;
            return;
        }
        let incoming_bytes =
            example.text.len() + example.label.len() + std::mem::size_of::<StoredExample>();
        if let Some(limit) = self.max_bytes {
            if incoming_bytes > limit {
                self.evictions += 1;
                return;
            }
            while !self.items.is_empty() && self.estimated_bytes() + incoming_bytes > limit {
                self.evict_one(&example);
            }
        }
        if self.items.len() >= self.capacity {
            self.evict_one(&example);
        }
        let seq = self.next_seq;
        self.next_seq += 1;
        self.items.push(StoredExample {
            example,
            added: seq,
            last_used: seq,
        });
    }

    pub fn class_counts(&self) -> BTreeMap<String, usize> {
        let mut counts = BTreeMap::new();
        for item in &self.items {
            *counts.entry(item.example.label.clone()).or_insert(0) += 1;
        }
        counts
    }

    fn evict_one(&mut self, incoming: &LabeledExample) {
        if self.items.is_empty() {
            return;
        }
        let index = match self.policy {
            EvictionPolicy::Fifo => 0,
            EvictionPolicy::Lru => {
                let mut best = 0usize;
                for (i, item) in self.items.iter().enumerate() {
                    if item.last_used < self.items[best].last_used {
                        best = i;
                    }
                }
                best
            }
            EvictionPolicy::Reservoir => {
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 7;
                self.rng ^= self.rng << 17;
                (self.rng % self.items.len().max(1) as u64) as usize
            }
            EvictionPolicy::Diversity => {
                let incoming_features = feature_set(&incoming.text);
                let mut worst = 0usize;
                let mut worst_score = -1.0f32;
                for (i, item) in self.items.iter().enumerate() {
                    let stored = feature_set(&item.example.text);
                    let shared = incoming_features.intersection(&stored).count() as f32;
                    let score = shared / (incoming_features.len().max(1) as f32);
                    if score > worst_score {
                        worst_score = score;
                        worst = i;
                    }
                }
                worst
            }
            EvictionPolicy::ClassBalancedReservoir => {
                let counts = self.class_counts();
                // Evict from the most populated class so counts stay balanced.
                let target_count = counts.values().copied().max().unwrap_or(1);
                let candidates: Vec<usize> = self
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, item)| {
                        counts.get(&item.example.label).copied().unwrap_or(0) >= target_count
                    })
                    .map(|(i, _)| i)
                    .collect();
                self.rng ^= self.rng << 13;
                self.rng ^= self.rng >> 7;
                self.rng ^= self.rng << 17;
                if candidates.is_empty() {
                    (self.rng as usize) % self.items.len()
                } else {
                    candidates[(self.rng as usize) % candidates.len()]
                }
            }
        };
        self.items.remove(index);
        self.evictions += 1;
    }
}

fn stored_example_bytes(s: &StoredExample) -> usize {
    s.example.text.len() + s.example.label.len() + std::mem::size_of::<StoredExample>()
}

/// Replaces entity-like spans with placeholders before features are built.
///
/// Prototype learning followed entity names rather than intent: with
/// `Alice → refund`, `Bob → account access`, the query `Bob requests a refund`
/// was classified as account access purely because `Bob` was in the account
/// prototype. Masking removes that shortcut.
///
/// The masks are structural — capitalisation, digit runs, currency, dates,
/// e-mail/URLs, percentages — not a dictionary of expected answers, so the rule
/// stays the same for every domain:
///
/// ```text
/// Alice            -> ent      (proper noun)
/// ORD-98721        -> ent      (identifier with letters)
/// 1234 / 000123    -> num      (long digit run)
/// R$ 1.234,56      -> money
/// 20/10/2026       -> date
/// ana@x.com        -> contact
/// 15%              -> pct
/// ```
///
/// Masking is deliberately lossy: it must not be used where the identity of an
/// actor is the security-relevant fact. Security decisions use `tokenize` on the
/// raw text, never the masked form.
pub fn mask_entities(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut pending_money = false;
    for raw in text.split_whitespace() {
        let cleaned = raw.trim_matches(|c: char| ".,;:!?()[]{}\"'".contains(c));
        if cleaned.is_empty() {
            continue;
        }
        let lower = cleaned.to_lowercase();
        if lower.contains('@') || lower.starts_with("http") || lower.starts_with("www.") {
            out.push("contact".into());
            continue;
        }
        if cleaned.starts_with("R$") || cleaned == "R$" || cleaned == "$" || cleaned == "US$" {
            pending_money = true;
            out.push("money".into());
            continue;
        }
        let digits = cleaned.chars().filter(|c| c.is_ascii_digit()).count();
        if digits > 0 && is_date(cleaned) {
            out.push("date".into());
            continue;
        }
        if cleaned.ends_with('%') {
            out.push("pct".into());
            continue;
        }
        // Identifiers are checked before bare digit runs so `ORD-98721` stays
        // recognisable as an identifier rather than a quantity.
        if is_identifier(cleaned) {
            pending_money = false;
            out.push("ent".into());
            continue;
        }
        if digits >= 3 || (pending_money && digits > 0) {
            pending_money = false;
            out.push("num".into());
            continue;
        }
        pending_money = false;
        if is_proper_noun(cleaned) {
            out.push("ent".into());
            continue;
        }
        out.push(cleaned.to_string());
    }
    out.join(" ")
}

fn is_date(token: &str) -> bool {
    let parts: Vec<&str> = token.split(['/', '-', '.']).collect();
    parts.len() == 3
        && parts[0].len() <= 2
        && parts[1].len() <= 2
        && parts[2].len() == 4
        && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()))
}

/// A capitalised alphabetic token: `Alice`, `Mercadinho`, `São`.
fn is_proper_noun(token: &str) -> bool {
    let mut chars = token.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_uppercase()
        && token.chars().count() > 1
        && chars.all(|c| c.is_lowercase() || !c.is_alphabetic())
}

/// `ORD-98721`, `INV_2026_04`, `#4471`.
fn is_identifier(token: &str) -> bool {
    let has_digit = token.chars().any(|c| c.is_ascii_digit());
    let has_alpha = token.chars().any(|c| c.is_alphabetic());
    has_digit && has_alpha && token.chars().any(|c| c == '-' || c == '_' || c == '#')
}

/// Lowercase, accent-fold, drop stopwords and 1-2 letter tokens.
pub fn tokenize(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter_map(|raw| {
            let folded = fold_accents(&raw.to_lowercase());
            if folded.chars().count() < 3 || is_pt_stopword(&folded) {
                None
            } else {
                Some(folded)
            }
        })
        .collect()
}

/// Feature set = exact tokens plus a 5-character prefix feature for tokens of
/// length >= 6.
///
/// The prefix feature absorbs Portuguese inflection (`duplicada`/`duplicado`,
/// `cobranca`/`cobrado`, `bloqueada`/`bloqueado`) without shipping a stemmer or a
/// dictionary. It is a crude normalizer, not lemmatization: it is documented as
/// such and its effect is measured, not assumed.
fn feature_set(text: &str) -> BTreeSet<String> {
    feature_set_with_mode(text, FeatureMaskMode::FullMask)
}

pub fn mask_entities_selective(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for (pos, raw) in text.split_whitespace().enumerate() {
        let cleaned = raw.trim_matches(|c: char| ".,;:!?()[]{}\"'".contains(c));
        if cleaned.is_empty() {
            continue;
        }
        let lower = cleaned.to_lowercase();
        if lower.contains('@') || lower.starts_with("http") || lower.starts_with("www.") {
            out.push("contact".into());
            continue;
        }
        let digits = cleaned.chars().filter(|c| c.is_ascii_digit()).count();
        if digits > 0 && is_date(cleaned) {
            out.push("date".into());
            continue;
        }
        if is_identifier(cleaned) {
            out.push("ent".into());
            continue;
        }
        if digits >= 5 {
            out.push("acctnum".into());
            continue;
        }
        if pos > 0 && is_proper_noun(cleaned) {
            out.push("ent".into());
            continue;
        }
        out.push(cleaned.to_string());
    }
    out.join(" ")
}

fn feature_set_with_mode(text: &str, mode: FeatureMaskMode) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = BTreeSet::new();
    let mut add_tokens = |src: &str, prefix_ns: &str| {
        for token in tokenize(src) {
            let p5: String = token.chars().take(5).collect();
            if token.chars().count() >= 6 {
                set.insert(format!("{prefix_ns}#{p5}"));
            }
            set.insert(format!("{prefix_ns}{token}"));
        }
    };
    match mode {
        FeatureMaskMode::FullMask => add_tokens(&mask_entities(text), ""),
        FeatureMaskMode::SelectiveMask => add_tokens(&mask_entities_selective(text), ""),
        FeatureMaskMode::NoneRaw => add_tokens(text, ""),
        FeatureMaskMode::DualChannel => {
            add_tokens(&mask_entities(text), "");
            add_tokens(text, "raw:");
        }
    }
    set
}

fn fold_accents(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ã' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'õ' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            other => other,
        })
        .collect()
}

fn is_pt_stopword(w: &str) -> bool {
    matches!(
        w,
        "que"
            | "para"
            | "com"
            | "sem"
            | "dos"
            | "das"
            | "uma"
            | "uns"
            | "umas"
            | "qual"
            | "quais"
            | "este"
            | "esta"
            | "isto"
            | "esse"
            | "essa"
            | "isso"
            | "pelo"
            | "pela"
            | "mais"
            | "menos"
            | "sobre"
            | "entre"
            | "onde"
            | "quando"
            | "quem"
            | "foi"
            | "ser"
            | "tem"
            | "ter"
            | "seu"
            | "sua"
            | "seus"
            | "suas"
            | "cada"
            | "mesmo"
            | "outro"
            | "outra"
            | "antes"
            | "depois"
            | "durante"
            | "tambem"
            | "porque"
            | "como"
            | "mas"
            | "nao"
            | "sim"
            | "aos"
            | "nas"
            | "nos"
            | "aqui"
            | "quero"
            | "queria"
            | "preciso"
            | "gostaria"
            | "poderia"
            | "favor"
            | "estou"
            | "meu"
            | "minha"
            | "meus"
            | "minhas"
            | "muito"
            | "faco"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn billing_examples() -> Vec<LabeledExample> {
        vec![
            LabeledExample::new("meu cartao foi cobrado duas vezes", "cobranca_duplicada"),
            LabeledExample::new("fui cobrado duas vezes no cartao", "cobranca_duplicada"),
            LabeledExample::new("pagamento duplicado na minha fatura", "cobranca_duplicada"),
            LabeledExample::new(
                "quero o reembolso do valor cobrado a mais",
                "cobranca_duplicada",
            ),
            LabeledExample::new("nao consigo acessar minha conta", "acesso"),
            LabeledExample::new("esqueci a senha e o login falha", "acesso"),
            LabeledExample::new("minha conta esta bloqueada", "acesso"),
            LabeledExample::new("o sistema nao aceita minha senha", "acesso"),
        ]
    }

    #[test]
    fn learns_two_intents_and_generalizes_to_new_wording() {
        let mut learner = PrototypeLearner::new();
        learner.fit(&billing_examples());
        let predictions = [
            (
                "houve uma cobranca repetida no meu cartao",
                "cobranca_duplicada",
            ),
            ("foi debitado duas vezes", "cobranca_duplicada"),
            ("o login nao funciona", "acesso"),
            ("conta bloqueada sem motivo", "acesso"),
        ];
        for (text, expected) in predictions {
            let p = learner.predict(text);
            assert!(!p.abstained, "should not abstain on {text}: {p:?}");
            assert_eq!(p.label, expected, "wrong label for {text}");
        }
    }

    #[test]
    fn abstains_on_out_of_distribution_text() {
        let mut learner = PrototypeLearner::new();
        learner.fit(&billing_examples());
        let p = learner.predict("previsao do tempo para amanha em recife");
        assert!(p.abstained, "expected abstention, got {p:?}");
        assert_eq!(p.label, "");
        assert!(p.novelty > 0.5);
    }

    #[test]
    fn prediction_is_independent_of_example_order() {
        let mut a = PrototypeLearner::new();
        let mut b = PrototypeLearner::new();
        let mut reversed = billing_examples();
        reversed.reverse();
        a.fit(&billing_examples());
        b.fit(&reversed);
        let text = "fui cobrado duas vezes";
        assert_eq!(a.predict(text).label, b.predict(text).label);
        assert!((a.predict(text).confidence - b.predict(text).confidence).abs() < 1e-6);
    }

    #[test]
    fn skill_is_not_promoted_without_independent_validation() {
        let mut skill = LearnedSkill::propose(
            "skill-billing-duplicate",
            "financeiro",
            "cobranca_duplicada",
            "teacher:mock",
            &billing_examples(),
        );
        assert_eq!(skill.state, SkillState::Proposed);
        assert!(!skill.state.may_decide());
        assert!(
            !skill.activate(),
            "proposal must not activate without validation"
        );

        let report = skill.validate(
            &[
                "cobraram duas vezes o mesmo pedido".to_string(),
                "tem uma cobranca duplicada aqui".to_string(),
            ],
            &[
                "quero mudar meu endereco de entrega".to_string(),
                "como faco para cancelar o plano".to_string(),
            ],
            DEFAULT_VALIDATION_GATE,
        );
        assert!(report.accepted, "report: {report:?}");
        assert_eq!(skill.state, SkillState::Validated);
        assert!(skill.activate());
        assert_eq!(skill.state, SkillState::Active);
    }

    #[test]
    fn validation_gate_rejects_a_skill_that_does_not_reproduce() {
        let mut skill = LearnedSkill::propose(
            "skill-bad",
            "financeiro",
            "cobranca_duplicada",
            "teacher:mock",
            &billing_examples(),
        );
        let report = skill.validate(
            &["o produto chegou quebrado".to_string()],
            &["a entrega atrasou".to_string()],
            0.9,
        );
        assert!(!report.accepted);
        assert_eq!(skill.state, SkillState::Proposed);
        assert!(!skill.activate());
    }

    #[test]
    fn monitored_degradation_and_revocation_are_recorded() {
        let mut skill = LearnedSkill::propose(
            "skill-billing-duplicate",
            "financeiro",
            "cobranca_duplicada",
            "teacher:mock",
            &billing_examples(),
        );
        skill.validate(
            &["cobranca duplicada no cartao".to_string()],
            &["mudar endereco".to_string()],
            0.5,
        );
        skill.activate();
        for _ in 0..10 {
            skill.record_outcome(false);
        }
        assert_eq!(skill.state, SkillState::Degraded);
        skill.revoke("accuracy collapse in production");
        assert_eq!(skill.state, SkillState::Revoked);
        assert_eq!(skill.version, 2);
        assert!(!skill.state.may_decide());
        assert!(skill.history.len() >= 4);
    }
}

#[cfg(test)]
mod bounded_store_tests {
    use super::*;

    fn example(text: &str, label: &str) -> LabeledExample {
        LabeledExample::new(text, label)
    }

    #[test]
    fn capacity_is_never_exceeded_and_evictions_are_counted() {
        let mut store = BoundedExampleStore::new(4, EvictionPolicy::Fifo);
        for i in 0..10 {
            store.insert(example(&format!("pedido numero {i}"), "a"));
        }
        assert_eq!(store.len(), 4);
        assert_eq!(store.evictions(), 6);
        assert_eq!(store.seen(), 10);
        assert!((store.utilization() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn fifo_keeps_the_newest_examples() {
        let mut store = BoundedExampleStore::new(2, EvictionPolicy::Fifo);
        store.insert(example("primeiro pedido", "a"));
        store.insert(example("segundo pedido", "b"));
        store.insert(example("terceiro pedido", "c"));
        let texts: Vec<String> = store.examples().into_iter().map(|e| e.text).collect();
        assert!(texts.contains(&"terceiro pedido".to_string()));
        assert!(!texts.contains(&"primeiro pedido".to_string()));
    }

    #[test]
    fn lru_protects_the_recently_used_label() {
        let mut store = BoundedExampleStore::new(2, EvictionPolicy::Lru);
        store.insert(example("fatura duplicada", "billing"));
        store.insert(example("acesso a conta", "access"));
        store.touch_label("billing");
        store.insert(example("entrega atrasada", "delivery"));
        let labels = store.labels();
        assert!(
            labels.contains(&"billing".to_string()),
            "lru dropped a used label"
        );
        assert_eq!(store.len(), 2);
    }

    #[test]
    fn diversity_drops_the_most_similar_neighbour() {
        let mut store = BoundedExampleStore::new(2, EvictionPolicy::Diversity);
        store.insert(example("fatura fatura duplicada", "billing"));
        store.insert(example("acesso conta senha", "access"));
        store.insert(example("fatura duplicada fatura", "billing"));
        // The near-duplicate billing example is the one that should go.
        assert_eq!(store.len(), 2);
        assert_eq!(store.evictions(), 1);
    }

    #[test]
    fn zero_capacity_stores_nothing() {
        let mut store = BoundedExampleStore::new(0, EvictionPolicy::Fifo);
        store.insert(example("qualquer texto", "a"));
        assert!(store.is_empty());
        assert_eq!(store.evictions(), 1);
        assert_eq!(store.utilization(), 0.0);
    }
}
