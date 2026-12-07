//! Typed scalar observations for research-only scoped condition composition.
//! The caller supplies the schema binding; neither text extraction nor source
//! authentication is implied. Missing/incompatible fields are never negatives.

use crate::research_conditions::{
    evaluate_with_resolver, AtomTrace, Condition, ConditionState, ScopedConditionCase,
    ScopedConditionOutcome,
};
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Scalar {
    Boolean { value: bool },
    Integer { value: i64, unit: String },
    Category { value: String, domain: String },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Comparison {
    Eq,
    Ge,
    Le,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    pub(crate) argument: String,
    pub(crate) predicate: String,
    pub(crate) value: Scalar,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    id: String,
    pub(crate) argument: String,
    pub(crate) predicate: String,
    comparison: Comparison,
    pub(crate) value: Scalar,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedFactCase {
    pub case: ScopedConditionCase,
    pub claims: Vec<Claim>,
}

pub(crate) fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

impl Scalar {
    pub(crate) fn valid(&self) -> bool {
        match self {
            Self::Boolean { .. } => true,
            Self::Integer { unit, .. } => identifier(unit),
            Self::Category { value, domain } => identifier(value) && identifier(domain),
        }
    }

    fn compare(&self, op: Comparison, expected: &Self) -> Option<bool> {
        match (self, expected, op) {
            (Self::Boolean { value: a }, Self::Boolean { value: b }, Comparison::Eq) => {
                Some(a == b)
            }
            (
                Self::Category {
                    value: a,
                    domain: ad,
                },
                Self::Category {
                    value: b,
                    domain: bd,
                },
                Comparison::Eq,
            ) if ad == bd => Some(a == b),
            (Self::Integer { value: a, unit: au }, Self::Integer { value: b, unit: bu }, op)
                if au == bu =>
            {
                Some(match op {
                    Comparison::Eq => a == b,
                    Comparison::Ge => a >= b,
                    Comparison::Le => a <= b,
                })
            }
            _ => None,
        }
    }
}

fn parse_facts(text: &str) -> Result<Vec<Fact>> {
    // Deserialize directly: duplicate struct fields are errors, not last-wins
    // JSON map updates. Each record is an atomic snapshot with scalar fields.
    ensure!(text.len() <= 4096, "typed evidence too large");
    let facts: Vec<Fact> = serde_json::from_str(text)?;
    ensure!(!facts.is_empty() && facts.len() <= 32, "invalid fact count");
    let mut keys = BTreeSet::new();
    for f in &facts {
        ensure!(
            identifier(&f.argument) && identifier(&f.predicate) && f.value.valid(),
            "invalid fact identifier or scalar"
        );
        ensure!(
            keys.insert((&f.argument, &f.predicate)),
            "duplicate scalar field in record"
        );
    }
    Ok(facts)
}

pub fn evaluate_typed_facts(input: &TypedFactCase) -> Result<ScopedConditionOutcome> {
    ensure!(
        !input.claims.is_empty() && input.claims.len() <= 64,
        "invalid claim count"
    );
    let mut claims = BTreeMap::new();
    for c in &input.claims {
        ensure!(
            identifier(&c.id)
                && identifier(&c.argument)
                && identifier(&c.predicate)
                && c.value.valid(),
            "invalid claim binding"
        );
        ensure!(
            matches!(c.comparison, Comparison::Eq) || matches!(c.value, Scalar::Integer { .. }),
            "ordered comparison requires integer"
        );
        ensure!(
            claims.insert(c.id.as_str(), c).is_none(),
            "duplicate claim ID"
        );
    }
    let mut used = BTreeSet::new();
    let mut pending: Vec<_> = input.case.alternatives.values().collect();
    let mut nodes = 0;
    while let Some(c) = pending.pop() {
        nodes += 1;
        ensure!(nodes <= 64, "condition complexity exceeded");
        match c {
            Condition::Atom { proposition } => {
                used.insert(proposition.as_str());
            }
            Condition::All { terms } | Condition::Any { terms } => pending.extend(terms),
            Condition::Not { term } => pending.push(term),
        }
    }
    ensure!(
        used == claims.keys().copied().collect(),
        "condition/claim inventory mismatch"
    );
    let parsed: BTreeMap<_, _> = input
        .case
        .evidence
        .iter()
        .map(|e| (e.id.as_str(), parse_facts(&e.excerpt).ok()))
        .collect();
    let mut out = evaluate_with_resolver(&input.case, &|id, evidence| {
        let claim = claims[id];
        let mut support_ids = Vec::new();
        let mut contradiction_ids = Vec::new();
        for item in evidence {
            if let Some(facts) = &parsed[item.id.as_str()] {
                for fact in facts
                    .iter()
                    .filter(|f| f.argument == claim.argument && f.predicate == claim.predicate)
                {
                    match fact.value.compare(claim.comparison, &claim.value) {
                        Some(true) => support_ids.push(item.id.clone()),
                        Some(false) => contradiction_ids.push(item.id.clone()),
                        None => {}
                    }
                }
            }
        }
        support_ids.sort();
        contradiction_ids.sort();
        AtomTrace {
            state: ConditionState::from_bits(
                !support_ids.is_empty(),
                !contradiction_ids.is_empty(),
            ),
            support_ids,
            contradiction_ids,
            semantic_fallback_ids: vec![],
        }
    })?;
    // Scope exclusion takes precedence. Invalid typed records do not vote and
    // must not appear as eligible in the final trace.
    out.eligible_ids.retain(|id| {
        if parsed[id.as_str()].is_none() {
            out.excluded.insert(id.clone(), "invalid_typed_record");
            false
        } else {
            true
        }
    });
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalar_comparisons_are_exact_and_unit_bound() {
        let a = Scalar::Integer {
            value: i64::MAX,
            unit: "ms".into(),
        };
        let b = Scalar::Integer {
            value: i64::MAX - 1,
            unit: "ms".into(),
        };
        assert_eq!(a.compare(Comparison::Ge, &b), Some(true));
        assert_eq!(a.compare(Comparison::Le, &b), Some(false));
        assert_eq!(
            a.compare(
                Comparison::Eq,
                &Scalar::Integer {
                    value: i64::MAX,
                    unit: "s".into()
                }
            ),
            None
        );
        assert_eq!(
            a.compare(Comparison::Eq, &Scalar::Boolean { value: true }),
            None
        );
        let c = Scalar::Category {
            value: "ready".into(),
            domain: "state".into(),
        };
        assert_eq!(
            c.compare(
                Comparison::Eq,
                &Scalar::Category {
                    value: "ready".into(),
                    domain: "other".into()
                }
            ),
            None
        );
    }

    #[test]
    fn rejects_duplicate_fields_and_ambiguous_snapshots() {
        let fact = r#"{"argument":"a","predicate":"p","value":{"type":"boolean","value":true}}"#;
        assert!(parse_facts(&format!("[{fact}]")).is_ok());
        assert!(parse_facts(&format!("[{fact},{fact}]")).is_err());
        assert!(parse_facts(r#"[{"argument":"a","predicate":"p","value":{"type":"boolean","value":true,"value":false}}]"#).is_err());
        assert!(parse_facts(r#"[{"argument":"a","predicate":"p","value":{"type":"integer","value":1.5,"unit":"ms"}}]"#).is_err());
    }
}
