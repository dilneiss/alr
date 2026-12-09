//! Rubric-aware `Score` (V8.6 / V9.4).
//!
//! Treats a rubric as a structured ordinal scale with:
//! * **levels** — ordered descriptions (and optional explicit numeric anchors);
//! * **direction** — ascending or descending semantics;
//! * **range** — the reported numeric scale `[min, max]`.
//!
//! V9.4 fixes the historical PAVA-on-density bug (which flattened below-top
//! evidence into uniform distributions), incorporates EN/PT-BR stemming,
//! accent folding, negation-aware contradiction penalties, and typed
//! quantitative threshold matching via [`crate::quantity`], guarantees a valid
//! cumulative-monotone distribution `P(Y >= k)`, separates accepted-only vs
//! all-input ordinal metrics, and provides explicit multi-criteria aggregation
//! with uncertainty propagation.

use crate::noul_predicates::project_monotone_non_increasing;
use crate::quantity::{fold_lower_ascii, score_rubric_quantitative_alignment};
use crate::semantic_compiler::stem_en_pt_v92;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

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
        let span = self.max - self.min;
        if span.is_finite() && span > 0.0 {
            span
        } else {
            1e-9
        }
    }

    /// Map a normalized position (`0` = first level, `1` = last) onto the scale.
    pub fn to_scale(&self, normalized: f64) -> f64 {
        let normalized = normalized.clamp(0.0, 1.0);
        if normalized == 0.0 {
            return match self.direction {
                ScoreDirection::Ascending => self.min,
                ScoreDirection::Descending => self.max,
            };
        }
        if normalized == 1.0 {
            return match self.direction {
                ScoreDirection::Ascending => self.max,
                ScoreDirection::Descending => self.min,
            };
        }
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

    /// Convert a scale target to its ordinal position in the listed levels.
    /// Unlike `from_scale`, this honors nonuniform anchors. Targets outside
    /// the effective anchor range cannot identify an ordinal position.
    pub fn ordinal_from_scale(&self, score: f64) -> Option<f64> {
        if !score.is_finite() || self.levels.len() < 2 {
            return None;
        }
        let last = self.levels.len() - 1;
        let first_value = self.level_scale_value(0);
        let last_value = self.level_scale_value(last);
        if score < first_value.min(last_value) || score > first_value.max(last_value) {
            return None;
        }
        if !self.has_custom_anchors() {
            return Some(self.from_scale(score));
        }
        for index in 0..last {
            let a = self.level_scale_value(index);
            let b = self.level_scale_value(index + 1);
            if (a.min(b)..=a.max(b)).contains(&score) {
                let fraction = (score - a) / (b - a);
                return Some((index as f64 + fraction) / last as f64);
            }
        }
        None
    }

    /// Compute the deterministic scale value of listed level `idx`, honoring explicit numeric
    /// anchors when present and within `[min, max]`, otherwise interpolating uniformly.
    pub fn level_scale_value(&self, idx: usize) -> f64 {
        if let Some(v) = self.levels.get(idx).and_then(|l| l.value) {
            if v.is_finite() && v >= self.min - 1e-6 && v <= self.max + 1e-6 {
                return v;
            }
        }
        let denom = self.levels.len().saturating_sub(1).max(1) as f64;
        self.to_scale(idx as f64 / denom)
    }

    /// Whether the effective numeric anchors differ from the uniform scale.
    pub(crate) fn has_custom_anchors(&self) -> bool {
        let denom = self.levels.len().saturating_sub(1).max(1) as f64;
        self.levels
            .iter()
            .enumerate()
            .any(|(i, _)| self.level_scale_value(i) != self.to_scale(i as f64 / denom))
    }

    /// Continuous expected score. Keep the historical uniform-scale path
    /// bit-for-bit; on nonuniform scales use the actual level values instead.
    pub(crate) fn expected_scale_value(
        &self,
        probabilities: &[f64],
        ordinal_normalized: f64,
    ) -> f64 {
        if self.has_custom_anchors() {
            probabilities
                .iter()
                .enumerate()
                .map(|(i, &p)| self.level_scale_value(i) * p)
                .sum::<f64>()
                .clamp(self.min, self.max)
        } else {
            self.to_scale(ordinal_normalized)
        }
    }

    /// Stable deterministic digest of this rubric's levels, range, direction,
    /// and nonuniform effective anchors. Uniform rubrics keep their legacy ID.
    pub fn rubric_digest(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(self.direction.as_str().as_bytes());
        h.update(self.min.to_le_bytes());
        h.update(self.max.to_le_bytes());
        for lv in &self.levels {
            h.update(lv.label.as_bytes());
            h.update(b"|");
            h.update(lv.description.as_bytes());
            h.update(b"\n");
        }
        if self.has_custom_anchors() {
            h.update(b"\0custom-scale-anchors-v1\0");
            for i in 0..self.levels.len() {
                h.update(self.level_scale_value(i).to_le_bytes());
            }
        }
        let out = h.finalize();
        format!(
            "rubric-{}",
            out.iter()
                .take(6)
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        )
    }
}

fn parse_optional_number(value: Option<&Value>, field: &str) -> anyhow::Result<Option<f64>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|v| v.is_finite())
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("{field} must be a finite number")),
    }
}

