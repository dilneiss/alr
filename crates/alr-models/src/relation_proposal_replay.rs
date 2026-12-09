//! Research-only, untrusted learned proposal replay. An alignment is a search
//! hint, never an assertion. The complete active inventory must independently
//! entail the same answer before a proposed record subset can be certified.
use super::*;
use crate::quantity::SymbolicOptionProof;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationProposal {
    request: DecisionsRequest,
    question_id: String,
    selected_option: usize,
    claim_sha256: String,
    sources: Vec<SourceProposal>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceProposal {
    evidence_id: String,
    sha256: String,
    selected_ranges: Vec<[usize; 2]>,
    alignment: Vec<Alignment>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Alignment {
    claim: [usize; 2],
    source: [usize; 2],
}

#[derive(Debug, Serialize)]
pub struct RelationReplay {
    status: &'static str,
    solver: Option<&'static str>,
    full_inventory_option: Option<usize>,
    selected_records: Vec<String>,
    // The model's spans are NOT certified as sufficient: replay uses the
    // original complete records, retaining modality and coreference context.
    proof_granularity: &'static str,
    action_authorized: bool,
}

fn valid_range(text: &str, [start, end]: [usize; 2]) -> bool {
    start < end && text.get(start..end).is_some()
}

pub fn replay_relation_proposal(input: &RelationProposal) -> RelationReplay {
    let mut out = RelationReplay {
        status: "invalid_proposal",
        solver: None,
        full_inventory_option: None,
        selected_records: Vec::new(),
        proof_granularity: "complete_records",
        action_authorized: false,
    };
    let req = &input.request;
    // Replay must be reproducible, not depend on the wall clock or inline state.
    if validate_decisions_request(req).is_err()
        || req.reference_time.is_none()
        || req.state.is_some()
        || input.sources.is_empty()
        || input.sources.len() > 8
        || req.evidence.len() > 8
        || req.evidence.iter().any(|r| r.supersedes.is_some())
    {
        return out;
    }
    let Some(q) = req.questions.get(&input.question_id) else {
        return out;
    };
    if inverse_option_intent(q, req) {
        return out;
    }
    let (options, claim) = match q.question_type {
        DecisionQuestionType::Noul => {
            let Some(p) = q.proposition.as_ref() else {
                return out;
            };
            (event_noul_alternatives(p).to_vec(), p.clone())
        }
        DecisionQuestionType::Choice => {
            let Some(candidates) = q
                .criteria
                .as_ref()
                .and_then(|c| parse_choice_candidates(c).ok())
            else {
                return out;
            };
            let options: Vec<_> = candidates.into_iter().map(|c| c.description).collect();
            let Some(claim) = options.get(input.selected_option).cloned() else {
                return out;
            };
            (options, claim)
        }
        DecisionQuestionType::Score => {
            let Some(rubric) = q.criteria.as_ref().and_then(|c| parse_rubric(c).ok()) else {
                return out;
            };
            let options: Vec<_> = rubric.levels.into_iter().map(|l| l.description).collect();
            let Some(claim) = options.get(input.selected_option).cloned() else {
                return out;
            };
            (options, claim)
        }
    };
    if input.selected_option >= options.len() || sha256_hex(claim.as_bytes()) != input.claim_sha256
    {
        return out;
    }
    let shared = prepare_shared_context(
        req,
        DecisionExecutionProfile::Fast,
        &DecisionsEvalContext::default(),
    );
    let mut selected = BTreeSet::new();
    for source in &input.sources {
        let Some(record) = shared
            .active
            .iter()
            .find(|r| r.item.id == source.evidence_id)
        else {
            return out;
        };
        let text = &record.item.excerpt;
        if !selected.insert(source.evidence_id.clone())
            || record.injection_detected
            || record.clean_excerpt != text.trim()
            || sha256_hex(text.as_bytes()) != source.sha256
            || source.selected_ranges.is_empty()
            || source.selected_ranges.len() > 128
            || source.alignment.len() > 512
            || source
                .selected_ranges
                .iter()
                .any(|&r| !valid_range(text, r))
            || source
                .alignment
                .iter()
                .any(|a| !valid_range(&claim, a.claim) || !valid_range(text, a.source))
        {
            return out;
        }
    }
    out.selected_records = selected.iter().cloned().collect();
    if shared
        .active
        .iter()
        .any(|r| r.injection_detected || r.clean_excerpt != r.item.excerpt.trim())
    {
        return out;
    }
    let descriptions: Vec<_> = options.iter().map(String::as_str).collect();
    let solve = |request: &DecisionsRequest, context: &SharedBatchContext| {
        let records: Vec<_> = context
            .active
            .iter()
            .map(|r| r.clean_excerpt.as_str())
            .collect();
        let items: Vec<_> = context.active.iter().map(|r| &r.item).collect();
        if items.is_empty()
            || (items.len() > 1
                && !strict_option_joint_scope(&items, request.reference_time.as_deref()))
            || !crate::noul_evidence::mixed_formula_temporal_scope(
                &records,
                &descriptions,
                request.reference_time.as_deref(),
            )
        {
            return ("unresolved", None);
        }
        if explicit_option_conflict_indices(&descriptions, context, request, q).is_some() {
            return ("conflict", None);
        }
        match exact_option_proof(&records, &descriptions, context, request, q) {
            Some((SymbolicOptionProof::Unique(i), strategy)) => (strategy, Some(i)),
            _ => ("unresolved", None),
        }
    };
    let (strategy, full) = solve(req, &shared);
    out.full_inventory_option = full;
    out.solver = full.map(|_| strategy);
    if strategy == "conflict" {
        out.status = "conflict";
        return out;
    }
    let Some(full) = full else {
        out.status = "unresolved";
        return out;
    };
    if full != input.selected_option {
        out.status = "disagrees";
        return out;
    }
    let mut reduced = req.clone();
    reduced.evidence.retain(|r| selected.contains(&r.id));
    let context = prepare_shared_context(
        &reduced,
        DecisionExecutionProfile::Fast,
        &DecisionsEvalContext::default(),
    );
    let (reduced_strategy, reduced_option) = solve(&reduced, &context);
    out.status = if reduced_option == Some(full) && reduced_strategy == strategy {
        "verified_record_subset"
    } else {
        "unverified_record_subset"
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> RelationProposal {
        let claim =
            "The caretaker cleaned the cabinet 783 and The installer installed the cabinet 783";
        let a = " The cabinet 783 was cleaned by the caretaker. ";
        let b = "The cabinet 783 was installed by the installer.";
        let ev = |id: &str, excerpt: &str| json!({"id":id,"excerpt":excerpt,"subject_id":"cabinet_783","valid_from":"2026-01-01T00:00:00Z","valid_until":"2026-12-31T00:00:00Z"});
        let source = |id: &str, excerpt: &str| json!({"evidence_id":id,"sha256":sha256_hex(excerpt.as_bytes()),"selected_ranges":[[0,excerpt.len()]],"alignment":[]});
        serde_json::from_value(json!({"request":{"profile":"fast","reference_time":"2026-12-02T00:00:00Z","subject":{"id":"cabinet_783","name":"Cabinet 783"},"evidence":[ev("a",a),ev("b",b)],"questions":{"q":{"type":"noul","proposition":claim}}},"question_id":"q","selected_option":0,"claim_sha256":sha256_hex(claim.as_bytes()),"sources":[source("a",a),source("b",b)]})).unwrap()
    }

    #[test]
    fn proposals_require_complete_record_proof_and_matching_conclusion() {
        let mut p = sample();
        let r = replay_relation_proposal(&p);
        assert_eq!(r.status, "verified_record_subset", "{r:?}");
        assert!(!r.action_authorized);
        p.sources.pop();
        assert_eq!(
            replay_relation_proposal(&p).status,
            "unverified_record_subset"
        );
        p.selected_option = 1;
        assert_eq!(replay_relation_proposal(&p).status, "disagrees");
    }

    #[test]
    fn proposals_cannot_erase_conflicts_or_forge_source_offsets() {
        let mut p = sample();
        let mut conflict = p.request.evidence[0].clone();
        conflict.id = "c".into();
        conflict.excerpt = "The caretaker did not clean the cabinet 783.".into();
        p.request.evidence.push(conflict);
        assert_eq!(replay_relation_proposal(&p).status, "conflict");
        let mut p = sample();
        p.sources[0].sha256 = "0".repeat(64);
        assert_eq!(replay_relation_proposal(&p).status, "invalid_proposal");
        let mut p = sample();
        p.sources[0].selected_ranges[0] = [1, usize::MAX];
        assert_eq!(replay_relation_proposal(&p).status, "invalid_proposal");
        assert!(!valid_range("é", [0, 1]));
        assert!(valid_range("é", [0, 2]));
    }
}
