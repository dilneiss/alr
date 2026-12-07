//! C58: independent record retrieval and bounded coverage diagnostics.
//! This cannot certify that the caller supplied every relevant record.
//! Only the supplied, eligible inventory is considered; no serving authority.
use crate::research_conditions::{
    asserted_clause, evaluate_contrastive_conditions, ConditionState, PremiseContrast,
    ScopedConditionCase,
};
use crate::research_fact_alignment::Head;
use crate::research_premise_alignment::{
    evaluate_premise_alignment, views, PairExample, PairLabel, PremiseModel, PremiseOutcome,
};
use crate::semantic_compiler::SemanticCompilerModel;
use anyhow::{ensure, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

// Fixed research margins, specified independently of the evaluation labels.
const MATCH: f64 = 1.0;
const IRRELEVANT: f64 = -1.0;
const SEPARATION: f64 = 0.5;

pub struct RetrievalModel {
    head: Head,
}

impl RetrievalModel {
    pub fn learn(model: &SemanticCompilerModel, examples: &[PairExample]) -> Result<Self> {
        ensure!(
            (12..=4096).contains(&examples.len()),
            "invalid retrieval inventory"
        );
        let mut unique = BTreeSet::new();
        let mut x = Vec::new();
        let mut y = Vec::new();
        for e in examples {
            ensure!(
                e.proposition != e.opposite && asserted_clause(&e.evidence),
                "invalid retrieval example"
            );
            let pair = if e.proposition < e.opposite {
                (&e.proposition, &e.opposite)
            } else {
                (&e.opposite, &e.proposition)
            };
            ensure!(
                unique.insert((pair, &e.evidence)),
                "duplicate retrieval supervision"
            );
            x.push(views(model, &e.proposition, &e.opposite, &e.evidence)?.0);
            y.push(e.label != PairLabel::Unrelated);
        }
        Ok(Self {
            head: Head::fit(&x, &y)?,
        })
    }
    fn score(&self, model: &SemanticCompilerModel, c: &PremiseContrast, text: &str) -> Result<f64> {
        let score = self
            .head
            .score(&views(model, &c.proposition, &c.opposite, text)?.0);
        ensure!(score.is_finite(), "nonfinite retrieval score");
        Ok(score)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageState {
    Assigned,
    Unrelated,
    Nonasserted,
    Unresolved,
    Contradictory,
}

#[derive(Debug, Serialize)]
pub struct RecordCoverage {
    pub evidence_id: String,
    pub state: CoverageState,
    pub assigned_premise: Option<String>,
    pub lexical_premises: Vec<String>,
    pub retrieval_scores: BTreeMap<String, f64>,
    pub decisive_premises: Vec<String>,
    pub reason: &'static str,
}

fn retrieve(scores: &BTreeMap<String, f64>) -> Option<&str> {
    let mut ordered: Vec<_> = scores.iter().collect();
    ordered.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
    let (p, top) = ordered.first()?;
    let next = ordered.get(1).map_or(f64::NEG_INFINITY, |(_, v)| **v);
    (**top >= MATCH && **top - next >= SEPARATION).then_some(p.as_str())
}

fn classify(
    asserted: bool,
    lexical: &[String],
    decisive: &[String],
    scores: &BTreeMap<String, f64>,
    complete_scores: bool,
    conflict: bool,
) -> (CoverageState, Option<String>, &'static str) {
    use CoverageState::*;
    if conflict {
        return (Contradictory, None, "conflicting_record");
    }
    if !asserted {
        return (Nonasserted, None, "nonasserted_record");
    }
    if !complete_scores {
        return (Unresolved, None, "retrieval_unavailable");
    }
    // Lexical assignment is a separate anchor. An independent strong rival
    // match or multiple decisive votes makes the record unresolved.
    if lexical.len() > 1 || decisive.len() > 1 {
        return (Unresolved, None, "multiple_premise_votes");
    }
    let candidate = retrieve(scores);
    if let Some(p) = lexical.first() {
        if candidate.is_some_and(|q| q != p) || decisive != [p.clone()] {
            return (Unresolved, None, "lexical_retrieval_disagreement");
        }
        return (Assigned, Some(p.clone()), "lexical_anchor");
    }
    if let Some(p) = candidate {
        if decisive.len() == 1 && decisive[0] == p {
            return (Assigned, Some(p.into()), "retrieval_and_polarity_agree");
        }
        return (Unresolved, Some(p.into()), "retrieved_polarity_unresolved");
    }
    if decisive.is_empty() && !scores.is_empty() && scores.values().all(|x| *x <= IRRELEVANT) {
        return (Unrelated, None, "all_premises_rejected");
    }
    (Unresolved, None, "ambiguous_or_uncovered_record")
}

#[derive(Serialize)]
pub struct CoverageOutcome {
    pub premise: PremiseOutcome,
    pub records: Vec<RecordCoverage>,
    pub supplied_inventory_covered: bool,
    pub strict_choice: Option<String>,
    /// Experimental extension: retain C56 on incomplete coverage. This is
    /// not a guarantee of safety, because C56 itself has known wrong choices.
    pub fallback_choice: Option<String>,
}

pub fn evaluate_evidence_coverage(
    case: &ScopedConditionCase,
    contrasts: &[PremiseContrast],
    model: &SemanticCompilerModel,
    polarity: &PremiseModel,
    retrieval: &RetrievalModel,
) -> Result<CoverageOutcome> {
    let baseline = evaluate_contrastive_conditions(case, contrasts, None)?;
    let premise = evaluate_premise_alignment(case, contrasts, model, polarity)?;
    let eligible: BTreeSet<_> = premise.outcome.eligible_ids.iter().collect();
    let mut records = Vec::new();
    for r in &case.evidence {
        if !eligible.contains(&r.id) {
            continue;
        }
        let mut lexical = Vec::new();
        let mut decisive = Vec::new();
        let mut scores = BTreeMap::new();
        let mut conflict = false;
        let asserted = asserted_clause(&r.excerpt);
        for c in contrasts {
            let v = premise.votes[&c.proposition]
                .iter()
                .find(|v| v.evidence_id == r.id)
                .expect("validated record inventory");
            if matches!(v.lexical, ConditionState::True | ConditionState::False) {
                lexical.push(c.proposition.clone());
            }
            if matches!(v.state, ConditionState::True | ConditionState::False) {
                decisive.push(c.proposition.clone());
            }
            conflict |= v.state == ConditionState::Conflicting;
            if asserted {
                if let Ok(score) = retrieval.score(model, c, &r.excerpt) {
                    scores.insert(c.proposition.clone(), score);
                }
            }
        }
        lexical.sort();
        decisive.sort();
        let (state, assigned_premise, reason) = classify(
            asserted,
            &lexical,
            &decisive,
            &scores,
            scores.len() == contrasts.len(),
            conflict,
        );
        records.push(RecordCoverage {
            evidence_id: r.id.clone(),
            state,
            assigned_premise,
            lexical_premises: lexical,
            retrieval_scores: scores,
            decisive_premises: decisive,
            reason,
        });
    }
    records.sort_by(|a, b| a.evidence_id.cmp(&b.evidence_id));
    // Nonasserted observations cannot settle a condition; they are recorded
    // but do not certify external completeness. Conflicts in distinct records
    // are still vetoed by the C57 composition.
    let covered = records.iter().all(|r| {
        matches!(
            r.state,
            CoverageState::Assigned | CoverageState::Unrelated | CoverageState::Nonasserted
        )
    });
    let strict_choice = if covered {
        premise.guarded_choice.clone()
    } else {
        None
    };
    // Never replace an existing C56 route; this ablation asks whether extra
    // resolutions can be added only when the entire supplied set is covered.
    let fallback_choice = baseline.guarded_choice.or_else(|| strict_choice.clone());
    Ok(CoverageOutcome {
        premise,
        records,
        supplied_inventory_covered: covered,
        strict_choice,
        fallback_choice,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scores(a: f64, b: f64) -> BTreeMap<String, f64> {
        BTreeMap::from([("a".into(), a), ("b".into(), b)])
    }
    #[test]
    fn uncovered_relevant_record_cannot_disappear() {
        let (s, p, _) = classify(true, &[], &[], &scores(2., -2.), true, false);
        assert_eq!(s, CoverageState::Unresolved);
        assert_eq!(p.as_deref(), Some("a"));
        assert_eq!(
            classify(true, &[], &[], &scores(-0.9, -2.), true, false).0,
            CoverageState::Unresolved
        );
        assert_eq!(
            classify(true, &[], &[], &scores(-1., -2.), true, false).0,
            CoverageState::Unrelated
        );
    }
    #[test]
    fn ambiguous_assignment_and_failed_features_veto() {
        assert_eq!(
            classify(true, &[], &["a".into()], &scores(2., 1.8), true, false).0,
            CoverageState::Unresolved
        );
        assert_eq!(
            classify(
                true,
                &["a".into()],
                &["a".into()],
                &scores(0., 2.),
                true,
                false
            )
            .0,
            CoverageState::Unresolved
        );
        assert_eq!(
            classify(
                true,
                &["a".into()],
                &["a".into()],
                &scores(2., 0.),
                false,
                false
            )
            .0,
            CoverageState::Unresolved
        );
        assert_eq!(
            classify(true, &[], &[], &scores(-2., -2.), true, true).0,
            CoverageState::Contradictory
        );
        assert_eq!(
            classify(true, &[], &["a".into()], &scores(2., 0.), true, false).0,
            CoverageState::Assigned
        );
    }
}
