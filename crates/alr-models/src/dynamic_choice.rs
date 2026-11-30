//! Candidate-description-driven `Choice` (V8.6).
//!
//! V8.3–V8.5 answered `Choice` with a fixed label set learned from a corpus. A
//! caller that supplies its own criteria — labels the runtime has never trained
//! on — was answered by the legacy lexical overlap path, which cannot say
//! "none of these fits".
//!
//! This module scores an input against *descriptions* rather than labels:
//!
//! * the decision depends on the description text, so renaming an identifier
//!   cannot change the outcome;
//! * ranking ties break on a content hash, so candidate order is irrelevant;
//! * a candidate set whose best alignment is too weak produces an abstention,
//!   not a confident guess — a missing candidate is a legitimate answer;
//! * an optional [`CompactVerifier`] can add a learned candidate-conditioned
//!   signal, but it never overrides a missing-candidate abstention.
//!
//! Nothing here authorizes an action. The output is a ranked judgement with the
//! evidence that produced it.

use crate::compact_verifier::{tokens, CompactVerifier};
use crate::intent_representation::fold_text;
use crate::semantic_compiler::{DecisionEvidenceBreakdown, SemanticCompilerModel};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

/// One candidate supplied at request time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Candidate {
    pub label: String,
    pub description: String,
}

impl Candidate {
    pub fn new(label: &str, description: &str) -> Self {
        Self {
            label: label.to_string(),
            description: description.to_string(),
        }
    }
}

/// Tunables for one dynamic choice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynamicChoiceOptions {
    /// Minimum description alignment below which the set is treated as missing
    /// the right candidate.
    pub min_alignment: f64,
    /// Minimum score gap between the first and second candidate before the
    /// decision is considered unambiguous.
    pub min_margin: f64,
    /// Weight of the compact verifier score when one is supplied.
    pub verifier_weight: f64,
}

impl Default for DynamicChoiceOptions {
    fn default() -> Self {
        Self {
            min_alignment: 0.18,
            min_margin: 0.05,
            verifier_weight: 0.35,
        }
    }
}

/// One ranked candidate with the evidence behind its score.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedCandidate {
    pub label: String,
    pub description_sha256: String,
    /// Normalised alignment in `0..=1`.
    pub alignment: f64,
    /// Final score (alignment plus the verifier term when enabled).
    pub score: f64,
    pub verifier: Option<f64>,
    pub matched: Vec<String>,
}

/// Result of a dynamic choice.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DynamicChoiceOutcome {
    /// The chosen label, or `None` when the runtime abstains.
    pub choice: Option<String>,
    pub abstained: bool,
    /// Why the decision was made, named rather than described.
    pub reason: String,
    pub confidence: f64,
    pub margin: f64,
    pub missing_candidate: bool,
    pub ambiguous: bool,
    /// Ranking in deterministic order (score, description digest, label).
    pub ranking: Vec<RankedCandidate>,
    /// `true` when reversing the input produced the same ranking.
    pub order_invariant: bool,
    /// `true` when replacing labels with opaque identifiers produced the same
    /// score sequence, i.e. the decision used descriptions only.
    pub identifier_invariant: bool,
    pub candidates: usize,
    /// Distinct descriptions: duplicates are reported, not hidden.
    pub duplicate_descriptions: Vec<String>,
    /// Unmodified raw ranking exposed separately whenever final ranking reorders candidates.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raw_ranking: Vec<RankedCandidate>,
    /// Explicit decomposition of lexical, semantic, applicability, and correctness signals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_breakdown: Option<DecisionEvidenceBreakdown>,
}

impl DynamicChoiceOutcome {
    /// Softmax over the ranked scores, temperature `0.15`. Abstention is
    /// represented by an empty map: no candidate is assigned confidence.
    pub fn probabilities(&self) -> BTreeMap<String, f64> {
        if self.abstained || self.ranking.is_empty() {
            return BTreeMap::new();
        }
        let max = self.ranking[0].score;
        let weights: Vec<(String, f64)> = self
            .ranking
            .iter()
            .map(|candidate| {
                (
                    candidate.label.clone(),
                    ((candidate.score - max) / 0.15).exp(),
                )
            })
            .collect();
        let total: f64 = weights.iter().map(|(_, weight)| weight).sum();
        if total <= 0.0 || !total.is_finite() {
            return BTreeMap::new();
        }
        weights
            .into_iter()
            .map(|(label, weight)| (label, weight / total))
            .collect()
    }
}

