//! Rubric-aware `Score` (V8.6).
//!
//! V8.5 evaluated `Score` by matching the input against the strings of an
//! ordered rubric and returning the expected level. That is a lexical
//! classification dressed as ordinal regression: it can produce a precise
//! number from no evidence, and it silently assumed every rubric was ascending
//! on `0..n-1`.
//!
//! This module treats a rubric as an ordinal scale with three explicit parts:
//!
//! * **levels** — ordered descriptions (or explicit anchors with values);
//! * **direction** — ascending or descending semantics;
//! * **range** — the numeric scale reported to the caller.
//!
//! The score is an expectation over a monotone distribution (pool-adjacent
//! violators), so it cannot order levels inconsistently, and it is reported with
//! an 80% interval. When no level has real evidence the result abstains: the
//! numeric output then spans the whole scale instead of pretending precision.
//!
//! Changing only the range (`0..10` → `0..100`) is a linear transformation of
//! the same normalized judgement; the module exposes that normalized value so
//! the invariance is measurable.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Which end of the scale the strongest evidence points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoreDirection {
    /// Level 0 is the lowest value; the last level is the highest.
    Ascending,
    /// Level 0 is the highest value; the last level is the lowest.
    Descending,
}

impl ScoreDirection {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ascending" | "asc" | "normal" | "increasing" => Some(Self::Ascending),
            "descending" | "desc" | "reverse" | "reversed" | "decreasing" => Some(Self::Descending),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ascending => "ascending",
            Self::Descending => "descending",
        }
    }
}

/// One level of an ordinal rubric.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RubricLevel {
    pub label: String,
    pub description: String,
    /// Explicit numeric anchor, when the caller supplied one.
    pub value: Option<f64>,
}

/// A parsed ordinal rubric.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rubric {
    pub levels: Vec<RubricLevel>,
    pub min: f64,
    pub max: f64,
    pub direction: ScoreDirection,
    pub unit: Option<String>,
}

impl Rubric {
    pub fn range(&self) -> f64 {
        (self.max - self.min).max(1e-9)
    }

    /// Map a normalized position (`0` = first level, `1` = last) onto the scale.
    pub fn to_scale(&self, normalized: f64) -> f64 {
        let normalized = normalized.clamp(0.0, 1.0);
        match self.direction {
            ScoreDirection::Ascending => self.min + normalized * self.range(),
            ScoreDirection::Descending => self.max - normalized * self.range(),
        }
    }

    /// Inverse of [`Rubric::to_scale`].
    pub fn from_scale(&self, score: f64) -> f64 {
        let clamped = score.clamp(self.min, self.max);
        match self.direction {
            ScoreDirection::Ascending => (clamped - self.min) / self.range(),
            ScoreDirection::Descending => (self.max - clamped) / self.range(),
        }
    }
}

