//! Research-only directional relation features for the Portuguese binary baseline.
//!
//! A bounded Portuguese/Latin subset of NFC, casefolding and whitespace
//! normalization. Unsupported text fails closed; this is not general Unicode.
use crate::research_quantized_head::HeadError;
use std::cmp::Ordering;

pub const STRUCTURAL_DIM: usize = 13;
const MAX_TEXT_BYTES: usize = 16 * 1024;

type Span = (usize, usize);

#[derive(Default)]
struct TokenScratch {
    ordered: Vec<Span>,
    unique: Vec<Span>,
    bigrams: Vec<(Span, Span)>,
}

/// Reusable offsets only; no borrowed input or hashed token identities persist.
#[derive(Default)]
pub struct StructuralScratch {
    premise: TokenScratch,
    hypothesis: TokenScratch,
}

fn word(text: &str, span: Span) -> &str {
    &text[span.0..span.1]
}

fn bigram(text: &str, spans: (Span, Span)) -> (&str, &str) {
    (word(text, spans.0), word(text, spans.1))
}

impl TokenScratch {
    fn fill(&mut self, text: &str) {
        self.ordered.clear();
        self.unique.clear();
        self.bigrams.clear();
        let mut start = None;
        for (i, c) in text.char_indices() {
            if c.is_alphanumeric() || c == '_' {
                start.get_or_insert(i);
            } else if let Some(begin) = start.take() {
                self.ordered.push((begin, i));
            }
        }
        if let Some(begin) = start {
            self.ordered.push((begin, text.len()));
        }
        self.unique.extend_from_slice(&self.ordered);
        self.unique
            .sort_unstable_by(|&a, &b| word(text, a).cmp(word(text, b)));
        self.unique
            .dedup_by(|a, b| word(text, *a) == word(text, *b));
        self.bigrams
            .extend(self.ordered.windows(2).map(|w| (w[0], w[1])));
        self.bigrams
            .sort_unstable_by(|&a, &b| bigram(text, a).cmp(&bigram(text, b)));
        self.bigrams
            .dedup_by(|a, b| bigram(text, *a) == bigram(text, *b));
    }
}

fn common_count<T, U>(
    a: &[T],
    b: &[U],
    mut compare: impl FnMut(&T, &U) -> Ordering,
    mut on_equal: impl FnMut(&T),
) -> usize {
    let (mut i, mut j, mut count) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        match compare(&a[i], &b[j]) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                count += 1;
                on_equal(&a[i]);
                i += 1;
                j += 1;
            }
        }
    }
    count
}

fn ratio(a: usize, b: usize) -> f64 {
    a as f64 / b.max(1) as f64
}

fn flag(value: bool) -> f64 {
    if value {
        1.0
    } else {
        0.0
    }
}

/// Normalize raw text within the supported Portuguese/Latin domain.
/// Only the listed canonical compositions and single-character case folds
/// are supported. Do not silently approximate arbitrary Unicode text.
pub fn normalize_relation_text(raw: &str) -> Result<String, HeadError> {
    let mut out = String::new();
    normalize_relation_text_into(raw, &mut out)?;
    Ok(out)
}

pub(crate) fn normalize_relation_text_into(raw: &str, out: &mut String) -> Result<(), HeadError> {
    out.clear();
    if raw.len() > MAX_TEXT_BYTES {
        return Err(HeadError::Invalid("relation text size limit"));
    }
    out.reserve(raw.len());
    let mut pending_space = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        // Python str.split includes these four additional ASCII separators.
        if c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}') {
            pending_space = !out.is_empty();
            continue;
        }
        let mut lower = c.to_lowercase();
        let mut value = lower
            .next()
            .ok_or(HeadError::Invalid("empty case mapping"))?;
        if lower.next().is_some() {
            return Err(HeadError::Invalid(
                "unsupported multi-character case mapping",
            ));
        }
        if let Some(&mark) = chars.peek() {
            let composed = match mark {
                '\u{300}' => match value {
                    'a' => Some('à'),
                    'e' => Some('è'),
                    'i' => Some('ì'),
                    'o' => Some('ò'),
                    'u' => Some('ù'),
                    _ => None,
                },
                '\u{301}' => match value {
                    'a' => Some('á'),
                    'e' => Some('é'),
                    'i' => Some('í'),
                    'o' => Some('ó'),
                    'u' => Some('ú'),
                    _ => None,
                },
                '\u{302}' => match value {
                    'a' => Some('â'),
                    'e' => Some('ê'),
                    'i' => Some('î'),
                    'o' => Some('ô'),
                    'u' => Some('û'),
                    _ => None,
                },
                '\u{303}' => match value {
                    'a' => Some('ã'),
                    'o' => Some('õ'),
                    'n' => Some('ñ'),
                    _ => None,
                },
                '\u{308}' => match value {
                    'a' => Some('ä'),
                    'e' => Some('ë'),
                    'i' => Some('ï'),
                    'o' => Some('ö'),
                    'u' => Some('ü'),
                    _ => None,
                },
                '\u{327}' if value == 'c' => Some('ç'),
                _ => None,
            };
            if let Some(composed) = composed {
                value = composed;
                chars.next();
            }
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(value);
    }
    validate_normalized_text(out)?;
    Ok(())
}

