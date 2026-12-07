//! C57: separate premise matching from polarity. Research-only supervised
//! residual over the frozen representation and conservative C56 lexical vote.
//! Scores are logits, not proof or calibrated probabilities.
use crate::decisions::DecisionEvidenceItem;
use crate::research_conditions::{
    asserted_clause, evaluate_contrastive_conditions, evaluate_with_resolver, AtomTrace,
    ConditionState, PremiseContrast, ScopedConditionCase, ScopedConditionOutcome,
};
use crate::research_fact_alignment::{features, Head};
use crate::semantic_compiler::SemanticCompilerModel;
use anyhow::{ensure, Result};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};

// Fixed exploratory margins, specified before evaluation. Do not tune on
// C55/C56 controls or the C57 fresh family report.
const MATCH_MARGIN: f64 = 1.0;
const POLARITY_MARGIN: f64 = 1.0;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PairLabel {
    Support,
    Refute,
    Unrelated,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairExample {
    pub proposition: String,
    pub opposite: String,
    pub evidence: String,
    pub label: PairLabel,
}

pub struct PremiseModel {
    matching: Head,
    polarity: Head,
}

pub(crate) fn views(
    model: &SemanticCompilerModel,
    proposition: &str,
    opposite: &str,
    evidence: &str,
) -> Result<(Vec<f64>, Vec<f64>)> {
    let p = features(model, proposition, evidence)?;
    let n = features(model, opposite, evidence)?;
    // Matching is invariant to exchanging the two hypotheses. Polarity is
    // antisymmetric by construction (score(x)-score(-x))/2.
    let mut matching = Vec::with_capacity(p.len() * 3);
    let mut polarity = Vec::with_capacity(p.len());
    for (a, b) in p.into_iter().zip(n) {
        matching.extend([a.max(b), a.min(b), (a - b).abs()]);
        polarity.push(a - b);
    }
    Ok((matching, polarity))
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct PremiseScores {
    pub match_logit: f64,
    pub polarity_logit: f64,
}

impl PremiseScores {
    fn state(self) -> ConditionState {
        if !self.match_logit.is_finite()
            || !self.polarity_logit.is_finite()
            || self.match_logit < MATCH_MARGIN
        {
            return ConditionState::Unknown;
        }
        if self.polarity_logit >= POLARITY_MARGIN {
            ConditionState::True
        } else if self.polarity_logit <= -POLARITY_MARGIN {
            ConditionState::False
        } else {
            ConditionState::Unknown
        }
    }
}

impl PremiseModel {
    pub fn learn(model: &SemanticCompilerModel, examples: &[PairExample]) -> Result<Self> {
        ensure!(
            (12..=4096).contains(&examples.len()),
            "invalid premise supervision size"
        );
        let mut unique = BTreeSet::new();
        let mut mx = Vec::new();
        let mut my = Vec::new();
        let mut px = Vec::new();
        let mut py = Vec::new();
        let mut support = 0;
        let mut refute = 0;
        for e in examples {
            ensure!(
                e.proposition != e.opposite && asserted_clause(&e.evidence),
                "nonasserted or identical supervision"
            );
            let (a, b) = if e.proposition < e.opposite {
                (&e.proposition, &e.opposite)
            } else {
                (&e.opposite, &e.proposition)
            };
            ensure!(
                unique.insert((a, b, &e.evidence)),
                "duplicate contrast supervision"
            );
            let (m, p) = views(model, &e.proposition, &e.opposite, &e.evidence)?;
            mx.push(m);
            my.push(e.label != PairLabel::Unrelated);
            if e.label != PairLabel::Unrelated {
                let positive = e.label == PairLabel::Support;
                support += usize::from(positive);
                refute += usize::from(!positive);
                px.push(p.iter().map(|v| -v).collect());
                py.push(!positive);
                px.push(p);
                py.push(positive);
            }
        }
        ensure!(
            support >= 2 && refute >= 2,
            "both polarity classes required"
        );
        Ok(Self {
            matching: Head::fit(&mx, &my)?,
            polarity: Head::fit(&px, &py)?,
        })
    }
    pub fn score(
        &self,
        model: &SemanticCompilerModel,
        proposition: &str,
        opposite: &str,
        evidence: &str,
    ) -> Result<PremiseScores> {
        let (m, p) = views(model, proposition, opposite, evidence)?;
        let reversed: Vec<_> = p.iter().map(|v| -v).collect();
        Ok(PremiseScores {
            match_logit: self.matching.score(&m),
            polarity_logit: (self.polarity.score(&p) - self.polarity.score(&reversed)) / 2.0,
        })
    }
}

#[derive(Debug, Serialize)]
pub struct PremiseVote {
    pub evidence_id: String,
    pub lexical: ConditionState,
    pub state: ConditionState,
    pub scores: Option<PremiseScores>,
    pub unresolved_match: bool,
    pub reason: &'static str,
}

#[derive(Serialize)]
pub struct PremiseOutcome {
    pub outcome: ScopedConditionOutcome,
    pub votes: BTreeMap<String, Vec<PremiseVote>>,
    pub guarded_choice: Option<String>,
    pub unresolved_match_veto: bool,
}

pub fn evaluate_premise_alignment(
    case: &ScopedConditionCase,
    contrasts: &[PremiseContrast],
    model: &SemanticCompilerModel,
    head: &PremiseModel,
) -> Result<PremiseOutcome> {
    // The C56 evaluator validates the full binding/condition inventory first.
    let baseline = evaluate_contrastive_conditions(case, contrasts, None)?;
    let opposites: BTreeMap<_, _> = contrasts
        .iter()
        .map(|c| (c.proposition.as_str(), c.opposite.as_str()))
        .collect();
    let votes = RefCell::new(BTreeMap::new());
    let outcome = evaluate_with_resolver(case, &|p, evidence: &[&DecisionEvidenceItem]| {
        let mut rows = Vec::new();
        let mut support = Vec::new();
        let mut refute = Vec::new();
        let mut learned = Vec::new();
        for item in evidence {
            let prior = baseline.votes[p]
                .iter()
                .find(|v| v.evidence_id == item.id)
                .expect("validated evidence inventory")
                .state;
            // Never override a decisive lexical vote. In particular, preserve
            // both sides of existing conflicts, rather than selecting a winner.
            let mut state = prior;
            let mut scores = None;
            let mut unresolved = false;
            let mut reason = "lexical";
            if prior == ConditionState::Unknown && asserted_clause(&item.excerpt) {
                if let Ok(s) = head.score(model, p, opposites[p], &item.excerpt) {
                    state = s.state();
                    unresolved = s.match_logit >= MATCH_MARGIN && state == ConditionState::Unknown;
                    scores = Some(s);
                    reason = if unresolved {
                        "matched_polarity_unresolved"
                    } else if state != ConditionState::Unknown {
                        "learned_residual"
                    } else {
                        "insufficient_match"
                    };
                    if state != ConditionState::Unknown {
                        learned.push(item.id.clone());
                    }
                } else {
                    reason = "feature_unavailable";
                }
            } else if prior == ConditionState::Unknown {
                reason = "nonasserted";
            }
            if matches!(state, ConditionState::True | ConditionState::Conflicting) {
                support.push(item.id.clone());
            }
            if matches!(state, ConditionState::False | ConditionState::Conflicting) {
                refute.push(item.id.clone());
            }
            rows.push(PremiseVote {
                evidence_id: item.id.clone(),
                lexical: prior,
                state,
                scores,
                unresolved_match: unresolved,
                reason,
            });
        }
        support.sort();
        refute.sort();
        learned.sort();
        rows.sort_by(|a, b| a.evidence_id.cmp(&b.evidence_id));
        votes.borrow_mut().insert(p.to_string(), rows);
        AtomTrace {
            state: ConditionState::from_bits(!support.is_empty(), !refute.is_empty()),
            support_ids: support,
            contradiction_ids: refute,
            semantic_fallback_ids: learned,
        }
    })?;
    let votes: BTreeMap<String, Vec<PremiseVote>> = votes.into_inner();
    let unresolved_match_veto = votes.values().flatten().any(|v| v.unresolved_match);
    let guarded_choice = if unresolved_match_veto
        || outcome
            .atoms
            .values()
            .any(|a| a.state == ConditionState::Conflicting)
    {
        None
    } else {
        outcome.diagnostic_choice.clone()
    };
    Ok(PremiseOutcome {
        outcome,
        votes,
        guarded_choice,
        unresolved_match_veto,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alignment_and_polarity_are_independent_gates() {
        assert_eq!(
            PremiseScores {
                match_logit: 0.9,
                polarity_logit: 100.
            }
            .state(),
            ConditionState::Unknown
        );
        assert_eq!(
            PremiseScores {
                match_logit: 2.,
                polarity_logit: 0.9
            }
            .state(),
            ConditionState::Unknown
        );
        assert_eq!(
            PremiseScores {
                match_logit: 2.,
                polarity_logit: -1.
            }
            .state(),
            ConditionState::False
        );
        assert_eq!(
            PremiseScores {
                match_logit: 2.,
                polarity_logit: 1.
            }
            .state(),
            ConditionState::True
        );
        assert_eq!(
            PremiseScores {
                match_logit: f64::NAN,
                polarity_logit: 2.
            }
            .state(),
            ConditionState::Unknown
        );
    }
}