/// Parse the `criteria` payload of a `score` question.
///
/// Accepted shapes:
/// * `["low", "medium", "high"]` — ordered levels, scale `0..n-1`;
/// * `{"levels": [...], "min": 1, "max": 5, "direction": "ascending"}`;
/// * `{"levels": [{"label": "P1", "description": "...", "value": 1}, ...]}`.
pub fn parse_rubric(criteria: &Value) -> anyhow::Result<Rubric> {
    use anyhow::{bail, Context};
    let empty = |what: &str| anyhow::anyhow!("rubric {what} must not be empty");
    let (raw_levels, min, max, direction, unit) = match criteria {
        Value::Array(items) => {
            let levels = items
                .iter()
                .enumerate()
                .map(|(index, item)| match item {
                    Value::String(text) => Ok(RubricLevel {
                        label: index.to_string(),
                        description: text.clone(),
                        value: Some(index as f64),
                    }),
                    Value::Object(map) => Ok(RubricLevel {
                        label: map
                            .get("label")
                            .or_else(|| map.get("id"))
                            .and_then(|value| value.as_str())
                            .unwrap_or(&index.to_string())
                            .to_string(),
                        description: map
                            .get("description")
                            .or_else(|| map.get("text"))
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .to_string(),
                        value: map.get("value").and_then(|value| value.as_f64()),
                    }),
                    other => bail!("rubric level is neither a string nor an object: {other}"),
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            (
                levels,
                0.0,
                (items.len() as f64) - 1.0,
                ScoreDirection::Ascending,
                None,
            )
        }
        Value::Object(map) => {
            let levels_value = map
                .get("levels")
                .or_else(|| map.get("criteria"))
                .context("rubric object needs `levels`")?;
            let items = levels_value
                .as_array()
                .context("`levels` must be an array")?;
            if items.is_empty() {
                return Err(empty("levels"));
            }
            let levels = items
                .iter()
                .enumerate()
                .map(|(index, item)| match item {
                    Value::String(text) => Ok(RubricLevel {
                        label: index.to_string(),
                        description: text.clone(),
                        value: Some(index as f64),
                    }),
                    Value::Object(level) => Ok(RubricLevel {
                        label: level
                            .get("label")
                            .or_else(|| level.get("id"))
                            .and_then(|value| value.as_str())
                            .unwrap_or(&index.to_string())
                            .to_string(),
                        description: level
                            .get("description")
                            .or_else(|| level.get("text"))
                            .and_then(|value| value.as_str())
                            .unwrap_or("")
                            .to_string(),
                        value: level.get("value").and_then(|value| value.as_f64()),
                    }),
                    other => bail!("rubric level is neither a string nor an object: {other}"),
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            let min = map
                .get("min")
                .and_then(|value| value.as_f64())
                .unwrap_or(0.0);
            let max = map
                .get("max")
                .and_then(|value| value.as_f64())
                .unwrap_or((items.len() as f64) - 1.0);
            let direction = map
                .get("direction")
                .and_then(|value| value.as_str())
                .and_then(ScoreDirection::parse)
                .unwrap_or(ScoreDirection::Ascending);
            let unit = map
                .get("unit")
                .and_then(|value| value.as_str())
                .map(str::to_string);
            (levels, min, max, direction, unit)
        }
        _ => bail!("rubric must be an array of levels or an object with `levels`"),
    };
    if raw_levels.len() < 2 {
        bail!("a rubric needs at least two levels");
    }
    if max <= min {
        bail!("rubric `max` must be greater than `min`");
    }
    if raw_levels
        .iter()
        .all(|level| level.description.trim().is_empty())
    {
        bail!("every rubric level has an empty description");
    }
    Ok(Rubric {
        levels: raw_levels,
        min,
        max,
        direction,
        unit,
    })
}

/// One scored rubric.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RubricScoreOutcome {
    /// Score on the rubric's own scale.
    pub score: f64,
    /// Position in `0..=1` after direction normalization.
    pub normalized: f64,
    pub level: usize,
    pub level_label: String,
    pub probabilities: Vec<f64>,
    pub confidence: f64,
    pub abstained: bool,
    pub reason: String,
    /// `true` when the level distribution is monotone non-decreasing (ascending
    /// rubrics) or non-increasing (descending rubrics) after projection.
    pub monotone: bool,
    pub monotone_violations: usize,
    /// 80% interval on the rubric scale, widened to the full scale on abstention.
    pub interval_80: (f64, f64),
    pub evidence: Vec<Vec<String>>,
    pub levels: usize,
}

const LEVEL_STOPWORDS: [&str; 30] = [
    "the", "a", "an", "of", "to", "in", "on", "for", "and", "or", "is", "are", "was", "were", "be",
    "been", "has", "have", "had", "that", "this", "it", "its", "with", "no", "not", "very", "ao",
    "de", "da",
];

fn level_tokens(text: &str) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for token in crate::concept_lexicon::expanded_tokens(text) {
        if token.starts_with("c:") {
            if seen.insert(token.clone()) {
                out.push(token);
            }
            continue;
        }
        if token.len() < 3 || LEVEL_STOPWORDS.contains(&token.as_str()) {
            continue;
        }
        if seen.insert(token.clone()) {
            out.push(token);
        }
    }
    out
}

fn token_hit(query_token: &str, level_token: &str) -> f64 {
    if query_token == level_token {
        return 1.0;
    }
    if query_token.starts_with("c:") || level_token.starts_with("c:") {
        return 0.0;
    }
    let (short, long) = if query_token.len() <= level_token.len() {
        (query_token, level_token)
    } else {
        (level_token, query_token)
    };
    if short.len() >= 5 && long.starts_with(short) {
        return 0.55;
    }
    0.0
}

/// Isotonic, non-decreasing projection (pool adjacent violators).
fn isotonic_increasing(values: &[f64]) -> Vec<f64> {
    let mut blocks: Vec<(f64, usize)> = Vec::new();
    for value in values {
        blocks.push((*value, 1));
        while blocks.len() > 1 {
            let last = blocks[blocks.len() - 1];
            let previous = blocks[blocks.len() - 2];
            if previous.0 <= last.0 {
                break;
            }
            blocks.pop();
            let merged_weight = previous.1 + last.1;
            let merged =
                (previous.0 * previous.1 as f64 + last.0 * last.1 as f64) / merged_weight as f64;
            *blocks.last_mut().expect("block") = (merged, merged_weight);
        }
    }
    let mut out = Vec::with_capacity(values.len());
    for (value, weight) in blocks {
        for _ in 0..weight {
            out.push(value);
        }
    }
    out
}

fn weighted_quantile(probabilities: &[f64], q: f64) -> f64 {
    if probabilities.is_empty() {
        return 0.0;
    }
    let total: f64 = probabilities.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    let mut cumulative = 0.0;
    for (index, probability) in probabilities.iter().enumerate() {
        cumulative += probability / total;
        if cumulative >= q {
            return index as f64;
        }
    }
    (probabilities.len() - 1) as f64
}

/// Score an input against an ordinal rubric.
pub fn score(query: &str, rubric: &Rubric) -> RubricScoreOutcome {
    let query_tokens = level_tokens(query);
    let level_tokens_all: Vec<Vec<String>> = rubric
        .levels
        .iter()
        .map(|level| level_tokens(&level.description))
        .collect();

    // Document frequency across levels: a word present in every level describes
    // the rubric, not a level, and must not discriminate.
    let mut frequency: BTreeMap<&str, usize> = BTreeMap::new();
    for tokens in &level_tokens_all {
        for token in tokens {
            *frequency.entry(token.as_str()).or_default() += 1;
        }
    }
    let count = rubric.levels.len().max(1) as f64;

    let mut raw = Vec::with_capacity(rubric.levels.len());
    let mut evidence: Vec<Vec<String>> = Vec::with_capacity(rubric.levels.len());
    for tokens_of_level in &level_tokens_all {
        let mut matched = Vec::new();
        let mut covered = 0.0;
        let mut total = 0.0;
        for token in tokens_of_level {
            let df = *frequency.get(token.as_str()).unwrap_or(&1) as f64;
            let weight = (count / df).ln().max(0.0) + 0.5;
            total += weight;
            let hit = query_tokens
                .iter()
                .map(|query_token| token_hit(query_token, token))
                .fold(0.0f64, f64::max);
            if hit > 0.0 {
                covered += weight * hit;
                matched.push(token.clone());
            }
        }
        evidence.push(matched);
        raw.push(covered / total.max(1e-9));
    }

    let has_evidence = raw.iter().any(|value| *value > 0.0);
    // Levels are listed in the rubric's own order. A descending rubric lists the
    // highest value first, so projecting in listing order would impose the
    // monotonicity constraint on a decreasing sequence and the projection would
    // depend on how the author happened to write the levels. Project on the
    // numeric scale instead, then map back to the listed order for reporting.
    let in_scale_order: Vec<f64> = match rubric.direction {
        ScoreDirection::Ascending => raw.clone(),
        ScoreDirection::Descending => raw.iter().rev().copied().collect(),
    };
    let projected_scale = isotonic_increasing(&in_scale_order);
    let violations = projected_scale
        .windows(2)
        .filter(|pair| pair[0] > pair[1] + 1e-9)
        .count();
    let projected: Vec<f64> = match rubric.direction {
        ScoreDirection::Ascending => projected_scale,
        ScoreDirection::Descending => projected_scale.iter().rev().copied().collect(),
    };

    if !has_evidence {
        let midpoint = rubric.to_scale(0.5);
        return RubricScoreOutcome {
            score: (midpoint * 1000.0).round() / 1000.0,
            normalized: 0.5,
            level: rubric.levels.len() / 2,
            level_label: rubric.levels[rubric.levels.len() / 2].label.clone(),
            probabilities: vec![1.0 / rubric.levels.len() as f64; rubric.levels.len()],
            confidence: 0.0,
            abstained: true,
            reason: "no_level_evidence".to_string(),
            monotone: true,
            monotone_violations: 0,
            interval_80: (rubric.min.min(midpoint), rubric.max.max(midpoint)),
            evidence,
            levels: rubric.levels.len(),
        };
    }

    let max = projected.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let temperature = 0.55;
    let mut weights: Vec<f64> = projected
        .iter()
        .map(|value| ((value - max) / temperature).exp())
        .collect();
    let total: f64 = weights.iter().sum();
    if total > 0.0 && total.is_finite() {
        for weight in weights.iter_mut() {
            *weight /= total;
        }
    } else {
        let uniform = 1.0 / rubric.levels.len() as f64;
        weights = vec![uniform; rubric.levels.len()];
    }

    let expected: f64 = weights
        .iter()
        .enumerate()
        .map(|(index, probability)| index as f64 * probability)
        .sum();
    let normalized = (expected / (rubric.levels.len() - 1) as f64).clamp(0.0, 1.0);
    let score = rubric.to_scale(normalized);
    let (mode, confidence) =
        weights
            .iter()
            .enumerate()
            .fold((0usize, 0.0f64), |best, (index, probability)| {
                if *probability > best.1 {
                    (index, *probability)
                } else {
                    best
                }
            });
    let lower = weighted_quantile(&weights, 0.1);
    let upper = weighted_quantile(&weights, 0.9);
    let interval = (
        rubric.to_scale(lower / (rubric.levels.len() - 1) as f64),
        rubric.to_scale(upper / (rubric.levels.len() - 1) as f64),
    );
    RubricScoreOutcome {
        score: (score * 1000.0).round() / 1000.0,
        normalized,
        level: mode,
        level_label: rubric.levels[mode].label.clone(),
        probabilities: weights,
        confidence: confidence.clamp(0.0, 0.99),
        abstained: false,
        reason: "aligned_levels".to_string(),
        monotone: violations == 0,
        monotone_violations: violations,
        interval_80: (interval.0.min(interval.1), interval.0.max(interval.1)),
        evidence,
        levels: rubric.levels.len(),
    }
}

/// Aggregate ordinal metrics. `tolerance` is the absolute score difference that
/// still counts as agreement (usually one level).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OrdinalMetrics {
    pub rows: usize,
    pub mae: f64,
    pub rmse: f64,
    pub spearman: f64,
    pub kendall: f64,
    pub exact: f64,
    pub tolerance_agreement: f64,
    pub monotone_violations: usize,
    pub abstentions: usize,
}

pub fn ordinal_metrics(
    predictions: &[(f64, bool)],
    gold: &[f64],
    tolerance: f64,
) -> OrdinalMetrics {
    let n = predictions.len().min(gold.len());
    if n == 0 {
        return OrdinalMetrics::default();
    }
    let mut abs = 0.0;
    let mut squared = 0.0;
    let mut exact = 0usize;
    let mut within = 0usize;
    let mut abstentions = 0usize;
    let mut preds = Vec::with_capacity(n);
    let mut truths = Vec::with_capacity(n);
    for index in 0..n {
        let (prediction, abstained) = predictions[index];
        let truth = gold[index];
        abstentions += usize::from(abstained);
        let error = (prediction - truth).abs();
        abs += error;
        squared += error * error;
        exact += usize::from(error < 1e-9);
        within += usize::from(error <= tolerance + 1e-9);
        preds.push(prediction);
        truths.push(truth);
    }
    OrdinalMetrics {
        rows: n,
        mae: abs / n as f64,
        rmse: (squared / n as f64).sqrt(),
        spearman: spearman(&preds, &truths),
        kendall: kendall_tau_b(&preds, &truths),
        exact: exact as f64 / n as f64,
        tolerance_agreement: within as f64 / n as f64,
        monotone_violations: 0,
        abstentions,
    }
}

fn ranks(values: &[f64]) -> Vec<f64> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by(|a, b| values[*a].total_cmp(&values[*b]));
    let mut out = vec![0.0; values.len()];
    let mut index = 0;
    while index < order.len() {
        let mut end = index;
        while end + 1 < order.len() && (values[order[end + 1]] - values[order[index]]).abs() < 1e-12
        {
            end += 1;
        }
        let average = (index + end) as f64 / 2.0 + 1.0;
        for position in index..=end {
            out[order[position]] = average;
        }
        index = end + 1;
    }
    out
}

