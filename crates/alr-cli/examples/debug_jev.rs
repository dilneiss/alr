//! Prints per-question judgment traces for one Kit-JEV catalog.
//!
//! Usage: `cargo run -p alr-cli --example debug_jev -- <catalog.json> [app-id]`

use alr_cli::kit_jev::KitCatalog;
use alr_models::jev_playground::{JevAnswerOutput, JevTypedJudgeEngine};

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "data/blind6_kit_jev.json".to_string());
    let filter = std::env::args().nth(2);
    let raw = std::fs::read_to_string(&path).expect("catalog must be readable");
    let catalog: KitCatalog = serde_json::from_str(&raw).expect("catalog schema");
    let engine = JevTypedJudgeEngine::new();
    for app in catalog.apps.iter().filter(|app| app.modelo) {
        if filter.as_deref().is_some_and(|id| id != app.id) {
            continue;
        }
        for (case_index, case) in app.casos.iter().enumerate() {
            let Ok(response) = engine.evaluate(&case.request) else {
                continue;
            };
            for (key, question) in &case.request.questions {
                let Some(expected) = case.esperado.get(key) else {
                    continue;
                };
                let answer = response.answers.get(key);
                let rendered = match answer {
                    Some(JevAnswerOutput::Noul { noul }) => format!("noul={noul:.2}"),
                    Some(JevAnswerOutput::Choice {
                        choice, confidence, ..
                    }) => {
                        format!("choice={choice} conf={confidence:.2}")
                    }
                    Some(JevAnswerOutput::Score {
                        score, confidence, ..
                    }) => {
                        format!("score={score:.2} conf={confidence:.2}")
                    }
                    other => format!("{other:?}"),
                };
                let state = case.request.state.as_text();
                let trace = if question.r#type == "noul" {
                    let a = engine.assess_noul(&state, question);
                    format!(
                        " strategy={} evidence={} aff={:?} neg={:?}",
                        a.strategy, a.evidence_state, a.affirmative, a.negative
                    )
                } else {
                    String::new()
                };
                println!(
                    "{}[{case_index}] {key} ({}) exp={expected} got {rendered}{trace}",
                    app.id, question.r#type
                );
            }
        }
    }
}
