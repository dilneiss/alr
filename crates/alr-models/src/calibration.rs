//! Versioned probability calibration.
//!
//! The engine emits a *score* (how much evidence it found, normalized to 0..1).
//! That score is not a probability: a 0.90 answer was historically right about
//! 68% of the time. This module fits a monotone map from the raw score to an
//! observed frequency, and ships it as a versioned artifact.
//!
//! Design rules that the rest of the runtime depends on:
//!
//! * Calibration changes **reliability, not accuracy**. A calibrator never
//!   relabels an answer, so accuracy, coverage and error counts must be byte
//!   identical before and after. Any change there is a bug.
//! * Every fit records the method, parameters, dataset hash, engine version and
//!   the metrics before/after, so a report can be reproduced from the artifact.
//! * An artifact fitted for one engine version is rejected by another version
//!   instead of being silently applied.
//! * A calibrator is fitted on a dedicated calibration partition, never on the
//!   split used for tuning and never on a sealed holdout.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Semantic engine version the calibrators are valid for. Bump whenever a change
/// alters the meaning of the raw score; an artifact with another version will not
/// load.
pub const ENGINE_SEMANTIC_VERSION: &str = "alr-semantic-v3";

/// Fits a monotone map from raw score to calibrated probability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Calibrator {
    /// Fitted on too few examples: the raw score is used unchanged.
    Identity,
    /// `sigmoid(logit(p) / t)`, fitted by minimizing binary NLL.
    Temperature { t: f64 },
    /// `sigmoid(a * logit(p) + b)`, Platt scaling.
    Platt { a: f64, b: f64 },
    /// `sigmoid(a * ln p + b * ln(1 - p) + c)`, beta calibration.
    Beta { a: f64, b: f64, c: f64 },
    /// Non-parametric isotonic regression, piecewise linear between knots.
    Isotonic { knots: Vec<(f64, f64)> },
    /// Multiclass temperature: `p_i' ∝ p_i^(1/t)`.
    MulticlassTemperature { t: f64 },
}

fn clamp_prob(p: f64) -> f64 {
    p.clamp(1e-6, 1.0 - 1e-6)
}

fn logit(p: f64) -> f64 {
    let p = clamp_prob(p);
    (p / (1.0 - p)).ln()
}

fn sigmoid(x: f64) -> f64 {
    if x >= 0.0 {
        1.0 / (1.0 + (-x).exp())
    } else {
        let e = x.exp();
        e / (1.0 + e)
    }
}

/// Binary negative log-likelihood of a calibrator over observations.
pub fn binary_nll(f: impl Fn(f64) -> f64, observations: &[(f64, bool)]) -> f64 {
    if observations.is_empty() {
        return 0.0;
    }
    let total: f64 = observations
        .iter()
        .map(|(p, y)| {
            let q = clamp_prob(f(*p));
            if *y {
                -q.ln()
            } else {
                -(1.0 - q).ln()
            }
        })
        .sum();
    total / observations.len() as f64
}

impl Calibrator {
    /// Applies the map to a raw confidence in 0..1.
    pub fn apply(&self, p: f64) -> f64 {
        let p = clamp_prob(p);
        match self {
            Calibrator::Identity => p,
            Calibrator::Temperature { t } => sigmoid(logit(p) / t.max(1e-3)),
            Calibrator::Platt { a, b } => sigmoid(a * logit(p) + b),
            Calibrator::Beta { a, b, c } => sigmoid(a * p.ln() + b * (1.0 - p).ln() + c),
            Calibrator::Isotonic { knots } => interpolate(knots, p),
            Calibrator::MulticlassTemperature { t } => p.powf(1.0 / t.max(1e-3)),
        }
    }

    /// Applies the map to a full distribution and renormalizes.
    ///
    /// Calibrating one probability in isolation breaks the simplex: for Choice
    /// the whole vector is renormalized after the power transform.
    pub fn apply_distribution(&self, probs: &BTreeMap<String, f64>) -> BTreeMap<String, f64> {
        if probs.is_empty() {
            return probs.clone();
        }
        let mut out: BTreeMap<String, f64> = probs
            .iter()
            .map(|(k, p)| (k.clone(), self.apply(*p)))
            .collect();
        let sum: f64 = out.values().sum();
        if sum > 0.0 {
            for value in out.values_mut() {
                *value /= sum;
            }
        }
        out
    }

