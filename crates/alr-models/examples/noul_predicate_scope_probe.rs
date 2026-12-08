//! Development-only diagnostic for factual predicate attribution with a loaded model.
use alr_models::{
    decisions::{attribute_record, evaluate_decisions, DecisionsEvalContext, DecisionsRequest},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected artifact path"))?;
    let raw = std::fs::read(path)?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    ensure!(model.spec.v95.is_some(), "expected V95 model");
    let cases = [
        (
            "en_report_missing",
            "The regional board confirms monthly safety inspections.",
            "The regional board cancels monthly safety inspections",
            "UNKNOWN",
        ),
        (
            "pt_report_missing",
            "A comissão regional informa revisões técnicas mensais.",
            "A comissão regional suspende revisões técnicas mensais",
            "UNKNOWN",
        ),
        (
            "en_report_exact",
            "The regional board confirms monthly safety inspections.",
            "The regional board confirms monthly safety inspections",
            "TRUE",
        ),
        (
            "pt_report_exact",
            "A comissão regional informa revisões técnicas mensais.",
            "A comissão regional informa revisões técnicas mensais",
            "TRUE",
        ),
        (
            "en_report_negative",
            "The inspector reports that the terminal is not active.",
            "The terminal is active",
            "FALSE",
        ),
        (
            "pt_report_negative",
            "O fiscal informa que o terminal não está ativo.",
            "O terminal está ativo",
            "FALSE",
        ),
        (
            "en_action_missing",
            "The regional board schedules monthly safety inspections.",
            "The regional board cancels monthly safety inspections",
            "UNKNOWN",
        ),
        (
            "pt_action_missing",
            "A comissão regional agenda revisões técnicas mensais.",
            "A comissão regional suspende revisões técnicas mensais",
            "UNKNOWN",
        ),
        (
            "en_action_exact",
            "The regional board cancels monthly safety inspections.",
            "The regional board cancels monthly safety inspections",
            "TRUE",
        ),
        (
            "pt_action_exact",
            "A comissão regional suspende revisões técnicas mensais.",
            "A comissão regional suspende revisões técnicas mensais",
            "TRUE",
        ),
        (
            "en_report_paraphrase",
            "The inspector says the unit was repaired.",
            "The inspector reports that the unit was repaired",
            "TRUE",
        ),
        (
            "pt_report_paraphrase",
            "O fiscal diz que a unidade foi reparada.",
            "O fiscal informa que a unidade foi reparada",
            "TRUE",
        ),
    ];
    let mut rows = Vec::new();
    for (id, evidence, claim, gold) in cases {
        let (polarity, coverage) = attribute_record(evidence, claim);
        for loaded in [false, true] {
            let ctx = DecisionsEvalContext {
                semantic_model: loaded.then_some(&model),
                ..Default::default()
            };
            for profile in ["fast", "balanced", "deep_local"] {
                let req: DecisionsRequest = serde_json::from_value(
                    json!({"profile":profile,"reference_time":"2026-12-02T00:00:00Z","evidence":[{"id":"e","excerpt":evidence,"trust_tier":"verified_internal"}],"questions":{"q":{"type":"noul","proposition":claim}}}),
                )?;
                let response = evaluate_decisions(&req, &ctx)?;
                let answer = &response.answers["q"];
                ensure!(!answer.action_authorized, "unexpected authorization");
                let wire = serde_json::to_value(answer)?;
                rows.push(json!({"id":id,"loaded":loaded,"profile":profile,"gold":gold,"state":wire["state"],"correct":wire["state"]==gold,"attributed":polarity,"coverage":coverage,"strategy":answer.decision_strategy,"citations":answer.citations,"action_authorized":answer.action_authorized}));
            }
        }
    }
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"development_only":true,"formal_qualification":false,"candidate_sha256":hex::encode(Sha256::digest(&raw)),"debug_assertions":cfg!(debug_assertions),"rows":rows}),
    )?;
    Ok(())
}
