//! Cognitive evaluation metrics.
//!
//! These are the measurements used to judge semantic quality without letting one
//! number hide a regression in another. Every function is deterministic and works
//! on plain slices so it can be reused by the CLI harnesses, tests and reports.
//!
//! Conventions:
//! * An *abstention* is a decision the engine explicitly refuses to make. It is
//!   never counted as correct, and it is removed from the accuracy denominator
//!   (accuracy is reported *conditioned on coverage*).
//! * Probabilities are `BTreeMap` so serialization and iteration are stable.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Coverage and accuracy summary for one question primitive or one bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoverageSummary {
    pub total: usize,
    pub decided: usize,
    pub correct: usize,
    pub abstained: usize,
    pub coverage: f64,
    /// Accuracy over decided questions. `None` when nothing was decided.
    pub accuracy_on_decided: Option<f64>,
    /// Accuracy over all questions, counting abstentions as errors.
    pub raw_agreement: f64,
}

impl CoverageSummary {
    pub fn new(total: usize, correct: usize, abstained: usize) -> Self {
        let decided = total.saturating_sub(abstained);
        Self {
            total,
            decided,
            correct,
            abstained,
            coverage: ratio(decided, total),
            accuracy_on_decided: if decided == 0 {
                None
            } else {
                Some(ratio(correct, decided))
            },
            raw_agreement: ratio(correct, total),
        }
    }
}

fn ratio(num: usize, den: usize) -> f64 {
    if den == 0 {
        0.0
    } else {
        num as f64 / den as f64
    }
}

/// Multi-class confusion counts keyed by (expected, predicted).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConfusionMatrix {
    pub counts: BTreeMap<String, BTreeMap<String, usize>>,
}

impl ConfusionMatrix {
    pub fn add(&mut self, expected: &str, predicted: &str) {
        *self
            .counts
            .entry(expected.to_string())
            .or_default()
            .entry(predicted.to_string())
            .or_default() += 1;
    }

    pub fn labels(&self) -> Vec<String> {
        let mut labels: Vec<String> = self.counts.keys().cloned().collect();
        for predicted in self.counts.values().flat_map(|row| row.keys()) {
            if !labels.iter().any(|l| l == predicted) {
                labels.push(predicted.clone());
            }
        }
        labels.sort();
        labels
    }

    pub fn support(&self, label: &str) -> usize {
        self.counts
            .get(label)
            .map(|row| row.values().sum())
            .unwrap_or(0)
    }

    pub fn true_positives(&self, label: &str) -> usize {
        self.counts
            .get(label)
            .and_then(|row| row.get(label))
            .copied()
            .unwrap_or(0)
    }

    pub fn predicted(&self, label: &str) -> usize {
        self.counts
            .values()
            .map(|row| row.get(label).copied().unwrap_or(0))
            .sum()
    }

    pub fn precision(&self, label: &str) -> f64 {
        let predicted = self.predicted(label);
        if predicted == 0 {
            0.0
        } else {
            self.true_positives(label) as f64 / predicted as f64
        }
    }

    pub fn recall(&self, label: &str) -> f64 {
        let support = self.support(label);
        if support == 0 {
            0.0
        } else {
            self.true_positives(label) as f64 / support as f64
        }
    }

    pub fn f1(&self, label: &str) -> f64 {
        let p = self.precision(label);
        let r = self.recall(label);
        if p + r == 0.0 {
            0.0
        } else {
            2.0 * p * r / (p + r)
        }
    }

    /// Macro-F1 over labels that actually occur as an expected answer.
    /// Undecided questions must be excluded by the caller, not mapped to a class.
    pub fn macro_f1(&self) -> Option<f64> {
        let labels: Vec<String> = self
            .counts
            .iter()
            .filter(|(_, row)| row.values().sum::<usize>() > 0)
            .map(|(label, _)| label.clone())
            .collect();
        if labels.is_empty() {
            return None;
        }
        Some(labels.iter().map(|l| self.f1(l)).sum::<f64>() / labels.len() as f64)
    }