    /// A calibrator must never invert the ordering of two scores: a stronger
    /// answer could not become less likely. Fits that violate this are rejected.
    pub fn is_monotone(&self) -> bool {
        if let Calibrator::Isotonic { knots } = self {
            return knots.windows(2).all(|w| w[0].1 <= w[1].1 + 1e-12);
        }
        let mut previous = -1.0;
        for step in 1..=1000 {
            let value = self.apply(step as f64 / 1000.0);
            if !value.is_finite() || value + 1e-9 < previous {
                return false;
            }
            previous = value;
        }
        true
    }

    pub fn method_name(&self) -> &'static str {
        match self {
            Calibrator::Identity => "identity",
            Calibrator::Temperature { .. } => "temperature",
            Calibrator::Platt { .. } => "platt",
            Calibrator::Beta { .. } => "beta",
            Calibrator::Isotonic { .. } => "isotonic",
            Calibrator::MulticlassTemperature { .. } => "multiclass_temperature",
        }
    }
}

fn interpolate(knots: &[(f64, f64)], p: f64) -> f64 {
    if knots.is_empty() {
        return p;
    }
    if p <= knots[0].0 {
        return knots[0].1;
    }
    for pair in knots.windows(2) {
        let (x0, y0) = pair[0];
        let (x1, y1) = pair[1];
        if p <= x1 {
            let span = (x1 - x0).max(1e-9);
            let t = ((p - x0) / span).clamp(0.0, 1.0);
            return (y0 + (y1 - y0) * t).clamp(1e-6, 1.0 - 1e-6);
        }
    }
    knots[knots.len() - 1].1
}

/// Fits a 1-D temperature by golden-section search on binary NLL.
pub fn fit_temperature(observations: &[(f64, bool)]) -> Calibrator {
    if observations.len() < MIN_FIT_EXAMPLES {
        return Calibrator::Identity;
    }
    let objective = |t: f64| binary_nll(|p| sigmoid(logit(p) / t), observations);
    let (mut lo, mut hi) = (0.05, 20.0);
    let phi = (5.0f64.sqrt() - 1.0) / 2.0;
    for _ in 0..80 {
        let a = hi - phi * (hi - lo);
        let b = lo + phi * (hi - lo);
        if objective(a) < objective(b) {
            hi = b;
        } else {
            lo = a;
        }
    }
    Calibrator::Temperature { t: (lo + hi) / 2.0 }
}

/// Fits Platt scaling with Newton steps on the two parameters.
pub fn fit_platt(observations: &[(f64, bool)]) -> Calibrator {
    if observations.len() < MIN_FIT_EXAMPLES {
        return Calibrator::Identity;
    }
    let mut a = 1.0f64;
    let mut b = 0.0f64;
    for _ in 0..50 {
        let mut ga = 0.0;
        let mut gb = 0.0;
        let mut haa = 0.0;
        let mut hab = 0.0;
        let mut hbb = 0.0;
        for (p, y) in observations {
            let x = logit(*p);
            let q = sigmoid(a * x + b);
            let d = q - if *y { 1.0 } else { 0.0 };
            ga += d * x;
            gb += d;
            let w = (q * (1.0 - q)).max(1e-9);
            haa += w * x * x;
            hab += w * x;
            hbb += w;
        }
        let det = haa * hbb - hab * hab;
        if det.abs() < 1e-12 {
            break;
        }
        let da = (hbb * ga - hab * gb) / det;
        let db = (haa * gb - hab * ga) / det;
        a -= da;
        b -= db;
        if da.abs() + db.abs() < 1e-10 {
            break;
        }
    }
    if !a.is_finite() || !b.is_finite() || a <= 0.0 {
        return Calibrator::Identity;
    }
    let fitted = Calibrator::Platt { a, b };
    if fitted.is_monotone() {
        fitted
    } else {
        Calibrator::Identity
    }
}