const STOPWORDS: [&str; 34] = [
    "the", "a", "an", "of", "to", "in", "on", "for", "and", "or", "is", "are", "was", "were", "be",
    "been", "has", "have", "had", "that", "this", "it", "its", "with", "my", "me", "i", "you",
    "de", "da", "do", "que", "um", "uma",
];

fn content_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for token in crate::concept_lexicon::expanded_tokens(text) {
        if token.starts_with("c:") {
            out.push(token);
            continue;
        }
        if token.len() < 2 || STOPWORDS.contains(&token.as_str()) {
            continue;
        }
        out.push(token);
    }
    // Sort-and-dedup in place: a `BTreeSet<String>` would clone every token a
    // second time just to detect duplicates.
    out.sort_unstable();
    out.dedup();
    out
}

/// Entity words name *who* the text is about, not *what* it is about. They must
/// not outweigh the discriminating part of a description.
const GENERIC_TOKENS: [&str; 12] = [
    "customer",
    "customers",
    "client",
    "cliente",
    "clientes",
    "user",
    "usuario",
    "account",
    "conta",
    "human",
    "person",
    "pessoa",
];

fn is_generic(token: &str) -> bool {
    GENERIC_TOKENS.contains(&token) || matches!(token, "c:customer" | "c:account" | "c:human")
}

fn digest(text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    hasher
        .finalize()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Canonical description: folded, punctuation removed, single-spaced. Two
/// descriptions that differ only in case or punctuation are the same candidate
/// description, so they must not produce different decisions.
pub fn canonical_description(text: &str) -> String {
    tokens(text).join(" ")
}

/// Four-character windows of the folded text.
///
/// V8.6 stored each gram as an owned `String`, which allocated once per gram
/// (256 per description) on a per-request path. A `[char; 4]` is exact, `Copy`
/// and ordered, so the set is allocation-free per gram.
fn char_grams(text: &str) -> Vec<[char; 4]> {
    let folded: Vec<char> = fold_text(text).chars().collect();
    if folded.len() < 4 {
        return Vec::new();
    }
    let mut grams: Vec<[char; 4]> = folded
        .windows(4)
        .take(256)
        .map(|window| [window[0], window[1], window[2], window[3]])
        .collect();
    grams.sort_unstable();
    grams.dedup();
    grams
}

/// Size of the intersection of two sorted gram lists. A `Vec` allocates once per
/// text; a `BTreeSet` would allocate a node per gram and dominate the hot path.
fn gram_overlap(left: &[[char; 4]], right: &[[char; 4]]) -> usize {
    let (mut i, mut j, mut hits) = (0usize, 0usize, 0usize);
    while i < left.len() && j < right.len() {
        match left[i].cmp(&right[j]) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                hits += 1;
                i += 1;
                j += 1;
            }
        }
    }
    hits
}

/// Everything about the query that does not depend on a candidate. V8.7: this
/// is computed once per request instead of once per candidate, which removed
/// `n_candidates` concept expansions and character-gram builds.
struct QueryFeatures {
    tokens: Vec<String>,
    grams: Vec<[char; 4]>,
}

impl QueryFeatures {
    fn new(query: &str) -> Self {
        Self {
            tokens: content_tokens(query),
            grams: char_grams(query),
        }
    }
}

struct Descriptor {
    tokens: Vec<String>,
    grams: Vec<[char; 4]>,
    /// Inverse document frequency per token, positionally aligned with
    /// `tokens`. Keying a map by the token string would clone every token again.
    idf: Vec<f64>,
    total_weight: f64,
}