/// Compute the fixed thirteen features in the original training order.
/// This is a scoped normalized Portuguese/Latin text contract, not a general
/// Unicode Python regex implementation. Reject unsupported characters.
fn validate_normalized_text(text: &str) -> Result<(), HeadError> {
    if text.is_empty()
        || text.len() > MAX_TEXT_BYTES
        || text.trim() != text
        || text.contains("  ")
        || text.chars().any(|c| {
            !(c == ' '
                || (c.is_ascii_graphic() && !c.is_ascii_uppercase())
                || matches!(
                    c,
                    'à' | 'á'
                        | 'â'
                        | 'ã'
                        | 'ä'
                        | 'é'
                        | 'ê'
                        | 'ë'
                        | 'è'
                        | 'í'
                        | 'ì'
                        | 'î'
                        | 'ï'
                        | 'ó'
                        | 'ò'
                        | 'ô'
                        | 'õ'
                        | 'ö'
                        | 'ú'
                        | 'ù'
                        | 'û'
                        | 'ü'
                        | 'ç'
                        | 'ñ'
                        | '\u{200b}'
                        | '“'
                        | '”'
                        | '‘'
                        | '’'
                        | '–'
                        | '—'
                        | '…'
                ))
        })
    {
        return Err(HeadError::Invalid("unsupported normalized relation text"));
    }
    Ok(())
}

pub fn structural_features(
    premise: &str,
    hypothesis: &str,
) -> Result<[f64; STRUCTURAL_DIM], HeadError> {
    structural_features_with_scratch(premise, hypothesis, &mut StructuralScratch::default())
}