/// Parse an ordinal rubric from a level array or an object with levels, scale,
/// direction and optional numeric anchors. Reject ambiguous effective levels.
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
                        value: None,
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
                        value: parse_optional_number(map.get("value"), "rubric level value")?,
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
                        value: None,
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
                        value: parse_optional_number(level.get("value"), "rubric level value")?,
                    }),
                    other => bail!("rubric level is neither a string nor an object: {other}"),
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            let min = parse_optional_number(map.get("min"), "rubric min")?.unwrap_or(0.0);
            let max = parse_optional_number(map.get("max"), "rubric max")?
                .unwrap_or((items.len() as f64) - 1.0);
            let direction = match map.get("direction") {
                None | Some(Value::Null) => ScoreDirection::Ascending,
                Some(value) => value
                    .as_str()
                    .and_then(ScoreDirection::parse)
                    .context("invalid rubric direction")?,
            };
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
    if max <= min || !min.is_finite() || !max.is_finite() || !(max - min).is_finite() {
        bail!("rubric `max` must be finite and greater than `min`");
    }
    if raw_levels
        .iter()
        .all(|level| level.description.trim().is_empty())
    {
        bail!("every rubric level has an empty description");
    }
    let rubric = Rubric {
        levels: raw_levels,
        min,
        max,
        direction,
        unit,
    };
    let mut labels = BTreeSet::new();
    let mut previous = None;
    for (index, level) in rubric.levels.iter().enumerate() {
        if level.label.trim().is_empty() || !labels.insert(level.label.as_str()) {
            bail!("rubric level labels must be nonempty and unique");
        }
        if level.value.is_some_and(|v| v < min || v > max) {
            bail!("rubric level {index} value is outside the scale");
        }
        let value = rubric.level_scale_value(index);
        if !value.is_finite() || value < min || value > max {
            bail!("rubric level {index} has an invalid scale value");
        }
        if previous.is_some_and(|p| match direction {
            ScoreDirection::Ascending => value <= p,
            ScoreDirection::Descending => value >= p,
        }) {
            bail!("rubric level values must be strictly ordered by direction");
        }
        previous = Some(value);
    }
    Ok(rubric)
}

fn default_calibration_status() -> String {
    "uncalibrated_structural".to_string()
}

/// Keep the historical three-decimal presentation on ordinary scales, without
/// collapsing narrow scales or overflowing the intermediate multiplication.
pub(crate) fn rounded_scale_score(score: f64, min: f64, max: f64) -> f64 {
    let scaled = score * 1000.0;
    if max - min <= 0.001 || !scaled.is_finite() {
        score.clamp(min, max)
    } else {
        (scaled.round() / 1000.0).clamp(min, max)
    }
}

/// One scored rubric.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RubricScoreOutcome {
    /// Expected score on the rubric's own scale.
    pub score: f64,
    /// Position in `0..=1` in the rubric's listed order.
    pub normalized: f64,
    pub level: usize,
    pub level_label: String,
    pub probabilities: Vec<f64>,
    pub confidence: f64,
    pub abstained: bool,
    pub reason: String,
    /// `true` when cumulative exceedance probabilities `P(Y >= k)` are monotone non-increasing.
    pub monotone: bool,
    pub monotone_violations: usize,
    /// 80% interval on the rubric scale, widened to the full scale on abstention.
    pub interval_80: (f64, f64),
    pub evidence: Vec<Vec<String>>,
    pub levels: usize,
    #[serde(default)]
    pub score_distribution: Vec<f64>,
    #[serde(default)]
    pub evidence_strength: f64,
    #[serde(default)]
    pub predictive_uncertainty: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub applicable_rubric_id: Option<String>,
    #[serde(default)]
    pub supporting_evidence: Vec<String>,
    #[serde(default)]
    pub contradicting_evidence: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncertainty_reason: Option<String>,
    #[serde(default = "default_calibration_status")]
    pub calibration_status: String,
    #[serde(default)]
    pub action_authorized: bool,
}

const LEVEL_STOPWORDS: [&str; 42] = [
    "the", "a", "an", "of", "to", "in", "on", "for", "and", "or", "is", "are", "was", "were", "be",
    "been", "has", "have", "had", "that", "this", "it", "its", "with", "very", "ao", "de", "da",
    "do", "das", "dos", "em", "na", "no", "para", "por", "com", "um", "uma", "e", "ou", "se",
];

const NEG_PREFIX_WORDS: [&str; 12] = [
    "no", "not", "never", "without", "zero", "none", "nao", "nunca", "sem", "nenhum", "nenhuma",
    "jamais",
];

#[derive(Debug, Clone)]
struct PolarToken {
    raw: String,
    stem: String,
    negated: bool,
    is_concept: bool,
}

fn extract_polar_tokens(text: &str) -> Vec<PolarToken> {
    let folded = fold_lower_ascii(text);
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    // A bounded lexical cue must not spill into another sentence or record.
    for clause in folded.split(['.', ';', '!', '?', '\n', '\r']) {
        let words: Vec<String> = clause
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect();
        let mut neg_window = 0usize;
        for (index, w) in words.iter().enumerate() {
            if NEG_PREFIX_WORDS.contains(&w.as_str()) {
                if !crate::noul_evidence::is_additive_focus_cue(&words, index) {
                    neg_window = 2;
                }
                continue;
            }
            let is_neg = neg_window > 0;
            neg_window = neg_window.saturating_sub(1);
            if w.len() < 3
                || LEVEL_STOPWORDS.contains(&w.as_str())
                || w.chars().all(|c| c.is_ascii_digit())
            {
                continue;
            }
            let stem = stem_en_pt_v92(w);
            if seen.insert((stem.clone(), is_neg)) {
                out.push(PolarToken {
                    raw: w.clone(),
                    stem,
                    negated: is_neg,
                    is_concept: false,
                });
            }
        }
    }

    for token in crate::concept_lexicon::expanded_tokens(text) {
        if token.starts_with("c:") && seen.insert((token.clone(), false)) {
            out.push(PolarToken {
                raw: token.clone(),
                stem: token,
                negated: false,
                is_concept: true,
            });
        }
    }
    out
}

fn token_similarity(q_tok: &PolarToken, l_tok: &PolarToken) -> (f64, bool) {
    if q_tok.is_concept || l_tok.is_concept {
        if q_tok.is_concept && l_tok.is_concept && q_tok.stem == l_tok.stem {
            return (0.75, false);
        }
        return (0.0, false);
    }
    let lex_sim = if q_tok.raw == l_tok.raw {
        1.0
    } else if q_tok.stem == l_tok.stem {
        0.88
    } else {
        let (short, long) = if q_tok.stem.len() <= l_tok.stem.len() {
            (q_tok.stem.as_str(), l_tok.stem.as_str())
        } else {
            (l_tok.stem.as_str(), q_tok.stem.as_str())
        };
        if short.len() >= 4 && long.starts_with(short) {
            0.65
        } else {
            0.0
        }
    };
    if lex_sim <= 0.0 {
        return (0.0, false);
    }
    let polarity_contradicts = q_tok.negated != l_tok.negated;
    (lex_sim, polarity_contradicts)
}

