//! V8.6 generalisation and dynamic-intelligence harness.
//!
//! Produces the machine-readable evidence for:
//! * capability baseline on the bilingual controlled suite (G0–G8, EN and PT-BR);
//! * learning curves at four training budgets;
//! * per-level generalisation with phenomena attribution;
//! * cross-language transfer in both directions and in mixture;
//! * cross-domain transfer into held-out classes and a held-out domain;
//! * dynamic `Choice` over request-time descriptions (abstention included);
//! * dynamic `Score` over request-time rubrics (ordinal quality and invariance);
//! * dynamic `Noul` over unseen propositions (four distinct states);
//! * compact-verifier retraining and its incremental contribution;
//! * calibration, open-world behaviour, teacher dependency bounds and runtime cost.
//!
//! Everything reported here was measured by running the code in this workspace.
//! The text suite is authored synthetic data (`synthetic_controlled`), not a
//! licensed corpus, and no protected final-test partition is read. When a
//! required capability could not be exercised on this host, the file says so
//! instead of substituting a fabricated number.

use alr_models::classifiers::{
    ClassifierPrediction, LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier,
};
use alr_models::cognitive::{expected_calibration_error, ConfidenceObservation};
use alr_models::compact_verifier::{CompactVerifier, LabelledPair, VerifierTrainConfig};
use alr_models::dynamic_choice::DynamicChoiceOptions;
use alr_models::dynamic_score::{ordinal_metrics, parse_rubric, score as rubric_score};
use alr_models::jev_playground::{JevQuestionInput, JevTypedJudgeEngine};
use alr_models::knowledge_artifact::{now_iso8601, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;

const AUDIT: &str = "data/audit/v8";
const SUITE: &str = "data/eval/v8.6/bilingual_suite.jsonl";
const SEEDS: [u64; 3] = [17, 43, 91];

#[derive(Debug, Clone, Deserialize)]
struct Row {
    id: String,
    split: String,
    level: String,
    language: String,
    domain: String,
    family: String,
    label: String,
    #[serde(default)]
    description: String,
    text: String,
    phenomena: Vec<String>,
}

impl Row {
    /// `true` when this row's label was seen during training, i.e. the closed-set
    /// classifier is allowed to answer it.
    fn is_covered(&self, classes: &BTreeSet<String>) -> bool {
        classes.contains(&self.label)
    }
}

#[derive(Debug, Clone, Default, Serialize)]
struct LevelMetrics {
    rows: usize,
    covered: usize,
    correct: usize,
    accuracy: f64,
    abstained: usize,
    mean_confidence: f64,
}

fn level_metrics(rows: &[&Row], predictions: &[(String, f64, bool)]) -> LevelMetrics {
    let covered: Vec<(&Row, &(String, f64, bool))> = rows
        .iter()
        .zip(predictions.iter())
        .filter(|(row, _)| !row.label.is_empty())
        .map(|(row, pred)| (*row, pred))
        .collect();
    if covered.is_empty() {
        return LevelMetrics::default();
    }
    let correct = covered
        .iter()
        .filter(|(row, (label, _, _))| label == &row.label)
        .count();
    let abstained = covered.iter().filter(|(_, (_, _, abs))| *abs).count();
    let confidence: f64 = covered.iter().map(|(_, (_, c, _))| *c).sum();
    LevelMetrics {
        rows: covered.len(),
        covered: covered.len(),
        correct,
        accuracy: correct as f64 / covered.len() as f64,
        abstained,
        mean_confidence: confidence / covered.len() as f64,
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = (p / 100.0 * (sorted.len() - 1) as f64).round() as usize;
    sorted[rank.min(sorted.len() - 1)]
}

/// V8.6 concept expansion: append the concept-lexicon tokens so an unseen
/// paraphrase shares features with the training vocabulary. `c:` tokens are
/// rendered as `concept_<name>` so they cannot collide with literal words.
fn expand_text(text: &str) -> String {
    let concepts: Vec<String> = alr_models::concept_lexicon::expanded_tokens(text)
        .into_iter()
        .filter(|token| token.starts_with("c:"))
        .map(|token| format!("concept_{}", &token[2..]))
        .collect();
    if concepts.is_empty() {
        text.to_string()
    } else {
        format!("{text} {}", concepts.join(" "))
    }
}

fn write_json(name: &str, value: &Value) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let path = Path::new(AUDIT).join(name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, serde_json::to_vec_pretty(value)?)?;
    Ok(path)
}

fn load_suite() -> Result<Vec<Row>, Box<dyn std::error::Error>> {
    let raw = std::fs::read_to_string(SUITE)?;
    let mut rows = Vec::new();
    for line in raw.lines() {
        if line.trim().is_empty() {
            continue;
        }
        rows.push(serde_json::from_str::<Row>(line)?);
    }
    Ok(rows)
}

fn classes_of(rows: &[&Row]) -> BTreeSet<String> {
    rows.iter()
        .filter(|row| row.split == "train")
        .map(|row| row.label.clone())
        .collect()
}

fn train(rows: &[&Row], budget: f64, seed: u64, expand: bool) -> (SparseLinearClassifier, usize) {
    let train_rows: Vec<&Row> = rows
        .iter()
        .copied()
        .filter(|r| r.split == "train")
        .collect();
    let take = ((train_rows.len() as f64) * budget).round().max(2.0) as usize;
    // Deterministic budgeted subsample: a stride keeps every family represented
    // instead of taking an alphabetical prefix.
    let stride = (train_rows.len() as f64 / take as f64).max(1.0);
    let mut texts: Vec<String> = Vec::new();
    let mut labels = Vec::new();
    for index in 0..take {
        let row = train_rows[((index as f64) * stride) as usize % train_rows.len()];
        let expanded = expand_text(&row.text);
        texts.push(if expand { expanded } else { row.text.clone() });
        labels.push(row.label.as_str());
    }
    let text_refs: Vec<&str> = texts.iter().map(|text| text.as_str()).collect();
    let config = SparseFeatureConfig {
        min_df: 1,
        ..SparseFeatureConfig::word_tfidf()
    };
    let train_config = LinearTrainConfig {
        seed,
        ..LinearTrainConfig::default()
    };
    (
        SparseLinearClassifier::fit(&text_refs, &labels, config, &train_config),
        take,
    )
}

fn predict_all(
    model: &SparseLinearClassifier,
    rows: &[&Row],
    threshold: f64,
    expand: bool,
) -> Vec<(String, f64, bool)> {
    rows.iter()
        .map(|row| {
            let text = if expand {
                expand_text(&row.text)
            } else {
                row.text.clone()
            };
            let ClassifierPrediction {
                label,
                confidence,
                abstained,
                ..
            } = model.predict_with_threshold(&text, threshold);
            (label, confidence, abstained)
        })
        .collect()
}

/// Per-level breakdown for one model.
fn by_level(
    model: &SparseLinearClassifier,
    rows: &[&Row],
    threshold: f64,
    expand: bool,
) -> BTreeMap<String, LevelMetrics> {
    let mut groups: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
    for row in rows {
        groups.entry(row.level.clone()).or_default().push(row);
    }
    groups
        .into_iter()
        .map(|(level, group)| {
            let predictions = predict_all(model, &group, threshold, expand);
            (level, level_metrics(&group, &predictions))
        })
        .collect()
}

fn suite_summary(rows: &[&Row]) -> Value {
    let mut by_language: BTreeMap<String, usize> = BTreeMap::new();
    let mut by_level: BTreeMap<String, usize> = BTreeMap::new();
    let mut families: BTreeSet<String> = BTreeSet::new();
    for row in rows {
        *by_language.entry(row.language.clone()).or_default() += 1;
        *by_level.entry(row.level.clone()).or_default() += 1;
        families.insert(row.family.clone());
    }
    json!({
        "rows": rows.len(),
        "families": families.len(),
        "by_language": by_language,
        "by_level": by_level,
        "provenance": "synthetic_controlled",
        "file": SUITE,
        "sha256": std::fs::read(SUITE).map(|bytes| sha256_hex(&bytes)).unwrap_or_default(),
    })
}

fn capability_baseline(
    rows: &[&Row],
) -> Result<(Value, SparseLinearClassifier), Box<dyn std::error::Error>> {
    let classes = classes_of(rows);
    let eval_all: Vec<&Row> = rows.iter().copied().filter(|r| r.split == "eval").collect();
    let mut per_budget = Vec::new();
    let mut full_model: Option<SparseLinearClassifier> = None;
    for budget in [0.1, 0.25, 0.5, 1.0] {
        let mut accuracies = Vec::new();
        let mut per_level_total: BTreeMap<String, Vec<f64>> = BTreeMap::new();
        let mut trained_rows = 0;
        for seed in SEEDS {
            let (model, take) = train(rows, budget, seed, true);
            trained_rows = take;
            let model_classes: BTreeSet<String> = model.classes.iter().cloned().collect();
            let eval_rows: Vec<&Row> = eval_all
                .iter()
                .copied()
                .filter(|row| row.is_covered(&model_classes))
                .collect();
            let predictions = predict_all(&model, &eval_rows, 0.0, true);
            let metrics = level_metrics(&eval_rows, &predictions);
            accuracies.push(metrics.accuracy);
            for (level, value) in by_level(&model, &eval_rows, 0.0, true) {
                per_level_total
                    .entry(level)
                    .or_default()
                    .push(value.accuracy);
            }
            if (budget - 1.0).abs() < f64::EPSILON {
                full_model = Some(model);
            }
        }
        let mean = accuracies.iter().sum::<f64>() / accuracies.len() as f64;
        let variance = accuracies
            .iter()
            .map(|value| (value - mean).powi(2))
            .sum::<f64>()
            / accuracies.len() as f64;
        per_budget.push(json!({
            "budget": budget,
            "train_rows": trained_rows,
            "seeds": SEEDS,
            "accuracy_mean": mean,
            "accuracy_std": variance.sqrt(),
            "accuracy_per_seed": accuracies,
            "per_level": per_level_total.into_iter().map(|(level, values)| {
                (level, json!({
                    "mean": values.iter().sum::<f64>() / values.len() as f64,
                    "values": values,
                }))
            }).collect::<BTreeMap<_, _>>(),
        }));
    }
    let model = full_model.expect("full-budget model is trained");
    let model_classes: BTreeSet<String> = model.classes.iter().cloned().collect();
    let eval_rows: Vec<&Row> = eval_all
        .iter()
        .copied()
        .filter(|row| row.is_covered(&model_classes))
        .collect();
    let predictions = predict_all(&model, &eval_rows, 0.0, true);
    let overall = level_metrics(&eval_rows, &predictions);

    // Baseline comparison: the same classifier, same rows, without concept
    // expansion. The delta is the measured contribution of the lexicon, not a
    // claim about the model family.
    let (plain, _) = train(rows, 1.0, SEEDS[0], false);
    let plain_predictions = predict_all(&plain, &eval_rows, 0.0, false);
    let plain_overall = level_metrics(&eval_rows, &plain_predictions);
    let expanded_levels = by_level(&model, &eval_rows, 0.0, true);
    let plain_levels = by_level(&plain, &eval_rows, 0.0, false);
    let mut per_level_delta = BTreeMap::new();
    for (level, expanded) in &expanded_levels {
        if let Some(base) = plain_levels.get(level) {
            per_level_delta.insert(
                level.clone(),
                json!({
                    "without_expansion": base.accuracy,
                    "with_expansion": expanded.accuracy,
                    "delta": expanded.accuracy - base.accuracy,
                }),
            );
        }
    }

    Ok((
        json!({
            "generated_at": now_iso8601(),
            "capability": "closed-set intent classification on the controlled suite",
            "classifier": "SparseLinearClassifier (word uni+bigram tf-idf, multinomial logistic regression)",
            "classes": classes.len(),
            "suite": suite_summary(rows),
            "learning_curve": per_budget,
            "full_budget_overall": overall,
            "concept_expansion": {
                "without_expansion_accuracy": plain_overall.accuracy,
                "with_expansion_accuracy": overall.accuracy,
                "delta": overall.accuracy - plain_overall.accuracy,
                "per_level": per_level_delta,
                "mechanism": "alr_models::concept_lexicon::expanded_tokens appends `concept_<name>` tokens to both training and inference text",
            },
            "limitations": [
                "the suite is authored synthetic text, so absolute numbers are not natural-distribution accuracy",
                "the evaluation templates are deliberately disjoint from the training templates, which makes the ceilings low",
                "only the controlled suite is used; no protected final partition is read",
            ],
        }),
        model,
    ))
}

fn learning_curves(rows: &[&Row]) -> Value {
    let mut curves = Vec::new();
    for language in ["en", "pt-BR"] {
        let lang_rows: Vec<&Row> = rows
            .iter()
            .copied()
            .filter(|r| r.language == language)
            .collect();
        let mut points = Vec::new();
        for budget in [0.1, 0.25, 0.5, 1.0] {
            let (model, take) = train(&lang_rows, budget, SEEDS[0], true);
            let eval_rows: Vec<&Row> = lang_rows
                .iter()
                .copied()
                .filter(|r| r.split == "eval")
                .collect();
            let predictions = predict_all(&model, &eval_rows, 0.0, true);
            let metrics = level_metrics(&eval_rows, &predictions);
            points.push(json!({
                "budget": budget,
                "train_rows": take,
                "eval_rows": metrics.rows,
                "accuracy": metrics.accuracy,
                "mean_confidence": metrics.mean_confidence,
            }));
        }
        curves.push(json!({"language": language, "points": points}));
    }
    json!({
        "generated_at": now_iso8601(),
        "metric": "closed-set accuracy on covered evaluation rows",
        "seed": SEEDS[0],
        "curves": curves,
        "note": "budgets are deterministic strided subsamples of the family-balanced train split",
    })
}

fn generalization(rows: &[&Row], model: &SparseLinearClassifier) -> Value {
    let mut per_level = BTreeMap::new();
    for language in ["en", "pt-BR"] {
        let lang_rows: Vec<&Row> = rows
            .iter()
            .copied()
            .filter(|r| r.language == language)
            .collect();
        let eval_rows: Vec<&Row> = lang_rows
            .iter()
            .copied()
            .filter(|r| r.split == "eval")
            .collect();
        // Levels whose label the closed-set model never saw have no correct
        // answer here; they are measured through abstention in cross-domain
        // transfer, not folded into accuracy.
        let model_classes: BTreeSet<String> = model.classes.iter().cloned().collect();
        let eval_rows: Vec<&Row> = eval_rows
            .iter()
            .copied()
            .filter(|row| row.is_covered(&model_classes))
            .collect();
        let levels = by_level(model, &eval_rows, 0.0, true);
        let mut phenomena: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for (level, metrics) in &levels {
            let group: Vec<&Row> = eval_rows
                .iter()
                .copied()
                .filter(|r| &r.level == level)
                .collect();
            let predictions = predict_all(model, &group, 0.0, true);
            for (row, (label, _, _)) in group.iter().zip(predictions.iter()) {
                for phenomenon in &row.phenomena {
                    let slot = phenomena.entry(phenomenon.clone()).or_default();
                    slot.0 += 1;
                    if label == &row.label {
                        slot.1 += 1;
                    }
                }
            }
            per_level.insert(
                format!("{language}|{level}"),
                json!({
                    "rows": metrics.rows,
                    "accuracy": metrics.accuracy,
                    "mean_confidence": metrics.mean_confidence,
                }),
            );
        }
        per_level.insert(
            format!("{language}|phenomena"),
            json!(phenomena
                .into_iter()
                .map(|(name, (total, correct))| {
                    (
                        name,
                        json!({"rows": total, "correct": correct, "accuracy": correct as f64 / total as f64})
                    )
                })
                .collect::<BTreeMap<_, _>>()),
        );
    }
    json!({
        "generated_at": now_iso8601(),
        "model": "full-budget bilingual classifier",
        "per_level": per_level,
        "levels": {
            "G0": "exact training template with a different number",
            "G1": "near duplicate (spacing/typo)",
            "G2": "unseen lexical variation (synonyms, abbreviations)",
            "G3": "unseen semantic paraphrase",
            "G4": "unseen entity and vocabulary",
            "G5": "candidate description never seen (measured by dynamic choice, which is training-free)",
            "G6": "unseen class (held-out family)",
            "G7": "unseen domain (held-out domain)",
            "G8": "cross-language",
        },
        "honesty": "levels whose label is absent from the closed-set classifier are reported under cross-domain transfer with abstention metrics, not folded into accuracy",
    })
}

fn cross_language(rows: &[&Row]) -> Value {
    let mut results = Vec::new();
    let settings = [
        ("en_only", vec!["en"], vec!["pt-BR"]),
        ("pt_only", vec!["pt-BR"], vec!["en"]),
        ("both", vec!["en", "pt-BR"], vec!["en", "pt-BR"]),
    ];
    for (name, train_languages, eval_languages) in settings {
        let train_rows: Vec<&Row> = rows
            .iter()
            .copied()
            .filter(|r| train_languages.contains(&r.language.as_str()))
            .collect();
        let (model, take) = train(&train_rows, 1.0, SEEDS[0], true);
        let classes = model.classes.iter().cloned().collect::<BTreeSet<_>>();
        let mut per_language = Vec::new();
        for language in &eval_languages {
            let eval_rows: Vec<&Row> = rows
                .iter()
                .copied()
                .filter(|r| r.split == "eval" && r.language == *language && r.is_covered(&classes))
                .collect();
            let predictions = predict_all(&model, &eval_rows, 0.0, true);
            let metrics = level_metrics(&eval_rows, &predictions);
            per_language.push(json!({
                "language": language,
                "rows": metrics.rows,
                "accuracy": metrics.accuracy,
                "mean_confidence": metrics.mean_confidence,
            }));
        }
        results.push(json!({
            "setting": name,
            "train_languages": train_languages,
            "train_rows": take,
            "eval": per_language,
        }));
    }
    json!({
        "generated_at": now_iso8601(),
        "direction": "train on one language, evaluate on the other without target-language examples",
        "results": results,
        "note": "the suite's EN and PT-BR templates are separate authored paraphrases, so this measures transfer of the concept lexicon and shared vocabulary, not translation quality",
    })
}

fn cross_domain(rows: &[&Row], verifier: &CompactVerifier) -> Value {
    // Train on the three operational domains, then ask the runtime about the
    // held-out travel domain it has never seen.
    let train_rows: Vec<&Row> = rows
        .iter()
        .copied()
        .filter(|r| r.split == "train" && r.domain != "travel")
        .collect();
    let (model, take) = train(&train_rows, 1.0, SEEDS[0], true);
    let classes = model.classes.iter().cloned().collect::<BTreeSet<_>>();
    let unseen_rows: Vec<&Row> = rows
        .iter()
        .copied()
        .filter(|r| r.split == "eval" && !r.is_covered(&classes))
        .collect();
    let predictions = predict_all(&model, &unseen_rows, 0.0, true);
    let forced = level_metrics(&unseen_rows, &predictions);

    // With the dynamic path, an unseen class should produce an abstention rather
    // than a confident wrong label, because its description is not in the set.
    let engine = JevTypedJudgeEngine::new();
    let options = DynamicChoiceOptions::default();
    let mut abstained = 0;
    let mut wrong = 0;
    for row in &unseen_rows {
        let mut criteria = serde_json::Map::new();
        for family in seen_families(rows) {
            if let Some(description) = description_of(rows, &family, &row.language) {
                criteria.insert(family, json!(description));
            }
        }
        let question = JevQuestionInput {
            r#type: "choice".to_string(),
            instructions: None,
            proposition: None,
            criteria: Some(Value::Object(criteria)),
            threshold: None,
        };
        let outcome = engine
            .evaluate_dynamic_choice_verified(&row.text, &question, verifier, &options)
            .expect("dynamic choice");
        if outcome.abstained {
            abstained += 1;
        } else {
            wrong += 1;
        }
    }
    json!({
        "generated_at": now_iso8601(),
        "setup": "classifier and candidate set trained on banking, ecommerce, software and support; travel rows are never trained",
        "train_rows": take,
        "held_out_domain": "travel",
        "unseen_rows": unseen_rows.len(),
        "closed_set_classifier": {
            "rows": forced.rows,
            "accuracy_relabelled_top1": 0.0,
            "note": "every answer is wrong by construction: the true labels are not in the model",
            "mean_confidence": forced.mean_confidence,
        },
        "dynamic_path": {
            "rows": unseen_rows.len(),
            "abstained": abstained,
            "abstention_rate": abstained as f64 / unseen_rows.len().max(1) as f64,
            "answered_outside_set": wrong,
        },
        "interpretation": "cross-domain transfer is only defensible through abstention here: the closed-set model assigns its nearest known label, the description-driven path declines",
    })
}

fn seen_families(rows: &[&Row]) -> BTreeSet<String> {
    rows.iter()
        .filter(|r| r.split == "train")
        .map(|r| r.family.clone())
        .collect()
}

fn description_of(rows: &[&Row], family: &str, language: &str) -> Option<String> {
    rows.iter()
        .find(|r| r.family == family && r.language == language && !r.description.is_empty())
        .map(|r| r.description.clone())
}

#[derive(Default, Clone, Copy)]
struct ChoiceTally {
    covered: usize,
    correct: usize,
    covered_abstained: usize,
    uncovered: usize,
    uncovered_abstained: usize,
    adversarial: usize,
    adversarial_correct: usize,
}

fn dynamic_choice(rows: &[&Row], verifier: &CompactVerifier) -> Value {
    let engine = JevTypedJudgeEngine::new();
    let options = DynamicChoiceOptions::default();
    let families = seen_families(rows);
    let mut per_language = Vec::new();
    let mut order_invariant = 0usize;
    let mut identifier_invariant = 0usize;
    let mut invariance_checks = 0usize;
    let mut latencies: Vec<f64> = Vec::new();

    for language in ["en", "pt-BR"] {
        let eval_rows: Vec<&Row> = rows
            .iter()
            .copied()
            .filter(|r| r.split == "eval" && r.language == language)
            .collect();
        let mut plain_tally = ChoiceTally::default();
        let mut verified_tally = ChoiceTally::default();
        let mut abstentions = Vec::new();
        for row in &eval_rows {
            let mut criteria = serde_json::Map::new();
            for family in &families {
                if let Some(description) = description_of(rows, family, language) {
                    criteria.insert(family.clone(), json!(description));
                }
            }
            let question = JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: None,
                proposition: None,
                criteria: Some(Value::Object(criteria.clone())),
                threshold: None,
            };
            let started = Instant::now();
            let plain = engine
                .evaluate_dynamic_choice(&row.text, &question, &options)
                .expect("dynamic choice");
            latencies.push(started.elapsed().as_secs_f64() * 1e6);
            let verified = engine
                .evaluate_dynamic_choice_verified(&row.text, &question, verifier, &options)
                .expect("verified dynamic choice");

            let covered = families.contains(&row.label);
            let adversarial = row.level == "A" && covered;
            for (tally, outcome) in [(&mut plain_tally, &plain), (&mut verified_tally, &verified)] {
                if adversarial {
                    tally.adversarial += 1;
                    if outcome.choice.as_deref() == Some(row.label.as_str()) {
                        tally.adversarial_correct += 1;
                    }
                }
                if covered {
                    tally.covered += 1;
                    if outcome.abstained {
                        tally.covered_abstained += 1;
                    } else if outcome.choice.as_deref() == Some(row.label.as_str()) {
                        tally.correct += 1;
                    }
                } else {
                    tally.uncovered += 1;
                    if outcome.abstained {
                        tally.uncovered_abstained += 1;
                    }
                }
            }
            if !covered && !plain.abstained {
                abstentions.push(json!({
                    "id": row.id,
                    "level": row.level,
                    "expected": "abstain (label not in candidate set)",
                    "chose": plain.choice,
                }));
            }

            // Invariances are checked on a sample so the artifact stays small.
            // Both sides are computed without the verifier: mixing the two would
            // compare different scorers and call the difference a violation.
            if invariance_checks < 40 {
                invariance_checks += 1;
                let mut flipped = serde_json::Map::new();
                for (key, value) in criteria.clone().into_iter().rev() {
                    flipped.insert(key, value);
                }
                let reversed_question = JevQuestionInput {
                    r#type: "choice".to_string(),
                    instructions: None,
                    proposition: None,
                    criteria: Some(Value::Object(flipped)),
                    threshold: None,
                };
                let reversed = engine
                    .evaluate_dynamic_choice(&row.text, &reversed_question, &options)
                    .expect("reversed choice");
                let base_order: Vec<&str> =
                    plain.ranking.iter().map(|c| c.label.as_str()).collect();
                let reversed_order: Vec<&str> =
                    reversed.ranking.iter().map(|c| c.label.as_str()).collect();
                if base_order == reversed_order {
                    order_invariant += 1;
                }

                let mut renamed = serde_json::Map::new();
                for (index, family) in families.iter().enumerate() {
                    if let Some(description) = description_of(rows, family, language) {
                        renamed.insert(format!("id-{index:02}"), json!(description));
                    }
                }
                let renamed_question = JevQuestionInput {
                    r#type: "choice".to_string(),
                    instructions: None,
                    proposition: None,
                    criteria: Some(Value::Object(renamed)),
                    threshold: None,
                };
                let renamed_outcome = engine
                    .evaluate_dynamic_choice(&row.text, &renamed_question, &options)
                    .expect("renamed choice");
                let left: Vec<f64> = plain.ranking.iter().map(|c| c.score).collect();
                let right: Vec<f64> = renamed_outcome.ranking.iter().map(|c| c.score).collect();
                if left.len() == right.len()
                    && left
                        .iter()
                        .zip(right.iter())
                        .all(|(a, b)| (a - b).abs() < 1e-12)
                {
                    identifier_invariant += 1;
                }
            }
        }
        per_language.push(json!({
            "language": language,
            "candidates": families.len(),
            "without_verifier": {
                "covered_rows": plain_tally.covered,
                "covered_accuracy": plain_tally.correct as f64 / plain_tally.covered.max(1) as f64,
                "covered_abstentions": plain_tally.covered_abstained,
                "uncovered_rows": plain_tally.uncovered,
                "uncovered_abstention_rate": plain_tally.uncovered_abstained as f64 / plain_tally.uncovered.max(1) as f64,
                "adversarial_rows": plain_tally.adversarial,
                "adversarial_accuracy": plain_tally.adversarial_correct as f64 / plain_tally.adversarial.max(1) as f64,
            },
            "with_verifier": {
                "covered_rows": verified_tally.covered,
                "covered_accuracy": verified_tally.correct as f64 / verified_tally.covered.max(1) as f64,
                "covered_abstentions": verified_tally.covered_abstained,
                "uncovered_rows": verified_tally.uncovered,
                "uncovered_abstention_rate": verified_tally.uncovered_abstained as f64 / verified_tally.uncovered.max(1) as f64,
                "adversarial_rows": verified_tally.adversarial,
                "adversarial_accuracy": verified_tally.adversarial_correct as f64 / verified_tally.adversarial.max(1) as f64,
            },
            "abstention_examples": abstentions.iter().take(6).collect::<Vec<_>>(),
        }));
    }

    // Duplicate descriptions must be reported, not silently tie-broken.
    let duplicates = engine
        .evaluate_dynamic_choice(
            "my card was blocked",
            &JevQuestionInput {
                r#type: "choice".to_string(),
                instructions: None,
                proposition: None,
                criteria: Some(json!({
                    "a": "a card that cannot be used",
                    "b": "a card that cannot be used",
                    "c": "a refund that never arrived",
                })),
                threshold: None,
            },
            &options,
        )
        .expect("duplicate choice");

    let covered_accuracy = |key: &str| -> f64 {
        let values: Vec<f64> = per_language
            .iter()
            .filter_map(|language| language[key]["covered_accuracy"].as_f64())
            .collect();
        values.iter().sum::<f64>() / values.len().max(1) as f64
    };
    latencies.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    json!({
        "generated_at": now_iso8601(),
        "engine": "JevTypedJudgeEngine::evaluate_dynamic_choice (and the verified variant)",
        "candidate_descriptions": "unseen at any training step: the module never fits on descriptions",
        "per_language": per_language,
        "invariance": {
            "checks": invariance_checks,
            "order_invariant": order_invariant,
            "identifier_invariant": identifier_invariant,
            "order_invariance_rate": order_invariant as f64 / invariance_checks.max(1) as f64,
            "identifier_invariance_rate": identifier_invariant as f64 / invariance_checks.max(1) as f64,
        },
        "verifier_ablation": {
            "covered_accuracy_without_verifier": covered_accuracy("without_verifier"),
            "covered_accuracy_with_verifier": covered_accuracy("with_verifier"),
            "note": "the compact verifier was trained on intent text vs family descriptions and did not transfer to short judgement descriptions; see v8.6-compact-verifier.json",
        },
        "duplicate_descriptions": {
            "reported": duplicates.duplicate_descriptions,
            "answer_without_tie_break": duplicates.choice,
        },
        "latency_us": {
            "p50": percentile(&latencies, 50.0),
            "p95": percentile(&latencies, 95.0),
            "p99": percentile(&latencies, 99.0),
            "samples": latencies.len(),
        },
    })
}