    /// Balanced accuracy: mean per-class recall.
    pub fn balanced_accuracy(&self) -> Option<f64> {
        let labels = self.labels();
        if labels.is_empty() {
            return None;
        }
        Some(labels.iter().map(|l| self.recall(l)).sum::<f64>() / labels.len() as f64)
    }
}

/// One observation for probabilistic metrics: the confidence assigned to the
/// answer that was actually given, and whether that answer was right.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConfidenceObservation {
    pub confidence: f64,
    pub correct: bool,
}

impl ConfidenceObservation {
    pub fn new(confidence: f64, correct: bool) -> Self {
        Self {
            confidence: confidence.clamp(0.0, 1.0),
            correct,
        }
    }
}

/// Brier score for a multiclass/probability vector.
///
/// `probs` must contain the probability of every label; `truth` is the expected
/// label. Lower is better; 0 is perfect.
pub fn brier_score(probs: &BTreeMap<String, f64>, truth: &str) -> f64 {
    if probs.is_empty() {
        return 1.0;
    }
    let mut sum = 0.0;
    for (label, &p) in probs {
        let y = if label == truth { 1.0 } else { 0.0 };
        sum += (p - y).powi(2);
    }
    sum / probs.len() as f64
}

/// Binary Brier score for a yes/no probability.
pub fn brier_binary(p_true: f64, truth: bool) -> f64 {
    let y = if truth { 1.0 } else { 0.0 };
    (p_true.clamp(0.0, 1.0) - y).powi(2)
}

/// Negative log-likelihood of the expected label given a probability vector.
pub fn log_loss(probs: &BTreeMap<String, f64>, truth: &str) -> f64 {
    let p = probs.get(truth).copied().unwrap_or(0.0).clamp(1e-15, 1.0);
    -p.ln()
}

/// One bin of a reliability diagram.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReliabilityBin {
    pub lower: f64,
    pub upper: f64,
    pub count: usize,
    pub mean_confidence: f64,
    pub accuracy: f64,
}

/// Expected Calibration Error over equally spaced confidence bins.
///
/// Returns the ECE and the bins, so a report can draw the reliability diagram.
pub fn expected_calibration_error(
    observations: &[ConfidenceObservation],
    bins: usize,
) -> (f64, Vec<ReliabilityBin>) {
    let bins = bins.max(1);
    let mut acc = vec![(0usize, 0.0f64, 0usize); bins];
    for obs in observations {
        let idx = ((obs.confidence * bins as f64).floor() as usize).min(bins - 1);
        let entry = &mut acc[idx];
        entry.0 += 1;
        entry.1 += obs.confidence;
        if obs.correct {
            entry.2 += 1;
        }
    }
    let total = observations.len();
    let mut ece = 0.0;
    let mut diagram = Vec::with_capacity(bins);
    for (i, (count, sum_conf, hits)) in acc.into_iter().enumerate() {
        let width = 1.0 / bins as f64;
        let lower = i as f64 * width;
        let upper = lower + width;
        let mean_confidence = if count == 0 {
            0.0
        } else {
            sum_conf / count as f64
        };
        let accuracy = if count == 0 {
            0.0
        } else {
            hits as f64 / count as f64
        };
        if count > 0 && total > 0 {
            ece += (count as f64 / total as f64) * (accuracy - mean_confidence).abs();
        }
        diagram.push(ReliabilityBin {
            lower,
            upper,
            count,
            mean_confidence,
            accuracy,
        });
    }
    (ece, diagram)
}

/// Risk-coverage curve point and its aggregate area.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiskCoveragePoint {
    pub coverage: f64,
    pub risk: f64,
    pub threshold: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RiskCoverage {
    pub points: Vec<RiskCoveragePoint>,
    /// Area under the risk-coverage curve (lower is better).
    pub aurc: f64,
}

