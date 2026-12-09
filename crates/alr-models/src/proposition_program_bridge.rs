//! Connect the research compiler to the canonical Decisions request and
//! provenance contract without introducing a new serving authority.
use super::*;
use crate::quantity::SymbolicOptionProof;
use crate::research_proposition_program::{
    execute, source_token_ranges, LogicalState, ProgramCase, ProgramOutcome, SourceProgram,
};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompiledQuestion {
    request: DecisionsRequest,
    question_id: String,
    mode: String,
    sources: Vec<CompiledSource>,
    alternatives: Vec<CompiledAlternative>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompiledSource {
    evidence_id: String,
    sha256: String,
    token_ranges: Vec<[usize; 2]>,
    program: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompiledAlternative {
    description_sha256: String,
    token_ranges: Vec<[usize; 2]>,
    program: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct CompiledQuestionReplay {
    pub conditional: ProgramOutcome,
    pub native_option: Option<usize>,
    pub native_strategy: Option<&'static str>,
    pub native_agreement: bool,
    pub semantic_verified: bool,
    pub action_authorized: bool,
}

pub fn replay_compiled_question(input: &CompiledQuestion) -> Result<CompiledQuestionReplay> {
    let req = &input.request;
    validate_decisions_request(req)?;
    anyhow::ensure!(
        matches!(input.mode.as_str(), "source" | "linked_source")
            && req.reference_time.is_some()
            && req.state.is_none()
            && req.evidence.len() <= 16
            && req.evidence.iter().all(|r| r.supersedes.is_none()),
        "invalid or unsupported research request"
    );
    let q = req
        .questions
        .get(&input.question_id)
        .context("missing question")?;
    anyhow::ensure!(
        !inverse_option_intent(q, req),
        "inverse option intent is unsupported"
    );
    let (descriptions, native_options, anchors) = match q.question_type {
        DecisionQuestionType::Noul => {
            let prop = q.proposition.as_ref().context("missing proposition")?;
            (
                vec![prop.clone()],
                event_noul_alternatives(prop).to_vec(),
                Vec::new(),
            )
        }
        DecisionQuestionType::Choice => {
            let choices =
                parse_choice_candidates(q.criteria.as_ref().context("missing criteria")?)?;
            let options: Vec<_> = choices.into_iter().map(|c| c.description).collect();
            (options.clone(), options, Vec::new())
        }
        DecisionQuestionType::Score => {
            let rubric = parse_rubric(q.criteria.as_ref().context("missing criteria")?)?;
            let anchors = (0..rubric.levels.len())
                .map(|i| rubric.level_scale_value(i))
                .collect();
            let options: Vec<_> = rubric.levels.into_iter().map(|l| l.description).collect();
            (options.clone(), options, anchors)
        }
    };
    anyhow::ensure!(
        input.alternatives.len() == descriptions.len(),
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
        "incomplete or altered active inventory"
    );
    let mut seen = BTreeSet::new();
    let mut premises = Vec::new();
    for source in &input.sources {
        let record = context
            .active
            .iter()
            .find(|r| r.item.id == source.evidence_id)
            .context("excluded or unknown source")?;
        anyhow::ensure!(
            seen.insert(source.evidence_id.clone())
                && sha256_hex(record.item.excerpt.as_bytes()) == source.sha256
                && source_token_ranges(&record.item.excerpt) == source.token_ranges,
            "duplicate or modified source"
        );
        premises.push(SourceProgram {
            id: record.item.id.clone(),
            text: record.item.excerpt.clone(),
            sha256: source.sha256.clone(),
            program: source.program.clone(),
        });
    }
    let mut claims = Vec::new();
    for (i, (description, alternative)) in descriptions.iter().zip(&input.alternatives).enumerate()
    {
        anyhow::ensure!(
            sha256_hex(description.as_bytes()) == alternative.description_sha256
                && source_token_ranges(description) == alternative.token_ranges,
            "changed alternative"
        );
        let mut id = format!("compiled_claim_{i}");
        while seen.contains(&id) {
            id.push('_');
        }
        claims.push(SourceProgram {
            id,
            text: description.clone(),
            sha256: alternative.description_sha256.clone(),
            program: alternative.program.clone(),
        });
    }
    let conditional = execute(&ProgramCase {
        premises,
        claims,
        mode: input.mode.clone(),
        primitive: q.question_type.as_str().into(),
        score_anchors: anchors,
    })?;
    // The native solver replays the *original text*, not the decoded program.
    // Agreement is evidence of compatibility, not verification of the parser.
    let records: Vec<_> = context
        .active
        .iter()
        .map(|r| r.clean_excerpt.as_str())
        .collect();
    let native: Vec<_> = native_options.iter().map(String::as_str).collect();
    let result = if explicit_option_conflict_indices(&native, &context, req, q).is_none() {
        exact_option_proof(&records, &native, &context, req, q)
    } else {
        None
    };
    let (native_option, native_strategy) = match result {
        Some((SymbolicOptionProof::Unique(i), strategy)) => (Some(i), Some(strategy)),
        _ => (None, None),
    };
    let inferred = if q.question_type == DecisionQuestionType::Noul {
        match conditional.states.first() {
            Some(LogicalState::True) => Some(0),
            Some(LogicalState::False) => Some(1),
            _ => None,
        }
    } else {
        conditional.selected_option
    };
    Ok(CompiledQuestionReplay {
        conditional,
        native_option,
        native_strategy,
        native_agreement: native_option.is_some() && native_option == inferred,
        semantic_verified: false,
        action_authorized: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compiled_programs_cannot_omit_active_or_bind_foreign_records() {
        let claim = "Pip is red";
        let text = "Pip is red";
        let program = vec!["a1", "p2", "p0"];
        let mut input: CompiledQuestion = serde_json::from_value(json!({"request":{"reference_time":"2026-01-01T00:00:00Z","subject":{"id":"pip"},"evidence":[{"id":"e","excerpt":text,"subject_id":"pip"}],"questions":{"q":{"type":"noul","proposition":claim}}},"question_id":"q","mode":"source","sources":[{"evidence_id":"e","sha256":sha256_hex(text.as_bytes()),"program":program,"token_ranges":[[0,3],[4,6],[7,10]]}],"alternatives":[{"description_sha256":sha256_hex(claim.as_bytes()),"program":program,"token_ranges":[[0,3],[4,6],[7,10]]}]})).unwrap();
        let result = replay_compiled_question(&input).unwrap();
        assert_eq!(result.conditional.states, [LogicalState::True]);
        assert!(!result.semantic_verified && !result.action_authorized);
        input.sources[0].token_ranges[1] = [4, 7];
        assert!(replay_compiled_question(&input).is_err());
        input.sources[0].token_ranges[1] = [4, 6];
        input.alternatives[0].token_ranges[0] = [1, 3];
        assert!(replay_compiled_question(&input).is_err());
        input.alternatives[0].token_ranges[0] = [0, 3];
        input.request.evidence[0].subject_id = Some("other".into());
        assert!(replay_compiled_question(&input).is_err());
        input.request.evidence[0].subject_id = Some("pip".into());
        input.sources.clear();
        assert!(replay_compiled_question(&input).is_err());
    }
}
