//! Offline diagnostic using an explicitly supplied frozen artifact.
use alr_models::{
    decisions::{evaluate_decisions, DecisionsEvalContext, DecisionsRequest},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::Instant;

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected artifact path"))?;
    let raw = std::fs::read(path)?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    ensure!(model.spec.v95.is_some(), "expected V95 semantic model");
    let context = DecisionsEvalContext {
        semantic_model: Some(&model),
        ..Default::default()
    };
    let families = [
        (
            "en_polarity",
            "The pressure gauge is calibrated",
            "The pressure gauge is not calibrated",
            "The pressure gauge is installed",
        ),
        (
            "pt_polarity",
            "A válvula está fechada", // i18n-exempt: Portuguese factual-evaluation input fixture
            "A válvula não está fechada", // i18n-exempt: Portuguese factual-evaluation input fixture
            "A válvula foi instalada", // i18n-exempt: Portuguese factual-evaluation input fixture
        ),
        (
            "en_roles",
            "The technician notified the supervisor",
            "The supervisor notified the technician",
            "The technician met the supervisor",
        ),
        (
            "pt_roles",
            "O técnico notificou o supervisor", // i18n-exempt: Portuguese factual-evaluation input fixture
            "O supervisor notificou o técnico", // i18n-exempt: Portuguese factual-evaluation input fixture
            "O técnico encontrou o supervisor", // i18n-exempt: Portuguese factual-evaluation input fixture
        ),
    ];
    let mut rows = Vec::new();
    for (family, a, b, unknown) in families {
        for profile in ["fast", "balanced", "deep_local"] {
            for (scenario, evidence, expected) in [
                ("first", a, Some("a")),
                ("second", b, Some("b")),
                ("unknown", unknown, None),
                ("identical", a, None),
            ] {
                for reverse in [false, true] {
                    let mut candidates = vec![
                        json!({"id":"a","description":a}),
                        json!({"id":"b","description":if scenario == "identical" { a } else { b }}),
                    ];
                    if reverse {
                        candidates.reverse();
                    }
                    let req: DecisionsRequest = serde_json::from_value(json!({
                        "profile":profile,"reference_time":"2026-12-02T00:00:00Z",
                        "evidence":[{"id":"e","excerpt":evidence}],
                        "questions":{"q":{"type":"choice","criteria":candidates}}
                    }))?;
                    let start = Instant::now();
                    let response = evaluate_decisions(&req, &context)?;
                    let elapsed_us = start.elapsed().as_micros();
                    let answer = &response.answers["q"];
                    ensure!(!answer.action_authorized, "unexpected authorization");
                    if scenario == "identical" {
                        ensure!(
                            answer.answer.is_null()
                                && answer.probabilities.is_empty()
                                && answer.confidence == 0.0
                                && answer.calibrated_probability.is_none()
                                && answer.decision_strategy == "choice_candidate_identity_guard",
                            "identity guard failed: {answer:?}"
                        );
                    }
                    rows.push(json!({"family":family,"profile":profile,"scenario":scenario,"reverse":reverse,"expected":expected,"answer":answer.answer,"strategy":answer.decision_strategy,"correct":answer.answer==expected.map_or(Value::Null, |s| json!(s)),"elapsed_us":elapsed_us,"action_authorized":answer.action_authorized}));
                }
            }
        }
    }
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"development_only":true,"formal_qualification":false,"candidate_sha256":hex::encode(Sha256::digest(&raw)),"debug_assertions":cfg!(debug_assertions),"rows":rows}),
    )?;
    Ok(())
}
