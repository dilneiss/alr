//! Evaluation of the typed engine over a frozen split of the Kit-JEV catalog.
//!
//! This is the measurement harness used by the reports. It never modifies the
//! answer key and never writes to the catalog: it only records what the engine
//! answered and scores it with the metrics in `alr_models::cognitive`.
//!
//! The JSON it emits is the machine-readable evidence behind
//! `docs/reports/semantic-engine-evaluation.md` and `calibration-report.md`.

use crate::kit_jev::{KitApp, KitCatalog};
use crate::kit_split::{sha256_hex, Split};
use alr_models::cognitive::{
    brier_binary, brier_score, expected_calibration_error, high_confidence_errors, log_loss,
    ordinal_errors, risk_coverage, spearman, ConfidenceObservation, ConfusionMatrix,
    CoverageSummary, ReliabilityBin, RiskCoveragePoint,
};
use alr_models::jev_playground::{JevAnswerOutput, JevQuestionInput, JevTypedJudgeEngine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// One scored answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalRecord {
    pub app: String,
    pub category: String,
    pub question: String,
    pub primitive: String,
    pub expected: Value,
    pub predicted: Value,
    pub correct: bool,
    pub abstained: bool,
    pub confidence: f64,
    /// Confidence after the versioned calibrator, when one was applied. `None`
    /// means the raw score was used and no calibration claim is made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibrated_confidence: Option<f64>,
    pub probabilities: BTreeMap<String, f64>,
    pub error_kind: Option<String>,
    pub strategy: Option<String>,
    pub evidence_state: Option<String>,
    pub latency_micros: u128,
}