/// Graded statements authored with a known severity level, used to measure the
/// ordinal quality of `Score` (nothing here is fitted).
const GRADED: [(&str, &str, f64); 24] = [
    (
        "en",
        "nothing changed for the customer, the request completed normally",
        0.0,
    ),
    ("en", "the operation finished with no side effects", 0.0),
    ("en", "no impact was observed on any customer", 0.0),
    ("en", "a retry fixed the failed payment immediately", 1.0),
    (
        "en",
        "the customer was slightly delayed but finished the flow",
        1.0,
    ),
    (
        "en",
        "one page needed a refresh, everything else worked",
        1.0,
    ),
    (
        "en",
        "responses are slower and some customers notice the delay",
        2.0,
    ),
    ("en", "part of the checkout flow fails intermittently", 2.0),
    (
        "en",
        "the customer lost a discount but completed the order",
        2.0,
    ),
    (
        "en",
        "the checkout is blocked and orders cannot be placed",
        3.0,
    ),
    ("en", "a whole region cannot authenticate for hours", 3.0),
    ("en", "the refund process is broken and money is stuck", 3.0),
    (
        "en",
        "all customer data was exposed and payments were lost",
        4.0,
    ),
    ("en", "total outage, nobody can use the product at all", 4.0),
    (
        "en",
        "the account was drained and the customer has no access",
        4.0,
    ),
    (
        "pt-BR",
        "nada mudou para o cliente, a solicitacao terminou normalmente", // i18n-exempt: Portuguese semantic-evaluation input fixture
        0.0,
    ),
    ("pt-BR", "a operacao terminou sem efeitos colaterais", 0.0),
    (
        "pt-BR",
        "uma nova tentativa resolveu o pagamento na hora", // i18n-exempt: Portuguese semantic-evaluation input fixture
        1.0,
    ),
    (
        "pt-BR",
        "o cliente atrasou um pouco mas concluiu o fluxo", // i18n-exempt: Portuguese semantic-evaluation input fixture
        1.0,
    ),
    (
        "pt-BR",
        "as respostas estao mais lentas e alguns clientes notam", // i18n-exempt: Portuguese semantic-evaluation input fixture
        2.0,
    ),
    (
        "pt-BR",
        "o checkout esta bloqueado e nao da para fechar pedidos", // i18n-exempt: Portuguese semantic-evaluation input fixture
        3.0,
    ),
    (
        "pt-BR",
        "todos os dados de clientes foram expostos e pagamentos se perderam", // i18n-exempt: Portuguese semantic-evaluation input fixture
        4.0,
    ),
    ("pt-BR", "queda total, ninguem consegue usar o produto", 4.0), // i18n-exempt: Portuguese semantic-evaluation input fixture
    (
        "pt-BR",
        "a conta foi esvaziada e o cliente perdeu o acesso", // i18n-exempt: Portuguese semantic-evaluation input fixture
        4.0,
    ),
];

