//! Compositional ordered-property constraints with source-bound replay.
//!
//! This is an exact solver for admitted assertions, not a learned parser or
//! an assumption that arbitrary natural-language properties are comparable.
//! All comparisons refer to explicit paths of the same numbered entity.
use super::{Bound, Checked, Comparison, Interval};
use crate::noul_evidence::{numbered_property_identity, numeric_interval_frame};
use crate::quantity::{DecimalValue, UnitFamily};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

const MAX_STATEMENTS: usize = 64;
const MAX_NODES: usize = 128;

#[derive(Clone, Copy, Debug)]
enum Relation {
    Less,
    LessEqual,
    Equal,
    NotEqual,
    GreaterEqual,
    Greater,
}

impl Relation {
    fn from_order(order: Ordering, negated: bool) -> Self {
        match (order, negated) {
            (Ordering::Less, false) => Self::Less,
            (Ordering::Less, true) => Self::GreaterEqual,
            (Ordering::Equal, false) => Self::Equal,
            (Ordering::Equal, true) => Self::NotEqual,
            (Ordering::Greater, false) => Self::Greater,
            (Ordering::Greater, true) => Self::LessEqual,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Constraint(usize, Relation, usize);

/// A network over a dense totally ordered domain is satisfiable iff its
/// non-strict reachability SCCs contain neither a strict edge nor a forbidden
/// equality. Distinct SCCs can be assigned distinct increasing values in a
/// topological order, including between exactly ordered finite constants.
fn satisfiable(nodes: usize, constraints: &[Constraint]) -> bool {
    let mut reach = vec![0u128; nodes];
    for (i, row) in reach.iter_mut().enumerate() {
        *row = 1u128 << i;
    }
    let mut strict = Vec::new();
    let mut unequal = Vec::new();
    for &Constraint(a, relation, b) in constraints {
        match relation {
            Relation::Less | Relation::LessEqual => {
                reach[a] |= 1u128 << b;
                if matches!(relation, Relation::Less) {
                    strict.push((a, b));
                }
            }
            Relation::Greater | Relation::GreaterEqual => {
                reach[b] |= 1u128 << a;
                if matches!(relation, Relation::Greater) {
                    strict.push((b, a));
                }
            }
            Relation::Equal => {
                reach[a] |= 1u128 << b;
                reach[b] |= 1u128 << a;
            }
            Relation::NotEqual => unequal.push((a, b)),
        }
    }
    for k in 0..nodes {
        let bit = 1u128 << k;
        let next = reach[k];
        for row in &mut reach {
            if *row & bit != 0 {
                *row |= next;
            }
        }
    }
    let reaches = |a: usize, b: usize| reach[a] & (1u128 << b) != 0;
    !strict.into_iter().any(|(a, b)| reaches(b, a))
        && !unequal
            .into_iter()
            .any(|(a, b)| reaches(a, b) && reaches(b, a))
}

fn possible_orders(
    nodes: usize,
    constraints: &mut Vec<Constraint>,
    a: usize,
    b: usize,
) -> Vec<Ordering> {
    let mut orders = Vec::new();
    for order in [Ordering::Less, Ordering::Equal, Ordering::Greater] {
        constraints.push(Constraint(a, Relation::from_order(order, false), b));
        if satisfiable(nodes, constraints) {
            orders.push(order);
        }
        constraints.pop();
    }
    orders
}

#[derive(Clone, Debug)]
enum Fact {
    Measurement {
        property: String,
        family: UnitFamily,
        interval: Interval,
    },
    Comparison(Comparison),
}

#[derive(Clone, Debug)]
struct Binding {
    source: usize,
    range: [usize; 2],
    fact: Fact,
}

pub(super) struct GraphInventory {
    bindings: Vec<Binding>,
    pub(super) state: Checked,
}

fn parse_binding(statement: &str, claim: &Comparison) -> Option<Fact> {
    if let Some(relation) = super::super::parse(statement) {
        return (relation.entity == claim.entity && relation.portuguese == claim.portuguese)
            .then_some(Fact::Comparison(relation));
    }
    let (entity, property) = numbered_property_identity(statement)?;
    if entity != claim.entity || claim.portuguese == statement.starts_with("The ") {
        return None;
    }
    let frame = numeric_interval_frame(statement)?;
    let interval = if let Some(value) = frame.observed {
        let bound = Some(Bound {
            value,
            closed: true,
        });
        Interval {
            lower: bound,
            upper: bound,
        }
    } else {
        Interval {
            lower: frame.lower.map(|value| Bound {
                value,
                closed: true,
            }),
            upper: frame.upper.map(|value| Bound {
                value,
                closed: false,
            }),
        }
    };
    Some(Fact::Measurement {
        property,
        family: frame.family,
        interval,
    })
}

fn parse_records(records: &[&str], claim: &Comparison) -> Option<Vec<Binding>> {
    if !(1..=8).contains(&records.len()) {
        return None;
    }
    let mut bindings = Vec::new();
    for (source, record) in records.iter().enumerate() {
        if record.trim().is_empty()
            || record.len() > 16 * 1024
            || record.contains(['"', '“', '”', '«', '»', '?', '!', ';', ':'])
        {
            return None;
        }
        let mut start = 0;
        let boundaries = record
            .char_indices()
            .filter_map(|(i, c)| {
                (c == '.'
                    && record[i + 1..]
                        .chars()
                        .next()
                        .is_some_and(char::is_whitespace))
                .then_some(i + 1)
            })
            .chain(std::iter::once(record.len()));
        for end in boundaries {
            let part = &record[start..end];
            let offset = start + part.len() - part.trim_start().len();
            let statement = part.trim();
            start = end;
            if statement.is_empty() {
                continue;
            }
            if bindings.len() == MAX_STATEMENTS {
                return None;
            }
            bindings.push(Binding {
                source,
                range: [offset, offset + statement.len()],
                fact: parse_binding(statement, claim)?,
            });
        }
    }
    Some(bindings)
}

fn constant(
    value: DecimalValue,
    constants: &mut Vec<(DecimalValue, usize)>,
    nodes: &mut usize,
    constraints: &mut Vec<Constraint>,
) -> Option<usize> {
    let mut orders = Vec::new();
    for &(other, id) in constants.iter() {
        let order = value.cmp_exact(&other).ok()?;
        if order == Ordering::Equal {
            return Some(id);
        }
        orders.push((order, id));
    }
    if *nodes == MAX_NODES {
        return None;
    }
    let id = *nodes;
    *nodes += 1;
    for (order, other) in orders {
        constraints.push(Constraint(id, Relation::from_order(order, false), other));
    }
    constants.push((value, id));
    Some(id)
}

fn solve(bindings: &[&Binding], claim: &Comparison) -> Option<Vec<Ordering>> {
    let mut properties = BTreeSet::new();
    let mut family = None;
    for binding in bindings {
        match &binding.fact {
            Fact::Comparison(relation) => {
                properties.insert(relation.left.as_str());
                properties.insert(relation.right.as_str());
            }
            Fact::Measurement {
                property,
                family: unit_family,
                ..
            } => {
                properties.insert(property.as_str());
                // A mixed-dimensional document is unsupported by this graph.
                if family.is_some_and(|f| f != *unit_family) {
                    return None;
                }
                family = Some(*unit_family);
            }
        }
    }
    let ids: BTreeMap<_, _> = properties
        .into_iter()
        .enumerate()
        .map(|(i, p)| (p, i))
        .collect();
    let left = *ids.get(claim.left.as_str())?;
    let right = *ids.get(claim.right.as_str())?;
    let mut nodes = ids.len();
    if nodes > MAX_NODES {
        return None;
    }
    let mut components: Vec<usize> = (0..nodes).collect();
    for binding in bindings {
        if let Fact::Comparison(relation) = &binding.fact {
            let a = components[ids[relation.left.as_str()]];
            let b = components[ids[relation.right.as_str()]];
            for c in &mut components {
                if *c == b {
                    *c = a;
                }
            }
        }
    }
    let relevant = [components[left], components[right]];
    if components.iter().any(|c| !relevant.contains(c)) {
        return None;
    }
    // A unit anchor licenses its exact property kind, not arbitrary adjacent
    // names. An unmeasured kind cannot acquire a dimension solely because a
    // source compares it with a measured property. Cross-kind relations are
    // admitted only when each kind has its own compatible measurement anchor.
    fn kind(property: &str, portuguese: bool) -> Option<&str> {
        if portuguese {
            property.split_whitespace().next()
        } else {
            property.split_whitespace().last()
        }
    }
    let anchors: BTreeSet<_> = bindings
        .iter()
        .filter_map(|b| match &b.fact {
            Fact::Measurement { property, .. } => Some((
                components[ids[property.as_str()]],
                kind(property, claim.portuguese),
            )),
            _ => None,
        })
        .collect();
    let anchored: BTreeSet<_> = anchors.iter().map(|(component, _)| *component).collect();
    for component in relevant {
        let kinds: BTreeSet<_> = ids
            .iter()
            .filter(|(_, i)| components[**i] == component)
            .map(|(p, _)| kind(p, claim.portuguese))
            .collect();
        if kinds.len() != 1
            && kinds
                .iter()
                .any(|kind| !anchors.contains(&(component, *kind)))
        {
            return None;
        }
    }
    let mut constraints = Vec::new();
    let mut constants = Vec::new();
    for binding in bindings {
        match &binding.fact {
            Fact::Comparison(relation) => constraints.push(Constraint(
                ids[relation.left.as_str()],
                Relation::from_order(relation.order, relation.negated),
                ids[relation.right.as_str()],
            )),
            Fact::Measurement {
                property, interval, ..
            } => {
                let id = ids[property.as_str()];
                if let Some(bound) = interval.lower {
                    let c = constant(bound.value, &mut constants, &mut nodes, &mut constraints)?;
                    constraints.push(Constraint(
                        c,
                        if bound.closed {
                            Relation::LessEqual
                        } else {
                            Relation::Less
                        },
                        id,
                    ));
                }
                if let Some(bound) = interval.upper {
                    let c = constant(bound.value, &mut constants, &mut nodes, &mut constraints)?;
                    constraints.push(Constraint(
                        id,
                        if bound.closed {
                            Relation::LessEqual
                        } else {
                            Relation::Less
                        },
                        c,
                    ));
                }
            }
        }
    }
    if !satisfiable(nodes, &constraints) {
        return Some(Vec::new());
    }
    if components[left] != components[right]
        && !(anchored.contains(&components[left]) && anchored.contains(&components[right]))
    {
        return Some(vec![Ordering::Less, Ordering::Equal, Ordering::Greater]);
    }
    Some(possible_orders(nodes, &mut constraints, left, right))
}

pub(super) fn inventory(records: &[&str], claim: &Comparison) -> Option<GraphInventory> {
    let bindings = parse_records(records, claim)?;
    if !bindings
        .iter()
        .any(|b| matches!(b.fact, Fact::Comparison(_)))
    {
        return None;
    }
    let full: Vec<_> = bindings.iter().collect();
    let orders = solve(&full, claim)?;
    let state = if orders.is_empty() {
        let mut needed: Vec<_> = (0..records.len()).collect();
        let mut i = 0;
        while i < needed.len() && needed.len() > 1 {
            let trial: Vec<_> = full
                .iter()
                .copied()
                .filter(|b| {
                    needed
                        .iter()
                        .enumerate()
                        .any(|(j, s)| j != i && *s == b.source)
                })
                .collect();
            if solve(&trial, claim).is_some_and(|orders| orders.is_empty()) {
                needed.remove(i);
            } else {
                i += 1;
            }
        }
        Checked::Conflict(needed)
    } else {
        Checked::Orders(orders)
    };
    Some(GraphInventory { bindings, state })
}

fn order_name(order: Ordering) -> &'static str {
    match order {
        Ordering::Less => "less",
        Ordering::Equal => "equal",
        Ordering::Greater => "greater",
    }
}

impl GraphInventory {
    pub(super) fn certificate(
        &self,
        records: &[(&str, &str)],
        claim: &Comparison,
    ) -> Option<Value> {
        let Checked::Orders(orders) = &self.state else {
            return None;
        };
        let bindings: Vec<_> = self.bindings.iter().map(|b| {
            let (id, text) = records[b.source];
            let fact = match &b.fact {
                Fact::Measurement { property, family, interval } => json!({"kind":"measurement","property":property,"unit_family":family.canonical_tag(),"interval":interval.json()}),
                Fact::Comparison(relation) => json!({"kind":"comparison","left_property":relation.left,"right_property":relation.right,"operator":order_name(relation.order),"negated":relation.negated}),
            };
            json!({"evidence_id":id,"sha256":hex::encode(Sha256::digest(text.as_bytes())),"utf8_range":b.range,"entity":claim.entity,"fact":fact})
        }).collect();
        Some(
            json!({"schema":"ALR-EXACT-ORDER-GRAPH-1","entity":claim.entity,"left_property":claim.left,"right_property":claim.right,"operator":order_name(claim.order),"negated":claim.negated,"possible_orders":orders.iter().copied().map(order_name).collect::<Vec<_>>(),"bindings":bindings}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(relation: Relation, a: i32, b: i32) -> bool {
        match relation {
            Relation::Less => a < b,
            Relation::LessEqual => a <= b,
            Relation::Equal => a == b,
            Relation::NotEqual => a != b,
            Relation::GreaterEqual => a >= b,
            Relation::Greater => a > b,
        }
    }

    #[test]
    fn exhaustive_three_variable_graph_matches_independent_world_enumeration() {
        let relations = [
            None,
            Some(Relation::Less),
            Some(Relation::LessEqual),
            Some(Relation::Equal),
            Some(Relation::NotEqual),
            Some(Relation::GreaterEqual),
            Some(Relation::Greater),
        ];
        for ab in relations {
            for bc in relations {
                for ac in relations {
                    let mut constraints: Vec<_> = [(0, ab, 1), (1, bc, 2), (0, ac, 2)]
                        .into_iter()
                        .filter_map(|(a, r, b)| Some(Constraint(a, r?, b)))
                        .collect();
                    let mut expected = BTreeSet::new();
                    for a in 0..3 {
                        for b in 0..3 {
                            for c in 0..3 {
                                let world = [a, b, c];
                                if constraints
                                    .iter()
                                    .all(|&Constraint(i, r, j)| holds(r, world[i], world[j]))
                                {
                                    expected.insert(a.cmp(&c));
                                }
                            }
                        }
                    }
                    let actual = possible_orders(3, &mut constraints, 0, 2);
                    assert_eq!(
                        actual,
                        expected.into_iter().collect::<Vec<_>>(),
                        "{ab:?} {bc:?} {ac:?}"
                    );
                }
            }
        }
    }
}