impl EvalRecord {
    /// Confidence used for reliability metrics: calibrated when available,
    /// otherwise the raw engine score.
    pub fn effective_confidence(&self) -> f64 {
        self.calibrated_confidence.unwrap_or(self.confidence)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrimitiveMetrics {
    pub primitive: String,
    pub summary: CoverageSummary,
    /// Score only: exact match against any accepted ordinal value.
    /// Unlike the historical one-level tolerance, this never rounds an
    /// uncommitted continuous prediction to manufacture an exact hit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_matches: Option<usize>,
    /// Score only: exact matches divided by all labeled Score checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exact_accuracy: Option<f64>,
    pub macro_f1: Option<f64>,
    pub balanced_accuracy: Option<f64>,
    pub brier: Option<f64>,
    pub log_loss: Option<f64>,
    /// Ordinal only: mean absolute error over the raw score.
    pub mae: Option<f64>,
    pub rmse: Option<f64>,
    pub bias: Option<f64>,
    pub spearman: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SplitEvaluation {
    pub split: String,
    pub apps: usize,
    pub questions: usize,
    pub checks: usize,
    pub summary: CoverageSummary,
    pub by_primitive: Vec<PrimitiveMetrics>,
    pub by_category: BTreeMap<String, CoverageSummary>,
    pub by_error_kind: BTreeMap<String, usize>,
    pub ece: f64,
    pub calibration_bins: Vec<ReliabilityBin>,
    pub high_confidence_errors: usize,
    pub high_confidence_total: usize,
    pub aurc: f64,
    pub risk_coverage: Vec<RiskCoveragePoint>,
    pub records_sha256: String,
}

impl SplitEvaluation {
    /// Arithmetic identities every evaluation must satisfy.
    ///
    /// ```text
    /// total    = correct + incorrect + abstained
    /// decided  = correct + incorrect
    /// coverage = decided / total
    /// selective_accuracy = correct / decided
    /// raw_agreement      = correct / total
    /// ```
    ///
    /// This exists because a previous round shipped a report with 1,287 decided
    /// and a README with 1,291: the two came from different runs. A report that
    /// fails these identities is not evidence.
    pub fn check_invariants(&self) -> Result<(), String> {
        let s = &self.summary;
        // `CoverageSummary` stores total/correct/abstained; incorrect is derived so
        // the identity below is the thing under test, not an assumption.
        let incorrect = s.total.saturating_sub(s.correct + s.abstained);
        if s.total != s.correct + incorrect + s.abstained {
            return Err(format!(
                "total {} != correct {} + incorrect {} + abstained {}",
                s.total, s.correct, incorrect, s.abstained
            ));
        }
        if s.decided != s.correct + incorrect {
            return Err(format!("decided {} != decided sum", s.decided));
        }
        let expected_coverage = if s.total == 0 {
            0.0
        } else {
            s.decided as f64 / s.total as f64
        };
        if (s.coverage - expected_coverage).abs() > 1e-9 {
            return Err(format!("coverage {} != {}", s.coverage, expected_coverage));
        }
        let expected_accuracy = if s.decided == 0 {
            0.0
        } else {
            s.correct as f64 / s.decided as f64
        };
        let reported_accuracy = s.accuracy_on_decided.unwrap_or(0.0);
        if (reported_accuracy - expected_accuracy).abs() > 1e-9 {
            return Err(format!(
                "accuracy {} != {}",
                reported_accuracy, expected_accuracy
            ));
        }
        let expected_raw = if s.total == 0 {
            0.0
        } else {
            s.correct as f64 / s.total as f64
        };
        if (s.raw_agreement - expected_raw).abs() > 1e-9 {
            return Err(format!(
                "raw agreement {} != {}",
                s.raw_agreement, expected_raw
            ));
        }
        // Per-primitive identities must agree with the global totals.
        let primitive_total: usize = self.by_primitive.iter().map(|p| p.summary.total).sum();
        if primitive_total != s.total {
            return Err(format!(
                "primitive totals {primitive_total} != global total {}",
                s.total
            ));
        }
        Ok(())
    }

    /// Compact JSON for reports and dashboards.
    pub fn to_json(&self, records: &[EvalRecord]) -> Value {
        json!({
            "split": self.split,
            "apps": self.apps,
            "questions": self.questions,
            "checks": self.checks,
            "summary": self.summary,
            "by_primitive": self.by_primitive,
            "by_category": self.by_category,
            "by_error_kind": self.by_error_kind,
            "calibration": {
                "ece": self.ece,
                "bins": self.calibration_bins,
                "high_confidence_errors": self.high_confidence_errors,
                "high_confidence_total": self.high_confidence_total,
            },
            "risk_coverage": {
                "aurc": self.aurc,
                "points": self.risk_coverage,
            },
            "records_sha256": self.records_sha256,
            "records": records,
        })
    }
}

/// Score for one expected value, mirroring the production comparison rules:
/// an array of acceptable answers, `Noul` exactly 0.5 is an abstention, and a
/// `Score` is correct within one level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Correct,
    Incorrect,
    Abstain,
}

pub fn compare(answer: &JevAnswerOutput, expected: &Value, primitive: &str) -> Outcome {
    if let Value::Array(options) = expected {
        let outcomes: Vec<Outcome> = options
            .iter()
            .map(|option| compare(answer, option, primitive))
            .collect();
        if outcomes.contains(&Outcome::Correct) {
            return Outcome::Correct;
        }
        if outcomes.contains(&Outcome::Abstain) {
            return Outcome::Abstain;
        }
        return Outcome::Incorrect;
    }
    match primitive {
        "choice" => {
            let Some(want) = expected.as_str().filter(|value| !value.is_empty()) else {
                return Outcome::Incorrect;
            };
            match answer {
                JevAnswerOutput::Choice { choice, .. } if choice == want => Outcome::Correct,
                _ => Outcome::Incorrect,
            }
        }
        "noul" => {
            let JevAnswerOutput::Noul { noul } = answer else {
                return Outcome::Incorrect;
            };
            if !noul.is_finite() || !(0.0..=1.0).contains(noul) {
                return Outcome::Incorrect;
            }
            let want = match expected {
                Value::Bool(value) => *value,
                Value::Number(value) if value.as_i64() == Some(0) => false,
                Value::Number(value) if value.as_i64() == Some(1) => true,
                _ => return Outcome::Incorrect,
            };
            if (*noul - 0.5).abs() < 1e-6 {
                return Outcome::Abstain;
            }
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
            match answer {
                JevAnswerOutput::Score { score, .. }
                    if score.is_finite()
                        && want.is_finite()
                        && ((*score as f64).round() - want).abs() <= 1.0 =>
                {
                    Outcome::Correct
                }
                _ => Outcome::Incorrect,
            }
        }
        _ => Outcome::Incorrect,
    }
}

fn confidence_of(answer: &JevAnswerOutput) -> f64 {
    match answer {
        JevAnswerOutput::Noul { noul } => (noul.max(1.0 - noul)).clamp(0.0, 1.0) as f64,
        JevAnswerOutput::Choice { confidence, .. } => *confidence as f64,
        JevAnswerOutput::Score { confidence, .. } => *confidence as f64,
    }
}

fn probabilities_of(answer: &JevAnswerOutput) -> BTreeMap<String, f64> {
    match answer {
        JevAnswerOutput::Noul { noul } => {
            let mut map = BTreeMap::new();
            map.insert("true".to_string(), *noul as f64);
            map.insert("false".to_string(), (1.0 - *noul) as f64);
            map
        }
        JevAnswerOutput::Choice { probabilities, .. } => {
            probabilities.iter().map(|(k, v)| (k.clone(), *v)).collect()
        }
        JevAnswerOutput::Score { probabilities, .. } => {
            probabilities.iter().map(|(k, v)| (k.clone(), *v)).collect()
        }
    }
}

fn predicted_of(answer: &JevAnswerOutput) -> Value {
    match answer {
        JevAnswerOutput::Noul { noul } => json!(*noul),
        JevAnswerOutput::Choice { choice, .. } => json!(choice),
        JevAnswerOutput::Score { score, .. } => json!(*score),
    }
}

/// Heuristic failure taxonomy. It is descriptive, not authoritative: a record can
/// have more than one plausible cause and only the first matching bucket is kept.
fn classify_error(
    outcome: Outcome,
    answer: &JevAnswerOutput,
    expected: &Value,
    question: &JevQuestionInput,
    target_text: &str,
) -> Option<String> {
    if outcome == Outcome::Correct {
        return None;
    }
    let bare = expected.is_array();
    if outcome == Outcome::Abstain {
        return Some(if bare {
            "abstention_multi_key".to_string()
        } else {
            "abstention_insufficient_evidence".to_string()
        });
    }
    let lower = target_text.to_lowercase();
    let has_negation = ["nao", "não", "nunca", "jamais", "nenhum", "nenhuma", "sem "] // i18n-exempt: Portuguese negation tokens used to parse localized input
        .iter()
        .any(|n| lower.contains(n));
    let numeric = question
        .instructions
        .as_deref()
        .map(|i| i.chars().any(|c| c.is_ascii_digit()))
        .unwrap_or(false);

    match (question.r#type.as_str(), answer) {
        ("noul", JevAnswerOutput::Noul { .. }) => {
            let want = expected
                .as_bool()
                .or_else(|| expected.as_i64().map(|n| n != 0))
                .unwrap_or(false);
            if want {
                Some(if has_negation {
                    "noul_negation_miss".to_string()
                } else {
                    "noul_false_negative".to_string()
                })
            } else {
                Some(if has_negation {
                    "noul_negation_false_positive".to_string()
                } else {
                    "noul_false_positive".to_string()
                })
            }
        }
        ("choice", JevAnswerOutput::Choice { choice, .. }) => {
            let fallback = ["outro", "other", "nenhuma", "none", "neutro", "indefinido"]; // i18n-exempt: localized fallback values accepted from input
            if fallback.contains(&choice.to_lowercase().as_str()) {
                Some("choice_fallback_selected".to_string())
            } else if bare {
                Some("choice_ambiguous_key".to_string())
            } else {
                Some("choice_wrong_class".to_string())
            }
        }
        ("score", JevAnswerOutput::Score { score, .. }) => {
            let want = expected.as_f64().unwrap_or(0.0);
            let err = (*score as f64 - want).abs();
            Some(if numeric {
                "score_numeric_reasoning".to_string()
            } else if err > 3.0 {
                "score_scale_error".to_string()
            } else {
                "score_out_of_tolerance".to_string()
            })
        }
        _ => Some("type_mismatch".to_string()),
    }
}

/// Text the question is really about: the guillemet-delimited targets when the
/// instruction provides them, otherwise the state.
fn target_text(state: &str, question: &JevQuestionInput) -> String {
    if let Some(instr) = &question.instructions {
        let mut targets = Vec::new();
        let mut cursor = instr.as_str();
        while let Some(start) = cursor.find('«') {
            let after = &cursor[start + '«'.len_utf8()..];
            if let Some(end) = after.find('»') {
                targets.push(after[..end].trim().to_string());
                cursor = &after[end + '»'.len_utf8()..];
            } else {
                break;
            }
        }
        if !targets.is_empty() {
            return targets.join(" ");
        }
    }
    state.to_string()
}

/// Runs the catalog split and returns both the aggregate report and raw records.
pub fn evaluate_split(
    catalog: &KitCatalog,
    engine: &JevTypedJudgeEngine,
    split: Split,
) -> (SplitEvaluation, Vec<EvalRecord>) {
    evaluate_partition(catalog, engine, split.as_str(), |id| split.includes(id))
}

/// Runs an arbitrary partition of the catalog.
///
/// The v2 partitions (`calibration`, `validation`, `sealed_final`) go through
/// here; the predicate decides membership so a new partition cannot accidentally
/// reuse the v1 rule.
pub fn evaluate_partition(
    catalog: &KitCatalog,
    engine: &JevTypedJudgeEngine,
    name: &str,
    includes: impl Fn(&str) -> bool,
) -> (SplitEvaluation, Vec<EvalRecord>) {
    let mut records = Vec::new();
    let mut apps = 0usize;
    let mut questions = 0usize;
    let mut labeled_checks = 0usize;

    for app in catalog.apps.iter().filter(|a| a.modelo) {
        if !includes(&app.id) {
            continue;
        }
        apps += 1;
        for case in &app.casos {
            questions += case.request.questions.len();
            labeled_checks += case.esperado.len();
            // Keep the decision trace beside each prediction. Previously the
            // harness discarded the engine's Noul strategy/evidence state and
            // wrote null for both fields, making error audits unable to
            // distinguish insufficient evidence from predicate-parser abstain.
            let (response, trace_by_id) = match engine.evaluate_with_trace(&case.request) {
                Ok((response, traces)) => (
                    Ok(response),
                    traces
                        .into_iter()
                        .map(|trace| (trace.question_id.clone(), trace))
                        .collect::<BTreeMap<_, _>>(),
                ),
                Err(error) => (Err(error), BTreeMap::new()),
            };
            // Sorted keys: the answer key is a HashMap and must not leak its
            // iteration order into the artifacts.
            let mut keys: Vec<&String> = case.esperado.keys().collect();
            keys.sort();
            for question_id in keys {
                let expected = &case.esperado[question_id];
                let question = case.request.questions.get(question_id);
                let answer = response
                    .as_ref()
                    .ok()
                    .and_then(|value| value.answers.get(question_id));
                let trace = trace_by_id.get(question_id);
                let primitive = question.map_or("missing_question", |value| value.r#type.as_str());
                // Evaluation failures and missing keys must not disappear from
                // the denominator: doing so spuriously raises reported accuracy.
                // Null is a missing prediction, not Noul abstention or Score zero.
                let record = if let (Some(question), Some(answer)) = (question, answer) {
                    let outcome = compare(answer, expected, &question.r#type);
                    let target = target_text(&case.request.state.as_text(), question);
                    EvalRecord {
                        app: app.id.clone(),
                        category: app.categoria.clone(),
                        question: question_id.clone(),
                        primitive: primitive.to_string(),
                        expected: expected.clone(),
                        predicted: predicted_of(answer),
                        correct: outcome == Outcome::Correct,
                        abstained: outcome == Outcome::Abstain,
                        confidence: confidence_of(answer),
                        calibrated_confidence: None,
                        probabilities: probabilities_of(answer),
                        error_kind: classify_error(outcome, answer, expected, question, &target),
                        strategy: trace.map(|value| value.strategy.clone()),
                        evidence_state: trace.map(|value| value.evidence_state.clone()),
                        latency_micros: trace.map_or(0, |value| value.latency_micros),
                    }
                } else {
                    let reason = if question.is_none() {
                        "missing_question"
                    } else if response.is_err() {
                        "evaluation_error"
                    } else {
                        "missing_answer"
                    };
                    EvalRecord {
                        app: app.id.clone(),
                        category: app.categoria.clone(),
                        question: question_id.clone(),
                        primitive: primitive.to_string(),
                        expected: expected.clone(),
                        predicted: Value::Null,
                        correct: false,
                        abstained: false,
                        confidence: 0.0,
                        calibrated_confidence: None,
                        probabilities: BTreeMap::new(),
                        error_kind: Some(reason.to_string()),
                        strategy: None,
                        evidence_state: None,
                        latency_micros: 0,
                    }
                };
                records.push(record);
            }
        }
    }

    assert_eq!(
        records.len(),
        labeled_checks,
        "evaluation must retain every declared gold label, including failures"
    );
    let report = aggregate(name, apps, questions, &records);
    (report, records)
}

/// Replaces the recorded confidence with the calibrated one, per primitive.
///
/// Calibration maps confidence only: the predicted label, the correctness flag
/// and the abstention flag are never touched, so accuracy and coverage must stay
/// identical. `check_invariants` verifies that on every run.
pub fn apply_calibration(
    records: &mut [EvalRecord],
    calibrators: &BTreeMap<String, alr_models::calibration::Calibrator>,
) {
    for record in records.iter_mut() {
        if record.abstained {
            continue;
        }
        let Some(calibrator) = calibrators.get(&record.primitive) else {
            continue;
        };
        // Binary calibrators are fitted on (confidence, correct), even for
        // choice. Only multiclass temperature needs all class probabilities.
        let calibrated = match calibrator {
            alr_models::calibration::Calibrator::MulticlassTemperature { .. }
                if record.primitive == "choice" =>
            {
                let label = record.predicted.as_str().unwrap_or_default();
                calibrator
                    .apply_distribution(&record.probabilities)
                    .get(label)
                    .copied()
                    .unwrap_or_else(|| calibrator.apply(record.confidence))
            }
            _ => calibrator.apply(record.confidence),
        };
        record.calibrated_confidence = Some(calibrated);
    }
}

/// Recomputes a report from already-scored records.
///
/// Used after applying a calibrator: the records are unchanged except for the
/// calibrated confidence, so accuracy must come out identical and only the
/// reliability metrics may move.
pub fn aggregate_records(
    name: &str,
    apps: usize,
    questions: usize,
    records: &[EvalRecord],
) -> SplitEvaluation {
    aggregate(name, apps, questions, records)
}

fn aggregate(
    split: &str,
    apps: usize,
    questions: usize,
    records: &[EvalRecord],
) -> SplitEvaluation {
    let total = records.len();
    let correct = records.iter().filter(|r| r.correct).count();
    let abstained = records.iter().filter(|r| r.abstained).count();
    let summary = CoverageSummary::new(total, correct, abstained);

    let mut by_category: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut by_error_kind: BTreeMap<String, usize> = BTreeMap::new();
    for r in records {
        let entry = by_category.entry(r.category.clone()).or_default();
        entry.0 += 1;
        if r.correct {
            entry.1 += 1;
        }
        if r.abstained {
            entry.2 += 1;
        }
        if let Some(kind) = &r.error_kind {
            *by_error_kind.entry(kind.clone()).or_default() += 1;
        }
    }

    let mut primitives: Vec<String> = records.iter().map(|r| r.primitive.clone()).collect();
    primitives.sort();
    primitives.dedup();
    let by_primitive = primitives
        .iter()
        .map(|primitive| primitive_metrics(primitive, records))
        .collect();

    // Calibration uses the confidence of the answer that was actually given, and
    // only decided questions (an abstention has no calibrated claim to check).
    let observations: Vec<ConfidenceObservation> = records
        .iter()
        .filter(|r| !r.abstained)
        .map(|r| ConfidenceObservation::new(r.effective_confidence(), r.correct))
        .collect();
    let (ece, calibration_bins) = expected_calibration_error(&observations, 10);
    let (hc_errors, hc_total) = high_confidence_errors(&observations, 0.80);
    let rc = risk_coverage(&observations);
    let downsample = |points: &[RiskCoveragePoint]| -> Vec<RiskCoveragePoint> {
        if points.len() <= 40 {
            return points.to_vec();
        }
        let step = (points.len() / 40).max(1);
        points.iter().step_by(step).cloned().collect()
    };

    let canonical = records
        .iter()
        .map(|r| {
            format!(
                "{}|{}|{}|{}|{}|{}",
                r.app, r.question, r.primitive, r.predicted, r.correct, r.abstained
            )
        })
        .collect::<Vec<_>>()
        .join("\n");

    SplitEvaluation {
        split: split.to_string(),
        apps,
        questions,
        checks: total,
        summary: summary.clone(),
        by_primitive,
        by_category: by_category
            .into_iter()
            .map(|(k, (t, c, a))| (k, CoverageSummary::new(t, c, a)))
            .collect(),
        by_error_kind,
        ece,
        calibration_bins,
        high_confidence_errors: hc_errors,
        high_confidence_total: hc_total,
        aurc: rc.aurc,
        risk_coverage: downsample(&rc.points),
        records_sha256: sha256_hex(canonical.as_bytes()),
    }
}

/// Numeric values accepted by the answer key for one check.
fn acceptable_numbers(expected: &Value) -> Vec<f64> {
    match expected {
        Value::Number(n) => n.as_f64().into_iter().collect(),
        Value::Array(items) => items.iter().filter_map(|v| v.as_f64()).collect(),
        _ => Vec::new(),
    }
}

fn score_exact_match(predicted: &Value, expected: &Value) -> bool {
    let Some(got) = predicted.as_f64().filter(|v| v.is_finite()) else {
        return false;
    };
    acceptable_numbers(expected)
        .into_iter()
        .any(|want| want.is_finite() && (got - want).abs() <= 1e-6)
}

fn primitive_metrics(primitive: &str, records: &[EvalRecord]) -> PrimitiveMetrics {
    let subset: Vec<&EvalRecord> = records
        .iter()
        .filter(|r| r.primitive == primitive)
        .collect();
    let total = subset.len();
    let correct = subset.iter().filter(|r| r.correct).count();
    let abstained = subset.iter().filter(|r| r.abstained).count();
    let summary = CoverageSummary::new(total, correct, abstained);
    let exact_matches = (primitive == "score").then(|| {
        subset
            .iter()
            .filter(|record| score_exact_match(&record.predicted, &record.expected))
            .count()
    });

    let mut confusion = ConfusionMatrix::default();
    let mut brier_sum = 0.0;
    let mut brier_n = 0usize;
    let mut logloss_sum = 0.0;
    let mut logloss_n = 0usize;
    let mut ordinal_errors_list: Vec<f64> = Vec::new();
    let mut predicted_scores: Vec<f64> = Vec::new();
    let mut expected_scores: Vec<f64> = Vec::new();

    for r in &subset {
        if r.abstained {
            continue;
        }
        match primitive {
            "choice" => {
                let (Some(want), Some(got)) = (r.expected.as_str(), r.predicted.as_str()) else {
                    continue;
                };
                confusion.add(want, got);
                brier_sum += brier_score(&r.probabilities, want);
                brier_n += 1;
                logloss_sum += log_loss(&r.probabilities, want);
                logloss_n += 1;
            }
            "noul" => {
                let want = match &r.expected {
                    Value::Bool(value) => *value,
                    Value::Number(value) if value.as_i64() == Some(0) => false,
                    Value::Number(value) if value.as_i64() == Some(1) => true,
                    _ => continue,
                };
                let Some(p_true) = r
                    .predicted
                    .as_f64()
                    .filter(|value| value.is_finite() && (0.0..=1.0).contains(value))
                else {
                    continue;
                };
                confusion.add(
                    if want { "true" } else { "false" },
                    if r.correct {
                        if want {
                            "true"
                        } else {
                            "false"
                        }
                    } else if want {
                        "false"
                    } else {
                        "true"
                    },
                );
                brier_sum += brier_binary(p_true, want);
                brier_n += 1;
                let p_label = if want { p_true } else { 1.0 - p_true };
                logloss_sum += -(p_label.clamp(1e-15, 1.0)).ln();
                logloss_n += 1;
            }
            "score" => {
                // The answer key may accept several values (a list). Scoring against
                // `0.0` whenever it was a list inflated MAE and destroyed the
                // Spearman correlation: that was a metric bug, not model behaviour.
                let Some(got) = r.predicted.as_f64().filter(|value| value.is_finite()) else {
                    continue;
                };
                let Some(want) = acceptable_numbers(&r.expected).into_iter().min_by(|a, b| {
                    (got - *a)
                        .abs()
                        .partial_cmp(&(got - *b).abs())
                        .unwrap_or(std::cmp::Ordering::Equal)
                }) else {
                    continue;
                };
                ordinal_errors_list.push(got - want);
                predicted_scores.push(got);
                expected_scores.push(want);
            }
            _ => {}
        }
    }

    let (mae, rmse, bias) = ordinal_errors(ordinal_errors_list.into_iter());
    PrimitiveMetrics {
        primitive: primitive.to_string(),
        summary,
        exact_matches,
        exact_accuracy: exact_matches.map(|matches| {
            if total == 0 {
                0.0
            } else {
                matches as f64 / total as f64
            }
        }),
        macro_f1: if primitive == "choice" {
            confusion.macro_f1()
        } else {
            None
        },
        balanced_accuracy: if primitive == "choice" {
            confusion.balanced_accuracy()
        } else {
            None
        },
        brier: if brier_n > 0 {
            Some(brier_sum / brier_n as f64)
        } else {
            None
        },
        log_loss: if logloss_n > 0 {
            Some(logloss_sum / logloss_n as f64)
        } else {
            None
        },
        mae: if primitive == "score" && !expected_scores.is_empty() {
            Some(mae)
        } else {
            None
        },
        rmse: if primitive == "score" && !expected_scores.is_empty() {
            Some(rmse)
        } else {
            None
        },
        bias: if primitive == "score" && !expected_scores.is_empty() {
            Some(bias)
        } else {
            None
        },
        spearman: if primitive == "score" {
            spearman(&predicted_scores, &expected_scores)
        } else {
            None
        },
    }
}

/// Convenience: number of apps in each side, after loading the catalog.
pub fn split_sizes(catalog: &KitCatalog) -> (usize, usize) {
    let dev = catalog
        .apps
        .iter()
        .filter(|a| a.modelo && Split::Dev.includes(&a.id))
        .count();
    let holdout = catalog
        .apps
        .iter()
        .filter(|a| a.modelo && Split::Holdout.includes(&a.id))
        .count();
    (dev, holdout)
}

/// Apps in a split, for the manifest and for debugging.
pub fn apps_in(catalog: &KitCatalog, split: Split) -> Vec<&KitApp> {
    catalog
        .apps
        .iter()
        .filter(|a| a.modelo && split.includes(&a.id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn invalid_noul_probabilities_and_gold_cannot_inflate_accuracy() {
        for probability in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 1.1] {
            let answer = JevAnswerOutput::Noul { noul: probability };
            assert_eq!(compare(&answer, &json!(false), "noul"), Outcome::Incorrect);
            assert_eq!(compare(&answer, &json!(true), "noul"), Outcome::Incorrect);
        }
        let negative = JevAnswerOutput::Noul { noul: 0.2 };
        for invalid in [json!(null), json!(-1), json!(2), json!("false"), json!({})] {
            assert_eq!(compare(&negative, &invalid, "noul"), Outcome::Incorrect);
        }
        assert_eq!(compare(&negative, &json!(false), "noul"), Outcome::Correct);
        assert_eq!(compare(&negative, &json!(0), "noul"), Outcome::Correct);
        assert_eq!(
            compare(&JevAnswerOutput::Noul { noul: 0.8 }, &json!(1), "noul"),
            Outcome::Correct
        );
        assert_eq!(
            compare(&JevAnswerOutput::Noul { noul: 0.5 }, &json!(false), "noul"),
            Outcome::Abstain
        );
    }

    #[test]
    fn score_tolerance_is_explicit_and_nonfinite_predictions_never_pass() {
        let score = |value| JevAnswerOutput::Score {
            score: value,
            legend: HashMap::new(),
            probabilities: HashMap::new(),
            confidence: 0.5,
        };
        assert_eq!(compare(&score(2.0), &json!(1), "score"), Outcome::Correct);
        assert_eq!(compare(&score(2.0), &json!(4), "score"), Outcome::Incorrect);
        assert_eq!(
            compare(&score(f32::NAN), &json!(2), "score"),
            Outcome::Incorrect
        );
        assert_eq!(
            compare(&score(f32::INFINITY), &json!(2), "score"),
            Outcome::Incorrect
        );
        assert!(score_exact_match(&json!(2.0), &json!([1, 2])));
        assert!(score_exact_match(&json!(3.0), &json!([2, 3])));
        assert!(!score_exact_match(&json!(2.25), &json!([2, 3])));
        assert!(!score_exact_match(&json!(null), &json!([0, 1])));
        assert!(!score_exact_match(&json!(3.0), &json!([0, 1])));
    }

    #[test]
    fn missing_gold_question_and_unsupported_answer_keep_full_denominator() {
        let catalog: KitCatalog = serde_json::from_value(json!({
            "versao": 1,
            "gerado_em": "synthetic",
            "origem": "synthetic",
            "total": 1,
            "modelos": 1,
            "com_exemplos": 1,
            "com_gabarito": 1,
            "apps": [{
                "n": 1,
                "id": "synthetic-app",
                "tipo": "model",
                "titulo": "Synthetic",
                "emoji": "",
                "categoria": "test",
                "resumo": "Test fixture",
                "modelo": true,
                "casos": [{
                    "request": {
                        "state": "The system is operational.",
                        "questions": {
                            "known": {"type": "noul", "proposition": "The system is operational."},
                            "unsupported": {"type": "unknown_primitive"}
                        }
                    },
                    "esperado": {
                        "known": true,
                        "unsupported": true,
                        "missing": false
                    }
                }]
            }]
        }))
        .unwrap();
        let (report, records) =
            evaluate_partition(&catalog, &JevTypedJudgeEngine::new(), "synthetic", |_| true);
        assert_eq!(report.apps, 1);
        assert_eq!(report.questions, 2);
        assert_eq!(report.checks, 3);
        assert_eq!(records.len(), 3);
        report.check_invariants().unwrap();
        let missing = records.iter().find(|r| r.question == "missing").unwrap();
        assert_eq!(missing.error_kind.as_deref(), Some("missing_question"));
        assert!(!missing.correct && !missing.abstained);
        assert_eq!(missing.predicted, Value::Null);
        let unsupported = records
            .iter()
            .find(|r| r.question == "unsupported")
            .unwrap();
        assert!(!unsupported.correct && !unsupported.abstained);
        assert!(
            matches!(
                unsupported.error_kind.as_deref(),
                Some("evaluation_error" | "missing_answer")
            ),
            "unsupported primitive must be counted as a failed answer"
        );
    }

    #[test]
    fn noul_trace_is_preserved_in_evaluation_records() {
        let catalog: KitCatalog = serde_json::from_value(json!({
            "versao": 1,
            "gerado_em": "synthetic",
            "origem": "synthetic",
            "total": 1,
            "modelos": 1,
            "com_exemplos": 1,
            "com_gabarito": 1,
            "apps": [{
                "n": 1,
                "id": "trace-app",
                "tipo": "model",
                "titulo": "Trace",
                "emoji": "",
                "categoria": "test",
                "resumo": "Trace fixture",
                "modelo": true,
                "casos": [{
                    "request": {
                        "state": "The system is operational.",
                        "questions": {
                            "known": {"type": "noul", "proposition": "The system is operational."}
                        }
                    },
                    "esperado": {"known": true}
                }]
            }]
        }))
        .unwrap();
        let (_, records) =
            evaluate_partition(&catalog, &JevTypedJudgeEngine::new(), "trace", |_| true);
        assert_eq!(records.len(), 1);
        assert!(records[0].strategy.is_some());
        assert!(records[0].evidence_state.is_some());
    }

    #[test]
    fn choice_calibration_respects_the_fitted_target() {
        use alr_models::calibration::Calibrator;
        let mut record = EvalRecord {
            app: "synthetic".into(),
            category: "test".into(),
            question: "choice".into(),
            primitive: "choice".into(),
            expected: json!("a"),
            predicted: json!("a"),
            correct: true,
            abstained: false,
            confidence: 0.8,
            calibrated_confidence: None,
            probabilities: BTreeMap::from([("a".into(), 0.64), ("b".into(), 0.36)]),
            error_kind: None,
            strategy: None,
            evidence_state: None,
            latency_micros: 0,
        };
        for (method, expected) in [
            (Calibrator::Identity, 0.8),
            (Calibrator::Temperature { t: 2.0 }, 2.0 / 3.0),
            (Calibrator::MulticlassTemperature { t: 2.0 }, 4.0 / 7.0),
        ] {
            apply_calibration(
                std::slice::from_mut(&mut record),
                &BTreeMap::from([("choice".into(), method)]),
            );
            assert!((record.calibrated_confidence.unwrap() - expected).abs() < 1e-10);
            assert_eq!(record.confidence, 0.8);
            assert_eq!(record.predicted, json!("a"));
        }
    }

    #[test]
    fn missing_numeric_prediction_is_not_fabricated_as_a_zero_error_score() {
        let record = EvalRecord {
            app: "synthetic".into(),
            category: "test".into(),
            question: "score".into(),
            primitive: "score".into(),
            expected: json!(0),
            predicted: Value::Null,
            correct: false,
            abstained: false,
            confidence: 0.0,
            calibrated_confidence: None,
            probabilities: BTreeMap::new(),
            error_kind: Some("missing_answer".into()),
            strategy: None,
            evidence_state: None,
            latency_micros: 0,
        };
        let report = aggregate_records("synthetic", 1, 1, &[record]);
        assert_eq!(report.summary.total, 1);
        assert_eq!(report.summary.correct, 0);
        let score = report
            .by_primitive
            .iter()
            .find(|value| value.primitive == "score")
            .unwrap();
        assert_eq!(score.mae, None);
        assert_eq!(score.rmse, None);
        assert_eq!(score.bias, None);
        assert_eq!(score.exact_matches, Some(0));
        assert_eq!(score.exact_accuracy, Some(0.0));
        report.check_invariants().unwrap();
    }
}
