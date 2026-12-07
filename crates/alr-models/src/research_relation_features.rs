//! Research-only directional relation features for the Portuguese binary baseline.
//!
//! The text contract is NFC, casefolded, whitespace-collapsed input. This
//! module does not implement Python's full Unicode normalization contract.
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

/// Compute the fixed thirteen features in the original training order.
/// This is a scoped normalized Portuguese/Latin text contract, not a general
/// Unicode Python regex implementation. Reject unsupported characters.
pub fn structural_features(
    premise: &str,
    hypothesis: &str,
) -> Result<[f64; STRUCTURAL_DIM], HeadError> {
    for text in [premise, hypothesis] {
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
    }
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