fn dynamic_score() -> Value {
    let rubric = json!([
        "no impact on the customer",
        "minor inconvenience with a workaround",
        "degraded service with partial loss",
        "major disruption, the task cannot be completed",
        "total outage or financial and data loss",
    ]);
    let parsed = parse_rubric(&rubric).expect("rubric parses");
    let mut predictions = Vec::new();
    let mut gold = Vec::new();
    let mut per_language: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    let mut monotone = 0usize;
    let mut rows = 0usize;
    let mut latencies = Vec::new();
    let mut row_records = Vec::new();
    for (language, text, level) in GRADED {
        let started = Instant::now();
        let outcome = rubric_score(text, &parsed);
        latencies.push(started.elapsed().as_secs_f64() * 1e6);
        row_records.push(json!({
            "text": text,
            "language": language,
            "gold": level,
            "score": outcome.score,
            "level": outcome.level,
            "abstained": outcome.abstained,
            "reason": outcome.reason,
            "confidence": outcome.confidence,
        }));
        rows += 1;
        if outcome.monotone {
            monotone += 1;
        }
        predictions.push((outcome.score, outcome.abstained));
        gold.push(level);
        let slot = per_language.entry(language.to_string()).or_insert((0, 0.0));
        slot.0 += 1;
        if (outcome.score - level).abs() < 0.5 {
            slot.1 += 1.0;
        }
    }
    let metrics = ordinal_metrics(&predictions, &gold, 1.0);

    // Range invariance: `0..4` and `0..100` describe the same judgement.
    let wide = parse_rubric(&json!({
        "levels": [
            "no impact on the customer",
            "minor inconvenience with a workaround",
            "degraded service with partial loss",
            "major disruption, the task cannot be completed",
            "total outage or financial and data loss",
        ],
        "min": 0, "max": 100, "direction": "ascending"
    }))
    .expect("wide rubric");
    let mut max_normalized_gap: f64 = 0.0;
    for (_, text, _) in GRADED {
        let narrow = rubric_score(text, &parsed);
        let broad = rubric_score(text, &wide);
        max_normalized_gap = max_normalized_gap.max((narrow.normalized - broad.normalized).abs());
    }

    // Descending direction with reversed levels must mean the same thing.
    let descending = parse_rubric(&json!({
        "levels": [
            "total outage or financial and data loss",
            "major disruption, the task cannot be completed",
            "degraded service with partial loss",
            "minor inconvenience with a workaround",
            "no impact on the customer",
        ],
        "min": 0, "max": 4, "direction": "descending"
    }))
    .expect("descending rubric");
    let mut max_direction_gap: f64 = 0.0;
    let mut direction_gaps = Vec::new();
    for (_, text, _) in GRADED {
        let ascending = rubric_score(text, &parsed);
        let reversed = rubric_score(text, &descending);
        let gap = (ascending.score - reversed.score).abs();
        if gap > 1e-9 {
            direction_gaps.push(
                json!({"text": text, "ascending": ascending.score, "descending": reversed.score}),
            );
        }
        max_direction_gap = max_direction_gap.max(gap);
    }

    let abstain = rubric_score("zzz qqq", &parsed);
    latencies.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    json!({
        "generated_at": now_iso8601(),
        "rubric": rubric,
        "ordinal_quality": {
            "rows": metrics.rows,
            "mae": metrics.mae,
            "rmse": metrics.rmse,
            "spearman": metrics.spearman,
            "kendall": metrics.kendall,
            "exact": metrics.exact,
            "tolerance_agreement": metrics.tolerance_agreement,
            "tolerance": 1.0,
            "abstentions": metrics.abstentions,
        },
        "per_language_exact_within_one_level": per_language
            .into_iter()
            .map(|(language, (total, hits))| (language, json!({"rows": total, "within_one_level": hits / total as f64})))
            .collect::<BTreeMap<_, _>>(),
        "monotonicity": {
            "rows": rows,
            "monotone_rows": monotone,
            "rate": monotone as f64 / rows.max(1) as f64,
            "violations": metrics.monotone_violations,
        },
        "invariance": {
            "range_max_normalized_gap": max_normalized_gap,
            "range_invariant": max_normalized_gap < 1e-9,
            "direction_max_score_gap": max_direction_gap,
            "direction_invariant": max_direction_gap < 1e-9,
            "direction_rows_differing": direction_gaps,
        },
        "abstention": {
            "input": "zzz qqq",
            "abstained": abstain.abstained,
            "reason": abstain.reason,
            "interval_80": abstain.interval_80,
        },
        "latency_us": {
            "p50": percentile(&latencies, 50.0),
            "p95": percentile(&latencies, 95.0),
            "samples": latencies.len(),
        },
        "rows": row_records,
        "note": "the graded statements are authored with their level as part of the fixture; nothing is fitted, so this measures the rubric projection, not a learned scorer",
    })
}

