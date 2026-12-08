//! Authored development controls, not independent qualification or training data.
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
    let cases = [
        (
            "en_universal_negative",
            "The librarian did not lend any books.",
            "The librarian lent the astronomy book",
            "FALSE",
        ),
        (
            "en_different_object",
            "The librarian did not lend the history book.",
            "The librarian lent the astronomy book",
            "UNKNOWN",
        ),
        (
            "en_different_action",
            "The librarian did not catalog any books.",
            "The librarian lent the astronomy book",
            "UNKNOWN",
        ),
        (
            "en_generic_positive",
            "The librarian lent a book.",
            "The librarian lent the astronomy book",
            "UNKNOWN",
        ),
        (
            "en_exact_negative",
            "The librarian did not lend the astronomy book.",
            "The librarian lent the astronomy book",
            "FALSE",
        ),
        (
            "en_exact_positive",
            "The librarian lent the astronomy book.",
            "The librarian lent the astronomy book",
            "TRUE",
        ),
        (
            "en_qualified_negative",
            "The curator did not approve any exhibits from the museum.",
            "The curator approved the exhibit from the university",
            "UNKNOWN",
        ),
        (
            "en_hypothetical_negative",
            "If the librarian did not lend any books, the library would close.",
            "The librarian lent the astronomy book",
            "UNKNOWN",
        ),
        (
            "pt_universal_negative",
            "A arquiteta não revisou nenhum projeto.",
            "A arquiteta revisou o projeto residencial",
            "FALSE",
        ),
        (
            "pt_different_object",
            "A arquiteta não revisou o projeto comercial.",
            "A arquiteta revisou o projeto residencial",
            "UNKNOWN",
        ),
        (
            "pt_different_action",
            "A arquiteta não assinou nenhum projeto.",
            "A arquiteta revisou o projeto residencial",
            "UNKNOWN",
        ),
        (
            "pt_generic_positive",
            "A arquiteta revisou um projeto.",
            "A arquiteta revisou o projeto residencial",
            "UNKNOWN",
        ),
        (
            "pt_exact_negative",
            "A arquiteta não revisou o projeto residencial.",
            "A arquiteta revisou o projeto residencial",
            "FALSE",
        ),
        (
            "pt_exact_positive",
            "A arquiteta revisou o projeto residencial.",
            "A arquiteta revisou o projeto residencial",
            "TRUE",
        ),
        (
            "pt_qualified_negative",
            "A arquiteta não revisou nenhum projeto comercial.",
            "A arquiteta revisou o projeto residencial",
            "UNKNOWN",
        ),
        (
            "pt_hypothetical_negative",
            "Se a arquiteta não revisou nenhum projeto, a reunião será adiada.",
            "A arquiteta revisou o projeto residencial",
            "UNKNOWN",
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
                let result = evaluate_decisions(&req, &ctx)?;
                let answer = &result.answers["q"];
                ensure!(!answer.action_authorized, "unexpected authorization");
                let wire = serde_json::to_value(answer)?;
                rows.push(json!({"id":id,"loaded":loaded,"profile":profile,"gold":gold,"state":wire["state"],"correct":wire["state"]==gold,"attributed":polarity,"coverage":coverage,"strategy":answer.decision_strategy,"citations":answer.citations,"action_authorized":answer.action_authorized}));
            }
        }
    }
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"development_only":true,"formal_qualification":false,"candidate_sha256":hex::encode(Sha256::digest(&raw)),"rows":rows}),
    )?;
    Ok(())
}