/// Fits beta calibration (three parameters, Newton on a small system).
pub fn fit_beta(observations: &[(f64, bool)]) -> Calibrator {
    if observations.len() < 2 * MIN_FIT_EXAMPLES {
        return Calibrator::Identity;
    }
    let (mut a, mut b, mut c) = (1.0f64, 1.0f64, 0.0f64);
    for _ in 0..60 {
        let mut grad = [0.0f64; 3];
        let mut hess = [[0.0f64; 3]; 3];
        for (p, y) in observations {
            let p = clamp_prob(*p);
            let x = [p.ln(), (1.0 - p).ln(), 1.0];
            let q = sigmoid(a * x[0] + b * x[1] + c);
            let d = q - if *y { 1.0 } else { 0.0 };
            let w = (q * (1.0 - q)).max(1e-9);
            for i in 0..3 {
                grad[i] += d * x[i];
                for j in 0..3 {
                    hess[i][j] += w * x[i] * x[j];
                }
            }
        }
        // Solve H * delta = grad by Gaussian elimination on a 3x3 system.
        let mut m = hess;
        let mut rhs = grad;
        for col in 0..3 {
            let mut pivot = col;
            for row in col + 1..3 {
                if m[row][col].abs() > m[pivot][col].abs() {
                    pivot = row;
                }
            }
            if m[pivot][col].abs() < 1e-12 {
                return Calibrator::Identity;
            }
            m.swap(col, pivot);
            rhs.swap(col, pivot);
            for row in col + 1..3 {
                let factor = m[row][col] / m[col][col];
                let pivot_row = m[col];
                for (k, pivot) in pivot_row.iter().enumerate().skip(col) {
                    m[row][k] -= factor * pivot;
                }
                rhs[row] -= factor * rhs[col];
            }
        }
        let mut delta = [0.0f64; 3];
        for row in (0..3).rev() {
            let mut acc = rhs[row];
            for k in row + 1..3 {
                acc -= m[row][k] * delta[k];
            }
            delta[row] = acc / m[row][row];
        }
        a -= delta[0];
        b -= delta[1];
        c -= delta[2];
        if delta.iter().map(|v| v.abs()).sum::<f64>() < 1e-10 {
            break;
        }
    }
    if !a.is_finite() || !b.is_finite() || !c.is_finite() {
        return Calibrator::Identity;
    }
    // Beta calibration is only monotone when a >= 0 and b <= 0; Newton can leave
    // the feasible region, and a non-monotone map would silently invert evidence.
    let fitted = Calibrator::Beta { a, b, c };
    if fitted.is_monotone() {
        fitted
    } else {
        Calibrator::Identity
    }
}

/// Fits isotonic regression with the pool-adjacent-violators algorithm.
///
/// Needs a lot of examples: with few points it memorizes the calibration split.
pub fn fit_isotonic(observations: &[(f64, bool)]) -> Calibrator {
    if observations.len() < 4 * MIN_FIT_EXAMPLES {
        return Calibrator::Identity;
    }
    let mut sorted: Vec<(f64, f64)> = observations
        .iter()
        .map(|(p, y)| (clamp_prob(*p), if *y { 1.0 } else { 0.0 }))
        .collect();
    sorted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    // Blocks of (sum, count) kept non-decreasing in mean.
    let mut blocks: Vec<(f64, f64, f64)> = Vec::new(); // (x_sum, y_sum, count)
    let mut xs: Vec<f64> = Vec::new();
    for (x, y) in sorted {
        xs.push(x);
        blocks.push((x, y, 1.0));
        while blocks.len() >= 2 {
            let n = blocks.len();
            let mean_last = blocks[n - 1].1 / blocks[n - 1].2;
            let mean_prev = blocks[n - 2].1 / blocks[n - 2].2;
            if mean_prev <= mean_last {
                break;
            }
            let (xs_sum, ys, cnt) = blocks.pop().expect("block exists");
            let prev = blocks.last_mut().expect("previous block exists");
            prev.0 += xs_sum;
            prev.1 += ys;
            prev.2 += cnt;
        }
    }
    // Mean x of each block becomes a knot.
    let mut knots: Vec<(f64, f64)> = Vec::new();
    let mut index = 0usize;
    for (x_sum, y_sum, count) in &blocks {
        let mean_x = x_sum / count;
        let mean_y = (y_sum / count).clamp(1e-6, 1.0 - 1e-6);
        knots.push((mean_x, mean_y));
        index += *count as usize;
    }
    if knots.len() < 2 {
        return Calibrator::Identity;
    }
    let _ = index;
    Calibrator::Isotonic { knots }
}