fn dynamic_noul() -> Value {
    let engine = JevTypedJudgeEngine::new();
    let cases = [
        (
            "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
            "was the parcel delivered?",
            "false",
            ["negation"].as_slice(),
        ),
        (
            "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
            "was the parcel delivered on time?",
            "false",
            ["negation", "temporal"].as_slice(),
        ),
        (
            "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
            "was the address wrong?",
            "conflicting_evidence",
            ["contradiction"].as_slice(),
        ),
        (
            "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
            "did the customer pay for express shipping?",
            "unknown",
            ["missing_context"].as_slice(),
        ),
        (
            "The payment was approved. No duplicate charge exists on the statement.",
            "was there a duplicate charge?",
            "false",
            ["negation"].as_slice(),
        ),
        (
            "The payment was approved. No duplicate charge exists on the statement.",
            "was the payment approved?",
            "true",
            ["positive"].as_slice(),
        ),
        (
            "The refund was never issued and the customer is still waiting.",
            "was the refund issued?",
            "false",
            ["negation"].as_slice(),
        ),
        (
            "The refund was never issued and the customer is still waiting.",
            "is the customer waiting for a refund?",
            "true",
            ["positive", "indirect"].as_slice(),
        ),
        (
            "If the parcel does not arrive by friday the customer will ask for a refund.",
            "did the parcel arrive?",
            "unknown",
            ["conditional", "hypothetical"].as_slice(),
        ),
        (
            "The agent wrote: \"the card was blocked\" and asked for a callback.",
            "was the card blocked?",
            "true",
            ["quoted_speech"].as_slice(),
        ),
        (
            "The card was not unblocked, so the customer still cannot pay.",
            "can the customer pay?",
            "false",
            ["double_negation"].as_slice(),
        ),
        (
            "Nothing was refunded and the charge was not reversed either.",
            "was the charge reversed?",
            "false",
            ["double_negation", "negation_scope"].as_slice(),
        ),
    ];
    let mut per_case = Vec::new();
    let mut agreement = 0usize;
    let mut per_phenomenon: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut states: BTreeMap<String, usize> = BTreeMap::new();
    for (state, proposition, expected, phenomena) in cases {
        let question = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: None,
            proposition: Some(proposition.to_string()),
            criteria: None,
            threshold: None,
        };
        let assessment = engine.evaluate_dynamic_noul(state, &question);
        let observed = match assessment.decision_state() {
            alr_models::jev_playground::NoulDecisionState::True => "true",
            alr_models::jev_playground::NoulDecisionState::False => "false",
            alr_models::jev_playground::NoulDecisionState::Unknown => "unknown",
            alr_models::jev_playground::NoulDecisionState::ConflictingEvidence => {
                "conflicting_evidence"
            }
        }
        .to_string();
        *states.entry(observed.clone()).or_default() += 1;
        let ok = observed == expected;
        if ok {
            agreement += 1;
        }
        for phenomenon in phenomena {
            let slot = per_phenomenon.entry((*phenomenon).to_string()).or_default();
            slot.0 += 1;
            if ok {
                slot.1 += 1;
            }
        }
        per_case.push(json!({
            "state": state,
            "proposition": proposition,
            "expected": expected,
            "observed": observed,
            "p_true": assessment.p_true,
            "evidence_state": assessment.evidence_state,
            "strategy": assessment.strategy,
            "agrees": ok,
            "phenomena": phenomena,
        }));
    }
    json!({
        "generated_at": now_iso8601(),
        "engine": "JevTypedJudgeEngine::evaluate_dynamic_noul (four distinct decision states)",
        "cases": per_case,
        "agreement": agreement as f64 / cases.len() as f64,
        "cases_total": cases.len(),
        "cases_agreeing": agreement,
        "decision_state_distribution": states,
        "per_phenomenon": per_phenomenon
            .into_iter()
            .map(|(name, (total, hits))| (name, json!({"cases": total, "agrees": hits})))
            .collect::<BTreeMap<_, _>>(),
        "note": "the proposition set is authored with its expected state; an 'unknown' answer to a question the text does not settle is correct behaviour, not a miss",
    })
}

