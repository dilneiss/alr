//! Learn exact, subject-conditioned extraction patterns from annotated spans.
//! This deliberately abstains on unlearned syntax. It is not a general parser
//! or a replacement for independently supervised semantic extraction.
use crate::research_conditions::{exclude, ScopedConditionOutcome};
use crate::research_fact_alignment::{AlignmentGuard, AlignmentScores, GuardMode};
use crate::research_information_state::{InformationState, InformationStateModel};
use crate::research_typed_facts::{evaluate_typed_facts, identifier, Fact, Scalar, TypedFactCase};
use crate::semantic_compiler::SemanticCompilerModel;
use crate::semantic_v95::EncodedTextV95;
use anyhow::{ensure, Result};
use chrono::DateTime;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Example {
    text: String,
    subject: String,
    argument: String,
    predicate: String,
    surface: String,
    value: Scalar,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Pattern {
    prefix: String,
    middle: String,
    suffix: String,
    argument: String,
    predicate: String,
}

enum Values {
    Integer(String),
    Discrete(BTreeMap<String, Scalar>),
}

pub struct Extractor {
    patterns: BTreeMap<Pattern, Values>,
}

/// Fixed research operating points, not calibrated serving thresholds.
const MIN_SIMILARITY: f64 = 0.60;
const MIN_MARGIN: f64 = 0.08;

pub struct SemanticExtractor<'a> {
    exact: &'a Extractor,
    model: &'a SemanticCompilerModel,
    prototypes: Vec<(&'a Pattern, &'a Values, EncodedTextV95)>,
}

fn sha(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn unique_offset(text: &str, needle: &str) -> Result<usize> {
    ensure!(!needle.is_empty(), "empty annotated span");
    let mut matches = text.match_indices(needle);
    let start = matches
        .next()
        .ok_or_else(|| anyhow::anyhow!("annotated span absent"))?
        .0;
    ensure!(matches.next().is_none(), "ambiguous annotated span");
    Ok(start)
}

fn exact_integer(s: &str) -> Option<i64> {
    let n = s.parse::<i64>().ok()?;
    (n.to_string() == s).then_some(n)
}

#[derive(Serialize)]
pub struct Extraction {
    pub fact: Fact,
    pub subject_span: [usize; 2],
    pub value_span: [usize; 2],
    pub text_sha256: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantic_similarity: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contrast_scores: Option<AlignmentScores>,
}

impl Extractor {
    pub fn learn(examples: &[Example]) -> Result<Self> {
        ensure!(
            (1..=512).contains(&examples.len()),
            "invalid training inventory"
        );
        let mut patterns = BTreeMap::new();
        for e in examples {
            ensure!(
                e.text.len() <= 512
                    && identifier(&e.subject)
                    && identifier(&e.argument)
                    && identifier(&e.predicate)
                    && e.value.valid(),
                "invalid annotation"
            );
            let subject = unique_offset(&e.text, &e.subject)?;
            let after = subject + e.subject.len();
            let start = after + unique_offset(&e.text[after..], &e.surface)?;
            let end = start + e.surface.len();
            ensure!(start > after && end < e.text.len(), "unbounded slot");
            let pattern = Pattern {
                prefix: e.text[..subject].into(),
                middle: e.text[after..start].into(),
                suffix: e.text[end..].into(),
                argument: e.argument.clone(),
                predicate: e.predicate.clone(),
            };
            let values = patterns.entry(pattern).or_insert_with(|| match &e.value {
                Scalar::Integer { unit, .. } => Values::Integer(unit.clone()),
                _ => Values::Discrete(BTreeMap::new()),
            });
            match (values, &e.value) {
                (Values::Integer(a), Scalar::Integer { value, unit }) => ensure!(
                    a == unit && exact_integer(&e.surface) == Some(*value),
                    "inconsistent integer annotation"
                ),
                (Values::Discrete(map), v @ (Scalar::Boolean { .. } | Scalar::Category { .. })) => {
                    if let Some(old) = map.values().next() {
                        ensure!(
                            match (old, v) {
                                (Scalar::Boolean { .. }, Scalar::Boolean { .. }) => true,
                                (
                                    Scalar::Category { domain: a, .. },
                                    Scalar::Category { domain: b, .. },
                                ) => a == b,
                                _ => false,
                            },
                            "inconsistent discrete type"
                        );
                    }
                    ensure!(
                        map.get(&e.surface).is_none_or(|old| old == v),
                        "conflicting annotation"
                    );
                    map.insert(e.surface.clone(), v.clone());
                }
                _ => anyhow::bail!("incompatible training pattern"),
            }
        }
        Ok(Self { patterns })
    }

    pub fn pattern_count(&self) -> usize {
        self.patterns.len()
    }

    pub fn extract(&self, subject: &str, text: &str) -> Option<Extraction> {
        if !identifier(subject) || text.len() > 512 {
            return None;
        }
        let mut result = None;
        for (p, values) in &self.patterns {
            let Some(t) = text
                .strip_prefix(&p.prefix)
                .and_then(|t| t.strip_prefix(subject))
                .and_then(|t| t.strip_prefix(&p.middle))
                .and_then(|t| t.strip_suffix(&p.suffix))
            else {
                continue;
            };
            let value = match values {
                Values::Integer(unit) => exact_integer(t).map(|value| Scalar::Integer {
                    value,
                    unit: unit.clone(),
                }),
                Values::Discrete(map) => map.get(t).cloned(),
            };
            let Some(value) = value else {
                continue;
            };
            if result.is_some() {
                return None;
            } // ambiguous grammar, never pick a winner
            let s = p.prefix.len();
            let v = s + subject.len() + p.middle.len();
            result = Some(Extraction {
                fact: Fact {
                    argument: p.argument.clone(),
                    predicate: p.predicate.clone(),
                    value,
                },
                subject_span: [s, s + subject.len()],
                value_span: [v, v + t.len()],
                text_sha256: sha(text),
                semantic_similarity: None,
                contrast_scores: None,
            });
        }
        result
    }

    pub fn evaluate(&self, input: &TypedFactCase) -> Result<TextOutcome> {
        evaluate_with(input, |subject, text| self.extract(subject, text))
    }
}

// Whole whitespace-delimited spans, not a substring of another identifier.
fn spans(text: &str, surface: &str) -> Vec<(usize, usize)> {
    if surface.is_empty() {
        return vec![];
    }
    text.match_indices(surface)
        .filter_map(|(s, m)| {
            let e = s + m.len();
            let left = s == 0
                || text[..s]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace);
            let right =
                e == text.len() || text[e..].chars().next().is_some_and(char::is_whitespace);
            (left && right).then_some((s, e))
        })
        .collect()
}