pub(crate) fn weighted_quantile_continuous(probabilities: &[f64], q: f64) -> f64 {
    if probabilities.is_empty() {
        return 0.0;
    }
    let total: f64 = probabilities.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    let mut cumulative = 0.0;
    for (index, probability) in probabilities.iter().enumerate() {
        let p = probability / total;
        let prev = cumulative;
        cumulative += p;
        if cumulative >= q {
            let frac = if p > 1e-12 {
                ((q - prev) / p).clamp(0.0, 1.0)
            } else {
                0.5
            };
            return (index as f64 - 0.5 + frac).clamp(0.0, (probabilities.len() - 1) as f64);
        }
    }
    (probabilities.len() - 1) as f64
}

/// Convert non-negative probability simplex `probs` into a valid cumulative-monotone
/// ordinal distribution (`P(Y >= k)` projected non-increasing via PAVA), returning
/// `(simplex_probs, cum_exceedance, violations_before_proj)`.
pub fn enforce_cumulative_ordinal_simplex(raw_probs: &[f64]) -> (Vec<f64>, Vec<f64>, usize) {
    let l = raw_probs.len();
    if l <= 1 {
        return (vec![1.0; l], Vec::new(), 0);
    }
    let sum: f64 = raw_probs.iter().sum::<f64>().max(1e-12);
    let norm: Vec<f64> = raw_probs
        .iter()
        .map(|&p| (p / sum).clamp(0.0, 1.0))
        .collect();
    let mut raw_cum = Vec::with_capacity(l - 1);
    for k in 1..l {
        raw_cum.push(norm[k..].iter().sum::<f64>().clamp(0.0, 1.0));
    }
    let violations = raw_cum.windows(2).filter(|w| w[0] + 1e-9 < w[1]).count();
    let cum = project_monotone_non_increasing(&raw_cum);
    let mut probs = vec![0.0f64; l];
    probs[0] = (1.0 - cum[0]).clamp(0.0, 1.0);
    for k in 1..(l - 1) {
        probs[k] = (cum[k - 1] - cum[k]).clamp(0.0, 1.0);
    }
    probs[l - 1] = cum[l - 2].clamp(0.0, 1.0);
    let ps: f64 = probs.iter().sum::<f64>().max(1e-12);
    for p in &mut probs {
        *p /= ps;
    }
    (probs, cum, violations)
}