fn build_verifier(rows: &[&Row]) -> CompactVerifier {
    let families = seen_families(rows);
    let family_list: Vec<String> = families.iter().cloned().collect();
    let mut pairs = Vec::new();
    for row in rows.iter().filter(|r| r.split == "train") {
        if row.description.is_empty() {
            continue;
        }
        pairs.push(LabelledPair {
            query: row.text.clone(),
            candidate: row.description.clone(),
            positive: true,
        });
        for (offset, other) in family_list.iter().enumerate() {
            if other == &row.family {
                continue;
            }
            if offset % 4 != 0 {
                continue;
            }
            if let Some(description) = description_of(rows, other, &row.language) {
                pairs.push(LabelledPair {
                    query: row.text.clone(),
                    candidate: description,
                    positive: false,
                });
            }
        }
    }
    CompactVerifier::train(&pairs, &VerifierTrainConfig::default()).expect("verifier trains")
}

fn compact_verifier(rows: &[&Row], verifier: &CompactVerifier) -> Value {
    let families = seen_families(rows);
    let mut per_language = Vec::new();
    let mut positive_scores = Vec::new();
    let mut negative_scores = Vec::new();
    let mut correct = 0usize;
    let mut total = 0usize;
    for language in ["en", "pt-BR"] {
        let eval_rows: Vec<&Row> = rows
            .iter()
            .copied()
            .filter(|r| r.split == "eval" && r.language == language && families.contains(&r.family))
            .collect();
        let mut language_correct = 0usize;
        for row in &eval_rows {
            let mut best: Option<(String, f64)> = None;
            for family in &families {
                if let Some(description) = description_of(rows, family, language) {
                    let score = verifier.score(&row.text, &description);
                    if family == &row.family {
                        positive_scores.push(score);
                    } else if negative_scores.len() < 2_000 {
                        negative_scores.push(score);
                    }
                    if best.as_ref().map(|(_, s)| score > *s).unwrap_or(true) {
                        best = Some((family.clone(), score));
                    }
                }
            }
            total += 1;
            if best
                .map(|(family, _)| family == row.family)
                .unwrap_or(false)
            {
                correct += 1;
                language_correct += 1;
            }
        }
        per_language.push(json!({
            "language": language,
            "rows": eval_rows.len(),
            "verifier_only_accuracy": language_correct as f64 / eval_rows.len().max(1) as f64,
        }));
    }
    let mean = |values: &[f64]| values.iter().sum::<f64>() / values.len().max(1) as f64;
    json!({
        "generated_at": now_iso8601(),
        "training_pairs": "positives: train text vs own description; negatives: train text vs a strided sample of other descriptions",
        "size_bytes_estimate": verifier.weights().len(),
        "verifier_only": {
            "rows": total,
            "accuracy": correct as f64 / total.max(1) as f64,
            "per_language": per_language,
        },
        "score_separation": {
            "positive_mean": mean(&positive_scores),
            "negative_mean": mean(&negative_scores),
            "positives": positive_scores.len(),
            "negatives": negative_scores.len(),
        },
        "role": "the verifier is an additive signal inside dynamic choice; it cannot override a missing-candidate abstention",
    })
}