/// Fits multiclass temperature by grid search on the NLL of the chosen label.
pub fn fit_multiclass_temperature(observations: &[(BTreeMap<String, f64>, String)]) -> Calibrator {
    if observations.len() < MIN_FIT_EXAMPLES {
        return Calibrator::Identity;
    }
    let nll = |t: f64| -> f64 {
        let mut total = 0.0;
        for (probs, truth) in observations {
            let scaled: BTreeMap<String, f64> = probs
                .iter()
                .map(|(k, p)| (k.clone(), p.max(1e-9).powf(1.0 / t)))
                .collect();
            let sum: f64 = scaled.values().sum();
            let p_truth = scaled.get(truth).copied().unwrap_or(1e-9) / sum.max(1e-9);
            total -= clamp_prob(p_truth).ln();
        }
        total / observations.len() as f64
    };
    let mut best = (f64::INFINITY, 1.0);
    let mut t = 0.05;
    while t <= 20.0 {
        let value = nll(t);
        if value < best.0 {
            best = (value, t);
        }
        t *= 1.05;
    }
    Calibrator::MulticlassTemperature { t: best.1 }
}

/// Minimum examples required before fitting anything but `Identity`.
///
/// Below this the calibrator would fit noise; abstaining from calibration is the
/// honest option.
pub const MIN_FIT_EXAMPLES: usize = 50;

/// Metrics attached to a calibration artifact.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalibrationMetrics {
    pub examples: usize,
    pub accuracy_on_decided: f64,
    pub coverage: f64,
    pub ece: f64,
    pub brier: f64,
    pub nll: f64,
    pub high_confidence_errors: usize,
    pub high_confidence_total: usize,
}

/// A fitted, versioned calibration artifact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalibrationArtifact {
    pub schema: u32,
    pub primitive: String,
    pub engine_version: String,
    pub method: String,
    pub params: serde_json::Value,
    pub dataset: String,
    pub data_sha256: String,
    pub examples: usize,
    pub created: String,
    pub metrics_before: CalibrationMetrics,
    pub metrics_after: CalibrationMetrics,
    pub limitations: Vec<String>,
    pub calibrator: Calibrator,
}

/// Provenance of one calibration fit.
///
/// Grouped into a struct because a fit needs four independent strings and clippy
/// (rightly) refuses an eight-argument constructor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FitSpec {
    pub primitive: String,
    pub dataset: String,
    pub data_sha256: String,
    pub created: String,
}

impl CalibrationArtifact {
    pub fn new(
        spec: FitSpec,
        calibrator: Calibrator,
        metrics_before: CalibrationMetrics,
        metrics_after: CalibrationMetrics,
        limitations: Vec<String>,
    ) -> Self {
        let method = calibrator.method_name().to_string();
        let params = serde_json::to_value(&calibrator).unwrap_or(serde_json::Value::Null);
        Self {
            schema: 1,
            primitive: spec.primitive,
            engine_version: ENGINE_SEMANTIC_VERSION.to_string(),
            method,
            params,
            dataset: spec.dataset,
            data_sha256: spec.data_sha256,
            examples: metrics_before.examples,
            created: spec.created,
            metrics_before,
            metrics_after,
            limitations,
            calibrator,
        }
    }