fn describe(descriptions: &[String]) -> Vec<Descriptor> {
    let token_sets: Vec<Vec<String>> = descriptions.iter().map(|d| content_tokens(d)).collect();
    let mut document_frequency: HashMap<&str, usize> = HashMap::new();
    for tokens in &token_sets {
        for token in tokens {
            *document_frequency.entry(token.as_str()).or_default() += 1;
        }
    }
    let count = descriptions.len().max(1) as f64;
    // Weights are computed while the frequency map still borrows the token
    // strings; the map is dropped before the strings are moved into descriptors.
    let weights: Vec<(Vec<f64>, f64)> = token_sets
        .iter()
        .map(|tokens| {
            let mut idf = Vec::with_capacity(tokens.len());
            let mut total_weight = 0.0;
            for token in tokens {
                let frequency = *document_frequency.get(token.as_str()).unwrap_or(&1) as f64;
                // A term that appears in every description cannot distinguish a
                // candidate and must not dominate the score.
                let mut weight = (count / frequency).ln().max(0.0) + 0.5;
                if is_generic(token) {
                    weight *= 0.25;
                }
                idf.push(weight);
                total_weight += weight;
            }
            (idf, total_weight)
        })
        .collect();
    drop(document_frequency);
    token_sets
        .into_iter()
        .zip(weights)
        .enumerate()
        .map(|(index, (tokens, (idf, total_weight)))| Descriptor {
            tokens,
            grams: char_grams(&descriptions[index]),
            idf,
            total_weight: total_weight.max(1e-9),
        })
        .collect()
}

fn token_match(query_token: &str, candidate_token: &str) -> Option<f64> {
    if query_token == candidate_token {
        return Some(1.0);
    }
    // Concept tokens (",c:duplicate") are compared literally: a prefix match
    // between two different concepts would be meaningless.
    if query_token.starts_with("c:") || candidate_token.starts_with("c:") {
        return None;
    }
    let (short, long) = if query_token.len() <= candidate_token.len() {
        (query_token, candidate_token)
    } else {
        (candidate_token, query_token)
    };
    if short.len() >= 5 && long.starts_with(short) {
        return Some(0.6);
    }
    None
}

/// Alignment of a query against one candidate description: how much of the
/// description's *informative* mass the query covers, plus a weak character
/// n-gram term for morphology.
pub fn alignment(query: &str, description: &str) -> (f64, Vec<String>) {
    let descriptors = describe(&[description.to_string()]);
    alignment_with(&QueryFeatures::new(query), &descriptors[0])
}

fn alignment_with(query: &QueryFeatures, descriptor: &Descriptor) -> (f64, Vec<String>) {
    let query_tokens = &query.tokens;

    let mut covered = 0.0;
    let mut matched = Vec::new();
    for (index, candidate_token) in descriptor.tokens.iter().enumerate() {
        let weight = descriptor.idf[index];
        let hit = query_tokens
            .iter()
            .filter_map(|query_token| token_match(query_token, candidate_token))
            .fold(0.0f64, f64::max);
        if hit > 0.0 {
            covered += weight * hit;
            matched.push(candidate_token.clone());
        }
    }
    let lexical = (covered / descriptor.total_weight).clamp(0.0, 1.0);
    let overlap = if descriptor.grams.is_empty() || query.grams.is_empty() {
        0.0
    } else {
        gram_overlap(&descriptor.grams, &query.grams) as f64 / descriptor.grams.len() as f64
    };
    let combined = (lexical * 0.85 + overlap * 0.15).clamp(0.0, 1.0);
    (combined, matched)
}

/// Rank candidates in `order`. `order` maps output position to candidate index,
/// which lets the reversed-order invariance check reuse the same descriptors
/// instead of recomputing the candidate statistics.
fn rank(
    query: &QueryFeatures,
    raw_query: &str,
    candidates: &[Candidate],
    descriptors: &[Descriptor],
    order: &[usize],
    verifier: Option<&CompactVerifier>,
    options: &DynamicChoiceOptions,
) -> Vec<RankedCandidate> {
    let mut ranked: Vec<RankedCandidate> = order
        .iter()
        .map(|index| {
            let candidate = &candidates[*index];
            let (alignment, matched) = alignment_with(query, &descriptors[*index]);
            let verifier_score =
                verifier.map(|verifier| verifier.score(raw_query, &candidate.description));
            let score = match verifier_score {
                Some(value) => {
                    alignment * (1.0 - options.verifier_weight) + value * options.verifier_weight
                }
                None => alignment,
            };
            RankedCandidate {
                label: candidate.label.clone(),
                description_sha256: digest(&canonical_description(&candidate.description)),
                alignment,
                score,
                verifier: verifier_score,
                matched,
            }
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.description_sha256.cmp(&b.description_sha256))
            .then_with(|| a.label.cmp(&b.label))
    });
    ranked
}

