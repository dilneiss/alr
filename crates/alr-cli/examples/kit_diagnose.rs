//! Read-only Kit-JEV diagnostic runner.
//!
//! Usage:
//!   cargo run -p alr-cli --example kit_diagnose > data/audit/kit-diagnose.json
//!
//! It executes the same catalog and comparison rules as `kit_jev::run_all`,
//! but emits per-question mismatches so accuracy work can be prioritized
//! without changing the answer key.

use alr_cli::kit_jev::load_catalog;
use alr_models::jev_playground::{JevAnswerOutput, JevTypedJudgeEngine};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(PartialEq, Eq)]
enum Outcome {
    Correct,
    Incorrect,
    Abstain,
}

fn matches(answer: &JevAnswerOutput, expected: &Value, kind: &str) -> Outcome {
    if let Value::Array(options) = expected {
        let outcomes: Vec<_> = options
            .iter()
            .map(|option| matches(answer, option, kind))
            .collect();
        if outcomes.contains(&Outcome::Correct) {
            return Outcome::Correct;
        }
        if outcomes.contains(&Outcome::Abstain) {
            return Outcome::Abstain;
        }
        return Outcome::Incorrect;
    }
    match kind {
        "choice" => {
            let want = expected.as_str().unwrap_or_default();
            if matches!(answer, JevAnswerOutput::Choice { choice, .. } if choice == want) {
                Outcome::Correct
            } else {
                Outcome::Incorrect
            }
        }
        "noul" => {
            let JevAnswerOutput::Noul { noul } = answer else {
                return Outcome::Incorrect;
            };
            if (*noul - 0.5).abs() < 1e-6 {
                return Outcome::Abstain;
            }
            let want = expected
                .as_bool()
                .or_else(|| expected.as_i64().map(|n| n != 0))
                .unwrap_or(false);
            if (*noul >= 0.5) == want {
                Outcome::Correct
            } else {
                Outcome::Incorrect
            }
        }
        "score" => {
            let Some(want) = expected.as_f64() else {
                return Outcome::Incorrect;
            };
            if matches!(answer, JevAnswerOutput::Score { score, .. } if ((*score as f64).round() - want).abs() <= 1.0)
            {
                Outcome::Correct
            } else {
                Outcome::Incorrect
            }
        }
        _ => Outcome::Incorrect,
    }
}

fn actual(answer: &JevAnswerOutput) -> Value {
    match answer {
        JevAnswerOutput::Noul { noul } => json!({ "noul": noul, "bool": *noul >= 0.5 }),
        JevAnswerOutput::Choice {
            choice,
            confidence,
            probabilities,
        } => json!({
            "choice": choice,
            "confidence": confidence,
            "probabilities": probabilities
        }),
        JevAnswerOutput::Score {
            score,
            confidence,
            probabilities,
            ..
        } => json!({
            "score": score,
            "confidence": confidence,
            "probabilities": probabilities
        }),
    }
}

fn error_kind(answer: &JevAnswerOutput, expected: &Value, kind: &str) -> &'static str {
    if matches!(expected, Value::Array(_)) {
        return "ambiguous_or_multi_key";
    }
    match (kind, answer) {
        ("noul", JevAnswerOutput::Noul { .. }) => {
            let want = expected
                .as_bool()
                .or_else(|| expected.as_i64().map(|n| n != 0))
                .unwrap_or(false);
            if want {
                "noul_false_negative"
            } else {
                "noul_false_positive"
            }
        }
        ("choice", JevAnswerOutput::Choice { .. }) => "choice_wrong_class",
        ("score", JevAnswerOutput::Score { .. }) => "score_out_of_tolerance",
        _ => "type_mismatch",
    }
}

fn main() {
    let catalog = load_catalog().expect("Kit-JEV catalog must load");
    let engine = JevTypedJudgeEngine::new();

    let mut total = 0usize;
    let mut correct = 0usize;
    let mut abstentions = 0usize;
    let mut by_type: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut by_category: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut by_error: BTreeMap<String, usize> = BTreeMap::new();
    let mut mismatches = Vec::new();

    for app in catalog.apps.iter().filter(|app| app.modelo) {
        for case in &app.casos {
            let Ok(response) = engine.evaluate(&case.request) else {
                continue;
            };
            for (question_id, expected) in &case.esperado {
                let Some(question) = case.request.questions.get(question_id) else {
                    continue;
                };
                let Some(answer) = response.answers.get(question_id) else {
                    continue;
                };
                total += 1;
                let outcome = matches(answer, expected, &question.r#type);
                let ok = outcome == Outcome::Correct;
                if ok {
                    correct += 1;
                }
                if outcome == Outcome::Abstain {
                    abstentions += 1;
                }
                let type_entry = by_type.entry(question.r#type.clone()).or_default();
                type_entry.0 += 1;
                if ok {
                    type_entry.1 += 1;
                }
                if outcome == Outcome::Abstain {
                    type_entry.2 += 1;
                }
                let category_entry = by_category.entry(app.categoria.clone()).or_default();
                category_entry.0 += 1;
                if ok {
                    category_entry.1 += 1;
                }
                if outcome == Outcome::Incorrect {
                    let kind = error_kind(answer, expected, &question.r#type);
                    *by_error.entry(kind.to_string()).or_default() += 1;
                    mismatches.push(json!({
                        "app": app.id,
                        "title": app.titulo,
                        "category": app.categoria,
                        "question": question_id,
                        "type": question.r#type,
                        "error_kind": kind,
                        "expected": expected,
                        "actual": actual(answer),
                        "instructions": question.instructions,
                        "state": case.request.state.as_text(),
                    }));
                }
            }
        }
    }

    let ratio = |pair: &(usize, usize)| {
        if pair.0 == 0 {
            0.0
        } else {
            pair.1 as f64 / pair.0 as f64
        }
    };
    let type_report: BTreeMap<_, _> = by_type
        .iter()
        .map(|(kind, (total, correct, abstained))| {
            let decided = total - abstained;
            (
                kind,
                json!({
                    "total": total,
                    "correct": correct,
                    "abstentions": abstained,
                    "coverage": if *total == 0 { 0.0 } else { decided as f64 / *total as f64 },
                    "accuracy_on_decided": if decided == 0 { 0.0 } else { *correct as f64 / decided as f64 },
                }),
            )
        })
        .collect();
    let category_report: BTreeMap<_, _> = by_category
        .iter()
        .map(|(category, pair)| {
            (
                category,
                json!({ "total": pair.0, "correct": pair.1, "accuracy": ratio(pair) }),
            )
        })
        .collect();

    let official = alr_cli::kit_jev::run_all(&catalog, &engine);
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "summary": {
                "total": total,
                "correct": correct,
                "accuracy": if total == 0 { 0.0 } else { correct as f64 / total as f64 },
                "abstentions": abstentions,
                "coverage": if total == 0 { 0.0 } else { (total - abstentions) as f64 / total as f64 },
                "accuracy_on_decided": if total == abstentions { 0.0 } else { correct as f64 / (total - abstentions) as f64 },
                "models": catalog.modelos,
            },
            "official_run_all": {
                "total": official.gabarito_total,
                "correct": official.gabarito_acertos,
                "accuracy": official.gabarito_pct / 100.0,
                "abstentions": official.gabarito_abstencoes,
                "coverage": official.gabarito_cobertura / 100.0,
                "questions": official.perguntas,
            },
            "by_type": type_report,
            "by_category": category_report,
            "by_error_kind": by_error,
            "mismatch_count": mismatches.len(),
            "mismatches": mismatches,
        }))
        .expect("diagnostic JSON must serialize")
    );
}