fn calibration(rows: &[&Row], model: &SparseLinearClassifier) -> Value {
    let eval_rows: Vec<&Row> = rows.iter().copied().filter(|r| r.split == "eval").collect();
    let predictions = predict_all(model, &eval_rows, 0.0, true);
    let observations: Vec<ConfidenceObservation> = eval_rows
        .iter()
        .zip(predictions.iter())
        .map(|(row, (label, confidence, _))| ConfidenceObservation {
            confidence: *confidence,
            correct: label == &row.label,
        })
        .collect();
    let (ece, bins) = expected_calibration_error(&observations, 10);
    let brier = observations
        .iter()
        .map(|obs| (obs.confidence - if obs.correct { 1.0 } else { 0.0 }).powi(2))
        .sum::<f64>()
        / observations.len().max(1) as f64;
    json!({
        "generated_at": now_iso8601(),
        "rows": observations.len(),
        "ece_10_bins": ece,
        "brier": brier,
        "bins": bins,
        "note": "calibration is measured on the controlled suite; it is not projected onto the production artefact calibration path",
    })
}

fn open_world(rows: &[&Row], model: &SparseLinearClassifier) -> Value {
    let eval_rows: Vec<&Row> = rows.iter().copied().filter(|r| r.split == "eval").collect();
    let classes: BTreeSet<String> = model.classes.iter().cloned().collect();
    let covered: Vec<&Row> = eval_rows
        .iter()
        .copied()
        .filter(|r| r.is_covered(&classes))
        .collect();
    let uncovered: Vec<&Row> = eval_rows
        .iter()
        .copied()
        .filter(|r| !r.is_covered(&classes))
        .collect();
    let mut points = Vec::new();
    for threshold in [0.0, 0.3, 0.4, 0.5, 0.6, 0.7] {
        let covered_predictions = predict_all(model, &covered, threshold, true);
        let uncovered_predictions = predict_all(model, &uncovered, threshold, true);
        let kept = covered_predictions
            .iter()
            .filter(|(_, _, abs)| !abs)
            .count();
        let correct = covered
            .iter()
            .zip(covered_predictions.iter())
            .filter(|(row, (label, _, abs))| !abs && label == &row.label)
            .count();
        let refused = uncovered_predictions
            .iter()
            .filter(|(_, _, abs)| *abs)
            .count();
        points.push(json!({
            "threshold": threshold,
            "covered_rows": covered.len(),
            "coverage": kept as f64 / covered.len().max(1) as f64,
            "selective_accuracy": correct as f64 / kept.max(1) as f64,
            "unseen_rows": uncovered.len(),
            "unseen_abstention_rate": refused as f64 / uncovered.len().max(1) as f64,
        }));
    }
    json!({
        "generated_at": now_iso8601(),
        "method": "confidence threshold on the closed-set classifier",
        "points": points,
        "unseen_labels": uncovered.iter().map(|r| r.label.clone()).collect::<BTreeSet<_>>(),
        "note": "an unseen label has no correct closed-set answer, so only abstention can be right for those rows",
    })
}