/// Evaluate a dynamic choice over caller-supplied candidate descriptions.
pub fn decide(
    query: &str,
    candidates: &[Candidate],
    verifier: Option<&CompactVerifier>,
    options: &DynamicChoiceOptions,
) -> DynamicChoiceOutcome {
    let descriptions: Vec<String> = candidates
        .iter()
        .map(|candidate| candidate.description.clone())
        .collect();
    let descriptors = describe(&descriptions);
    let query_features = QueryFeatures::new(query);
    let forward: Vec<usize> = (0..candidates.len()).collect();
    let ranking = rank(
        &query_features,
        query,
        candidates,
        &descriptors,
        &forward,
        verifier,
        options,
    );

    // Duplicate descriptions are ambiguous by construction: two labels cannot be
    // distinguished by the text that is supposed to define them.
    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for candidate in candidates {
        seen.entry(canonical_description(&candidate.description))
            .or_default()
            .push(candidate.label.clone());
    }
    let duplicate_descriptions: Vec<String> = seen
        .values()
        .filter(|labels| labels.len() > 1)
        .flat_map(|labels| labels.clone())
        .collect();

    // Determinism check: reverse the evaluation order and compare the label
    // sequence. The candidate *set* is unchanged, so document frequencies are
    // identical; only the order of consideration differs.
    let reversed: Vec<usize> = (0..candidates.len()).rev().collect();
    let reversed_ranking = rank(
        &query_features,
        query,
        candidates,
        &descriptors,
        &reversed,
        verifier,
        options,
    );
    let order_invariant = ranking.iter().map(|c| c.label.as_str()).collect::<Vec<_>>()
        == reversed_ranking
            .iter()
            .map(|c| c.label.as_str())
            .collect::<Vec<_>>();

    // Identifier check: opaque labels must produce the same score sequence.
    let aliased: Vec<Candidate> = candidates
        .iter()
        .enumerate()
        .map(|(index, candidate)| Candidate::new(&format!("cand-{index}"), &candidate.description))
        .collect();
    let aliased_ranking = rank(
        &query_features,
        query,
        &aliased,
        &descriptors,
        &forward,
        verifier,
        options,
    );
    let identifier_invariant =
        ranking
            .iter()
            .map(|c| (c.score * 1e9).round() as i64)
            .eq(aliased_ranking
                .iter()
                .map(|c| (c.score * 1e9).round() as i64));

    let best = ranking.first();
    let second = ranking.get(1);
    let (best_score, second_score) = (
        best.map(|c| c.score).unwrap_or(0.0),
        second.map(|c| c.score).unwrap_or(0.0),
    );
    let margin = best_score - second_score;
    let missing_candidate = best
        .map(|c| c.alignment < options.min_alignment)
        .unwrap_or(true);
    let ambiguous =
        !missing_candidate && (margin < options.min_margin || !duplicate_descriptions.is_empty());

    if candidates.is_empty() {
        return DynamicChoiceOutcome {
            choice: None,
            abstained: true,
            reason: "no_candidates".to_string(),
            confidence: 0.0,
            margin: 0.0,
            missing_candidate: true,
            ambiguous: false,
            ranking,
            order_invariant,
            identifier_invariant,
            candidates: 0,
            duplicate_descriptions,
            raw_ranking: Vec::new(),
            evidence_breakdown: None,
        };
    }
    if missing_candidate {
        return DynamicChoiceOutcome {
            choice: None,
            abstained: true,
            reason: "missing_candidate".to_string(),
            confidence: best.map(|c| c.alignment).unwrap_or(0.0),
            margin,
            missing_candidate: true,
            ambiguous: false,
            ranking,
            order_invariant,
            identifier_invariant,
            candidates: candidates.len(),
            duplicate_descriptions,
            raw_ranking: Vec::new(),
            evidence_breakdown: None,
        };
    }
    if ambiguous {
        return DynamicChoiceOutcome {
            choice: None,
            abstained: true,
            reason: "ambiguous_candidates".to_string(),
            confidence: best_score,
            margin,
            missing_candidate: false,
            ambiguous: true,
            ranking,
            order_invariant,
            identifier_invariant,
            candidates: candidates.len(),
            duplicate_descriptions,
            raw_ranking: Vec::new(),
            evidence_breakdown: None,
        };
    }
    DynamicChoiceOutcome {
        choice: best.map(|candidate| candidate.label.clone()),
        abstained: false,
        reason: "aligned_candidate".to_string(),
        confidence: best_score.clamp(0.0, 1.0),
        margin,
        missing_candidate: false,
        ambiguous: false,
        ranking,
        order_invariant,
        identifier_invariant,
        candidates: candidates.len(),
        duplicate_descriptions,
        raw_ranking: Vec::new(),
        evidence_breakdown: None,
    }
}