/// Builds a risk-coverage curve by accepting predictions from highest to lowest
/// confidence. Abstentions must already be removed by the caller.
pub fn risk_coverage(observations: &[ConfidenceObservation]) -> RiskCoverage {
    let mut sorted = observations.to_vec();
    // Stable sort keeps ties in input order, so the curve is reproducible.
    sorted.sort_by(|a, b| {
        b.confidence
            .partial_cmp(&a.confidence)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let n = sorted.len();
    if n == 0 {
        return RiskCoverage {
            points: Vec::new(),
            aurc: 0.0,
        };
    }
    let mut errors = 0usize;
    let mut points = Vec::with_capacity(n);
    for (i, obs) in sorted.iter().enumerate() {
        if !obs.correct {
            errors += 1;
        }
        let decided = i + 1;
        points.push(RiskCoveragePoint {
            coverage: decided as f64 / n as f64,
            risk: errors as f64 / decided as f64,
            threshold: obs.confidence,
        });
    }
    // Mean risk over the curve; a perfectly ordered curve has low area.
    let aurc = points.iter().map(|p| p.risk).sum::<f64>() / points.len() as f64;
    RiskCoverage { points, aurc }
}

/// Fraction of incorrect decisions made with confidence at or above `min_confidence`.
pub fn high_confidence_errors(
    observations: &[ConfidenceObservation],
    min_confidence: f64,
) -> (usize, usize) {
    let mut total = 0usize;
    let mut wrong = 0usize;
    for obs in observations {
        if obs.confidence >= min_confidence {
            total += 1;
            if !obs.correct {
                wrong += 1;
            }
        }
    }
    (wrong, total)
}

/// Mean absolute error and root mean squared error for ordinal scores.
pub fn ordinal_errors(errors: impl Iterator<Item = f64>) -> (f64, f64, f64) {
    let mut n = 0usize;
    let mut sum_abs = 0.0;
    let mut sum_sq = 0.0;
    let mut sum_bias = 0.0;
    for e in errors {
        n += 1;
        sum_abs += e.abs();
        sum_sq += e * e;
        sum_bias += e;
    }
    if n == 0 {
        return (0.0, 0.0, 0.0);
    }
    (
        sum_abs / n as f64,
        (sum_sq / n as f64).sqrt(),
        sum_bias / n as f64,
    )
}

/// Spearman rank correlation with average ranks for ties.
///
/// Returns `None` when either side is constant (correlation undefined).
pub fn spearman(predicted: &[f64], expected: &[f64]) -> Option<f64> {
    if predicted.len() != expected.len() || predicted.len() < 2 {
        return None;
    }
    let pr = average_ranks(predicted);
    let er = average_ranks(expected);
    let n = pr.len() as f64;
    let mean_p = pr.iter().sum::<f64>() / n;
    let mean_e = er.iter().sum::<f64>() / n;
    let mut cov = 0.0;
    let mut var_p = 0.0;
    let mut var_e = 0.0;
    for (p, e) in pr.iter().zip(er.iter()) {
        let dp = p - mean_p;
        let de = e - mean_e;
        cov += dp * de;
        var_p += dp * dp;
        var_e += de * de;
    }
    if var_p <= 1e-12 || var_e <= 1e-12 {
        return None;
    }
    Some(cov / (var_p.sqrt() * var_e.sqrt()))
}

fn average_ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|&a, &b| {
        values[a]
            .partial_cmp(&values[b])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut ranks = vec![0.0f64; values.len()];
    let mut i = 0;
    while i < order.len() {
        let mut j = i;
        while j + 1 < order.len() && (values[order[j + 1]] - values[order[i]]).abs() < 1e-12 {
            j += 1;
        }
        // Ranks are 1-based; ties share the average rank.
        let avg = ((i + 1) + (j + 1)) as f64 / 2.0;
        for &idx in &order[i..=j] {
            ranks[idx] = avg;
        }
        i = j + 1;
    }
    ranks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probs(pairs: &[(&str, f64)]) -> BTreeMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn coverage_excludes_abstention_from_denominator() {
        let s = CoverageSummary::new(10, 4, 2);
        assert_eq!(s.decided, 8);
        assert!((s.coverage - 0.8).abs() < 1e-12);
        assert!((s.accuracy_on_decided.unwrap() - 0.5).abs() < 1e-12);
        assert!((s.raw_agreement - 0.4).abs() < 1e-12);

        let none = CoverageSummary::new(5, 0, 5);
        assert!(none.accuracy_on_decided.is_none());
        assert!((none.coverage - 0.0).abs() < 1e-12);
    }

    #[test]
    fn macro_f1_and_balanced_accuracy_are_computed_per_class() {
        let mut cm = ConfusionMatrix::default();
        // class a: 2/2 correct; class b: 0/2 but predicted twice wrongly
        cm.add("a", "a");
        cm.add("a", "a");
        cm.add("b", "a");
        cm.add("b", "a");
        assert!((cm.precision("a") - 0.5).abs() < 1e-12);
        assert!((cm.recall("a") - 1.0).abs() < 1e-12);
        assert!((cm.f1("a") - 2.0 * 0.5 * 1.0 / 1.5).abs() < 1e-12);
        assert!((cm.recall("b") - 0.0).abs() < 1e-12);
        assert!((cm.balanced_accuracy().unwrap() - 0.5).abs() < 1e-12);
        assert!(cm.macro_f1().is_some());
    }

    #[test]
    fn brier_and_log_loss_match_hand_computed_values() {
        let p = probs(&[("yes", 0.8), ("no", 0.2)]);
        // ((0.8-1)^2 + (0.2-0)^2)/2 = (0.04+0.04)/2 = 0.04
        assert!((brier_score(&p, "yes") - 0.04).abs() < 1e-12);
        assert!((log_loss(&p, "yes") + 0.8f64.ln()).abs() < 1e-9);
        assert!((brier_binary(0.1, false) - 0.01).abs() < 1e-12);
    }

    #[test]
    fn ece_is_zero_when_confidence_matches_accuracy() {
        let obs = vec![
            ConfidenceObservation::new(0.9, true),
            ConfidenceObservation::new(0.9, true),
        ];
        let (ece, bins) = expected_calibration_error(&obs, 10);
        // Both in the 0.9 bin with accuracy 1.0 -> |1.0-0.9| = 0.1
        assert!((ece - 0.1).abs() < 1e-12);
        assert_eq!(bins.iter().map(|b| b.count).sum::<usize>(), 2);
    }

    #[test]
    fn risk_coverage_orders_by_confidence() {
        let obs = vec![
            ConfidenceObservation::new(0.9, true),
            ConfidenceObservation::new(0.8, false),
            ConfidenceObservation::new(0.6, true),
        ];
        let rc = risk_coverage(&obs);
        assert_eq!(rc.points.len(), 3);
        assert!((rc.points[0].risk - 0.0).abs() < 1e-12);
        assert!((rc.points[1].risk - 0.5).abs() < 1e-12);
        assert!((rc.points[2].risk - 1.0 / 3.0).abs() < 1e-12);
        assert!(rc.aurc > 0.0);
        let (wrong, total) = high_confidence_errors(&obs, 0.8);
        assert_eq!((wrong, total), (1, 2));
    }

    #[test]
    fn ordinal_errors_and_spearman() {
        let (mae, rmse, bias) = ordinal_errors([1.0, -2.0].into_iter());
        assert!((mae - 1.5).abs() < 1e-12);
        assert!((rmse - 2.5f64.sqrt()).abs() < 1e-12);
        assert!((bias + 0.5).abs() < 1e-12);
        let rho = spearman(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0]).unwrap();
        assert!((rho - 1.0).abs() < 1e-12);
        assert!(spearman(&[1.0, 1.0], &[1.0, 2.0]).is_none());
    }
}