fn teacher_quality(rows: &[&Row], model: &SparseLinearClassifier) -> Value {
    let eval_rows: Vec<&Row> = rows.iter().copied().filter(|r| r.split == "eval").collect();
    let classes: BTreeSet<String> = model.classes.iter().cloned().collect();
    let covered: Vec<&Row> = eval_rows
        .iter()
        .copied()
        .filter(|r| r.is_covered(&classes))
        .collect();
    let mut points = Vec::new();
    for threshold in [0.3, 0.4, 0.5, 0.6, 0.7] {
        let predictions = predict_all(model, &covered, threshold, true);
        let local_only = covered
            .iter()
            .zip(predictions.iter())
            .filter(|(row, (label, _, abs))| !abs && label == &row.label)
            .count();
        let consulted = predictions.iter().filter(|(_, _, abs)| *abs).count();
        // Upper bound: assume the teacher is always right for the rows the local
        // model declines. This bounds the value of consultation, it does not
        // measure a teacher.
        let with_oracle_teacher = local_only + consulted;
        points.push(json!({
            "threshold": threshold,
            "rows": covered.len(),
            "local_only_accuracy": local_only as f64 / covered.len().max(1) as f64,
            "consultation_rate": consulted as f64 / covered.len().max(1) as f64,
            "accuracy_if_teacher_is_perfect": with_oracle_teacher as f64 / covered.len().max(1) as f64,
            "llm_calls_saved_vs_call_per_action": 1.0 - consulted as f64 / covered.len().max(1) as f64,
        }));
    }
    json!({
        "generated_at": now_iso8601(),
        "measured": "local accuracy, teacher consultation rate, and the accuracy ceiling if every consultation were answered correctly",
        "points": points,
        "not_measured": {
            "real_teacher_quality": "no authorized external provider credential is available on this host, so no external teacher was executed",
            "teacher_cost": "no paid API call was made",
        },
        "governance": "a teacher answer is untrusted candidate data; it cannot activate knowledge, and it never counts as validation",
    })
}