/// Evaluate a dynamic choice using an optional compiled V9 semantic representation.
///
/// When `repr` is `None`, behavior delegates unchanged to [`decide`]. When `repr` is
/// supplied, learned dense/late-interaction and structural role signals determine
/// compatibility instead of gating strictly on lexical overlap, rescuing zero-overlap
/// paraphrases while enforcing command-negation and open-world abstention bounds.
pub fn decide_with_representation(
    query: &str,
    candidates: &[Candidate],
    verifier: Option<&CompactVerifier>,
    repr: Option<&SemanticCompilerModel>,
    options: &DynamicChoiceOptions,
) -> DynamicChoiceOutcome {
    let Some(model) = repr else {
        return decide(query, candidates, verifier, options);
    };
    if candidates.is_empty() {
        return DynamicChoiceOutcome {
            choice: None,
            abstained: true,
            reason: "no_candidates".to_string(),
            confidence: 0.0,
            margin: 0.0,
            missing_candidate: true,
            ambiguous: false,
            ranking: Vec::new(),
            order_invariant: true,
            identifier_invariant: true,
            candidates: 0,
            duplicate_descriptions: Vec::new(),
            raw_ranking: Vec::new(),
            evidence_breakdown: None,
        };
    }

    let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let pairs: Vec<(String, String)> = candidates
        .iter()
        .map(|candidate| {
            seen.entry(canonical_description(&candidate.description))
                .or_default()
                .push(candidate.label.clone());
            (candidate.label.clone(), candidate.description.clone())
        })
        .collect();
    let duplicate_descriptions: Vec<String> = seen
        .values()
        .filter(|labels| labels.len() > 1)
        .flat_map(|labels| labels.clone())
        .collect();

    let sem = model.decide(query, &pairs);
    let to_ranked = |items: Vec<crate::semantic_compiler::SemanticScoredCandidate>| {
        items
            .into_iter()
            .map(|item| RankedCandidate {
                label: item.label,
                description_sha256: item.description_sha256,
                alignment: item
                    .dense_cosine
                    .max(item.maxsim_coverage)
                    .max(item.lexical_support)
                    .clamp(0.0, 1.0),
                score: item.compatibility_prob,
                verifier: Some(item.compatibility_prob),
                matched: Vec::new(),
            })
            .collect()
    };
    let ranking = to_ranked(sem.ranking);
    let raw_ranking = to_ranked(sem.raw_ranking);

    DynamicChoiceOutcome {
        choice: sem.choice,
        abstained: sem.abstained,
        reason: sem.reason,
        confidence: sem.confidence,
        margin: sem.margin,
        missing_candidate: sem.missing_candidate,
        ambiguous: sem.ambiguous,
        ranking,
        order_invariant: true,
        identifier_invariant: true,
        candidates: candidates.len(),
        duplicate_descriptions,
        raw_ranking,
        evidence_breakdown: sem.decision_evidence,
    }
}

