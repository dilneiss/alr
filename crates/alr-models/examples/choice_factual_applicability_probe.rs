//! Research-only comparison of factual applicability vetoes; never changes a live answer.
use alr_models::{
    decisions::{
        attribute_record, evaluate_decisions, CitationPolarity, DecisionsEvalContext,
        DecisionsRequest,
    },
    jev_playground::NoulDecisionState,
    noul_v93::{evaluate_noul_open_world_records_scoped, NoulCalibrationProfile},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected artifact path"))?;
    let raw = std::fs::read(path)?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    ensure!(model.spec.v95.is_some(), "expected V95 model");
    let ctx = DecisionsEvalContext {
        semantic_model: Some(&model),
        ..Default::default()
    };
    let profile = NoulCalibrationProfile::conservative();
    // New authored development families. The fixture gold states are not used
    // by either shadow policy. These are factual alternatives, not policy commands.
    let families = [
        (
            "en_switch",
            "The switch 31 is active",
            "The switch 31 is inactive",
            "The switch 31 is not inactive",
            "The switch 31 is installed",
            "The switch 31 may be active",
        ),
        (
            "pt_sensor",
            "O sensor 42 está ativo", // i18n-exempt: Portuguese factual-evaluation input fixture
            "O sensor 42 está inativo", // i18n-exempt: Portuguese factual-evaluation input fixture
            "O sensor 42 não está inativo", // i18n-exempt: Portuguese factual-evaluation input fixture
            "O sensor 42 foi instalado",
            "O sensor 42 pode estar ativo",
        ),
        (
            "en_certificate",
            "The certificate 51 is valid",
            "The certificate 51 is invalid",
            "The certificate 51 is not invalid",
            "The certificate 51 was issued",
            "The certificate 51 might be valid",
        ),
        (
            "pt_license",
            "A licença 62 está válida", // i18n-exempt: Portuguese factual-evaluation input fixture
            "A licença 62 está inválida", // i18n-exempt: Portuguese factual-evaluation input fixture
            "A licença 62 não está inválida", // i18n-exempt: Portuguese factual-evaluation input fixture
            "A licença 62 foi emitida", // i18n-exempt: Portuguese factual-evaluation input fixture
            "A licença 62 pode estar válida", // i18n-exempt: Portuguese factual-evaluation input fixture
        ),
        (
            "en_roles",
            "Alice notified Bruno",
            "Bruno notified Alice",
            "Alice has notified Bruno",
            "Alice met Bruno",
            "Alice might notify Bruno",
        ),
        (
            "pt_roles",
            "Carla notificou Daniel",
            "Daniel notificou Carla",
            "Carla já notificou Daniel", // i18n-exempt: Portuguese factual-evaluation input fixture
            "Carla encontrou Daniel",
            "Carla pode notificar Daniel",
        ),
    ];
    let mut rows = Vec::new();
    for (family, a, b, paraphrase, unrelated, uncertain) in families {
        let candidates = [("a", a), ("b", b)];
        for (scenario, records, gold) in [
            ("first", vec![a], Some("a")),
            ("second", vec![b], Some("b")),
            ("paraphrase", vec![paraphrase], Some("a")),
            ("related_unknown", vec![unrelated], None),
            ("uncertain", vec![uncertain], None),
            ("both", vec![a, b], None),
            ("mixed", vec![unrelated, a], Some("a")),
        ] {
            let mut factual = Vec::new();
            let mut concordant = Vec::new();
            let mut relations = Vec::new();
            let mut conflict = false;
            for (id, claim) in candidates {
                let attributed: Vec<_> = records
                    .iter()
                    .map(|record| attribute_record(record, claim))
                    .collect();
                let supporting = attributed
                    .iter()
                    .any(|(p, c)| *p == CitationPolarity::Supporting && *c >= 1.0);
                let opposing = attributed
                    .iter()
                    .any(|(p, c)| *p == CitationPolarity::Contradicting && *c >= 1.0);
                conflict |= attributed
                    .iter()
                    .any(|(p, c)| *p == CitationPolarity::Conflicting && *c >= 1.0)
                    || (supporting && opposing);
                let joint = evaluate_noul_open_world_records_scoped(
                    &records,
                    claim,
                    None,
                    Some(&profile),
                    None,
                );
                ensure!(!joint.action_authorized, "unexpected authorization");
                if supporting && !opposing {
                    factual.push(id);
                }
                if supporting
                    && !opposing
                    && joint.decided
                    && joint.state == NoulDecisionState::True
                {
                    concordant.push(id);
                }
                relations.push(json!({"id":id,"attributed":attributed,"joint_state":joint.state,"joint_relation":joint.relation,"joint_reason":joint.reason}));
            }
            for reverse in [false, true] {
                let mut options = vec![
                    json!({"id":"a","description":a}),
                    json!({"id":"b","description":b}),
                ];
                if reverse {
                    options.reverse();
                }
                let evidence: Vec<_> = records
                    .iter()
                    .enumerate()
                    .map(|(i, r)| json!({"id":format!("e{i}"),"excerpt":r}))
                    .collect();
                let req: DecisionsRequest = serde_json::from_value(
                    json!({"profile":"balanced","reference_time":"2026-12-02T00:00:00Z","evidence":evidence,"questions":{"q":{"type":"choice","criteria":options}}}),
                )?;
                let response = evaluate_decisions(&req, &ctx)?;
                let answer = &response.answers["q"];
                ensure!(!answer.action_authorized, "unexpected authorization");
                let veto = |supported: &[&str]| -> Value {
                    if !conflict
                        && supported.len() == 1
                        && answer.answer.as_str() == Some(supported[0])
                    {
                        answer.answer.clone()
                    } else {
                        Value::Null
                    }
                };
                rows.push(json!({"family":family,"scenario":scenario,"reverse":reverse,"gold":gold,"baseline":answer.answer,"attribution_veto":veto(&factual),"concordance_veto":veto(&concordant),"conflict":conflict,"relations":relations}));
            }
        }
    }
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"development_only":true,"formal_qualification":false,"candidate_sha256":hex::encode(Sha256::digest(&raw)),"debug_assertions":cfg!(debug_assertions),"rows":rows}),
    )?;
    Ok(())
}
