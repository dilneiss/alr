//! Evaluates a fresh, unseen batch of Kit-JEV shaped cases.
//!
//! The batch lives in `data/blind_kit_jev.json` and was written after the rules
//! already existed, so it measures paraphrase robustness, not a totally blind
//! generalisation. It uses the same scoring path as the official harness
//! (`run_all` + `compare`), so the numbers are comparable with `kit_eval`.
//!
//! Usage: `cargo run -p alr-cli --example blind_kit_eval -- [catalog.json]`

use alr_cli::kit_eval::{compare, Outcome};
use alr_cli::kit_jev::{run_all, KitCatalog};
use alr_models::jev_playground::JevTypedJudgeEngine;

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "data/blind_kit_jev.json".to_string());
    let raw = std::fs::read_to_string(&path).expect("blind catalog must be readable");
    let catalog: KitCatalog =
        serde_json::from_str(&raw).expect("blind catalog must match the Kit-JEV schema");
    let engine = JevTypedJudgeEngine::new();
    let report = run_all(&catalog, &engine);

    println!(
        "apps={} questions={} checks={} correct={} abstained={} accuracy={:.4}",
        report.executados,
        report.perguntas,
        report.gabarito_total,
        report.gabarito_acertos,
        report.gabarito_abstencoes,
        report.gabarito_pct / 100.0
    );
    for (primitive, metrics) in &report.by_primitive {
        println!(
            "  {primitive}: total={} correct={} abstained={} strict={}",
            metrics.total,
            metrics.total - metrics.incorrect - metrics.abstained,
            metrics.abstained,
            metrics.correct_strict
        );
    }
    for app in &report.apps {
        println!(
            "  app {} total={} correct={} abstained={} pct={:?}",
            app.id,
            app.gabarito_total,
            app.gabarito_acertos,
            app.gabarito_abstencoes,
            app.gabarito_pct
        );
    }

    let mut failures = 0usize;
    for app in catalog.apps.iter().filter(|app| app.modelo) {
        for (case_index, caso) in app.casos.iter().enumerate() {
            let response = match engine.evaluate(&caso.request) {
                Ok(response) => response,
                Err(error) => {
                    println!("ERROR {} case {case_index}: {error}", app.id);
                    failures += 1;
                    continue;
                }
            };
            for (key, expected) in &caso.esperado {
                let (Some(question), Some(answer)) =
                    (caso.request.questions.get(key), response.answers.get(key))
                else {
                    println!("MISSING {} case {case_index} {key}", app.id);
                    failures += 1;
                    continue;
                };
                if compare(answer, expected, &question.r#type) != Outcome::Correct {
                    println!(
                        "FAIL {} case {case_index} {key} exp={expected} got={answer:?}",
                        app.id
                    );
                    failures += 1;
                }
            }
        }
    }
    println!("failures={failures}");
}