fn mask(text: &str, s: (usize, usize), v: (usize, usize)) -> Option<String> {
    if s.1 <= v.0 {
        Some(format!(
            "{} ENTITY {} VALUE {}",
            &text[..s.0],
            &text[s.1..v.0],
            &text[v.1..]
        ))
    } else if v.1 <= s.0 {
        Some(format!(
            "{} VALUE {} ENTITY {}",
            &text[..v.0],
            &text[v.1..s.0],
            &text[s.1..]
        ))
    } else {
        None
    }
}

impl<'a> SemanticExtractor<'a> {
    pub fn learn(exact: &'a Extractor, model: &'a SemanticCompilerModel) -> Result<Self> {
        let spec = model
            .spec
            .v95
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("semantic representation required"))?;
        ensure!(spec.v96.is_some(), "centered representation required");
        let mut prototypes = Vec::new();
        for (p, values) in &exact.patterns {
            let text = format!(
                "{} ENTITY {} VALUE {}",
                p.prefix,
                p.middle,
                p.suffix.trim_end_matches('.')
            );
            ensure!(
                spec.tokenize_raw_pieces(&text).len() <= spec.max_seq_len.saturating_sub(2),
                "prototype exceeds budget"
            );
            prototypes.push((p, values, spec.encode_text(model, &text)));
        }
        Ok(Self {
            exact,
            model,
            prototypes,
        })
    }

    pub fn extract(&self, subject: &str, text: &str) -> Option<Extraction> {
        self.extract_guarded(subject, text, None)
    }

    pub fn extract_guarded(
        &self,
        subject: &str,
        text: &str,
        guard: Option<(&AlignmentGuard, GuardMode)>,
    ) -> Option<Extraction> {
        if let Some(result) = self.exact.extract(subject, text) {
            return Some(result);
        }
        // Never rescue a malformed or ambiguous exact-template match.
        if self.exact.patterns.keys().any(|p| {
            text.strip_prefix(&p.prefix)
                .and_then(|t| t.strip_prefix(subject))
                .and_then(|t| t.strip_prefix(&p.middle))
                .and_then(|t| t.strip_suffix(&p.suffix))
                .is_some()
        }) {
            return None;
        }
        if !identifier(subject) || text.len() > 512 {
            return None;
        }
        let body = text.strip_suffix('.')?;
        if body.contains([
            '.', ',', ';', ':', '!', '?', '"', '\'', '\u{201c}', '\u{201d}', '\n', '\r',
        ]) {
            return None;
        }
        let subjects = spans(body, subject);
        if subjects.len() != 1 {
            return None;
        }
        let s = subjects[0];
        let clauses = crate::noul_v93::split_clauses(text);
        if clauses.len() != 1
            || !clauses[0].is_factual
            || clauses[0].superseded
            || clauses[0].negated_polarity
            || clauses[0].is_correction
        {
            return None;
        }
        let folded = crate::intent_representation::fold_text(body);
        if folded.split_whitespace().any(|w| {
            matches!(
                w,
                "previously"
                    | "yesterday"
                    | "formerly"
                    | "initially"
                    | "ontem"
                    | "anteriormente"
                    | "inicialmente"
                    | "maybe"
                    | "perhaps"
                    | "talvez"
                    | "possibly"
                    | "supostamente"
            )
        }) {
            return None;
        }
        let spec = self.model.spec.v95.as_ref()?;
        let ext = spec.v96.as_ref()?;
        let mut candidates = Vec::new();
        for (p, values, proto) in &self.prototypes {
            let found: Vec<_> = match values {
                Values::Discrete(map) => map
                    .iter()
                    .flat_map(|(surface, value)| {
                        spans(body, surface)
                            .into_iter()
                            .map(move |v| (v, value.clone()))
                    })
                    .collect(),
                Values::Integer(unit) => {
                    // The unit phrase is learned literally; it must immediately
                    // follow the number. No decimal coercion or unit conversion.
                    let suffix = p.suffix.trim_end_matches('.');
                    if suffix.trim().is_empty() {
                        continue;
                    }
                    body.split_whitespace()
                        .filter_map(|word| {
                            let value = exact_integer(word)?;
                            let matches = spans(body, word);
                            if matches.len() != 1 {
                                return None;
                            }
                            let v = matches[0];
                            let tail = body[v.1..].strip_prefix(suffix)?;
                            if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
                                return None;
                            }
                            Some((
                                v,
                                Scalar::Integer {
                                    value,
                                    unit: unit.clone(),
                                },
                            ))
                        })
                        .collect()
                }
            };
            if found.len() != 1 {
                continue;
            }
            let (v, value) = &found[0];
            let Some(context) = mask(body, s, *v) else {
                continue;
            };
            if spec.tokenize_raw_pieces(&context).len() > spec.max_seq_len.saturating_sub(2) {
                continue;
            }
            let encoded = spec.encode_text_cached(self.model, &context);
            let score = ext.centered_cosine(&encoded.sent_vec, &proto.sent_vec);
            if !score.is_finite() {
                continue;
            }
            candidates.push((
                score,
                Extraction {
                    fact: Fact {
                        argument: p.argument.clone(),
                        predicate: p.predicate.clone(),
                        value: value.clone(),
                    },
                    subject_span: [s.0, s.1],
                    value_span: [v.0, v.1],
                    text_sha256: sha(text),
                    semantic_similarity: Some(score),
                    contrast_scores: None,
                },
                *p,
                context,
            ));
        }
        candidates.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (score, result, pattern, context) = candidates.first()?;
        if *score < MIN_SIMILARITY
            || candidates
                .get(1)
                .is_some_and(|(next, _, _, _)| score - next < MIN_MARGIN)
        {
            return None;
        }
        let contrast_scores = if let Some((guard, mode)) = guard {
            let prototype = format!(
                "{} ENTITY {} VALUE {}",
                pattern.prefix,
                pattern.middle,
                pattern.suffix.trim_end_matches('.')
            );
            let scores = guard.score(self.model, &prototype, context).ok()?;
            if !scores.accepts_mode(mode) {
                return None;
            }
            Some(scores)
        } else {
            None
        };
        Some(Extraction {
            fact: result.fact.clone(),
            subject_span: result.subject_span,
            value_span: result.value_span,
            text_sha256: result.text_sha256.clone(),
            semantic_similarity: result.semantic_similarity,
            contrast_scores,
        })
    }

    pub fn evaluate(&self, input: &TypedFactCase) -> Result<TextOutcome> {
        evaluate_with(input, |subject, text| self.extract(subject, text))
    }

    pub fn evaluate_guarded(
        &self,
        input: &TypedFactCase,
        guard: &AlignmentGuard,
    ) -> Result<TextOutcome> {
        self.evaluate_guarded_mode(input, guard, GuardMode::Both)
    }

    pub fn evaluate_guarded_mode(
        &self,
        input: &TypedFactCase,
        guard: &AlignmentGuard,
        mode: GuardMode,
    ) -> Result<TextOutcome> {
        evaluate_with(input, |subject, text| {
            self.extract_guarded(subject, text, Some((guard, mode)))
        })
    }

    pub fn evaluate_information_state(
        &self,
        input: &TypedFactCase,
        state: &InformationStateModel,
    ) -> Result<TextOutcome> {
        evaluate_with(input, |subject, text| {
            let result = self.extract(subject, text)?;
            if result.semantic_similarity.is_none() {
                return Some(result);
            }
            let context = mask(
                text.strip_suffix('.')?,
                (result.subject_span[0], result.subject_span[1]),
                (result.value_span[0], result.value_span[1]),
            )?;
            let prediction = state.predict(self.model, &context).ok()?;
            (prediction.state == Some(InformationState::Observed)).then_some(result)
        })
    }
}

