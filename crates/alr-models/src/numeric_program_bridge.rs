//! Research-only numeric hypotheses over the canonical Decisions inventory.
use super::*;
use crate::quantity::SymbolicOptionProof;
use crate::research_numeric_program::{
    execute_numeric, Instruction, NumericProgram, NumericRecord, NumericReplay, NumericResult,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompiledNumericQuestion {
    request: DecisionsRequest,
    question_id: String,
    sources: Vec<NumericSource>,
    alternatives: Vec<NumericAlternative>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NumericSource {
    evidence_id: String,
    sha256: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NumericAlternative {
    description_sha256: String,
    program: Vec<Instruction>,
}
#[derive(Debug, Serialize)]
pub struct NumericQuestionReplay {
    pub conditional: Vec<NumericReplay>,
    pub selected_option: Option<usize>,
    pub ordinal_score: Option<f64>,
    pub native_agreement: bool,
    pub semantic_verified: bool,
    pub action_authorized: bool,
}
pub fn replay_numeric_question(input: &CompiledNumericQuestion) -> Result<NumericQuestionReplay> {
    let req = &input.request;
    validate_decisions_request(req)?;
    anyhow::ensure!(
        req.reference_time.is_some()
            && req.state.is_none()
            && req.evidence.len() <= 16
            && req.evidence.iter().all(|r| r.supersedes.is_none()),
        "unsupported research request"
    );
    let q = req
        .questions
        .get(&input.question_id)
        .context("missing question")?;
    anyhow::ensure!(!inverse_option_intent(q, req), "inverse intent unsupported");
    let (descriptions, native_options, anchors) = match q.question_type {
        DecisionQuestionType::Noul => {
            let p = q.proposition.as_ref().context("missing proposition")?;
            (vec![p.clone()], event_noul_alternatives(p).to_vec(), vec![])
        }
        DecisionQuestionType::Choice => {
            let opts: Vec<_> =
                parse_choice_candidates(q.criteria.as_ref().context("missing criteria")?)?
                    .into_iter()
                    .map(|c| c.description)
                    .collect();
            (opts.clone(), opts, vec![])
        }
        DecisionQuestionType::Score => {
            let rubric = parse_rubric(q.criteria.as_ref().context("missing criteria")?)?;
            let anchors = (0..rubric.levels.len())
                .map(|i| rubric.level_scale_value(i))
                .collect();
            let opts: Vec<_> = rubric.levels.into_iter().map(|l| l.description).collect();
            (opts.clone(), opts, anchors)
        }
    };
    anyhow::ensure!(
        input.alternatives.len() == descriptions.len() && descriptions.len() <= 10,
        "incomplete alternative inventory"
    );
    let context = prepare_shared_context(
        req,
        DecisionExecutionProfile::Fast,
        &DecisionsEvalContext::default(),
    );
    let items: Vec<_> = context.active.iter().map(|r| &r.item).collect();
    anyhow::ensure!(
        !items.is_empty()
            && (items.len() == 1
                || strict_option_joint_scope(&items, req.reference_time.as_deref())),
        "invalid joint scope"
    );
    anyhow::ensure!(
        context.active.len() == input.sources.len()
            && context
                .active
                .iter()
                .all(|r| !r.injection_detected && r.clean_excerpt == r.item.excerpt.trim()),
        "incomplete or altered inventory"
    );
    let mut seen = BTreeSet::new();
    let mut records = Vec::new();
    for source in &input.sources {
        let r = context
            .active
            .iter()
            .find(|r| r.item.id == source.evidence_id)
            .context("excluded or missing evidence")?;
        anyhow::ensure!(
            seen.insert(source.evidence_id.clone())
                && sha256_hex(r.item.excerpt.as_bytes()) == source.sha256,
            "duplicate or changed source"
        );
        records.push(NumericRecord {
            id: r.item.id.clone(),
            text: r.item.excerpt.clone(),
            sha256: source.sha256.clone(),
        });
    }
    let n = records.len();
    let mut conditional = Vec::new();
    for (text, alt) in descriptions.iter().zip(&input.alternatives) {
        anyhow::ensure!(
            sha256_hex(text.as_bytes()) == alt.description_sha256,
            "changed alternative"
        );
        let mut inventory = records.clone();
        let mut id = "compiled_constraint".to_owned();
        while seen.contains(&id) {
            id.push('_');
        }
        inventory.push(NumericRecord {
            id,
            text: text.clone(),
            sha256: alt.description_sha256.clone(),
        });
        let result = execute_numeric(&NumericProgram {
            records: inventory,
            program: alt.program.clone(),
        })?;
        anyhow::ensure!(
            matches!(result.result, NumericResult::Boolean { .. })
                && result.final_source_spans.iter().any(|s| s.record < n),
            "comparison lacks a source dependency"
        );
        conditional.push(result);
    }
    let winners: Vec<_> = conditional
        .iter()
        .enumerate()
        .filter_map(|(i, r)| {
            matches!(r.result, NumericResult::Boolean { value: true }).then_some(i)
        })
        .collect();
    let selected_option = if q.question_type == DecisionQuestionType::Noul {
        Some(if winners.is_empty() { 1 } else { 0 })
    } else if winners.len() == 1 {
        Some(winners[0])
    } else {
        None
    };
    let excerpts: Vec<_> = context
        .active
        .iter()
        .map(|r| r.clean_excerpt.as_str())
        .collect();
    let native: Vec<_> = native_options.iter().map(String::as_str).collect();
    let native_agreement = if explicit_option_conflict_indices(&native, &context, req, q).is_none()
    {
        matches!(exact_option_proof(&excerpts,&native,&context,req,q),Some((SymbolicOptionProof::Unique(i),_)) if selected_option==Some(i))
    } else {
        false
    };
    Ok(NumericQuestionReplay {
        conditional,
        selected_option,
        ordinal_score: if q.question_type == DecisionQuestionType::Score {
            selected_option.map(|i| anchors[i])
        } else {
            None
        },
        native_agreement,
        semantic_verified: false,
        action_authorized: false,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_comparison_requires_actual_source_and_complete_inventory() {
        let source = "Inventory is 20 units.";
        let claim = "Inventory exceeds 15 units.";
        let mut p:CompiledNumericQuestion=serde_json::from_value(json!({
            "request":{"reference_time":"2026-01-01T00:00:00Z","subject":{"id":"inventory"},"evidence":[{"id":"e","excerpt":source,"subject_id":"inventory"}],"questions":{"q":{"type":"noul","proposition":claim}}},
            "question_id":"q","sources":[{"evidence_id":"e","sha256":sha256_hex(source.as_bytes())}],
            "alternatives":[{"description_sha256":sha256_hex(claim.as_bytes()),"program":[{"op":"greater","args":[{"kind":"source","record":0,"start":13,"end":15},{"kind":"source","record":1,"start":18,"end":20}]}]}]
        })).unwrap();
        let r = replay_numeric_question(&p).unwrap();
        assert_eq!(r.selected_option, Some(0));
        assert!(!r.semantic_verified && !r.action_authorized);
        p.sources.clear();
        assert!(replay_numeric_question(&p).is_err());
    }

    #[test]
    fn ordinal_comparison_requires_unique_true_level_and_live_dependency() {
        let source = "Inventory is 20 units.";
        let low = "Inventory is at most 15 units.";
        let high = "Inventory exceeds 15 units.";
        let number = |text: &str| {
            let start = text.find("15").unwrap();
            json!({"kind":"source","record":1,"start":start,"end":start+2})
        };
        let operand = json!({"kind":"source","record":0,"start":13,"end":15});
        let mut p:CompiledNumericQuestion=serde_json::from_value(json!({
            "request":{"reference_time":"2026-01-01T00:00:00Z","subject":{"id":"inventory"},"evidence":[{"id":"e","excerpt":source,"subject_id":"inventory"}],"questions":{"q":{"type":"score","criteria":{"min":0,"max":10,"levels":[{"description":low,"value":0},{"description":high,"value":10}]}}}},
            "question_id":"q","sources":[{"evidence_id":"e","sha256":sha256_hex(source.as_bytes())}],
            "alternatives":[{"description_sha256":sha256_hex(low.as_bytes()),"program":[{"op":"at_most","args":[operand,number(low)]}]},{"description_sha256":sha256_hex(high.as_bytes()),"program":[{"op":"greater","args":[operand,number(high)]}]}]
        })).unwrap();
        let r = replay_numeric_question(&p).unwrap();
        assert_eq!(r.selected_option, Some(1));
        assert_eq!(r.ordinal_score, Some(10.0));
        p.alternatives[0].program =
            serde_json::from_value(json!([{"op":"greater","args":[operand,number(low)]}])).unwrap();
        assert_eq!(replay_numeric_question(&p).unwrap().selected_option, None);
        p.alternatives[0].program = serde_json::from_value(json!([
            {"op":"add","args":[operand,{"kind":"constant","value":1}]},
            {"op":"greater","args":[{"kind":"constant","value":2},{"kind":"constant","value":1}]}
        ]))
        .unwrap();
        assert!(replay_numeric_question(&p).is_err());
    }
}
