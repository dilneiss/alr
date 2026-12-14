//! Exact-match report for the Score primitive: prints each item with the
//! expected level and the value the engine returned.
//!
//! Usage: `cargo run -q -p alr-cli --example score_eval -- data/score_batch1_kit.json`

use alr_cli::kit_jev::KitCatalog;
use alr_models::jev_playground::{JevAnswerOutput, JevTypedJudgeEngine};

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("catalog path for the Score report");
    let raw = std::fs::read_to_string(&path).expect("catalog must be readable");
    let catalog: KitCatalog =
        serde_json::from_str(&raw).expect("catalog must match the Kit-JEV schema");
    let engine = JevTypedJudgeEngine::new();

    let mut total = 0usize;
    let mut exact = 0usize;
    let mut near_hits = 0usize;
    for app in catalog.apps.iter().filter(|app| app.modelo) {
        for (index, caso) in app.casos.iter().enumerate() {
            let response = match engine.evaluate(&caso.request) {
                Ok(response) => response,
                Err(error) => {
                    println!("ERROR {} case {index}: {error}", app.id);
                    continue;
                }
            };
            for (key, expected) in &caso.esperado {
                let Some(question) = caso.request.questions.get(key) else {
                    continue;
                };
                if question.r#type != "score" {
                    continue;
                }
                let wants: Vec<i64> = match expected {
                    serde_json::Value::Number(number) => number.as_i64().into_iter().collect(),
                    serde_json::Value::Array(items) => {
                        items.iter().filter_map(|item| item.as_i64()).collect()
                    }
                    _ => continue,
                };
                if wants.is_empty() {
                    continue;
                }
                let answer = response.answers.get(key);
                let got = match answer {
                    Some(JevAnswerOutput::Score { score, .. }) => *score,
                    _ => f32::NAN,
                };
                let hit = wants
                    .iter()
                    .any(|want| (got as f64 - *want as f64).abs() <= 1e-6);
                total += 1;
                if hit {
                    exact += 1;
                }
                let near = hit
                    || wants
                        .iter()
                        .any(|want| (got as f64 - *want as f64).abs() <= 1.0);
                if near {
                    near_hits += 1;
                }
                let mark = if hit { "OK" } else { "MISS" };
                let want = wants
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("|");
                let text = question
                    .instructions
                    .as_deref()
                    .unwrap_or("")
                    .rsplit_once('\u{ab}')
                    .map(|(_, tail)| tail.trim_end_matches(['\u{bb}', '\n', ' ']))
                    .unwrap_or("");
                println!(
                    "{} {key:<5} exp={want} got={got:.2} {mark} | {text}",
                    app.id
                );
            }
        }
    }
    let pct = 100.0 * exact as f64 / total.max(1) as f64;
    println!("score items={total} exact={exact} ({pct:.1}%) within_one={near_hits}");
}
