//! Exact comparison of explicitly scoped measurements.
//! The grammar is deliberately bounded. No learned confidence can establish
//! identity, units, an unobserved operand, or a relation between measurements.
use super::{canonical, clause_facts, numbered_property_identity};
use crate::quantity::SymbolicOptionProof;
use std::cmp::Ordering;

#[path = "noul_comparison_interval.rs"]
mod interval;
use interval::{observe, Checked};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Comparison {
    entity: String,
    left: String,
    right: String,
    order: Ordering,
    negated: bool,
    portuguese: bool,
}
fn parse(text: &str) -> Option<Comparison> {
    if text.len() > 1024 {
        return None;
    }
    let text = text.trim().strip_suffix('.').unwrap_or(text.trim());
    let (text, negated) =
        if let Some(inner) = text.strip_prefix("not (").and_then(|x| x.strip_suffix(')')) {
            (inner, true)
        } else if let Some(inner) = text.strip_prefix('(').and_then(|x| x.strip_suffix(')')) {
            (inner, false)
        } else {
            (text, false)
        };
    let facts = clause_facts(text);
    if facts.modality != "asserted"
        || facts.temporal != "unspecified"
        || facts.source.is_some()
        || facts.correction
        || facts.has_anaphor
    {
        return None;
    }
    let (left, right, order, copula, article) = [
        (" is greater than ", Ordering::Greater, "is", "the "),
        (" is less than ", Ordering::Less, "is", "the "),
        (" is equal to ", Ordering::Equal, "is", "the "),
        (" é maior que ", Ordering::Greater, "é", ""),
        (" é menor que ", Ordering::Less, "é", ""),
        (" é igual a ", Ordering::Equal, "é", ""),
        (" é igual ao ", Ordering::Equal, "é", "ao"),
        (" é igual à ", Ordering::Equal, "é", "à"),
    ]
    .into_iter()
    .find_map(|(marker, order, copula, article)| {
        text.split_once(marker)
            .map(|(l, r)| (l, r, order, copula, article))
    })?;
    let rhs = match article {
        "the " => format!("The {}", right.strip_prefix("the ")?),
        "ao" => format!("O {right}"),
        "à" => format!("A {right}"),
        _ => {
            if let Some(r) = right.strip_prefix("o ") {
                format!("O {r}")
            } else {
                format!("A {}", right.strip_prefix("a ")?)
            }
        }
    };
    // Check both property paths with the same identity grammar, preserving
    // the original property order. A comparison cannot bridge entity IDs.
    let a = numbered_property_identity(&format!("{left} {copula}"))?;
    let b = numbered_property_identity(&format!("{rhs} {copula}"))?;
    // The identity parser is deliberately not a complete sentence parser.
    // Check the path contains no extra copula or trailing argument.
    if a.0 != b.0
        || a.1 == b.1
        || left.split_whitespace().any(|w| {
            matches!(
                canonical(w).as_str(),
                "is" | "are" | "was" | "were" | "e" | "esta" | "estao"
            )
        })
        || rhs.split_whitespace().any(|w| {
            matches!(
                canonical(w).as_str(),
                "is" | "are" | "was" | "were" | "e" | "esta" | "estao"
            )
        })
    {
        return None;
    }
    Some(Comparison {
        entity: a.0,
        left: a.1,
        right: b.1,
        order,
        negated,
        portuguese: copula == "é",
    })
}
pub(crate) fn comparison_claim(text: &str) -> bool {
    parse(text).is_some()
}