fn evaluate_with(
    input: &TypedFactCase,
    extract: impl Fn(&str, &str) -> Option<Extraction>,
) -> Result<TextOutcome> {
    let now = DateTime::parse_from_rfc3339(&input.case.reference_time)?;
    ensure!(
        input.case.evidence.len() <= 64,
        "invalid evidence inventory"
    );
    let mut converted = input.clone();
    converted.case.evidence.clear();
    let mut traces = BTreeMap::new();
    let mut excluded = BTreeMap::new();
    let mut hashes = BTreeMap::new();
    for e in &input.case.evidence {
        ensure!(
            !e.id.trim().is_empty() && e.id.len() <= 128 && e.excerpt.len() <= 4096,
            "invalid evidence bounds"
        );
        let hash = sha(&e.excerpt);
        ensure!(
            hashes.insert(e.id.clone(), hash.clone()).is_none(),
            "duplicate evidence ID"
        );
        if let Some(reason) = exclude(e, &input.case.subject_id, now) {
            excluded.insert(e.id.clone(), reason);
            continue;
        }
        if e.sha256.as_deref() != Some(&hash) {
            excluded.insert(e.id.clone(), "record_digest_mismatch");
            continue;
        }
        let Some(trace) = extract(&input.case.subject_id, &e.excerpt) else {
            excluded.insert(e.id.clone(), "unlearned_or_ambiguous_text");
            continue;
        };
        let mut item = e.clone();
        item.excerpt = serde_json::to_string(&[&trace.fact])?;
        item.sha256 = Some(sha(&item.excerpt));
        converted.case.evidence.push(item);
        traces.insert(e.id.clone(), trace);
    }
    let mut outcome = evaluate_typed_facts(&converted)?;
    ensure!(
        outcome.excluded.is_empty(),
        "converted facts failed downstream validation"
    );
    outcome.excluded = excluded;
    Ok(TextOutcome {
        outcome,
        traces,
        raw_sha256: hashes,
    })
}

#[derive(Serialize)]
pub struct TextOutcome {
    pub outcome: ScopedConditionOutcome,
    pub traces: BTreeMap<String, Extraction>,
    pub raw_sha256: BTreeMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_slots_generalize_without_coercion() {
        let e = Example {
            text: "Asset T1 has 42 kg.".into(),
            subject: "T1".into(),
            argument: "scale".into(),
            predicate: "mass".into(),
            surface: "42".into(),
            value: Scalar::Integer {
                value: 42,
                unit: "kg".into(),
            },
        };
        let x = Extractor::learn(&[e]).unwrap();
        let result = x.extract("X9", "Asset X9 has -17 kg.").unwrap();
        assert_eq!(
            result.fact.value,
            Scalar::Integer {
                value: -17,
                unit: "kg".into()
            }
        );
        for s in [
            "Asset Y9 has 17 kg.",
            "Asset X9 has 17.0 kg.",
            "Asset X9 has 17 lb.",
            "Asset X9 has 017 kg.",
            "Asset X9 has 17 kg. Maybe.",
        ] {
            assert!(x.extract("X9", s).is_none());
        }
    }
}