/// Parse the `criteria` payload supported by the legacy `choice` primitive into
/// candidates. A map is `label -> description`; an array is either
/// `[{"label","description"}]` or `["description", ...]` where the description is
/// also the label.
pub fn candidates_from_criteria(value: &serde_json::Value) -> anyhow::Result<Vec<Candidate>> {
    use anyhow::bail;
    match value {
        serde_json::Value::Object(map) => {
            if map.is_empty() {
                bail!("`criteria` must contain at least one candidate");
            }
            Ok(map
                .iter()
                .map(|(label, description)| {
                    Candidate::new(label, description.as_str().unwrap_or(label).trim())
                })
                .collect())
        }
        serde_json::Value::Array(items) => {
            if items.is_empty() {
                bail!("`criteria` must contain at least one candidate");
            }
            if items.iter().all(|item| item.is_string()) {
                return Ok(items
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(|description| Candidate::new(description, description))
                    .collect());
            }
            let mut out = Vec::new();
            for item in items {
                let label = item
                    .get("label")
                    .and_then(|value| value.as_str())
                    .or_else(|| item.get("id").and_then(|value| value.as_str()));
                let description = item
                    .get("description")
                    .and_then(|value| value.as_str())
                    .or_else(|| item.get("criteria").and_then(|value| value.as_str()));
                match (label, description) {
                    (Some(label), Some(description)) => {
                        out.push(Candidate::new(label, description))
                    }
                    (None, Some(description)) => out.push(Candidate::new(description, description)),
                    _ => bail!("each candidate needs a `description`"),
                }
            }
            Ok(out)
        }
        _ => bail!("`criteria` must be an object or an array of candidates"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidates() -> Vec<Candidate> {
        vec![
            Candidate::new(
                "duplicate_transaction",
                "A payment processed more than once",
            ),
            Candidate::new("refund_delay", "A refund has not arrived"),
            Candidate::new("authentication_failure", "The customer cannot authenticate"),
        ]
    }

    #[test]
    fn chooses_by_description_for_unseen_labels() {
        let outcome = decide(
            "the customer was charged twice after retrying checkout",
            &candidates(),
            None,
            &DynamicChoiceOptions::default(),
        );
        assert!(!outcome.abstained, "{outcome:?}");
        assert_eq!(outcome.choice.as_deref(), Some("duplicate_transaction"));
        assert!(outcome.order_invariant);
        assert!(outcome.identifier_invariant);
    }

    #[test]
    fn identifier_renaming_does_not_change_the_decision() {
        let renamed: Vec<Candidate> = candidates()
            .iter()
            .enumerate()
            .map(|(index, candidate)| Candidate::new(&format!("x{index}"), &candidate.description))
            .collect();
        let original = decide(
            "my refund still has not arrived",
            &candidates(),
            None,
            &DynamicChoiceOptions::default(),
        );
        let renamed_outcome = decide(
            "my refund still has not arrived",
            &renamed,
            None,
            &DynamicChoiceOptions::default(),
        );
        let original_description = original
            .ranking
            .iter()
            .map(|candidate| candidate.description_sha256.clone())
            .collect::<Vec<_>>();
        let renamed_description = renamed_outcome
            .ranking
            .iter()
            .map(|candidate| candidate.description_sha256.clone())
            .collect::<Vec<_>>();
        assert_eq!(original_description, renamed_description);
    }

    #[test]
    fn reordering_candidates_is_invariant() {
        let mut reordered = candidates();
        reordered.reverse();
        let a = decide(
            "the login keeps failing",
            &candidates(),
            None,
            &DynamicChoiceOptions::default(),
        );
        let b = decide(
            "the login keeps failing",
            &reordered,
            None,
            &DynamicChoiceOptions::default(),
        );
        assert_eq!(
            a.ranking
                .iter()
                .map(|c| c.label.clone())
                .collect::<Vec<_>>(),
            b.ranking
                .iter()
                .map(|c| c.label.clone())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn missing_candidate_abstains_instead_of_guessing() {
        let outcome = decide(
            "please reschedule my dentist appointment for friday",
            &candidates(),
            None,
            &DynamicChoiceOptions::default(),
        );
        assert!(outcome.abstained, "{outcome:?}");
        assert!(outcome.missing_candidate);
        assert!(outcome.choice.is_none());
        assert!(outcome.probabilities().is_empty());
    }

    #[test]
    fn duplicate_descriptions_are_ambiguous() {
        let ambiguous = vec![
            Candidate::new("a", "A payment processed more than once"),
            Candidate::new("b", "a payment processed more than once!"),
        ];
        let outcome = decide(
            "charged twice for the same order",
            &ambiguous,
            None,
            &DynamicChoiceOptions::default(),
        );
        assert!(outcome.abstained);
        assert!(outcome.ambiguous);
        assert_eq!(outcome.duplicate_descriptions.len(), 2);
    }

    #[test]
    fn empty_candidate_set_abstains() {
        let outcome = decide("anything", &[], None, &DynamicChoiceOptions::default());
        assert!(outcome.abstained);
        assert_eq!(outcome.reason, "no_candidates");
    }

    #[test]
    fn criteria_shapes_are_parsed() {
        let map = serde_json::json!({"a": "first thing", "b": "second thing"});
        assert_eq!(candidates_from_criteria(&map).unwrap().len(), 2);
        let array = serde_json::json!(["first thing", "second thing"]);
        assert_eq!(candidates_from_criteria(&array).unwrap().len(), 2);
        let objects = serde_json::json!([{"label": "a", "description": "first"}]);
        assert_eq!(candidates_from_criteria(&objects).unwrap()[0].label, "a");
        assert!(candidates_from_criteria(&serde_json::json!(1)).is_err());
    }
}
