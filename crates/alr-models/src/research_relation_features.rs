//! Research-only directional relation features for the Portuguese binary baseline.
//!
//! A bounded Portuguese/Latin subset of NFC, casefolding and whitespace
//! normalization. Unsupported text fails closed; this is not general Unicode.
use crate::research_quantized_head::HeadError;
use std::collections::HashSet;

pub const STRUCTURAL_DIM: usize = 13;
const MAX_TEXT_BYTES: usize = 16 * 1024;

fn tokens(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|s| !s.is_empty())
        .collect()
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
    if raw.len() > MAX_TEXT_BYTES {
        return Err(HeadError::Invalid("relation text size limit"));
    }
    let mut out = String::with_capacity(raw.len());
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
    validate_normalized_text(&out)?;
    Ok(out)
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
    validate_normalized_text(premise)?;
    validate_normalized_text(hypothesis)?;
    let a = tokens(premise);
    let b = tokens(hypothesis);
    let x: HashSet<_> = a.iter().copied().collect();
    let y: HashSet<_> = b.iter().copied().collect();
    let common = x.intersection(&y).count();
    let neg = |set: &HashSet<&str>| {
        set.iter().any(|s| {
            matches!(
                *s,
                "não" | "nunca" | "nem" | "sem" | "nenhum" | "nenhuma" | "jamais"
            )
        })
    };
    let digits = |set: &HashSet<&str>| {
        set.iter()
            .filter(|s| s.bytes().any(|c| c.is_ascii_digit()))
            .count()
    };
    let digit_common = x
        .intersection(&y)
        .filter(|s| s.bytes().any(|c| c.is_ascii_digit()))
        .count();
    let ba: HashSet<_> = a.windows(2).map(|v| (v[0], v[1])).collect();
    let bb: HashSet<_> = b.windows(2).map(|v| (v[0], v[1])).collect();
    let na = neg(&x);
    let nb = neg(&y);
    Ok([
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
        flag(digits(&x) != digit_common || digits(&y) != digit_common),
        ratio(ba.intersection(&bb).count(), ba.union(&bb).count()),
        flag(a == b),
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