pub fn spearman(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let ra = ranks(&a[..n]);
    let rb = ranks(&b[..n]);
    let mean = (n as f64 + 1.0) / 2.0;
    let mut numerator = 0.0;
    let mut da = 0.0;
    let mut db = 0.0;
    for index in 0..n {
        let x = ra[index] - mean;
        let y = rb[index] - mean;
        numerator += x * y;
        da += x * x;
        db += y * y;
    }
    if da <= 0.0 || db <= 0.0 {
        return 0.0;
    }
    numerator / (da.sqrt() * db.sqrt())
}

pub fn kendall_tau_b(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len().min(b.len());
    if n < 2 {
        return 0.0;
    }
    let mut concordant: f64 = 0.0;
    let mut discordant: f64 = 0.0;
    let mut ties_a: f64 = 0.0;
    let mut ties_b: f64 = 0.0;
    for i in 0..n {
        for j in (i + 1)..n {
            let da = a[i] - a[j];
            let db = b[i] - b[j];
            if da.abs() < 1e-12 && db.abs() < 1e-12 {
                continue;
            }
            if da.abs() < 1e-12 {
                ties_a += 1.0;
                continue;
            }
            if db.abs() < 1e-12 {
                ties_b += 1.0;
                continue;
            }
            if da.signum() == db.signum() {
                concordant += 1.0;
            } else {
                discordant += 1.0;
            }
        }
    }
    let denominator: f64 =
        ((concordant + discordant + ties_a) * (concordant + discordant + ties_b)).sqrt();
    if denominator <= 0.0 {
        return 0.0;
    }
    (concordant - discordant) / denominator
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn severity() -> Rubric {
        parse_rubric(&json!([
            "no impact, informational only",
            "minor inconvenience for one customer",
            "degraded service for a team",
            "outage affecting many customers",
            "total outage with financial loss"
        ]))
        .expect("rubric")
    }

    #[test]
    fn orders_levels_with_evidence() {
        let outcome = score(
            "total outage, all customers blocked, financial loss",
            &severity(),
        );
        assert!(!outcome.abstained);
        assert_eq!(outcome.level, 4, "{outcome:?}");
        assert!(outcome.monotone);
        assert_eq!(outcome.monotone_violations, 0);
        assert!(outcome.probabilities.len() == 5);
    }

    #[test]
    fn no_evidence_abstains_with_a_wide_interval() {
        let outcome = score("banana smoothie recipe", &severity());
        assert!(outcome.abstained);
        assert_eq!(outcome.confidence, 0.0);
        assert!(outcome.interval_80.1 - outcome.interval_80.0 >= 4.0);
    }

    #[test]
    fn scale_change_is_a_linear_transformation() {
        let base = score("degraded service for a team", &severity());
        let wide = parse_rubric(&json!({
            "levels": [
                "no impact, informational only",
                "minor inconvenience for one customer",
                "degraded service for a team",
                "outage affecting many customers",
                "total outage with financial loss"
            ],
            "min": 0,
            "max": 100
        }))
        .expect("rubric");
        let scaled = score("degraded service for a team", &wide);
        assert!((base.normalized - scaled.normalized).abs() < 1e-9);
        assert!((scaled.score - base.normalized * 100.0).abs() < 1e-3);
    }

    #[test]
    fn reversed_direction_inverts_the_scale_not_the_judgement() {
        // A descending rubric lists the highest value first. Writing the same
        // rubric in the other order with the matching direction must produce the
        // same judgement, not a mirrored one.
        let ascending = parse_rubric(&json!({
            "levels": [
                "no impact, informational only",
                "minor inconvenience for one customer",
                "degraded service for a team",
                "outage affecting many customers",
                "total outage with financial loss"
            ],
            "min": 1,
            "max": 5
        }))
        .expect("ascending rubric");
        let descending = parse_rubric(&json!({
            "levels": [
                "total outage with financial loss",
                "outage affecting many customers",
                "degraded service for a team",
                "minor inconvenience for one customer",
                "no impact, informational only"
            ],
            "min": 1,
            "max": 5,
            "direction": "descending"
        }))
        .expect("descending rubric");
        let text = "total outage, all customers blocked, financial loss";
        let up = score(text, &ascending);
        let down = score(text, &descending);
        assert!(!up.abstained, "{up:?}");
        assert!(!down.abstained, "{down:?}");
        assert!((up.score - down.score).abs() < 1e-9, "{up:?} {down:?}");
        // `normalized` is a position in the listed order, so the two rubrics
        // report mirrored positions while agreeing on the scale value.
        assert!(
            (up.normalized - (1.0 - down.normalized)).abs() < 1e-9,
            "{up:?} {down:?}"
        );
        assert!(
            up.score > 3.5,
            "the worst statement must land at the top of the scale: {up:?}"
        );
    }

    #[test]
    fn malformed_rubrics_are_refused() {
        assert!(parse_rubric(&json!("text")).is_err());
        assert!(parse_rubric(&json!([])).is_err());
        assert!(parse_rubric(&json!(["only one"])).is_err());
        assert!(parse_rubric(&json!({"levels": ["a", "b"], "min": 5, "max": 1})).is_err());
    }
}