pub fn structural_features_with_scratch(
    premise: &str,
    hypothesis: &str,
    scratch: &mut StructuralScratch,
) -> Result<[f64; STRUCTURAL_DIM], HeadError> {
    validate_normalized_text(premise)?;
    validate_normalized_text(hypothesis)?;
    scratch.premise.fill(premise);
    scratch.hypothesis.fill(hypothesis);
    let a = &scratch.premise;
    let b = &scratch.hypothesis;
    let x = &a.unique;
    let y = &b.unique;
    let digit = |s: &str| s.bytes().any(|c| c.is_ascii_digit());
    let neg = |s: &str| {
        matches!(
            s,
            "não" | "nunca" | "nem" | "sem" | "nenhum" | "nenhuma" | "jamais"
        )
    };
    let mut digit_common = 0;
    let common = common_count(
        x,
        y,
        |&i, &j| word(premise, i).cmp(word(hypothesis, j)),
        |&i| digit_common += usize::from(digit(word(premise, i))),
    );
    let da = x.iter().filter(|&&i| digit(word(premise, i))).count();
    let db = y.iter().filter(|&&i| digit(word(hypothesis, i))).count();
    let na = x.iter().any(|&i| neg(word(premise, i)));
    let nb = y.iter().any(|&i| neg(word(hypothesis, i)));
    let bc = common_count(
        &a.bigrams,
        &b.bigrams,
        |&i, &j| bigram(premise, i).cmp(&bigram(hypothesis, j)),
        |_| {},
    );
    let same = a.ordered.len() == b.ordered.len()
        && a.ordered
            .iter()
            .zip(&b.ordered)
            .all(|(&i, &j)| word(premise, i) == word(hypothesis, j));
    Ok([
        ratio(common, x.len() + y.len() - common),
        ratio(common, x.len()),
        ratio(common, y.len()),
        ratio(a.ordered.len(), b.ordered.len()),
        ratio(b.ordered.len(), a.ordered.len()),
        (x.len() - common) as f64,
        (y.len() - common) as f64,
        flag(na),
        flag(nb),
        flag(na != nb),
        flag(da != digit_common || db != digit_common),
        ratio(bc, a.bigrams.len() + b.bigrams.len() - bc),
        flag(same),
    ])
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StructuralScaler {
    mean: [f64; STRUCTURAL_DIM],
    scale: [f64; STRUCTURAL_DIM],
}

impl StructuralScaler {
    pub fn transform(
        &self,
        values: [f64; STRUCTURAL_DIM],
    ) -> Result<[(usize, f64); STRUCTURAL_DIM], HeadError> {
        let mut result = [(0, 0.0); STRUCTURAL_DIM];
        for (i, value) in values.into_iter().enumerate() {
            if !self.mean[i].is_finite() || !self.scale[i].is_finite() || self.scale[i] <= 0.0 {
                return Err(HeadError::Invalid("invalid structural scaler"));
            }
            let scaled = (value - self.mean[i]) / self.scale[i];
            if !scaled.is_finite() {
                return Err(HeadError::Invalid("invalid scaled feature"));
            }
            result[i] = (i, scaled);
        }
        Ok(result)
    }
}

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SelectivePolicy {
    weight: f64,
    guard: f64,
    positive: Option<f64>,
    negative: Option<f64>,
}

impl SelectivePolicy {
    /// Binary diagnostic labels only: 1 entailment, 0 none, None abstain.
    pub fn decide(&self, structural: f64, lexical: f64) -> Result<Option<u8>, HeadError> {
        let valid = |v: f64| (0.0..=1.0).contains(&v);
        if ![self.weight, self.guard, structural, lexical]
            .into_iter()
            .all(valid)
            || [self.positive, self.negative]
                .into_iter()
                .flatten()
                .any(|v| !(0.5..=1.0).contains(&v))
        {
            return Err(HeadError::Invalid(
                "invalid selective policy or probability",
            ));
        }
        let p = (1.0 - self.weight) * structural + self.weight * lexical;
        Ok(if p >= 0.5 {
            (self.positive.is_some_and(|t| p >= t) && structural >= self.guard).then_some(1)
        } else {
            self.negative.is_some_and(|t| 1.0 - p >= t).then_some(0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    // Independent reference retaining the original hash-set semantics.
    fn reference(a: &str, b: &str) -> [f64; STRUCTURAL_DIM] {
        fn tokens(s: &str) -> Vec<&str> {
            s.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .filter(|s| !s.is_empty())
                .collect()
        }
        let a = tokens(a);
        let b = tokens(b);
        let x: HashSet<_> = a.iter().copied().collect();
        let y: HashSet<_> = b.iter().copied().collect();
        let common = x.intersection(&y).count();
        let neg = |s: &HashSet<&str>| {
            s.iter().any(|s| {
                matches!(
                    *s,
                    "não" | "nunca" | "nem" | "sem" | "nenhum" | "nenhuma" | "jamais"
                )
            })
        };
        let digit = |s: &&str| s.bytes().any(|c| c.is_ascii_digit());
        let dc = x.intersection(&y).filter(|s| digit(s)).count();
        let da = x.iter().filter(|s| digit(s)).count();
        let db = y.iter().filter(|s| digit(s)).count();
        let ba: HashSet<_> = a.windows(2).map(|w| (w[0], w[1])).collect();
        let bb: HashSet<_> = b.windows(2).map(|w| (w[0], w[1])).collect();
        let na = neg(&x);
        let nb = neg(&y);
        [
            ratio(common, x.union(&y).count()),
            ratio(common, x.len()),
            ratio(common, y.len()),
            ratio(a.len(), b.len()),
            ratio(b.len(), a.len()),
            x.difference(&y).count() as f64,
            y.difference(&x).count() as f64,
            flag(na),
            flag(nb),
            flag(na != nb),
            flag(da != dc || db != dc),
            ratio(ba.intersection(&bb).count(), ba.union(&bb).count()),
            flag(a == b),
        ]
    }

    #[test]
    fn sorted_structural_scratch_matches_hashset_reference() {
        let long = "ação não 2 gato ".repeat(100) + "fim";
        let cases = [
            "...",
            "—",
            "a",
            "não não nem",
            "sem 2 gatos",
            "2 3 2",
            "a_b b2 a_b",
            "ação, café!",
            "a a b a",
            "b a b",
            long.as_str(),
        ];
        let mut scratch = StructuralScratch::default();
        for a in cases {
            for b in cases {
                assert_eq!(
                    structural_features_with_scratch(a, b, &mut scratch).unwrap(),
                    reference(a, b),
                    "{a:?} / {b:?}"
                );
            }
        }
        assert!(structural_features_with_scratch("", "a", &mut scratch).is_err());
        assert_eq!(
            structural_features_with_scratch("...", "a", &mut scratch).unwrap(),
            reference("...", "a")
        );
    }

    #[test]
    fn normalization_buffer_reuse_replaces_previous_text() {
        let mut out = String::new();
        normalize_relation_text_into("  NÃO  TEM   CAFÉ ", &mut out).unwrap();
        assert_eq!(out, "não tem café");
        assert!(normalize_relation_text_into("東京", &mut out).is_err());
        normalize_relation_text_into("A", &mut out).unwrap();
        assert_eq!(out, "a");
    }

    #[test]
    fn normalizes_supported_raw_text_and_rejects_other_domains() {
        assert_eq!(
            normalize_relation_text("\t  NÃO\u{a0} TEM\u{1c}2  GATOS\n").unwrap(),
            "não tem 2 gatos"
        );
        assert_eq!(
            normalize_relation_text("AC\u{327}A\u{303}O E\u{301} CAFE\u{301}").unwrap(),
            "ação é café"
        );
        assert_eq!(
            normalize_relation_text("À Á Â Ã Ä È É Ê Ë Ì Í Î Ï Ò Ó Ô Õ Ö Ù Ú Û Ü Ç Ñ").unwrap(),
            "à á â ã ä è é ê ë ì í î ï ò ó ô õ ö ù ú û ü ç ñ"
        );
        assert_eq!(
            normalize_relation_text("A\u{200b}B — C").unwrap(),
            "a\u{200b}b — c"
        );
        for text in [
            "",
            " \t",
            "ß",
            "İ",
            "東京",
            "😀",
            "a\u{301}\u{308}",
            "x\u{301}",
            "a\0b",
        ] {
            assert!(normalize_relation_text(text).is_err(), "{text:?}");
        }
        assert!(normalize_relation_text(&"x".repeat(MAX_TEXT_BYTES + 1)).is_err());
    }

    #[test]
    fn structural_direction_negation_and_numeric_tokens() {
        let f = structural_features("não tem 2 gatos", "tem 3 gatos").unwrap();
        assert_eq!(
            f,
            [
                0.4,
                0.5,
                2.0 / 3.0,
                4.0 / 3.0,
                0.75,
                2.0,
                1.0,
                1.0,
                0.0,
                1.0,
                1.0,
                0.0,
                0.0
            ]
        );
        assert_ne!(
            f,
            structural_features("tem 3 gatos", "não tem 2 gatos").unwrap()
        );
        assert_eq!(structural_features("a_b", "a_b").unwrap()[12], 1.0);
        assert!(structural_features("A", "a").is_err());
        assert!(structural_features("a\t b", "a").is_err());
        assert!(structural_features("a\u{0301}", "a").is_err());
    }

    #[test]
    fn scaler_and_policy_reject_invalid_values() {
        let scaler = StructuralScaler {
            mean: [0.0; 13],
            scale: [2.0; 13],
        };
        assert_eq!(scaler.transform([4.0; 13]).unwrap()[12], (12, 2.0));
        let bad = StructuralScaler {
            mean: [0.0; 13],
            scale: [0.0; 13],
        };
        assert!(bad.transform([0.0; 13]).is_err());
        let policy = SelectivePolicy {
            weight: 1.0,
            guard: 0.5,
            positive: Some(0.94),
            negative: Some(0.57),
        };
        assert_eq!(policy.decide(0.49, 0.99).unwrap(), None);
        assert_eq!(policy.decide(0.5, 0.94).unwrap(), Some(1));
        assert_eq!(policy.decide(0.9, 0.1).unwrap(), Some(0));
        assert!(policy.decide(f64::NAN, 0.9).is_err());
        let abstain = SelectivePolicy {
            positive: None,
            negative: None,
            ..policy
        };
        assert_eq!(abstain.decide(1.0, 1.0).unwrap(), None);
    }
}