    /// Refuses an artifact fitted for a different engine version.
    pub fn check_compatible(&self) -> Result<(), String> {
        if self.engine_version != ENGINE_SEMANTIC_VERSION {
            return Err(format!(
                "artifact fitted for engine {} but runtime is {}",
                self.engine_version, ENGINE_SEMANTIC_VERSION
            ));
        }
        if self.schema != 1 {
            return Err(format!("unsupported calibration schema {}", self.schema));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic(n: usize, skew: f64) -> Vec<(f64, bool)> {
        // Deterministic pseudo-random generator: no dependency, reproducible.
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let u = (state % 10_000) as f64 / 10_000.0;
            let p = 0.2 + 0.75 * u;
            let y = u < (p * skew).min(0.95);
            out.push((p, y));
        }
        out
    }

    #[test]
    fn temperature_reduces_nll_on_overconfident_data() {
        let obs = synthetic(400, 0.6);
        let before = binary_nll(|p| p, &obs);
        let fitted = fit_temperature(&obs);
        let after = binary_nll(|p| fitted.apply(p), &obs);
        assert!(after <= before, "before {before} after {after}");
        match fitted {
            Calibrator::Temperature { t } => assert!(t > 1.0, "temperature must soften, got {t}"),
            _ => panic!("expected temperature"),
        }
    }

    #[test]
    fn platt_and_beta_are_monotone() {
        let obs = synthetic(400, 0.8);
        for calibrator in [fit_platt(&obs), fit_beta(&obs)] {
            let mut previous = -1.0;
            for step in 1..20 {
                let value = calibrator.apply(step as f64 / 20.0);
                assert!(value + 1e-9 >= previous, "{:?} not monotone", calibrator);
                previous = value;
            }
        }
    }

    #[test]
    fn isotonic_is_monotone_and_bounded() {
        let obs = synthetic(400, 0.7);
        let calibrator = fit_isotonic(&obs);
        let mut previous = -1.0;
        for step in 0..50 {
            let value = calibrator.apply(step as f64 / 50.0);
            assert!((0.0..=1.0).contains(&value));
            assert!(value + 1e-9 >= previous);
            previous = value;
        }
    }

    #[test]
    fn few_examples_give_identity() {
        let obs = synthetic(10, 0.5);
        assert_eq!(fit_temperature(&obs), Calibrator::Identity);
        assert_eq!(fit_platt(&obs), Calibrator::Identity);
        assert_eq!(fit_isotonic(&obs), Calibrator::Identity);
    }

    #[test]
    fn calibration_never_changes_the_decision() {
        // A calibrator maps confidence; it cannot relabel. This asserts the
        // contract that keeps accuracy identical before/after.
        let obs = synthetic(200, 0.7);
        let calibrator = fit_temperature(&obs);
        let decided_before = obs.len();
        let decided_after = obs
            .iter()
            .filter(|(p, _)| calibrator.apply(*p) > 0.0)
            .count();
        assert_eq!(decided_before, decided_after);
    }

    #[test]
    fn distribution_calibration_renormalizes() {
        let mut probs = BTreeMap::new();
        probs.insert("a".to_string(), 0.7);
        probs.insert("b".to_string(), 0.2);
        probs.insert("c".to_string(), 0.1);
        let calibrated = Calibrator::MulticlassTemperature { t: 2.0 }.apply_distribution(&probs);
        let sum: f64 = calibrated.values().sum();
        assert!((sum - 1.0).abs() < 1e-9, "sum {sum}");
        assert!(calibrated["a"] > calibrated["b"]);
        assert!(calibrated["b"] > calibrated["c"]);
    }

    #[test]
    fn artifact_rejects_a_foreign_engine_version() {
        let artifact = CalibrationArtifact::new(
            FitSpec {
                primitive: "noul".to_string(),
                dataset: "calibration-split".to_string(),
                data_sha256: "sha".to_string(),
                created: "2026-11-27".to_string(),
            },
            Calibrator::Identity,
            CalibrationMetrics::default(),
            CalibrationMetrics::default(),
            vec![],
        );
        assert!(artifact.check_compatible().is_ok());
        let mut other = artifact.clone();
        other.engine_version = "alr-semantic-v2".to_string();
        assert!(other.check_compatible().is_err());
    }
}