/// Score an input against an ordinal rubric using structural + quantitative + cumulative
/// ordinal scoring (deterministic fallback when no V9.4 neural Score artifact is loaded).
pub fn score(query: &str, rubric: &Rubric) -> RubricScoreOutcome {
    let rubric_id = rubric.rubric_digest();
    let query_tokens = extract_polar_tokens(query);
    let level_tokens_all: Vec<Vec<PolarToken>> = rubric
        .levels
        .iter()
        .map(|level| {
            let mut combined = extract_polar_tokens(&level.description);
            if !level.label.chars().all(|c| c.is_ascii_digit()) {
                for tok in extract_polar_tokens(&level.label) {
                    if !combined
                        .iter()
                        .any(|t| t.stem == tok.stem && t.negated == tok.negated)
                    {
                        combined.push(tok);
                    }
                }
            }
            combined
        })
        .collect();

    // Only tokens shared with the same polarity across all levels are
    // boilerplate. A negated predicate can distinguish otherwise identical levels.
    let mut frequency: BTreeMap<(&str, bool), usize> = BTreeMap::new();
    for tokens in &level_tokens_all {
        for token in tokens {
            *frequency
                .entry((token.stem.as_str(), token.negated))
                .or_default() += 1;
        }
    }
    let count = rubric.levels.len().max(1) as f64;

    let mut raw_logits = Vec::with_capacity(rubric.levels.len());
    let mut evidence: Vec<Vec<String>> = Vec::with_capacity(rubric.levels.len());
    let mut all_supporting = BTreeSet::new();
    let mut all_contradicting = BTreeSet::new();
    let mut best_pos_strength = 0.0f64;

    for (idx, tokens_of_level) in level_tokens_all.iter().enumerate() {
        let mut matched = Vec::new();
        let mut covered = 0.0;
        let mut contra_pen = 0.0;
        let mut total = 0.0;
        for token in tokens_of_level {
            let df = *frequency
                .get(&(token.stem.as_str(), token.negated))
                .unwrap_or(&1) as f64;
            if df >= count && !token.is_concept {
                // Skip pure boilerplate tokens present in literally every rubric level.
                continue;
            }
            let weight = (count / df).ln().max(0.0) + 0.5;
            total += weight;
            let mut best_support = 0.0f64;
            let mut best_contradiction = 0.0f64;
            for q_tok in &query_tokens {
                let (sim, pol_flip) = token_similarity(q_tok, token);
                if pol_flip {
                    best_contradiction = best_contradiction.max(sim);
                } else {
                    best_support = best_support.max(sim);
                }
            }
            // Equally strong opposite observations do not prove either polarity.
            if best_contradiction > best_support {
                contra_pen += weight * best_contradiction * 0.85;
                all_contradicting.insert(format!("negated:{}", token.raw));
            } else if best_support > best_contradiction {
                covered += weight * best_support;
                matched.push(token.raw.clone());
                all_supporting.insert(token.raw.clone());
            }
        }
        let lex_score = (covered - contra_pen) / total.max(1e-9);
        let pos_only = covered / total.max(1e-9);
        let (q_match, q_contra) =
            score_rubric_quantitative_alignment(query, &rubric.levels[idx].description);
        if q_match > 0.0 {
            matched.push(format!("quant_match:{q_match:.2}"));
            all_supporting.insert(format!("quant_match:lvl_{idx}"));
        }
        if q_contra > 0.0 {
            all_contradicting.insert(format!("quant_contra:lvl_{idx}"));
        }
        let combined = lex_score + 1.5 * q_match - 1.8 * q_contra;
        best_pos_strength = best_pos_strength.max(pos_only + q_match);
        evidence.push(matched);
        raw_logits.push(combined);
    }

    let has_meaningful_evidence =
        !query.trim().is_empty() && best_pos_strength >= 0.06 && (!all_supporting.is_empty());

    if !has_meaningful_evidence {
        let midpoint = rubric.to_scale(0.5);
        return RubricScoreOutcome {
            score: rounded_scale_score(midpoint, rubric.min, rubric.max),
            normalized: 0.5,
            level: rubric.levels.len() / 2,
            level_label: rubric.levels[rubric.levels.len() / 2].label.clone(),
            probabilities: vec![1.0 / rubric.levels.len() as f64; rubric.levels.len()],
            confidence: 0.0,
            abstained: true,
            reason: "no_level_evidence".to_string(),
            monotone: true,
            monotone_violations: 0,
            interval_80: (rubric.min, rubric.max),
            evidence,
            levels: rubric.levels.len(),
            score_distribution: vec![1.0 / rubric.levels.len() as f64; rubric.levels.len()],
            evidence_strength: 0.0,
            predictive_uncertainty: 1.0,
            applicable_rubric_id: Some(rubric_id),
            supporting_evidence: Vec::new(),
            contradicting_evidence: all_contradicting.into_iter().collect(),
            uncertainty_reason: Some("no_supporting_rubric_or_quantitative_evidence".to_string()),
            calibration_status: default_calibration_status(),
            action_authorized: false,
        };
    }

    // Sharp temperature preserves peak evidence cleanly across levels instead of washing
    // predictions toward the rubric midpoint, and never collapses below-top levels with PAVA.
    let max_logit = raw_logits.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let temperature = 0.14;
    let raw_weights: Vec<f64> = raw_logits
        .iter()
        .map(|value| ((value - max_logit) / temperature).clamp(-30.0, 0.0).exp())
        .collect();
    let (weights, _cum, violations) = enforce_cumulative_ordinal_simplex(&raw_weights);

    build_outcome_from_probs(
        rubric,
        rubric_id,
        weights,
        evidence,
        all_supporting.into_iter().collect(),
        all_contradicting.into_iter().collect(),
        best_pos_strength.clamp(0.0, 1.0),
        violations,
        "aligned_levels_cumulative".to_string(),
        None,
        default_calibration_status(),
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn build_outcome_from_probs(
    rubric: &Rubric,
    rubric_id: String,
    weights: Vec<f64>,
    evidence: Vec<Vec<String>>,
    supporting_evidence: Vec<String>,
    contradicting_evidence: Vec<String>,
    evidence_strength: f64,
    monotone_violations: usize,
    reason: String,
    uncertainty_reason: Option<String>,
    calibration_status: String,
    conformal_half_width_norm: Option<f64>,
) -> RubricScoreOutcome {
    let denom = (rubric.levels.len() - 1).max(1) as f64;
    let expected_idx: f64 = weights
        .iter()
        .enumerate()
        .map(|(index, probability)| index as f64 * probability)
        .sum();
    let normalized = (expected_idx / denom).clamp(0.0, 1.0);
    let has_custom_anchors = rubric.has_custom_anchors();
    let score = rubric.expected_scale_value(&weights, normalized);
    let (mode, mode_prob) =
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
    let max_ent = (rubric.levels.len().max(2) as f64).ln();
    let entropy = -weights
        .iter()
        .filter(|&&p| p > 1e-12)
        .map(|&p| p * p.ln())
        .sum::<f64>();
    let norm_entropy = (entropy / max_ent).clamp(0.0, 1.0);
    // An interval fitted for uniformly spaced ordinal levels is not an
    // independently calibrated interval on an arbitrary nonuniform scale.
    let interval = if has_custom_anchors {
        (rubric.min, rubric.max)
    } else if let Some(hw_norm) = conformal_half_width_norm {
        let half = (hw_norm * rubric.range()).max(0.05 * rubric.range());
        (
            (score - half).clamp(rubric.min, rubric.max),
            (score + half).clamp(rubric.min, rubric.max),
        )
    } else {
        let lower = weighted_quantile_continuous(&weights, 0.10);
        let upper = weighted_quantile_continuous(&weights, 0.90);
        let a = rubric.to_scale((lower / denom).clamp(0.0, 1.0));
        let b = rubric.to_scale((upper / denom).clamp(0.0, 1.0));
        (a.min(b), a.max(b))
    };

    let uncertainty = (0.55 * norm_entropy + 0.45 * (1.0 - evidence_strength)).clamp(0.0, 1.0);
    let confidence = mode_prob.clamp(0.0, 0.99);

    RubricScoreOutcome {
        score: rounded_scale_score(score, rubric.min, rubric.max),
        normalized,
        level: mode,
        level_label: rubric.levels[mode].label.clone(),
        probabilities: weights.clone(),
        confidence,
        abstained: false,
        reason,
        monotone: monotone_violations == 0,
        monotone_violations,
        interval_80: (interval.0.min(interval.1), interval.0.max(interval.1)),
        evidence,
        levels: rubric.levels.len(),
        score_distribution: weights,
        evidence_strength,
        predictive_uncertainty: if has_custom_anchors { 1.0 } else { uncertainty },
        applicable_rubric_id: Some(rubric_id),
        supporting_evidence,
        contradicting_evidence,
        uncertainty_reason,
        calibration_status: if has_custom_anchors {
            "uncalibrated_custom_scale".to_string()
        } else {
            calibration_status
        },
        action_authorized: false,
    }
}

/// One criterion inside a multi-criteria rubric specification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CriterionSpec {
    pub criterion_id: String,
    pub weight: f64,
    #[serde(default)]
    pub critical: bool,
    pub rubric: Rubric,
}

/// Multi-criteria rubric supporting weighted or unweighted aggregation and uncertainty propagation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiCriteriaRubric {
    pub rubric_id: String,
    pub min: f64,
    pub max: f64,
    pub criteria: Vec<CriterionSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CriterionScoreOutcome {
    pub criterion_id: String,
    pub weight: f64,
    pub critical: bool,
    pub outcome: RubricScoreOutcome,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiCriteriaScoreOutcome {
    pub rubric_id: String,
    pub overall_score: f64,
    pub overall_normalized: f64,
    pub interval_80: (f64, f64),
    pub predictive_uncertainty: f64,
    pub abstained: bool,
    pub uncertainty_reason: Option<String>,
    pub criteria_breakdown: Vec<CriterionScoreOutcome>,
    pub action_authorized: bool,
}

/// Parse a multi-criteria rubric (`{ "rubric_id": ..., "min": ..., "max": ..., "criteria": [...] }`).
pub fn parse_multi_criteria_rubric(spec: &Value) -> anyhow::Result<MultiCriteriaRubric> {
    use anyhow::{bail, Context};
    let obj = spec
        .as_object()
        .context("multi-criteria rubric must be a JSON object")?;
    let rubric_id = obj
        .get("rubric_id")
        .or_else(|| obj.get("id"))
        .and_then(|v| v.as_str())
        .unwrap_or("multi_criteria")
        .to_string();
    let min = parse_optional_number(obj.get("min"), "multi-criteria min")?.unwrap_or(0.0);
    let max = parse_optional_number(obj.get("max"), "multi-criteria max")?.unwrap_or(100.0);
    if !min.is_finite() || !max.is_finite() || max <= min || !(max - min).is_finite() {
        bail!("multi-criteria `max` must exceed `min`");
    }
    let arr = obj
        .get("criteria")
        .and_then(|v| v.as_array())
        .context("multi-criteria rubric requires `criteria` array")?;
    if arr.is_empty() {
        bail!("multi-criteria `criteria` must not be empty");
    }
    let mut criteria = Vec::with_capacity(arr.len());
    let mut ids = BTreeSet::new();
    let mut total_weight = 0.0;
    for (idx, item) in arr.iter().enumerate() {
        let cmap = item
            .as_object()
            .context("criterion entry must be a JSON object")?;
        let cid = cmap
            .get("criterion_id")
            .or_else(|| cmap.get("id"))
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| format!("c_{idx}"));
        if cid.trim().is_empty() || !ids.insert(cid.clone()) {
            bail!("criterion IDs must be nonempty and unique");
        }
        let weight = parse_optional_number(cmap.get("weight"), "criterion weight")?.unwrap_or(1.0);
        if !weight.is_finite() || weight <= 0.0 {
            bail!("criterion `{cid}` weight must be finite and positive");
        }
        total_weight += weight;
        if !total_weight.is_finite() {
            bail!("total criterion weight must be finite");
        }
        // An invalid explicit flag must never silently disable a critical gate.
        let critical = match cmap.get("critical") {
            None => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => bail!("criterion `{cid}` critical must be a boolean"),
        };
        let sub_val = cmap.get("rubric").unwrap_or(item);
        let rubric = parse_rubric(sub_val)?;
        criteria.push(CriterionSpec {
            criterion_id: cid,
            weight,
            critical,
            rubric,
        });
    }
    Ok(MultiCriteriaRubric {
        rubric_id,
        min,
        max,
        criteria,
    })
}

/// Score a multi-criteria rubric using explicit criterion weighting and propagated interval uncertainty.
pub fn score_multi_criteria<F>(
    query: &str,
    mc: &MultiCriteriaRubric,
    mut scorer: F,
) -> MultiCriteriaScoreOutcome
where
    F: FnMut(&str, &Rubric) -> RubricScoreOutcome,
{
    score_multi_criteria_by_criterion(mc, |criterion| scorer(query, &criterion.rubric))
}

/// Score each dimension from its own evidence window. The scorer receives the
/// complete criterion (identity, weight, criticality and rubric), allowing the
/// caller to retrieve and evaluate evidence independently per dimension.
///
/// This is the preferred path for multi-criteria decisions. The legacy
/// [`score_multi_criteria`] wrapper remains for callers that intentionally
/// supply one shared query to every criterion.
pub fn score_multi_criteria_by_criterion<F>(
    mc: &MultiCriteriaRubric,
    mut scorer: F,
) -> MultiCriteriaScoreOutcome
where
    F: FnMut(&CriterionSpec) -> RubricScoreOutcome,
{
    let total_w = mc.criteria.iter().map(|c| c.weight).sum::<f64>();
    let total_w = if total_w.is_finite() && total_w > 0.0 {
        total_w
    } else {
        1e-9
    };
    let mut norm_sum = 0.0;
    let mut uncertainty_sum = 0.0;
    let mut lower_norm = 0.0;
    let mut upper_norm = 0.0;
    let mut abstained_weight = 0.0;
    let mut critical_abstain = false;
    let mut breakdown = Vec::with_capacity(mc.criteria.len());

    for c in &mc.criteria {
        let w = c.weight / total_w;
        let out = scorer(c);
        let val_norm = ((out.score - c.rubric.min) / c.rubric.range()).clamp(0.0, 1.0);
        // Preserve the asymmetric bounds of each criterion, including the
        // full range of an abstained criterion. This is an interval envelope,
        // not a claim of jointly calibrated 80% coverage.
        let (lower, upper) = out.interval_80;
        let (lo, hi) = if out.abstained || !lower.is_finite() || !upper.is_finite() || lower > upper
        {
            (0.0, 1.0)
        } else {
            (
                ((lower - c.rubric.min) / c.rubric.range()).clamp(0.0, 1.0),
                ((upper - c.rubric.min) / c.rubric.range()).clamp(0.0, 1.0),
            )
        };
        norm_sum += w * val_norm;
        lower_norm += w * lo;
        upper_norm += w * hi;
        // Criterion-specific retrieval may still select a record for more than
        // one dimension. Independence is not established, and this heuristic is
        // not a variance estimate. A weighted mean retains uncertainty when
        // evidence is repeated instead of rewarding duplication.
        let uncertainty = if out.abstained || !(0.0..=1.0).contains(&out.predictive_uncertainty) {
            1.0
        } else {
            out.predictive_uncertainty
        };
        uncertainty_sum += w * uncertainty;
        if out.abstained {
            abstained_weight += w;
            if c.critical {
                critical_abstain = true;
            }
        }
        breakdown.push(CriterionScoreOutcome {
            criterion_id: c.criterion_id.clone(),
            weight: c.weight,
            critical: c.critical,
            outcome: out,
        });
    }

    let overall_abstained = critical_abstain || abstained_weight > 0.5;
    let custom_scale = mc.criteria.iter().any(|c| c.rubric.has_custom_anchors());
    let overall_normalized = if overall_abstained {
        0.5
    } else {
        norm_sum.clamp(0.0, 1.0)
    };
    let span = mc.max - mc.min;
    let overall_score = (mc.min + overall_normalized * span).clamp(mc.min, mc.max);
    let interval_80 = if overall_abstained || custom_scale {
        (mc.min, mc.max)
    } else {
        (
            (mc.min + lower_norm.clamp(0.0, 1.0) * span).clamp(mc.min, mc.max),
            (mc.min + upper_norm.clamp(0.0, 1.0) * span).clamp(mc.min, mc.max),
        )
    };
    let uncertainty_reason = if critical_abstain {
        Some("critical_criterion_abstained".to_string())
    } else if abstained_weight > 0.5 {
        Some("majority_weight_criteria_abstained".to_string())
    } else if abstained_weight > 0.0 {
        Some("partial_criterion_uncertainty_propagated".to_string())
    } else {
        None
    };

    MultiCriteriaScoreOutcome {
        rubric_id: mc.rubric_id.clone(),
        overall_score: rounded_scale_score(overall_score, mc.min, mc.max),
        overall_normalized,
        interval_80,
        predictive_uncertainty: if overall_abstained || custom_scale {
            1.0
        } else {
            uncertainty_sum.clamp(0.0, 1.0)
        },
        abstained: overall_abstained,
        uncertainty_reason,
        criteria_breakdown: breakdown,
        action_authorized: false,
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

/// Separated evaluation summary reporting **accepted-only** metrics distinctly from
/// **all-input** coverage & midpoint fallback metrics (`§10` anti-contamination guarantee).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SeparatedOrdinalMetrics {
    pub total_rows: usize,
    pub accepted_rows: usize,
    pub abstained_rows: usize,
    pub coverage: f64,
    pub accepted_only: OrdinalMetrics,
    pub all_inputs_with_fallback: OrdinalMetrics,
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
        exact += usize::from(error < 0.5);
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

/// Compute strictly separated `accepted_only` vs `all_inputs_with_fallback` ordinal metrics.
pub fn ordinal_metrics_separated(
    predictions: &[(f64, bool)],
    gold: &[f64],
    tolerance: f64,
) -> SeparatedOrdinalMetrics {
    let n = predictions.len().min(gold.len());
    let mut acc_preds = Vec::new();
    let mut acc_gold = Vec::new();
    let mut abstained = 0usize;
    for i in 0..n {
        if predictions[i].1 {
            abstained += 1;
        } else {
            acc_preds.push(predictions[i]);
            acc_gold.push(gold[i]);
        }
    }
    SeparatedOrdinalMetrics {
        total_rows: n,
        accepted_rows: acc_preds.len(),
        abstained_rows: abstained,
        coverage: if n > 0 {
            acc_preds.len() as f64 / n as f64
        } else {
            0.0
        },
        accepted_only: ordinal_metrics(&acc_preds, &acc_gold, tolerance),
        all_inputs_with_fallback: ordinal_metrics(&predictions[..n], &gold[..n], tolerance),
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
    let ma = ra.iter().sum::<f64>() / n as f64;
    let mb = rb.iter().sum::<f64>() / n as f64;
    let mut num = 0.0;
    let mut va = 0.0;
    let mut vb = 0.0;
    for index in 0..n {
        let da = ra[index] - ma;
        let db = rb[index] - mb;
        num += da * db;
        va += da * da;
        vb += db * db;
    }
    let den = (va * vb).sqrt();
    if den <= 0.0 {
        0.0
    } else {
        num / den
    }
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
        assert!(!outcome.action_authorized);

        let zero = score(
            "no impact, informational message completed cleanly",
            &severity(),
        );
        assert!(!zero.abstained);
        assert_eq!(zero.level, 0, "{zero:?}");
        assert!(
            zero.score < 1.0,
            "level 0 must NOT flatten to 2.0: {zero:?}"
        );
    }

    #[test]
    fn lexical_negation_respects_clause_boundaries_and_additive_focus() {
        for (query, predicate) in [
            ("Not approved. Sealed.", "sealed"),
            ("Not approved; sealed.", "sealed"),
            ("Not approved\nSealed", "sealed"),
            ("Não aprovado. Lacrado.", "lacrado"),
            ("Not only sealed but also inspected.", "sealed"),
            ("Não apenas lacrado, mas também inspecionado.", "lacrado"),
            ("Não somente lacrado.", "lacrado"),
        ] {
            let tokens = extract_polar_tokens(query);
            assert!(
                tokens.iter().any(|t| t.raw == predicate && !t.negated),
                "{query}"
            );
            assert!(
                !tokens.iter().any(|t| t.raw == predicate && t.negated),
                "{query}"
            );
            let rubric = parse_rubric(&json!([format!("not {predicate}"), predicate])).unwrap();
            let result = score(query, &rubric);
            assert!(
                !result.abstained && result.level == 1,
                "{query}: {result:?}"
            );
        }
        for (query, predicate) in [
            ("not sealed", "sealed"),
            ("não lacrado", "lacrado"),
            ("not only inspected but not sealed", "sealed"),
        ] {
            assert!(
                extract_polar_tokens(query)
                    .iter()
                    .any(|t| t.raw == predicate && t.negated),
                "{query}"
            );
        }
    }

    #[test]
    fn lexical_score_distinguishes_opposite_polarities_of_shared_terms() {
        for (positive, negative) in [("sealed", "not sealed"), ("lacrado", "não lacrado")] {
            let rubric = parse_rubric(&json!([negative, positive])).unwrap();
            for (query, expected) in [(negative, 0), (positive, 1)] {
                let result = score(query, &rubric);
                assert!(!result.abstained, "{query}: {result:?}");
                assert_eq!(result.level, expected, "{query}: {result:?}");
                assert!(result.probabilities[expected] > 0.9);
            }
        }
    }

    #[test]
    fn lexical_score_does_not_pick_polarity_from_evidence_order() {
        let rubric = parse_rubric(&json!(["not sealed", "sealed"])).unwrap();
        for query in ["sealed and not sealed", "not sealed and sealed"] {
            let result = score(query, &rubric);
            assert!(result.abstained, "{query}: {result:?}");
            assert_eq!(result.confidence, 0.0);
        }
    }

    #[test]
    fn no_evidence_abstains_with_a_wide_interval() {
        let outcome = score("banana smoothie recipe", &severity());
        assert!(outcome.abstained);
        assert_eq!(outcome.confidence, 0.0);
        assert!(outcome.interval_80.1 - outcome.interval_80.0 >= 4.0);
        assert!(outcome.uncertainty_reason.is_some());
    }

    #[test]
    fn nonuniform_anchors_preserve_distribution_and_distinguish_rubric_identity() {
        let uniform =
            parse_rubric(&json!({"min":0,"max":100,"levels":["low","medium","high"]})).unwrap();
        let mut custom = uniform.clone();
        custom.levels[1].value = Some(10.0);
        let mut other = custom.clone();
        other.levels[1].value = Some(20.0);
        assert_ne!(custom.rubric_digest(), uniform.rubric_digest());
        assert_ne!(custom.rubric_digest(), other.rubric_digest());
        let mut explicit_uniform = uniform.clone();
        explicit_uniform.levels[1].value = Some(50.0);
        assert_eq!(explicit_uniform.rubric_digest(), uniform.rubric_digest());
        let probabilities = [0.2, 0.6, 0.2];
        assert_eq!(uniform.expected_scale_value(&probabilities, 0.5), 50.0);
        assert_eq!(custom.expected_scale_value(&probabilities, 0.5), 26.0);
        let out = build_outcome_from_probs(
            &custom,
            custom.rubric_digest(),
            probabilities.to_vec(),
            vec![],
            vec![],
            vec![],
            1.0,
            0,
            "test".into(),
            None,
            "calibrated_conformal".into(),
            Some(0.1),
        );
        assert_eq!(out.score, 26.0);
        assert_eq!(out.probabilities, probabilities);
        assert_eq!(out.interval_80, (0.0, 100.0));
        assert_eq!(out.calibration_status, "uncalibrated_custom_scale");
        assert_eq!(out.predictive_uncertainty, 1.0);
        assert!(!out.action_authorized);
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
        assert!((scaled.score - base.normalized * 100.0).abs() < 1e-2);
    }

    #[test]
    fn reversed_direction_inverts_the_scale_not_the_judgement() {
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
        assert!(
            (up.normalized - (1.0 - down.normalized)).abs() < 1e-9,
            "{up:?} {down:?}"
        );
        assert!(up.score > 4.0, "worst statement must land near top: {up:?}");
    }

    #[test]
    fn multi_criteria_aggregation_and_separated_metrics_work() {
        let spec = parse_multi_criteria_rubric(&json!({
            "rubric_id": "support_quality",
            "min": 0,
            "max": 100,
            "criteria": [
                {
                    "criterion_id": "empathy",
                    "weight": 1.0,
                    "rubric": ["rude blame", "courteous acknowledgment"]
                },
                {
                    "criterion_id": "resolution",
                    "weight": 2.0,
                    "critical": true,
                    "rubric": ["unresolved", "refund credited immediately"]
                }
            ]
        }))
        .expect("parse mc");
        let out = score_multi_criteria(
            "Courteous acknowledgment and refund credited immediately",
            &spec,
            score,
        );
        assert!(!out.abstained);
        assert!(out.overall_score > 75.0);
        assert!(!out.action_authorized);

        let abst = score_multi_criteria("banana smoothie", &spec, score);
        assert!(abst.abstained);
        assert_eq!(abst.interval_80, (0.0, 100.0));

        let sep = ordinal_metrics_separated(&[(0.0, false), (2.0, true)], &[0.0, 4.0], 1.0);
        assert_eq!(sep.accepted_rows, 1);
        assert_eq!(sep.abstained_rows, 1);
        assert!((sep.accepted_only.mae - 0.0).abs() < 1e-9);
        assert!(sep.all_inputs_with_fallback.mae > 0.5);
    }

    #[test]
    fn multi_criteria_uncertainty_does_not_shrink_for_duplicate_evidence() {
        for count in [1, 2, 8, 32] {
            let criteria = (0..count)
                .map(|_| json!({"rubric":["low","high"]}))
                .collect::<Vec<_>>();
            let spec = parse_multi_criteria_rubric(&json!({"criteria":criteria})).unwrap();
            let out = score_multi_criteria("same evidence", &spec, |_, rubric| {
                let mut result = score("high", rubric);
                result.abstained = false;
                result.predictive_uncertainty = 0.6;
                result
            });
            assert!(!out.abstained);
            assert!(
                (out.predictive_uncertainty - 0.6).abs() < 1e-12,
                "{count}: {out:?}"
            );
            assert!(!out.action_authorized);
        }
    }

    #[test]
    fn multi_criteria_uncertainty_retains_unknown_weight() {
        let spec = parse_multi_criteria_rubric(&json!({"criteria":[
            {"weight":3,"rubric":["low","high"]},
            {"weight":1,"rubric":["absent","present"]}
        ]}))
        .unwrap();
        for uncertainty in [0.0, f64::NAN, f64::INFINITY] {
            let out = score_multi_criteria("high", &spec, |_, rubric| {
                let mut result = score("high", rubric);
                result.abstained = rubric.levels[0].description == "absent";
                result.predictive_uncertainty = if result.abstained { uncertainty } else { 0.2 };
                result
            });
            assert!(!out.abstained);
            assert!((out.predictive_uncertainty - 0.4).abs() < 1e-12, "{out:?}");
        }
    }

    #[test]
    fn multi_criteria_preserves_asymmetric_intervals_and_abstained_bounds() {
        let spec = parse_multi_criteria_rubric(&json!({
            "min": 0, "max": 100,
            "criteria": [
                {"weight":3, "rubric":{"min":10,"max":20,"levels":["low","high"]}},
                {"weight":1, "rubric":{"min":-4,"max":0,"direction":"descending","levels":["high","low"]}}
            ]
        })).unwrap();
        for missing in [false, true] {
            let out = score_multi_criteria("", &spec, |_, rubric| {
                let mut result = score("", rubric);
                if rubric.min == 10.0 {
                    result.score = 18.0;
                    result.interval_80 = (14.0, 19.0);
                    result.abstained = false;
                } else {
                    result.score = -2.0;
                    result.interval_80 = (-2.0, -1.0);
                    result.abstained = missing;
                }
                result
            });
            assert!(!out.abstained);
            assert_eq!(out.overall_score, 72.5);
            let expected = if missing { (30.0, 92.5) } else { (42.5, 86.25) };
            assert!((out.interval_80.0 - expected.0).abs() < 1e-9, "{out:?}");
            assert!((out.interval_80.1 - expected.1).abs() < 1e-9, "{out:?}");
            assert!(!out.action_authorized);
        }
    }

    #[test]
    fn malformed_rubrics_are_refused() {
        assert!(parse_rubric(&json!("text")).is_err());
        assert!(parse_rubric(&json!([])).is_err());
        assert!(parse_rubric(&json!(["only one"])).is_err());
        assert!(parse_rubric(&json!({"levels": ["a", "b"], "min": 5, "max": 1})).is_err());
    }

    #[test]
    fn c102_rejects_ambiguous_labels_and_invalid_scale_values() {
        for rubric in [
            json!([{"label":"same","description":"low"},{"label":"same","description":"high"}]),
            json!([{"label":" ","description":"low"},"high"]),
            json!([{"label":"1","description":"low"},"high"]),
            json!({"levels":["low","high"],"direction":"sideways"}),
            json!({"levels":["low","high"],"min":"0"}),
            json!({"levels":["low","high"],"min":-1e308,"max":1e308}),
            json!({"levels":[{"description":"low","value":"0"},"high"]}),
            json!({"levels":[{"description":"low","value":-1},"high"]}),
            json!({"levels":[{"description":"low","value":1},"high"]}),
            json!({"direction":"descending","levels":[{"description":"high","value":0},"low"]}),
            json!({"min":0,"max":10,"levels":["low",{"description":"middle","value":9},{"description":"high","value":8}]}),
        ] {
            assert!(parse_rubric(&rubric).is_err(), "accepted {rubric}");
        }
    }

    #[test]
    fn c102_valid_anchors_and_tiny_scale_preserve_order() {
        let descending = parse_rubric(&json!({"min":0,"max":100,"direction":"descending",
            "levels":["high",{"description":"medium","value":20},"low"]}))
        .unwrap();
        assert_eq!(
            (0..3)
                .map(|i| descending.level_scale_value(i))
                .collect::<Vec<_>>(),
            vec![100., 20., 0.]
        );
        let tiny =
            parse_rubric(&json!({"min":0,"max":1e-12,"levels":["low","medium","high"]})).unwrap();
        assert_eq!(tiny.level_scale_value(1), 5e-13);
        assert_eq!(tiny.level_scale_value(2), tiny.max);
        assert_eq!(tiny.from_scale(tiny.max), 1.0);
    }

    #[test]
    fn critical_criterion_requires_an_explicit_boolean_when_present() {
        for invalid in [
            json!("true"),
            json!("false"),
            json!(1),
            json!(0),
            Value::Null,
            json!([]),
            json!({}),
        ] {
            let spec =
                json!({"criteria":[{"id":"required","critical":invalid,"rubric":["low","high"]}]});
            let err = parse_multi_criteria_rubric(&spec).unwrap_err();
            assert!(err.to_string().contains("critical"), "{spec}: {err}");
        }
        for critical in [None, Some(false), Some(true)] {
            let mut required = json!({"id":"required","weight":1,"rubric":["absent","present"]});
            if let Some(value) = critical {
                required["critical"] = json!(value);
            }
            let spec = parse_multi_criteria_rubric(&json!({"criteria":[
                {"weight":3,"rubric":["low","high"]}, required
            ]}))
            .unwrap();
            let out = score_multi_criteria("high", &spec, score);
            assert_eq!(out.abstained, critical == Some(true), "{out:?}");
            assert!(!out.action_authorized);
        }
    }

    #[test]
    fn c102_multi_criteria_rejects_duplicate_ids_and_weight_overflow() {
        for criteria in [
            json!([{"id":"same","rubric":["low","high"]},{"id":"same","rubric":["low","high"]}]),
            json!([{"id":" ","rubric":["low","high"]}]),
            json!([{"weight":"1","rubric":["low","high"]}]),
            json!([{"weight":1e308,"rubric":["low","high"]},{"weight":1e308,"rubric":["low","high"]}]),
        ] {
            assert!(parse_multi_criteria_rubric(&json!({"criteria":criteria})).is_err());
        }
    }

    #[test]
    fn c102_multi_criteria_weight_scaling_is_invariant() {
        let build = |scale: f64| {
            parse_multi_criteria_rubric(&json!({"criteria":[
                {"weight":scale,"rubric":["no encryption","verified encryption"]},
                {"weight":2.*scale,"rubric":["no backup","verified backup"]}
            ]}))
            .unwrap()
        };
        let evaluate = |scale| {
            score_multi_criteria(
                "Verified encryption and verified backup",
                &build(scale),
                score,
            )
        };
        let ordinary = evaluate(1.);
        let small = evaluate(1e-12);
        assert!(!ordinary.abstained);
        assert_eq!(ordinary.abstained, small.abstained);
        assert_eq!(ordinary.overall_score, small.overall_score);
        assert_eq!(ordinary.interval_80, small.interval_80);
    }

    #[test]
    fn c102_score_presentation_stays_in_range_and_preserves_narrow_scales() {
        assert_eq!(rounded_scale_score(0.00045, 0.0004, 0.0005), 0.00045);
        assert_eq!(rounded_scale_score(1.234567, 0., 5.), 1.235);
        assert_eq!(rounded_scale_score(1.0001, 1.0001, 3.), 1.0001);
        assert_eq!(rounded_scale_score(1e308, 0., 1e308), 1e308);
        let rubric =
            parse_rubric(&json!({"min":1e-12,"max":3e-12,"levels":["low","high"]})).unwrap();
        let out = score("", &rubric);
        assert!(out.abstained);
        assert!((out.score - 2e-12).abs() <= 2e-12 * f64::EPSILON);
    }
}