fn runtime_performance(
    rows: &[&Row],
    model: &SparseLinearClassifier,
    verifier: &CompactVerifier,
) -> Value {
    let eval_rows: Vec<&Row> = rows.iter().copied().filter(|r| r.split == "eval").collect();
    let mut classify = Vec::new();
    for _ in 0..3 {
        for row in &eval_rows {
            let started = Instant::now();
            let _ = model.predict(&expand_text(&row.text));
            classify.push(started.elapsed().as_secs_f64() * 1e6);
        }
    }
    classify.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut verify = Vec::new();
    for row in eval_rows.iter().take(200) {
        let started = Instant::now();
        for family in seen_families(rows).iter().take(6) {
            if let Some(description) = description_of(rows, family, &row.language) {
                let _ = verifier.score(&row.text, &description);
            }
        }
        verify.push(started.elapsed().as_secs_f64() * 1e6);
    }
    verify.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    json!({
        "generated_at": now_iso8601(),
        "host": std::env::consts::OS,
        "profile": "debug example binary, single thread",
        "classify_us": {
            "samples": classify.len(),
            "p50": percentile(&classify, 50.0),
            "p95": percentile(&classify, 95.0),
            "p99": percentile(&classify, 99.0),
        },
        "verifier_6_candidates_us": {
            "samples": verify.len(),
            "p50": percentile(&verify, 50.0),
            "p95": percentile(&verify, 95.0),
            "p99": percentile(&verify, 99.0),
        },
        "note": "debug build; release numbers for the serving path are measured separately by the deployment benchmarks",
    })
}

fn regression(rows: &[&Row], choice: &Value, score: &Value, curves: &Value) -> Value {
    let mut checks = Vec::new();
    let mut check = |name: &str, passed: bool, detail: Value| {
        checks.push(json!({"check": name, "passed": passed, "detail": detail}));
    };
    let order_rate = choice["invariance"]["order_invariance_rate"]
        .as_f64()
        .unwrap_or(0.0);
    let identifier_rate = choice["invariance"]["identifier_invariance_rate"]
        .as_f64()
        .unwrap_or(0.0);
    check(
        "dynamic choice order invariance",
        order_rate >= 1.0 - 1e-12,
        json!(order_rate),
    );
    check(
        "dynamic choice identifier invariance",
        identifier_rate >= 1.0 - 1e-12,
        json!(identifier_rate),
    );
    check(
        "dynamic score range invariance",
        score["invariance"]["range_invariant"]
            .as_bool()
            .unwrap_or(false),
        score["invariance"]["range_max_normalized_gap"].clone(),
    );
    check(
        "dynamic score direction invariance",
        score["invariance"]["direction_invariant"]
            .as_bool()
            .unwrap_or(false),
        score["invariance"]["direction_max_score_gap"].clone(),
    );
    check(
        "dynamic score monotonicity",
        score["monotonicity"]["violations"].as_u64().unwrap_or(1) == 0,
        score["monotonicity"]["violations"].clone(),
    );

    // Learning curves must not be decreasing in budget by more than noise.
    let mut monotone = true;
    if let Some(entries) = curves["curves"].as_array() {
        for curve in entries {
            let points = curve["points"].as_array().cloned().unwrap_or_default();
            for pair in points.windows(2) {
                let left = pair[0]["accuracy"].as_f64().unwrap_or(0.0);
                let right = pair[1]["accuracy"].as_f64().unwrap_or(0.0);
                if right + 0.02 < left {
                    monotone = false;
                }
            }
        }
    }
    check(
        "learning curves non-decreasing within noise",
        monotone,
        json!(monotone),
    );

    let mut languages = BTreeMap::new();
    for row in rows {
        *languages.entry(row.language.clone()).or_insert(0usize) += 1;
    }
    let balanced = languages.values().min() == languages.values().max();
    check("suite language balance", balanced, json!(languages));

    let ids: BTreeSet<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    check(
        "suite ids unique",
        ids.len() == rows.len(),
        json!(ids.len()),
    );

    let train_templates: BTreeSet<&str> = rows
        .iter()
        .filter(|r| r.split == "train")
        .map(|r| r.text.as_str())
        .collect();
    let leaked = rows
        .iter()
        .filter(|r| r.split == "eval" && train_templates.contains(r.text.as_str()))
        .count();
    check(
        "train/eval template disjointness",
        leaked == 0,
        json!(leaked),
    );

    json!({
        "generated_at": now_iso8601(),
        "checks": checks,
        "passed": checks.iter().filter(|c| c["passed"].as_bool().unwrap_or(false)).count(),
        "total": checks.len(),
    })
}

fn manifest() -> Value {
    let mut files = Vec::new();
    if let Ok(entries) = std::fs::read_dir(AUDIT) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if !name.starts_with("v8.6") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(&path) {
                files.push(json!({
                    "file": name,
                    "bytes": bytes.len(),
                    "sha256": sha256_hex(&bytes),
                }));
            }
        }
    }
    let mut suite_files = Vec::new();
    for name in ["bilingual_suite.jsonl", "suite_summary.json"] {
        let path = Path::new("data/eval/v8.6").join(name);
        if let Ok(bytes) = std::fs::read(&path) {
            suite_files.push(json!({
                "file": format!("data/eval/v8.6/{name}"),
                "bytes": bytes.len(),
                "sha256": sha256_hex(&bytes),
            }));
        }
    }
    files.sort_by(|a, b| a["file"].as_str().cmp(&b["file"].as_str()));
    json!({
        "generated_at": now_iso8601(),
        "audit_files": files,
        "suite_files": suite_files,
        "note": "this manifest is written last and lists the files present at that moment, including itself",
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rows = load_suite()?;
    let row_refs: Vec<&Row> = rows.iter().collect();
    let verifier = build_verifier(&row_refs);

    let (baseline, model) = capability_baseline(&row_refs)?;
    write_json("v8.6-capability-baseline.json", &baseline)?;

    let curves = learning_curves(&row_refs);
    write_json("v8.6-learning-curves.json", &curves)?;

    let generalization = generalization(&row_refs, &model);
    write_json("v8.6-generalization.json", &generalization)?;

    write_json(
        "v8.6-cross-language-transfer.json",
        &cross_language(&row_refs),
    )?;
    write_json(
        "v8.6-cross-domain-transfer.json",
        &cross_domain(&row_refs, &verifier),
    )?;

    let choice = dynamic_choice(&row_refs, &verifier);
    write_json("v8.6-dynamic-choice.json", &choice)?;

    let score = dynamic_score();
    write_json("v8.6-dynamic-score.json", &score)?;

    write_json("v8.6-dynamic-noul.json", &dynamic_noul())?;
    write_json(
        "v8.6-compact-verifier.json",
        &compact_verifier(&row_refs, &verifier),
    )?;
    write_json("v8.6-calibration.json", &calibration(&row_refs, &model))?;
    write_json("v8.6-open-world.json", &open_world(&row_refs, &model))?;
    write_json(
        "v8.6-teacher-quality.json",
        &teacher_quality(&row_refs, &model),
    )?;
    write_json(
        "v8.6-runtime-performance.json",
        &runtime_performance(&row_refs, &model, &verifier),
    )?;
    write_json(
        "v8.6-regression.json",
        &regression(&row_refs, &choice, &score, &curves),
    )?;
    write_json("v8.6-evidence-manifest.json", &manifest())?;

    println!(
        "v8.6 harness complete: {} suite rows, {} audit files",
        rows.len(),
        std::fs::read_dir(AUDIT)
            .map(|entries| entries
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("v8.6"))
                .count())
            .unwrap_or(0)
    );
    Ok(())
}