pub(crate) fn comparison_relation(record: &str, claim: &str) -> Option<bool> {
    let claim = parse(claim)?;
    match observe(&[record], &claim) {
        Checked::Orders(orders) => {
            let truth = |o: Ordering| (o == claim.order) != claim.negated;
            let first = truth(*orders.first()?);
            orders
                .into_iter()
                .all(|o| truth(o) == first)
                .then_some(first)
        }
        Checked::Unknown | Checked::Conflict(_) => None,
    }
}
fn partition(
    options: &[&str],
    subject: Option<&str>,
) -> Result<Vec<Comparison>, SymbolicOptionProof> {
    use SymbolicOptionProof::{NotApplicable, Unresolved};
    if !(2..=3).contains(&options.len()) {
        return Err(NotApplicable);
    }
    let Some(claims) = options.iter().map(|x| parse(x)).collect::<Option<Vec<_>>>() else {
        return Err(NotApplicable);
    };
    let first = &claims[0];
    let normalize = |s: &str| {
        let s = s.trim().to_lowercase();
        ["the ", "o ", "a "]
            .iter()
            .find_map(|p| s.strip_prefix(p))
            .unwrap_or(&s)
            .to_owned()
    };
    if subject.is_some_and(|s| normalize(s) != first.entity)
        || claims.iter().any(|c| {
            c.entity != first.entity
                || c.left != first.left
                || c.right != first.right
                || c.portuguese != first.portuguese
        })
    {
        return Err(Unresolved);
    }
    let unique = |order: Ordering| -> Option<usize> {
        let mut winners = claims
            .iter()
            .enumerate()
            .filter(|(_, c)| (c.order == order) != c.negated);
        let i = winners.next()?.0;
        winners.next().is_none().then_some(i)
    };
    // A full disjoint partition; neither absent evidence nor omitted equality
    // can produce a decision by elimination.
    if [Ordering::Less, Ordering::Equal, Ordering::Greater]
        .into_iter()
        .any(|o| unique(o).is_none())
    {
        return Err(Unresolved);
    }
    Ok(claims)
}
pub(crate) fn comparison_options(
    records: &[&str],
    options: &[&str],
    subject: Option<&str>,
) -> SymbolicOptionProof {
    use SymbolicOptionProof::{Unique, Unresolved};
    let claims = match partition(options, subject) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let Checked::Orders(orders) = observe(records, &claims[0]) else {
        return Unresolved;
    };
    let winner = |o: Ordering| claims.iter().position(|c| (c.order == o) != c.negated);
    let Some(i) = orders.first().and_then(|&o| winner(o)) else {
        return Unresolved;
    };
    if orders.into_iter().all(|o| winner(o) == Some(i)) {
        Unique(i)
    } else {
        Unresolved
    }
}
pub(crate) fn comparison_conflict(
    records: &[&str],
    options: &[&str],
    subject: Option<&str>,
) -> Option<Vec<usize>> {
    let claims = partition(options, subject).ok()?;
    match observe(records, &claims[0]) {
        Checked::Conflict(ids) => Some(ids),
        _ => None,
    }
}
pub(crate) fn comparison_certificate(
    records: &[(&str, &str)],
    claim: &str,
) -> Option<serde_json::Value> {
    interval::certificate(records, &parse(claim)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_operand_paths_and_units() {
        let a = "The input mass of Batch 8316 is 2 kg.";
        let b = "The output mass of Batch 8316 is 1800 grams.";
        let q = "The input mass of Batch 8316 is greater than the output mass of Batch 8316";
        let neg = format!("not ({q})");
        assert_eq!(
            comparison_options(&[a, b], &[q, &neg], Some("Batch 8316")),
            SymbolicOptionProof::Unique(0)
        );
        assert_eq!(
            comparison_options(&[a], &[q, &neg], None),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            comparison_options(
                &[a, b, "The output mass of Batch 8316 is 3 kg."],
                &[q, &neg],
                None
            ),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            comparison_options(&[a, b], &[q, &neg], Some("Batch 8317")),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(comparison_relation(&format!("{a} {b}"), q), Some(true));
        assert_eq!(comparison_relation(&format!("{a} {b}"), &neg), Some(false));
        assert!(!comparison_claim(
            "The input mass of Batch 8316 is greater than the output mass of Batch 8317"
        ));
    }

    #[test]
    fn compositional_comparisons_use_all_relations_and_measurements() {
        let q = "The input mass of Batch 8316 is greater than the output mass of Batch 8316";
        let neg = format!("not ({q})");
        let edge = "The input mass of Batch 8316 is greater than the reference mass of Batch 8316.";
        let equal = "The reference mass of Batch 8316 is equal to the output mass of Batch 8316.";
        let lower = "The reference mass of Batch 8316 is at least 2 kg.";
        let upper = "The output mass of Batch 8316 is below 2000 grams.";
        let contradiction =
            "The output mass of Batch 8316 is greater than the input mass of Batch 8316.";
        let opts = [q, neg.as_str()];
        let result = |records: &[&str]| comparison_options(records, &opts, Some("Batch 8316"));
        assert_eq!(result(&[edge, equal]), SymbolicOptionProof::Unique(0));
        assert_eq!(
            result(&[upper, edge, lower]),
            SymbolicOptionProof::Unique(0)
        );
        assert_eq!(result(&[edge, upper]), SymbolicOptionProof::Unresolved);
        assert_eq!(
            result(&[edge, lower, upper, contradiction]),
            SymbolicOptionProof::Unresolved
        );
        assert!(comparison_conflict(&[edge, lower, upper, contradiction], &opts, None).is_some());
        assert_eq!(
            result(&[edge, equal, contradiction]),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            comparison_conflict(&[edge, equal, contradiction], &opts, None),
            Some(vec![0, 1, 2])
        );
        assert_eq!(
            result(&[
                edge,
                "The output mass of Batch 8316 is greater than the reference mass of Batch 8316."
            ]),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            result(&[
                edge,
                "The reference mass of Batch 8316 is at least 2 seconds.",
                upper
            ]),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            result(&[
                edge,
                "The reference mass of Batch 8317 is at least 2 kg.",
                upper
            ]),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            result(&[
                edge,
                equal,
                "The input temperature of Batch 8316 is equal to the input mass of Batch 8316."
            ]),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            result(&[
                edge,
                equal,
                "The input temperature of Batch 8316 is equal to the input mass of Batch 8316.",
                lower
            ]),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(result(&[edge, equal, ""]), SymbolicOptionProof::Unresolved);
        assert_eq!(
            result(&[
                edge,
                "The reference mass of Batch 8316 may be equal to the output mass of Batch 8316."
            ]),
            SymbolicOptionProof::Unresolved
        );
        assert_eq!(
            comparison_relation(&format!("{edge} {equal}"), q),
            Some(true)
        );
        let cert = comparison_certificate(&[("edge", edge), ("lower", lower), ("upper", upper)], q)
            .unwrap();
        assert_eq!(cert["schema"], "ALR-EXACT-ORDER-GRAPH-1");
        assert_eq!(cert["possible_orders"], serde_json::json!(["greater"]));
    }

    #[test]
    fn compositional_comparisons_preserve_negation_and_unknown() {
        let q = "The input mass of Batch 8316 is greater than the output mass of Batch 8316";
        let neg = format!("not ({q})");
        let non_strict =
            "not (The input mass of Batch 8316 is less than the reference mass of Batch 8316).";
        let strict =
            "The reference mass of Batch 8316 is greater than the output mass of Batch 8316.";
        let equal = "The reference mass of Batch 8316 is equal to the output mass of Batch 8316.";
        assert_eq!(
            comparison_options(&[non_strict, strict], &[q, &neg], None),
            SymbolicOptionProof::Unique(0)
        );
        assert_eq!(
            comparison_options(&[non_strict, equal], &[q, &neg], None),
            SymbolicOptionProof::Unresolved
        );
        let unequal =
            "not (The input mass of Batch 8316 is equal to the output mass of Batch 8316).";
        assert_eq!(
            comparison_options(&[non_strict, equal, unequal], &[q, &neg], None),
            SymbolicOptionProof::Unique(0)
        );
    }

    #[test]
    fn compositional_comparisons_admit_portuguese_nominal_heads_and_equality() {
        let q = "A massa inicial do Lote 8316 é maior que a massa final do Lote 8316";
        let neg = format!("not ({q})");
        let edge = "A massa inicial do Lote 8316 é maior que a massa intermediária do Lote 8316.";
        let equal = "A massa intermediária do Lote 8316 é igual à massa final do Lote 8316.";
        assert_eq!(
            comparison_options(&[edge, equal], &[q, &neg], Some("Lote 8316")),
            SymbolicOptionProof::Unique(0)
        );
        let q = "O peso inicial do Lote 8316 é maior que o peso final do Lote 8316";
        let neg = format!("not ({q})");
        let edge = "O peso inicial do Lote 8316 é maior que o peso intermediário do Lote 8316.";
        let equal = "O peso intermediário do Lote 8316 é igual ao peso final do Lote 8316.";
        assert_eq!(
            comparison_options(&[edge, equal], &[q, &neg], Some("Lote 8316")),
            SymbolicOptionProof::Unique(0)
        );
    }
}
