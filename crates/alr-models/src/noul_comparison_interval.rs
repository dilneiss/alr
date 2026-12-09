//! Exact interval constraints for source-bound comparisons.
//! Numerical overflow and incompatible dimensions are unsupported, never
//! treated as contradictions. All accepted measurements preserve their
//! original UTF-8 intervals, independently of learned proposal ranking.
use super::super::{numbered_property_identity, numeric_interval_frame, parsed_property_document};
use super::Comparison;
use crate::quantity::{DecimalValue, UnitFamily};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::BTreeMap;

#[path = "noul_comparison_graph.rs"]
mod graph;

#[derive(Clone, Copy, Debug)]
struct Bound {
    value: DecimalValue,
    closed: bool,
}
#[derive(Clone, Copy, Debug)]
struct Interval {
    lower: Option<Bound>,
    upper: Option<Bound>,
}
impl Interval {
    fn intersection(self, other: Self) -> Option<Option<Self>> {
        let extremum = |a: Option<Bound>, b: Option<Bound>, lower: bool| -> Option<Option<Bound>> {
            Some(match (a, b) {
                (None, x) | (x, None) => x,
                (Some(a), Some(b)) => Some(match a.value.cmp_exact(&b.value).ok()? {
                    Ordering::Equal => Bound {
                        value: a.value,
                        closed: a.closed && b.closed,
                    },
                    Ordering::Greater if lower => a,
                    Ordering::Less if !lower => a,
                    _ => b,
                }),
            })
        };
        let result = Self {
            lower: extremum(self.lower, other.lower, true)?,
            upper: extremum(self.upper, other.upper, false)?,
        };
        if let (Some(a), Some(b)) = (result.lower, result.upper) {
            match a.value.cmp_exact(&b.value).ok()? {
                Ordering::Greater => return Some(None),
                Ordering::Equal if !(a.closed && b.closed) => return Some(None),
                _ => {}
            }
        }
        Some(Some(result))
    }
    fn orders(self, other: Self) -> Option<Vec<Ordering>> {
        let strict_less = |lower: Option<Bound>, upper: Option<Bound>| -> Option<bool> {
            Some(match (lower, upper) {
                (Some(a), Some(b)) => a.value.cmp_exact(&b.value).ok()? == Ordering::Less,
                _ => true,
            })
        };
        let mut out = Vec::new();
        if strict_less(self.lower, other.upper)? {
            out.push(Ordering::Less);
        }
        if self.intersection(other)?.is_some() {
            out.push(Ordering::Equal);
        }
        if strict_less(other.lower, self.upper)? {
            out.push(Ordering::Greater);
        }
        (!out.is_empty()).then_some(out)
    }
    fn json(self) -> Value {
        let bound = |b: Bound| json!({"mantissa":b.value.mantissa.to_string(),"scale":b.value.scale,"inclusive":b.closed});
        json!({"lower":self.lower.map(bound),"upper":self.upper.map(bound)})
    }
}
#[derive(Clone, Debug)]
struct Observation {
    source: usize,
    range: [usize; 2],
    property: String,
    family: UnitFamily,
    interval: Interval,
}
pub(super) enum Checked {
    Orders(Vec<Ordering>),
    Conflict(Vec<usize>),
    Unknown,
}
struct Inventory {
    observations: Vec<Observation>,
    state: Checked,
}
fn inventory(records: &[&str], claim: &Comparison) -> Option<Inventory> {
    if !(1..=8).contains(&records.len()) {
        return None;
    }
    let mut observations = Vec::new();
    for (source, &record) in records.iter().enumerate() {
        let spans: Vec<std::ops::Range<usize>> = if numeric_interval_frame(record).is_some() {
            let start = record.len() - record.trim_start().len();
            std::iter::once(start..start + record.trim().len()).collect()
        } else {
            if record.len() > 16 * 1024 || record.contains(['"', '“', '”', '?', '!', ';', ':'])
            {
                return None;
            }
            parsed_property_document(record)?
                .iter()
                .map(|s| s.range.clone())
                .collect()
        };
        for range in spans {
            let statement = &record[range.clone()];
            let (entity, property) = numbered_property_identity(statement)?;
            if entity != claim.entity {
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
            if interval.lower.is_none() && interval.upper.is_none() {
                return None;
            }
            observations.push(Observation {
                source,
                range: [range.start, range.end],
                property,
                family: frame.family,
                interval,
            });
        }
    }
    let mut axes: BTreeMap<&str, Vec<&Observation>> = BTreeMap::new();
    for o in &observations {
        axes.entry(&o.property).or_default().push(o);
    }
    // Do not silently discard a possible co-reference or mix dimensions.
    for (property, group) in &axes {
        if *property != claim.left
            && *property != claim.right
            && [&claim.left, &claim.right]
                .iter()
                .any(|p| p.split_whitespace().last() == property.split_whitespace().last())
        {
            return None;
        }
        if group.iter().any(|o| o.family != group[0].family) {
            return None;
        }
    }
    if let (Some(l), Some(r)) = (
        axes.get(claim.left.as_str()),
        axes.get(claim.right.as_str()),
    ) {
        if l[0].family != r[0].family {
            return None;
        }
    }
    let mut domains = BTreeMap::new();
    let mut conflict = None;
    for (property, group) in axes {
        let relevant = property == claim.left || property == claim.right;
        // In one dimension, a finite family of intervals has empty
        // intersection iff a pair is disjoint. Preserve an actual witness.
        for (i, a) in group.iter().enumerate() {
            for b in &group[i + 1..] {
                if a.interval.intersection(b.interval)?.is_none() {
                    if !relevant {
                        return None;
                    }
                    let mut ids = vec![a.source, b.source];
                    ids.sort_unstable();
                    ids.dedup();
                    if conflict.as_ref().is_none_or(|old: &Vec<usize>| {
                        ids.len() < old.len() || ids.len() == old.len() && ids < *old
                    }) {
                        conflict = Some(ids);
                    }
                }
            }
        }
        let mut domain = group[0].interval;
        if conflict.is_none() {
            for o in &group[1..] {
                domain = domain.intersection(o.interval)??;
            }
            domains.insert(property, (group[0].family, domain));
        }
    }
    let state = if let Some(ids) = conflict {
        Checked::Conflict(ids)
    } else {
        match (
            domains.get(claim.left.as_str()),
            domains.get(claim.right.as_str()),
        ) {
            (Some((a, l)), Some((b, r))) if a == b => Checked::Orders(l.orders(*r)?),
            _ => Checked::Unknown,
        }
    };
    Some(Inventory {
        observations,
        state,
    })
}
pub(super) fn observe(records: &[&str], claim: &Comparison) -> Checked {
    if let Some(inventory) = graph::inventory(records, claim) {
        return inventory.state;
    }
    inventory(records, claim).map_or(Checked::Unknown, |i| i.state)
}
pub(super) fn certificate(records: &[(&str, &str)], claim: &Comparison) -> Option<Value> {
    let texts: Vec<_> = records.iter().map(|(_, t)| *t).collect();
    if let Some(inventory) = graph::inventory(&texts, claim) {
        return inventory.certificate(records, claim);
    }
    let checked = inventory(&texts, claim)?;
    let Checked::Orders(orders) = checked.state else {
        return None;
    };
    let name = |o: Ordering| match o {
        Ordering::Less => "less",
        Ordering::Equal => "equal",
        Ordering::Greater => "greater",
    };
    let bindings:Vec<_>=checked.observations.iter().map(|o|{
        let (id,text)=records[o.source];
        json!({"evidence_id":id,"sha256":hex::encode(Sha256::digest(text.as_bytes())),"utf8_range":o.range,
            "entity":claim.entity,"property":o.property,"unit_family":o.family.canonical_tag(),
            "interval":o.interval.json(),"operand":if o.property==claim.left{"left"}else if o.property==claim.right{"right"}else{"context"}})
    }).collect();
    Some(
        json!({"schema":"ALR-EXACT-INTERVAL-COMPARISON-1","entity":claim.entity,
        "left_property":claim.left,"right_property":claim.right,"operator":name(claim.order),"negated":claim.negated,
        "possible_orders":orders.into_iter().map(name).collect::<Vec<_>>(),"bindings":bindings}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn b(v: i128, closed: bool) -> Bound {
        Bound {
            value: DecimalValue::from_i128(v),
            closed,
        }
    }
    #[test]
    fn touching_and_open_bounds_do_not_invent_equality() {
        let a = Interval {
            lower: Some(b(20, true)),
            upper: None,
        };
        let x = Interval {
            lower: None,
            upper: Some(b(20, false)),
        };
        assert_eq!(a.orders(x), Some(vec![Ordering::Greater]));
        assert!(a.intersection(x).unwrap().is_none());
        let y = Interval {
            lower: Some(b(20, true)),
            upper: Some(b(20, true)),
        };
        assert_eq!(a.orders(y), Some(vec![Ordering::Equal, Ordering::Greater]));
        assert_eq!(y.orders(a), Some(vec![Ordering::Less, Ordering::Equal]));
    }
}
