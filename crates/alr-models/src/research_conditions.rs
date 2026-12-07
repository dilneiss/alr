//! Research-only four-valued composition of explicitly structured conditions.
//! Natural-language policy compilation, authentication and serving are out of
//! scope. An atom's lexical assessment is not a calibrated factual proof.

use crate::decisions::{sanitize_evidence_excerpt, DecisionEvidenceItem};
use crate::jev_playground::NoulDecisionState;
use crate::noul_v93::{
    evaluate_noul_v93, extract_pair_structural_features, split_clauses, NoulCalibrationProfile,
};
use crate::semantic_compiler::SemanticCompilerModel;
use anyhow::{ensure, Result};
use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConditionState {
    True,
    False,
    Unknown,
    Conflicting,
}

impl ConditionState {
    fn bits(self) -> (bool, bool) {
        match self {
            Self::True => (true, false),
            Self::False => (false, true),
            Self::Unknown => (false, false),
            Self::Conflicting => (true, true),
        }
    }

    pub(crate) fn from_bits(support: bool, refute: bool) -> Self {
        match (support, refute) {
            (true, false) => Self::True,
            (false, true) => Self::False,
            (false, false) => Self::Unknown,
            (true, true) => Self::Conflicting,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    Atom { proposition: String },
    All { terms: Vec<Condition> },
    Any { terms: Vec<Condition> },
    Not { term: Box<Condition> },
}

impl Condition {
    fn validate(&self, depth: usize, nodes: &mut usize) -> Result<()> {
        *nodes += 1;
        ensure!(depth <= 8 && *nodes <= 64, "condition complexity exceeded");
        match self {
            Self::Atom { proposition } => {
                ensure!(
                    !proposition.trim().is_empty() && proposition.len() <= 512,
                    "invalid proposition"
                );
                ensure!(
                    !crate::noul_evidence::has_normative_condition(proposition),
                    "normative atom is not a factual proposition"
                );
            }
            Self::All { terms } | Self::Any { terms } => {
                ensure!((2..=8).contains(&terms.len()), "invalid condition arity");
                for term in terms {
                    term.validate(depth + 1, nodes)?;
                }
            }
            Self::Not { term } => term.validate(depth + 1, nodes)?,
        }
        Ok(())
    }

    fn evaluate(
        &self,
        evidence: &[&DecisionEvidenceItem],
        atoms: &mut BTreeMap<String, AtomTrace>,
        resolver: &impl Fn(&str, &[&DecisionEvidenceItem]) -> AtomTrace,
    ) -> ConditionState {
        match self {
            Self::Atom { proposition } => {
                atoms
                    .entry(proposition.clone())
                    .or_insert_with(|| resolver(proposition, evidence))
                    .state
            }
            Self::Not { term } => {
                let (s, r) = term.evaluate(evidence, atoms, resolver).bits();
                ConditionState::from_bits(r, s)
            }
            Self::All { terms } => {
                let mut support = true;
                let mut refute = false;
                for term in terms {
                    let (s, r) = term.evaluate(evidence, atoms, resolver).bits();
                    support &= s;
                    refute |= r;
                }
                ConditionState::from_bits(support, refute)
            }
            Self::Any { terms } => {
                let mut support = false;
                let mut refute = true;
                for term in terms {
                    let (s, r) = term.evaluate(evidence, atoms, resolver).bits();
                    support |= s;
                    refute &= r;
                }
                ConditionState::from_bits(support, refute)
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopedConditionCase {
    pub subject_id: String,
    pub reference_time: String,
    pub evidence: Vec<DecisionEvidenceItem>,
    pub alternatives: BTreeMap<String, Condition>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AtomTrace {
    pub state: ConditionState,
    pub support_ids: Vec<String>,
    pub contradiction_ids: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub semantic_fallback_ids: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ScopedConditionOutcome {
    pub research_only: bool,
    pub formal_qualification: bool,
    pub action_authorized: bool,
    pub diagnostic_choice: Option<String>,
    pub states: BTreeMap<String, ConditionState>,
    pub atoms: BTreeMap<String, AtomTrace>,
    pub excluded: BTreeMap<String, &'static str>,
    pub eligible_ids: Vec<String>,
}

fn atom(proposition: &str, evidence: &[&DecisionEvidenceItem]) -> AtomTrace {
    atom_with_model(proposition, evidence, None)
}

/// The model may resolve an insufficient record, but it never overrides
/// explicit structural support, refutation, or conflict. Scope is enforced
/// before this function, and the fallback is restricted to single factual
/// nonhistorical clauses without known entity or role mismatch.
fn atom_with_model(
    proposition: &str,
    evidence: &[&DecisionEvidenceItem],
    model: Option<&SemanticCompilerModel>,
) -> AtomTrace {
    let mut support_ids = Vec::new();
    let mut contradiction_ids = Vec::new();
    let mut semantic_fallback_ids = Vec::new();
    for item in evidence {
        let relation = crate::noul_evidence::analyze(&item.excerpt, proposition);
        match relation.outcome().0 {
            "affirmative" => support_ids.push(item.id.clone()),
            "negative" => contradiction_ids.push(item.id.clone()),
            "conflicting" => {
                support_ids.push(item.id.clone());
                contradiction_ids.push(item.id.clone());
            }
            _ => {
                if let Some(model) = model {
                    let state = guarded_semantic_relation(&item.excerpt, proposition, model);
                    match state {
                        ConditionState::True => support_ids.push(item.id.clone()),
                        ConditionState::False => contradiction_ids.push(item.id.clone()),
                        ConditionState::Conflicting => {
                            support_ids.push(item.id.clone());
                            contradiction_ids.push(item.id.clone());
                        }
                        ConditionState::Unknown => continue,
                    }
                    semantic_fallback_ids.push(item.id.clone());
                }
            }
        }
    }
    support_ids.sort();
    contradiction_ids.sort();
    semantic_fallback_ids.sort();
    AtomTrace {
        state: ConditionState::from_bits(!support_ids.is_empty(), !contradiction_ids.is_empty()),
        support_ids,
        contradiction_ids,
        semantic_fallback_ids,
    }
}

fn guarded_semantic_relation(
    text: &str,
    proposition: &str,
    model: &SemanticCompilerModel,
) -> ConditionState {
    let Some(spec) = &model.spec.v95 else {
        return ConditionState::Unknown;
    };
    let budget = spec.max_seq_len.saturating_sub(2);
    if spec.tokenize_raw_pieces(text).len() > budget
        || spec.tokenize_raw_pieces(proposition).len() > budget
        || text.contains(['"', '\u{201c}', '\u{201d}', '\u{00ab}', '\u{00bb}'])
    {
        return ConditionState::Unknown;
    }
    let clauses = split_clauses(text);
    if clauses.len() != 1
        || !clauses[0].is_factual
        || clauses[0].superseded
        || clauses[0].temporal_tag == "past"
    {
        return ConditionState::Unknown;
    }
    let features = extract_pair_structural_features(text, proposition);
    if features[0] > 0.0 || features[5] > 0.0 || features[6] > 0.0 {
        return ConditionState::Unknown;
    }
    let out = evaluate_noul_v93(
        text,
        proposition,
        Some(model),
        Some(&NoulCalibrationProfile::conservative()),
    );
    if !out.used_neural_encoder || out.action_authorized {
        return ConditionState::Unknown;
    }
    match out.state {
        NoulDecisionState::True if out.decided => ConditionState::True,
        NoulDecisionState::False if out.decided => ConditionState::False,
        NoulDecisionState::ConflictingEvidence => ConditionState::Conflicting,
        _ => ConditionState::Unknown,
    }
}

pub(crate) fn exclude(
    item: &DecisionEvidenceItem,
    subject: &str,
    reference: DateTime<FixedOffset>,
) -> Option<&'static str> {
    if item.subject_id.as_deref() != Some(subject) {
        return Some("subject_not_explicitly_matched");
    }
    if item.trust_tier.is_untrusted() {
        return Some("untrusted");
    }
    if !matches!(
        item.source_type.as_str(),
        "inspection_record" | "observation" | "measurement" | "audit_report" | "api" | "database"
    ) || crate::noul_evidence::has_normative_condition(&item.excerpt)
    {
        return Some("not_factual_source");
    }
    let (clean, injected) = sanitize_evidence_excerpt(&item.excerpt);
    if injected || clean.is_empty() {
        return Some("unsafe_or_empty_excerpt");
    }
    // Require explicit, bounded validity rather than assuming a retrieved or
    // published record describes the present. Publication is not validity.
    let parse = |s: Option<&str>| s.and_then(|v| DateTime::parse_from_rfc3339(v).ok());
    let (Some(start), Some(end)) = (
        parse(item.valid_from.as_deref()),
        parse(item.valid_until.as_deref()),
    ) else {
        return Some("missing_or_invalid_validity");
    };
    if start > end || reference < start || reference > end {
        return Some("outside_validity");
    }
    for timestamp in [&item.published_at, &item.retrieved_at]
        .into_iter()
        .flatten()
    {
        if !DateTime::parse_from_rfc3339(timestamp).is_ok_and(|ts| ts <= reference) {
            return Some("future_or_invalid_timestamp");
        }
    }
    None
}

pub fn evaluate_scoped_conditions(case: &ScopedConditionCase) -> Result<ScopedConditionOutcome> {
    evaluate_with_resolver(case, &atom)
}

pub fn evaluate_scoped_conditions_with_model(
    case: &ScopedConditionCase,
    model: &SemanticCompilerModel,
) -> Result<ScopedConditionOutcome> {
    ensure!(model.spec.v95.is_some(), "semantic representation required");
    evaluate_with_resolver(case, &|prop, evidence| {
        atom_with_model(prop, evidence, Some(model))
    })
}

/// Caller-supplied explicit counterpropositions. They are policy annotations,
/// not independently proven logical complements.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PremiseContrast {
    pub proposition: String,
    pub opposite: String,
}

#[derive(Debug, Serialize)]
pub struct ContrastVote {
    pub evidence_id: String,
    pub positive: ConditionState,
    pub negative: ConditionState,
    pub state: ConditionState,
    pub used_neural_fallback: bool,
    pub reason: &'static str,
}

#[derive(Debug, Serialize)]
pub struct ContrastiveConditionOutcome {
    pub outcome: ScopedConditionOutcome,
    pub votes: BTreeMap<String, Vec<ContrastVote>>,
    pub guarded_choice: Option<String>,
}

fn dual_vote(positive: ConditionState, negative: ConditionState) -> ConditionState {
    use ConditionState::*;
    match (positive, negative) {
        (True, False) => True,
        (False, True) => False,
        (Conflicting, _) | (_, Conflicting) => Conflicting,
        _ => Unknown,
    }
}

/// More restrictive than legacy lexical resolution: only an isolated,
/// asserted, nonhistorical clause may vote. This guard is heuristic, not an
/// authentication or observation-verification mechanism.
pub(crate) fn asserted_clause(text: &str) -> bool {
    use crate::noul_v93::EvidenceSourceTag;
    if text.contains(['"', '\u{201c}', '\u{201d}', '\u{00ab}', '\u{00bb}']) {
        return false;
    }
    let clauses = split_clauses(text);
    clauses.len() == 1
        && clauses[0].is_factual
        && !clauses[0].superseded
        && clauses[0].temporal_tag != "past"
        && matches!(
            clauses[0].source,
            EvidenceSourceTag::Authoritative | EvidenceSourceTag::Correction
        )
}

fn contrast_atom(
    proposition: &str,
    opposite: &str,
    evidence: &[&DecisionEvidenceItem],
    model: Option<&SemanticCompilerModel>,
) -> (AtomTrace, Vec<ContrastVote>) {
    let mut support_ids = Vec::new();
    let mut contradiction_ids = Vec::new();
    let mut semantic_fallback_ids = Vec::new();
    let mut votes = Vec::with_capacity(evidence.len());
    for item in evidence {
        if !asserted_clause(&item.excerpt) {
            votes.push(ContrastVote {
                evidence_id: item.id.clone(),
                positive: ConditionState::Unknown,
                negative: ConditionState::Unknown,
                state: ConditionState::Unknown,
                used_neural_fallback: false,
                reason: "not_single_asserted_clause",
            });
            continue;
        }
        let p = atom_with_model(proposition, &[*item], model);
        let n = atom_with_model(opposite, &[*item], model);
        let state = dual_vote(p.state, n.state);
        let neural = !p.semantic_fallback_ids.is_empty() || !n.semantic_fallback_ids.is_empty();
        let (support, refute) = state.bits();
        if support {
            support_ids.push(item.id.clone());
        }
        if refute {
            contradiction_ids.push(item.id.clone());
        }
        if neural && (support || refute) {
            semantic_fallback_ids.push(item.id.clone());
        }
        votes.push(ContrastVote {
            evidence_id: item.id.clone(),
            positive: p.state,
            negative: n.state,
            state,
            used_neural_fallback: neural,
            reason: if state == ConditionState::Unknown {
                "unconfirmed_contrast"
            } else {
                "dual_relation"
            },
        });
    }
    support_ids.sort();
    contradiction_ids.sort();
    semantic_fallback_ids.sort();
    votes.sort_by(|a, b| a.evidence_id.cmp(&b.evidence_id));
    (
        AtomTrace {
            state: ConditionState::from_bits(
                !support_ids.is_empty(),
                !contradiction_ids.is_empty(),
            ),
            support_ids,
            contradiction_ids,
            semantic_fallback_ids,
        },
        votes,
    )
}

/// Research-only text shadow. No change to legacy Choice, NOUL, or Score.
/// Opposites must be supplied for exactly the atoms in the condition tree.
pub fn evaluate_contrastive_conditions(
    case: &ScopedConditionCase,
    contrasts: &[PremiseContrast],
    model: Option<&SemanticCompilerModel>,
) -> Result<ContrastiveConditionOutcome> {
    ensure!(
        (1..=64).contains(&contrasts.len()),
        "invalid contrast count"
    );
    let mut bindings = BTreeMap::new();
    let mut opposites = BTreeSet::new();
    for c in contrasts {
        ensure!(
            c.proposition != c.opposite
                && opposites.insert(c.opposite.as_str())
                && bindings
                    .insert(c.proposition.as_str(), c.opposite.as_str())
                    .is_none(),
            "duplicate or identical contrast binding"
        );
        Condition::Atom {
            proposition: c.opposite.clone(),
        }
        .validate(1, &mut 0)?;
    }
    let mut pending: Vec<_> = case.alternatives.values().collect();
    let mut used = BTreeSet::new();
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
        used == bindings.keys().copied().collect(),
        "contrast inventory mismatch"
    );
    let votes = RefCell::new(BTreeMap::new());
    let outcome = evaluate_with_resolver(case, &|p, evidence| {
        let (trace, rows) = contrast_atom(p, bindings[p], evidence, model);
        votes.borrow_mut().insert(p.to_string(), rows);
        trace
    })?;
    // Do not let a logically masked contradictory premise license a route.
    let guarded_choice = if outcome
        .atoms
        .values()
        .any(|a| a.state == ConditionState::Conflicting)
    {
        None
    } else {
        outcome.diagnostic_choice.clone()
    };
    Ok(ContrastiveConditionOutcome {
        outcome,
        votes: votes.into_inner(),
        guarded_choice,
    })
}

pub(crate) fn evaluate_with_resolver(
    case: &ScopedConditionCase,
    resolver: &impl Fn(&str, &[&DecisionEvidenceItem]) -> AtomTrace,
) -> Result<ScopedConditionOutcome> {
    ensure!(
        !case.subject_id.trim().is_empty() && case.subject_id.len() <= 256,
        "explicit subject required"
    );
    ensure!(
        (2..=14).contains(&case.alternatives.len()) && case.evidence.len() <= 64,
        "invalid research inventory size"
    );
    let reference = DateTime::parse_from_rfc3339(&case.reference_time)?;
    let mut nodes = 0;
    for (label, condition) in &case.alternatives {
        ensure!(
            !label.trim().is_empty() && label.len() <= 128,
            "invalid alternative label"
        );
        condition.validate(1, &mut nodes)?;
    }
    let mut ids = BTreeSet::new();
    let mut eligible = Vec::new();
    let mut excluded = BTreeMap::new();
    for item in &case.evidence {
        ensure!(
            !item.id.trim().is_empty() && item.id.len() <= 128 && ids.insert(&item.id),
            "duplicate or invalid evidence ID"
        );
        ensure!(item.excerpt.len() <= 4096, "research evidence too large");
        if let Some(reason) = exclude(item, &case.subject_id, reference) {
            excluded.insert(item.id.clone(), reason);
        } else {
            eligible.push(item);
        }
    }
    let mut atoms = BTreeMap::new();
    let states: BTreeMap<_, _> = case
        .alternatives
        .iter()
        .map(|(label, condition)| {
            (
                label.clone(),
                condition.evaluate(&eligible, &mut atoms, resolver),
            )
        })
        .collect();
    // Require a single satisfied alternative AND explicit refutation of all
    // rivals. Never treat unknown or conflicting rivals as false by default.
    let diagnostic_choice = states
        .iter()
        .find(|(label, state)| {
            **state == ConditionState::True
                && states
                    .iter()
                    .all(|(other, s)| other == *label || *s == ConditionState::False)
        })
        .map(|(label, _)| label.clone());
    let mut eligible_ids: Vec<_> = eligible.iter().map(|x| x.id.clone()).collect();
    eligible_ids.sort();
    Ok(ScopedConditionOutcome {
        research_only: true,
        formal_qualification: false,
        action_authorized: false,
        diagnostic_choice,
        states,
        atoms,
        excluded,
        eligible_ids,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn dual_relation_requires_both_polarities() {
        use ConditionState::*;
        assert_eq!(dual_vote(True, False), True);
        assert_eq!(dual_vote(False, True), False);
        for pair in [
            (True, True),
            (False, False),
            (True, Unknown),
            (Unknown, False),
        ] {
            assert_eq!(dual_vote(pair.0, pair.1), Unknown);
        }
        assert_eq!(dual_vote(True, Conflicting), Conflicting);
    }

    #[test]
    fn asserted_guard_excludes_quoted_and_hedged_text() {
        assert!(asserted_clause("The door is closed."));
        assert!(!asserted_clause("The door might be closed."));
        assert!(!asserted_clause("\"The door is closed.\""));
    }

    fn state(s: ConditionState, r: ConditionState, op: &str) -> ConditionState {
        let a = Condition::Atom {
            proposition: "a".into(),
        };
        let b = Condition::Atom {
            proposition: "b".into(),
        };
        let expr = if op == "all" {
            Condition::All { terms: vec![a, b] }
        } else {
            Condition::Any { terms: vec![a, b] }
        };
        let mut atoms = BTreeMap::from([
            (
                "a".into(),
                AtomTrace {
                    state: s,
                    support_ids: vec![],
                    contradiction_ids: vec![],
                    semantic_fallback_ids: vec![],
                },
            ),
            (
                "b".into(),
                AtomTrace {
                    state: r,
                    support_ids: vec![],
                    contradiction_ids: vec![],
                    semantic_fallback_ids: vec![],
                },
            ),
        ]);
        expr.evaluate(&[], &mut atoms, &atom)
    }

    #[test]
    fn four_valued_logic_preserves_unknown_and_conflict() {
        use ConditionState::*;
        assert_eq!(state(True, Unknown, "all"), Unknown);
        assert_eq!(state(True, Conflicting, "all"), Conflicting);
        assert_eq!(state(False, Unknown, "all"), False);
        assert_eq!(state(False, Unknown, "any"), Unknown);
        assert_eq!(state(False, Conflicting, "any"), Conflicting);
        assert_eq!(state(True, Unknown, "any"), True);
        // A decisive conjunct/disjunct may settle the expression; atom traces
        // still retain conflicts in the other branch.
        assert_eq!(state(False, Conflicting, "all"), False);
        assert_eq!(state(True, Conflicting, "any"), True);
    }

    #[test]
    fn rejects_empty_and_excessively_deep_expressions() {
        assert!(Condition::All { terms: vec![] }
            .validate(1, &mut 0)
            .is_err());
        let mut c = Condition::Atom {
            proposition: "a".into(),
        };
        for _ in 0..8 {
            c = Condition::Not { term: Box::new(c) };
        }
        assert!(c.validate(1, &mut 0).is_err());
        assert!(serde_json::from_value::<Condition>(
            json!({"op":"atom","proposition":"a","unexpected":true})
        )
        .is_err());
    }
}
