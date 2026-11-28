//! Constrained deterministic predicate evaluation for Noul (§15) and
//! monotonic ordinal cumulative-link regression for Score (§16).
//!
//! Keeps deterministic arithmetic/temporal/field logic strictly separate from
//! heuristic or probabilistic scoring, and explicitly abstains when required state
//! fields are missing, unparseable, or unit-incompatible.

use crate::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use crate::cognitive::spearman;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Structured deterministic predicate DSL for `noul` checks (§15).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum PredicateExpr {
    GreaterThan {
        field: String,
        value: f64,
        #[serde(default)]
        unit: Option<String>,
    },
    LessThan {
        field: String,
        value: f64,
        #[serde(default)]
        unit: Option<String>,
    },
    Equal {
        field: String,
        value: Value,
        #[serde(default)]
        unit: Option<String>,
    },
    Between {
        field: String,
        min: f64,
        max: f64,
        #[serde(default)]
        unit: Option<String>,
    },
    Contains {
        field: String,
        needle: String,
        #[serde(default)]
        case_sensitive: bool,
    },
    AllOf {
        clauses: Vec<PredicateExpr>,
    },
    AnyOf {
        clauses: Vec<PredicateExpr>,
    },
    Not {
        clause: Box<PredicateExpr>,
    },
    DateBefore {
        field: String,
        date: String,
    },
    DateAfter {
        field: String,
        date: String,
    },
    DurationExceeds {
        field: String,
        seconds: f64,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PredicateDecision {
    True,
    False,
    Abstain,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PredicateEvalOutcome {
    pub decision: PredicateDecision,
    pub p_true: f32,
    pub affirmative: Vec<String>,
    pub negative: Vec<String>,
    pub abstain_reason: Option<String>,
}

/// Extract flattened field -> Value map from JSON text or `key: value` / `key = value` lines.
pub fn parse_state_fields(raw_state: &str) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    let trimmed = raw_state.trim();
    if trimmed.is_empty() {
        return out;
    }
    if trimmed.starts_with('{') {
        if let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(trimmed) {
            flatten_json_obj("", &obj, &mut out);
            return out;
        }
    }
    for segment in trimmed.split(['\n', ';']) {
        let seg = segment.trim();
        let split = seg.split_once(':').or_else(|| seg.split_once('='));
        if let Some((k, v)) = split {
            let key = normalize_field_key(k);
            let val_s = v.trim();
            if !key.is_empty() && !val_s.is_empty() {
                if let Ok(parsed) = serde_json::from_str::<Value>(val_s) {
                    out.insert(key, parsed);
                } else {
                    out.insert(key, Value::String(val_s.to_string()));
                }
            }
        }
    }
    out
}

fn flatten_json_obj(
    prefix: &str,
    obj: &serde_json::Map<String, Value>,
    out: &mut BTreeMap<String, Value>,
) {
    for (k, v) in obj {
        let norm_k = normalize_field_key(k);
        let full = if prefix.is_empty() {
            norm_k.clone()
        } else {
            format!("{prefix}.{norm_k}")
        };
        match v {
            Value::Object(nested) => flatten_json_obj(&full, nested, out),
            other => {
                out.insert(full.clone(), other.clone());
                if !prefix.is_empty() {
                    out.entry(norm_k).or_insert_with(|| other.clone());
                }
            }
        }
    }
}

fn normalize_field_key(k: &str) -> String {
    k.trim().to_ascii_lowercase().replace([' ', '-'], "_")
}

fn lookup_field<'a>(fields: &'a BTreeMap<String, Value>, field: &str) -> Option<&'a Value> {
    let key = normalize_field_key(field);
    fields.get(&key).or_else(|| {
        fields
            .iter()
            .find(|(k, _)| k.rsplit('.').next() == Some(key.as_str()))
            .map(|(_, v)| v)
    })
}

/// Parse number + optional detected unit (`%`, `usd`, `brl`, `s`, `m`, `h`, `d`, `cents`).
pub fn parse_numeric_with_unit(v: &Value) -> Option<(f64, Option<String>)> {
    match v {
        Value::Number(n) => n.as_f64().map(|x| (x, None)),
        Value::String(s) => parse_numeric_str(s),
        Value::Bool(b) => Some((if *b { 1.0 } else { 0.0 }, Some("bool".into()))),
        _ => None,
    }
}

pub fn parse_numeric_str(raw: &str) -> Option<(f64, Option<String>)> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let unit = if lower.contains('%') || lower.contains("pct") || lower.contains("percent") {
        Some("%".to_string())
    } else if lower.contains("cents") || lower.contains("centavos") {
        Some("cents".to_string())
    } else if lower.contains("r$")
        || lower.contains("brl")
        || lower.contains('$')
        || lower.contains("usd")
        || lower.contains("eur")
    {
        Some("currency".to_string())
    } else if let Some((secs, _u)) = parse_duration_seconds_with_tag(s) {
        return Some((secs, Some("seconds".to_string())));
    } else {
        None
    };

    let filtered: String = s
        .chars()
        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-'))
        .collect();
    if filtered.is_empty() || filtered == "-" || filtered == "." || filtered == "," {
        return None;
    }
    // Handle both US (`1,250.50`) and BR/EU (`1.250,50`) separators cleanly.
    let canonical = if filtered.contains(',') && filtered.contains('.') {
        let last_c = filtered.rfind(',');
        let last_d = filtered.rfind('.');
        if last_c > last_d {
            filtered.replace('.', "").replace(',', ".")
        } else {
            filtered.replace(',', "")
        }
    } else if filtered.contains(',') {
        let parts: Vec<&str> = filtered.split(',').collect();
        if parts.len() == 2 && parts[1].len() <= 2 {
            filtered.replace(',', ".")
        } else {
            filtered.replace(',', "")
        }
    } else {
        filtered
    };
    canonical.parse::<f64>().ok().map(|n| (n, unit))
}

fn convert_to_target_unit(
    val: f64,
    src_unit: Option<&str>,
    target_unit: Option<&str>,
) -> Option<f64> {
    match (src_unit, target_unit) {
        (_, None) | (None, Some("currency")) | (None, Some("%")) => Some(val),
        (Some(su), Some(tu)) if su == tu => Some(val),
        (Some("cents"), Some("currency" | "usd" | "brl" | "dollars")) => Some(val / 100.0),
        (Some("currency" | "usd" | "brl" | "dollars"), Some("cents")) => Some(val * 100.0),
        (Some("seconds"), Some("seconds" | "s")) => Some(val),
        (Some("seconds"), Some("minutes" | "m" | "min")) => Some(val / 60.0),
        (Some("seconds"), Some("hours" | "h" | "hr")) => Some(val / 3600.0),
        (Some("seconds"), Some("days" | "d")) => Some(val / 86400.0),
        (Some("currency"), Some("usd" | "brl" | "eur")) => Some(val),
        (Some(_), Some(_)) => None,
        (None, Some(_)) => Some(val),
    }
}

fn parse_duration_seconds_with_tag(raw: &str) -> Option<(f64, &'static str)> {
    let lower = raw.trim().to_ascii_lowercase();
    let num_end = lower
        .char_indices()
        .take_while(|&(_, c)| c.is_ascii_digit() || matches!(c, '.' | ',' | ' '))
        .map(|(i, c)| i + c.len_utf8())
        .last()?;
    let num_str = lower[..num_end].trim().replace(',', ".");
    let val: f64 = num_str.parse().ok()?;
    let unit_str = lower[num_end..].trim();
    if matches!(
        unit_str,
        "s" | "sec" | "secs" | "second" | "seconds" | "segundo" | "segundos"
    ) {
        Some((val, "seconds"))
    } else if matches!(
        unit_str,
        "m" | "min" | "mins" | "minute" | "minutes" | "minuto" | "minutos"
    ) {
        Some((val * 60.0, "seconds"))
    } else if matches!(
        unit_str,
        "h" | "hr" | "hrs" | "hour" | "hours" | "hora" | "horas"
    ) {
        Some((val * 3600.0, "seconds"))
    } else if matches!(unit_str, "d" | "day" | "days" | "dia" | "dias") {
        Some((val * 86400.0, "seconds"))
    } else if matches!(
        unit_str,
        "w" | "wk" | "week" | "weeks" | "semana" | "semanas"
    ) {
        Some((val * 604800.0, "seconds"))
    } else {
        None
    }
}

/// Parse `YYYY-MM-DD` or `DD/MM/YYYY` into `(year, month, day)`.
pub fn parse_date_ymd(raw: &str) -> Option<(i32, u32, u32)> {
    let s = raw.trim().split('T').next().unwrap_or(raw).trim();
    if let Some((y, rest)) = s.split_once('-') {
        let parts: Vec<&str> = rest.split('-').collect();
        if parts.len() == 2 && y.len() == 4 {
            let yy: i32 = y.parse().ok()?;
            let mm: u32 = parts[0].parse().ok()?;
            let dd: u32 = parts[1].parse().ok()?;
            if (1..=12).contains(&mm) && (1..=31).contains(&dd) {
                return Some((yy, mm, dd));
            }
        }
    }
    if let Some((d, rest)) = s.split_once('/') {
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() == 2 && parts[1].len() == 4 {
            let dd: u32 = d.parse().ok()?;
            let mm: u32 = parts[0].parse().ok()?;
            let yy: i32 = parts[1].parse().ok()?;
            if (1..=12).contains(&mm) && (1..=31).contains(&dd) {
                return Some((yy, mm, dd));
            }
        }
    }
    None
}

/// Evaluate a structured [`PredicateExpr`] over extracted state fields using strict 3-valued logic.
pub fn evaluate_predicate(expr: &PredicateExpr, raw_state: &str) -> PredicateEvalOutcome {
    let fields = parse_state_fields(raw_state);
    eval_pred_map(expr, &fields)
}

fn eval_pred_map(expr: &PredicateExpr, fields: &BTreeMap<String, Value>) -> PredicateEvalOutcome {
    match expr {
        PredicateExpr::GreaterThan { field, value, unit } => {
            let Some(v) = lookup_field(fields, field) else {
                return abstain(&format!("missing field `{field}`"));
            };
            let Some((raw_num, src_unit)) = parse_numeric_with_unit(v) else {
                return abstain(&format!("unparseable numeric `{field}`"));
            };
            let target_unit = unit.as_deref().map(|u| u.to_ascii_lowercase());
            let Some(lhs) =
                convert_to_target_unit(raw_num, src_unit.as_deref(), target_unit.as_deref())
            else {
                return abstain(&format!("incompatible unit for `{field}`"));
            };
            let ok = lhs > *value;
            bool_outcome(ok, format!("{field}={lhs:.3} > {value:.3}"))
        }
        PredicateExpr::LessThan { field, value, unit } => {
            let Some(v) = lookup_field(fields, field) else {
                return abstain(&format!("missing field `{field}`"));
            };
            let Some((raw_num, src_unit)) = parse_numeric_with_unit(v) else {
                return abstain(&format!("unparseable numeric `{field}`"));
            };
            let target_unit = unit.as_deref().map(|u| u.to_ascii_lowercase());
            let Some(lhs) =
                convert_to_target_unit(raw_num, src_unit.as_deref(), target_unit.as_deref())
            else {
                return abstain(&format!("incompatible unit for `{field}`"));
            };
            let ok = lhs < *value;
            bool_outcome(ok, format!("{field}={lhs:.3} < {value:.3}"))
        }
        PredicateExpr::Between {
            field,
            min,
            max,
            unit,
        } => {
            if min > max {
                return abstain(&format!("invalid interval [{min}, {max}]"));
            }
            let Some(v) = lookup_field(fields, field) else {
                return abstain(&format!("missing field `{field}`"));
            };
            let Some((raw_num, src_unit)) = parse_numeric_with_unit(v) else {
                return abstain(&format!("unparseable numeric `{field}`"));
            };
            let target_unit = unit.as_deref().map(|u| u.to_ascii_lowercase());
            let Some(lhs) =
                convert_to_target_unit(raw_num, src_unit.as_deref(), target_unit.as_deref())
            else {
                return abstain(&format!("incompatible unit for `{field}`"));
            };
            let ok = lhs >= *min && lhs <= *max;
            bool_outcome(ok, format!("{min} <= {field}={lhs:.3} <= {max}"))
        }
        PredicateExpr::Equal { field, value, unit } => {
            let Some(v) = lookup_field(fields, field) else {
                return abstain(&format!("missing field `{field}`"));
            };
            if let (Some((ln, su)), Some((rn, tu))) =
                (parse_numeric_with_unit(v), parse_numeric_with_unit(value))
            {
                let target_u = unit.as_deref().map(|u| u.to_ascii_lowercase()).or(tu);
                let Some(lhs) = convert_to_target_unit(ln, su.as_deref(), target_u.as_deref())
                else {
                    return abstain(&format!("incompatible unit for `{field}`"));
                };
                let ok = (lhs - rn).abs() <= 1e-6;
                return bool_outcome(ok, format!("{field}={lhs:.3} == {rn:.3}"));
            }
            let ls = match v {
                Value::String(s) => s.trim().to_ascii_lowercase(),
                Value::Bool(b) => b.to_string(),
                other => other.to_string(),
            };
            let rs = match value {
                Value::String(s) => s.trim().to_ascii_lowercase(),
                Value::Bool(b) => b.to_string(),
                other => other.to_string(),
            };
            bool_outcome(ls == rs, format!("{field} == {rs}"))
        }
        PredicateExpr::Contains {
            field,
            needle,
            case_sensitive,
        } => {
            let Some(v) = lookup_field(fields, field) else {
                return abstain(&format!("missing field `{field}`"));
            };
            let hay = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let ok = if *case_sensitive {
                hay.contains(needle)
            } else {
                hay.to_ascii_lowercase()
                    .contains(&needle.to_ascii_lowercase())
            };
            bool_outcome(ok, format!("{field} contains `{needle}`"))
        }
        PredicateExpr::DateBefore { field, date } => {
            let Some(rhs) = parse_date_ymd(date) else {
                return abstain(&format!("invalid target date `{date}`"));
            };
            let Some(v) = lookup_field(fields, field) else {
                return abstain(&format!("missing date field `{field}`"));
            };
            let Some(lhs_str) = v.as_str() else {
                return abstain(&format!("non-string date field `{field}`"));
            };
            let Some(lhs) = parse_date_ymd(lhs_str) else {
                return abstain(&format!("unparseable date `{lhs_str}`"));
            };
            bool_outcome(lhs < rhs, format!("{field}={lhs_str} < {date}"))
        }
        PredicateExpr::DateAfter { field, date } => {
            let Some(rhs) = parse_date_ymd(date) else {
                return abstain(&format!("invalid target date `{date}`"));
            };
            let Some(v) = lookup_field(fields, field) else {
                return abstain(&format!("missing date field `{field}`"));
            };
            let Some(lhs_str) = v.as_str() else {
                return abstain(&format!("non-string date field `{field}`"));
            };
            let Some(lhs) = parse_date_ymd(lhs_str) else {
                return abstain(&format!("unparseable date `{lhs_str}`"));
            };
            bool_outcome(lhs > rhs, format!("{field}={lhs_str} > {date}"))
        }
        PredicateExpr::DurationExceeds { field, seconds } => {
            let Some(v) = lookup_field(fields, field) else {
                return abstain(&format!("missing duration field `{field}`"));
            };
            let dur_s = match v {
                Value::String(s) => parse_duration_seconds_with_tag(s).map(|x| x.0),
                Value::Number(n) => n.as_f64(),
                _ => None,
            };
            let Some(lhs_secs) = dur_s else {
                return abstain(&format!("unparseable duration `{field}`"));
            };
            bool_outcome(
                lhs_secs > *seconds,
                format!("{field}={lhs_secs:.1}s > {seconds:.1}s"),
            )
        }
        PredicateExpr::AllOf { clauses } => {
            if clauses.is_empty() {
                return abstain("empty AllOf clauses");
            }
            let mut aff = Vec::new();
            let mut abstains = Vec::new();
            for c in clauses {
                let res = eval_pred_map(c, fields);
                match res.decision {
                    // Kleene strong logic: False short-circuits AllOf to False!
                    PredicateDecision::False => {
                        return PredicateEvalOutcome {
                            decision: PredicateDecision::False,
                            p_true: 0.04,
                            affirmative: aff,
                            negative: res.negative,
                            abstain_reason: None,
                        };
                    }
                    PredicateDecision::Abstain => {
                        if let Some(r) = res.abstain_reason {
                            abstains.push(r);
                        }
                    }
                    PredicateDecision::True => aff.extend(res.affirmative),
                }
            }
            if !abstains.is_empty() {
                return abstain(&abstains.join("; "));
            }
            PredicateEvalOutcome {
                decision: PredicateDecision::True,
                p_true: 0.96,
                affirmative: aff,
                negative: Vec::new(),
                abstain_reason: None,
            }
        }
        PredicateExpr::AnyOf { clauses } => {
            if clauses.is_empty() {
                return abstain("empty AnyOf clauses");
            }
            let mut neg = Vec::new();
            let mut abstains = Vec::new();
            for c in clauses {
                let res = eval_pred_map(c, fields);
                match res.decision {
                    // Kleene strong logic: True short-circuits AnyOf to True!
                    PredicateDecision::True => {
                        return PredicateEvalOutcome {
                            decision: PredicateDecision::True,
                            p_true: 0.96,
                            affirmative: res.affirmative,
                            negative: neg,
                            abstain_reason: None,
                        };
                    }
                    PredicateDecision::Abstain => {
                        if let Some(r) = res.abstain_reason {
                            abstains.push(r);
                        }
                    }
                    PredicateDecision::False => neg.extend(res.negative),
                }
            }
            if !abstains.is_empty() {
                return abstain(&abstains.join("; "));
            }
            PredicateEvalOutcome {
                decision: PredicateDecision::False,
                p_true: 0.04,
                affirmative: Vec::new(),
                negative: neg,
                abstain_reason: None,
            }
        }
        PredicateExpr::Not { clause } => {
            let res = eval_pred_map(clause, fields);
            match res.decision {
                PredicateDecision::True => PredicateEvalOutcome {
                    decision: PredicateDecision::False,
                    p_true: 0.04,
                    affirmative: Vec::new(),
                    negative: res.affirmative,
                    abstain_reason: None,
                },
                PredicateDecision::False => PredicateEvalOutcome {
                    decision: PredicateDecision::True,
                    p_true: 0.96,
                    affirmative: res.negative,
                    negative: Vec::new(),
                    abstain_reason: None,
                },
                PredicateDecision::Abstain => res,
            }
        }
    }
}

fn abstain(reason: &str) -> PredicateEvalOutcome {
    PredicateEvalOutcome {
        decision: PredicateDecision::Abstain,
        p_true: 0.50,
        affirmative: Vec::new(),
        negative: Vec::new(),
        abstain_reason: Some(reason.to_string()),
    }
}

fn bool_outcome(ok: bool, tag: String) -> PredicateEvalOutcome {
    if ok {
        PredicateEvalOutcome {
            decision: PredicateDecision::True,
            p_true: 0.96,
            affirmative: vec![tag],
            negative: Vec::new(),
            abstain_reason: None,
        }
    } else {
        PredicateEvalOutcome {
            decision: PredicateDecision::False,
            p_true: 0.04,
            affirmative: Vec::new(),
            negative: vec![tag],
            abstain_reason: None,
        }
    }
}

/// Optional deterministic NL-to-predicate extractor when a prompt uses explicit field+operator syntax
/// (e.g. `criteria["predicate"]` or `"amount > 500"`, `"date before 2026-12-01"`, `"duration > 24 hours"`).
pub fn try_extract_predicate(
    criteria: Option<&Value>,
    instructions: Option<&str>,
    proposition: Option<&str>,
) -> Option<PredicateExpr> {
    if let Some(Value::Object(obj)) = criteria {
        if let Some(pred_val) = obj.get("predicate") {
            if let Ok(expr) = serde_json::from_value::<PredicateExpr>(pred_val.clone()) {
                return Some(expr);
            }
        }
    }
    let instr = instructions.unwrap_or("");
    let prop = proposition.unwrap_or("");
    let might_have_op = [instr, prop].into_iter().any(|s| {
        s.contains('>')
            || s.contains('<')
            || s.contains("==")
            || s.as_bytes()
                .windows(7)
                .any(|w| w.eq_ignore_ascii_case(b"between"))
    });
    if !might_have_op {
        return None;
    }
    let combined = format!("{instr} {prop}").trim().to_ascii_lowercase();
    if combined.is_empty() {
        return None;
    }
    // Check explicit bracketed or operator notation `[field > val]` or `field > value` when state uses structured fields.
    for op in [">", "<", "==", "between"] {
        if let Some((lhs_raw, rhs_raw)) = combined.split_once(op) {
            let field_tok = lhs_raw
                .split_whitespace()
                .last()
                .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '.'))
                .unwrap_or("");
            if field_tok.len() < 2
                || matches!(
                    field_tok,
                    "is" | "are" | "was" | "more" | "greater" | "less" | "than"
                )
            {
                continue;
            }
            if op == ">" {
                if let Some((num, unit)) = parse_numeric_str(rhs_raw) {
                    return Some(PredicateExpr::GreaterThan {
                        field: field_tok.to_string(),
                        value: num,
                        unit,
                    });
                }
            } else if op == "<" {
                if let Some((num, unit)) = parse_numeric_str(rhs_raw) {
                    return Some(PredicateExpr::LessThan {
                        field: field_tok.to_string(),
                        value: num,
                        unit,
                    });
                }
            }
        }
    }
    None
}

// =============================================================================
// §16 Ordinal & Monotonic Regression Predictor for Score
// =============================================================================

/// Pool-Adjacent Violators Algorithm (PAVA) isotonic projection forcing non-increasing
/// cumulative exceedance probabilities `1 >= p(Y>=1) >= p(Y>=2) >= ... >= p(Y>=L-1) >= 0`.
pub fn project_monotone_non_increasing(cum_probs: &[f64]) -> Vec<f64> {
    if cum_probs.is_empty() {
        return Vec::new();
    }
    // Apply standard non-decreasing PAVA on negated values (`-p`), then negate back.
    let mut blocks: Vec<(f64, usize)> = Vec::with_capacity(cum_probs.len());
    for &p in cum_probs {
        let neg = -p.clamp(0.0, 1.0);
        blocks.push((neg, 1));
        while blocks.len() >= 2 {
            let n = blocks.len();
            let (v1, w1) = blocks[n - 2];
            let (v2, w2) = blocks[n - 1];
            if v1 > v2 {
                let merged_v = (v1 * w1 as f64 + v2 * w2 as f64) / (w1 + w2) as f64;
                blocks.pop();
                blocks.pop();
                blocks.push((merged_v, w1 + w2));
            } else {
                break;
            }
        }
    }
    let mut out = Vec::with_capacity(cum_probs.len());
    for (v, w) in blocks {
        let pos = (-v).clamp(0.0, 1.0);
        for _ in 0..w {
            out.push(pos);
        }
    }
    out
}

/// Canonical text pair representation for ASSIN 2 5-level ordinal STS regression,
/// matching exact token-overlap normalization between training and read-only final evaluation.
pub fn format_assin2_ordinal_pair(premise: &str, hypothesis: &str) -> String {
    let p_toks: std::collections::BTreeSet<String> = premise
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_string)
        .collect();
    let h_toks: std::collections::BTreeSet<String> = hypothesis
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_string)
        .collect();
    let overlap = p_toks.intersection(&h_toks).count();
    format!("{premise} [SEP] {hypothesis} [overlap={overlap}]")
}

/// Ordinal cumulative-link linear sparse classifier enforcing strict ordinal probability simplex (§16).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrdinalScorePredictor {
    pub num_levels: usize,
    pub cumulative_heads: Vec<SparseLinearClassifier>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrdinalPrediction {
    pub expected_score: f64,
    pub predicted_level: usize,
    pub level_probabilities: Vec<f64>,
    pub cumulative_exceedance: Vec<f64>,
    pub confidence: f64,
}

impl OrdinalScorePredictor {
    /// Fit $L - 1$ cumulative binary boundary classifiers $P(Y \ge k \mid x)$ for $k = 1 \dots L-1$.
    pub fn fit(
        texts: &[&str],
        gold_levels: &[usize],
        num_levels: usize,
        seed: u64,
    ) -> Result<Self> {
        if num_levels < 2 || texts.len() != gold_levels.len() || texts.is_empty() {
            anyhow::bail!("ordinal predictor requires >=2 levels and equal non-empty texts/levels");
        }
        let mut heads = Vec::with_capacity(num_levels - 1);
        for k in 1..num_levels {
            let labels: Vec<&str> = gold_levels
                .iter()
                .map(|&y| if y >= k { "GE" } else { "LT" })
                .collect();
            let clf = SparseLinearClassifier::fit(
                texts,
                &labels,
                SparseFeatureConfig::word_and_char_student(),
                &LinearTrainConfig {
                    c_reg: 4.0,
                    epochs: 35,
                    learning_rate: 0.12,
                    batch_size: (texts.len() / 20).clamp(8, 128),
                    seed: seed + k as u64,
                },
            );
            heads.push(clf);
        }
        Ok(Self {
            num_levels,
            cumulative_heads: heads,
        })
    }

    pub fn predict(&self, text: &str) -> OrdinalPrediction {
        let raw_cum: Vec<f64> = self
            .cumulative_heads
            .iter()
            .map(|h| {
                let p = h.predict(text);
                p.probabilities.get("GE").copied().unwrap_or(0.0)
            })
            .collect();
        let cum = project_monotone_non_increasing(&raw_cum);
        let l = self.num_levels;
        let mut probs = vec![0.0f64; l];
        if l == 1 {
            probs[0] = 1.0;
        } else {
            probs[0] = (1.0 - cum[0]).clamp(0.0, 1.0);
            for k in 1..(l - 1) {
                probs[k] = (cum[k - 1] - cum[k]).clamp(0.0, 1.0);
            }
            probs[l - 1] = cum[l - 2].clamp(0.0, 1.0);
        }
        let sum: f64 = probs.iter().sum::<f64>().max(1e-12);
        for p in &mut probs {
            *p /= sum;
        }
        let expected_score: f64 = probs.iter().enumerate().map(|(i, &p)| (i as f64) * p).sum();
        let (predicted_level, confidence) = probs
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, &p)| (i, p))
            .unwrap_or((0, 0.5));
        OrdinalPrediction {
            expected_score,
            predicted_level,
            level_probabilities: probs,
            cumulative_exceedance: cum,
            confidence,
        }
    }
}

/// Complete separate Score metrics required by §16.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrdinalMetricsSummary {
    pub count: usize,
    pub mae: f64,
    pub rmse: f64,
    pub bias: f64,
    pub spearman_rho: f64,
    #[serde(default)]
    pub kendall_tau: f64,
    pub exact_agreement: f64,
    pub within_one_agreement: f64,
}

/// Deterministic Kendall's tau-b rank correlation handling ties cleanly.
pub fn kendall_tau_b(preds: &[f64], gold: &[f64]) -> f64 {
    let n = preds.len().min(gold.len());
    if n < 2 {
        return 0.0;
    }
    let eps = 1e-9;
    let mut concordant = 0.0f64;
    let mut discordant = 0.0f64;
    let mut pairs_x = 0.0f64;
    let mut pairs_y = 0.0f64;
    for i in 0..n {
        for j in (i + 1)..n {
            let dx = preds[i] - preds[j];
            let dy = gold[i] - gold[j];
            let tx = dx.abs() <= eps;
            let ty = dy.abs() <= eps;
            if !tx {
                pairs_x += 1.0;
            }
            if !ty {
                pairs_y += 1.0;
            }
            if !tx && !ty {
                if dx * dy > 0.0 {
                    concordant += 1.0;
                } else {
                    discordant += 1.0;
                }
            }
        }
    }
    let denom = (pairs_x * pairs_y).sqrt();
    if denom <= 1e-12 {
        0.0
    } else {
        (concordant - discordant) / denom
    }
}

pub fn score_ordinal_predictions(preds: &[(f64, usize)], gold: &[f64]) -> OrdinalMetricsSummary {
    let n = preds.len().min(gold.len());
    if n == 0 {
        return OrdinalMetricsSummary {
            count: 0,
            mae: 0.0,
            rmse: 0.0,
            bias: 0.0,
            spearman_rho: 0.0,
            kendall_tau: 0.0,
            exact_agreement: 0.0,
            within_one_agreement: 0.0,
        };
    }
    let pred_scores: Vec<f64> = preds.iter().take(n).map(|x| x.0).collect();
    let mut abs_sum = 0.0;
    let mut sq_sum = 0.0;
    let mut err_sum = 0.0;
    let mut exact = 0usize;
    let mut within_one = 0usize;
    for i in 0..n {
        let p = preds[i].0;
        let g = gold[i];
        let diff = p - g;
        abs_sum += diff.abs();
        sq_sum += diff * diff;
        err_sum += diff;
        let p_lvl = p.round() as isize;
        let g_lvl = g.round() as isize;
        if p_lvl == g_lvl {
            exact += 1;
        }
        if (p_lvl - g_lvl).abs() <= 1 {
            within_one += 1;
        }
    }
    let nf = n as f64;
    OrdinalMetricsSummary {
        count: n,
        mae: abs_sum / nf,
        rmse: (sq_sum / nf).sqrt(),
        bias: err_sum / nf,
        spearman_rho: spearman(&pred_scores, &gold[..n]).unwrap_or(0.0),
        kendall_tau: kendall_tau_b(&pred_scores, &gold[..n]),
        exact_agreement: exact as f64 / nf,
        within_one_agreement: within_one as f64 / nf,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_currency_percent_duration_date_and_boolean_predicates_work() {
        let state = r#"{
            "order": { "total": "R$ 1.250,50", "status": "Approved" },
            "discount_pct": "12.5%",
            "wait_time": "36 hours",
            "expires": "2026-12-01"
        }"#;
        let expr = PredicateExpr::AllOf {
            clauses: vec![
                PredicateExpr::GreaterThan {
                    field: "total".into(),
                    value: 1000.0,
                    unit: Some("currency".into()),
                },
                PredicateExpr::Between {
                    field: "discount_pct".into(),
                    min: 5.0,
                    max: 20.0,
                    unit: Some("%".into()),
                },
                PredicateExpr::DurationExceeds {
                    field: "wait_time".into(),
                    seconds: 24.0 * 3600.0,
                },
                PredicateExpr::DateBefore {
                    field: "expires".into(),
                    date: "2026-12-15".into(),
                },
                PredicateExpr::Not {
                    clause: Box::new(PredicateExpr::Equal {
                        field: "status".into(),
                        value: Value::String("rejected".into()),
                        unit: None,
                    }),
                },
            ],
        };
        let out = evaluate_predicate(&expr, state);
        assert_eq!(out.decision, PredicateDecision::True);
        assert!(out.p_true > 0.90);
    }

    #[test]
    fn missing_or_incompatible_units_abstain_cleanly() {
        let missing = evaluate_predicate(
            &PredicateExpr::GreaterThan {
                field: "amount".into(),
                value: 100.0,
                unit: None,
            },
            r#"{"status":"ok"}"#,
        );
        assert_eq!(missing.decision, PredicateDecision::Abstain);
        assert!((missing.p_true - 0.50).abs() < 1e-6);

        let unparseable = evaluate_predicate(
            &PredicateExpr::DateBefore {
                field: "deadline".into(),
                date: "2026-12-01".into(),
            },
            r#"{"deadline":"soon"}"#,
        );
        assert_eq!(unparseable.decision, PredicateDecision::Abstain);
        assert!((unparseable.p_true - 0.50).abs() < 1e-6);

        let mismatch_unit = evaluate_predicate(
            &PredicateExpr::GreaterThan {
                field: "wait_time".into(),
                value: 100.0,
                unit: Some("%".into()),
            },
            r#"{"wait_time":"12 hours"}"#,
        );
        assert_eq!(mismatch_unit.decision, PredicateDecision::Abstain);
    }

    #[test]
    fn kleene_short_circuit_handles_partial_missing_fields_soundly() {
        let state = r#"{"amount": 50}"#;
        // False AND Missing == False soundly without guessing.
        let all = evaluate_predicate(
            &PredicateExpr::AllOf {
                clauses: vec![
                    PredicateExpr::GreaterThan {
                        field: "amount".into(),
                        value: 100.0,
                        unit: None,
                    },
                    PredicateExpr::Contains {
                        field: "missing_notes".into(),
                        needle: "urgent".into(),
                        case_sensitive: false,
                    },
                ],
            },
            state,
        );
        assert_eq!(all.decision, PredicateDecision::False);

        // True OR Missing == True soundly.
        let any = evaluate_predicate(
            &PredicateExpr::AnyOf {
                clauses: vec![
                    PredicateExpr::LessThan {
                        field: "amount".into(),
                        value: 100.0,
                        unit: None,
                    },
                    PredicateExpr::Contains {
                        field: "missing_notes".into(),
                        needle: "urgent".into(),
                        case_sensitive: false,
                    },
                ],
            },
            state,
        );
        assert_eq!(any.decision, PredicateDecision::True);
    }

    #[test]
    fn pava_projection_enforces_monotone_cumulative_exceedance() {
        let raw = vec![0.70, 0.90, 0.40, 0.50, 0.10];
        let proj = project_monotone_non_increasing(&raw);
        for w in proj.windows(2) {
            assert!(w[0] >= w[1] - 1e-12, "non-monotone: {:?}", proj);
        }
    }

    #[test]
    fn ordinal_score_predictor_orders_severity_correctly() {
        let texts = vec![
            "minor question simple typo easy fix",
            "small visual glitch low impact",
            "moderate delay customer waited two hours",
            "service degraded errors spiking major incident",
            "critical production outage total data loss financial impact",
            "emergency security breach complete outage",
        ];
        let levels = vec![0, 0, 1, 2, 3, 3];
        let model = OrdinalScorePredictor::fit(&texts, &levels, 4, 7).unwrap();
        let low = model.predict("minor typo visual question");
        let high = model.predict("critical security breach financial outage");
        assert!(
            high.expected_score > low.expected_score + 0.5,
            "expected high ({}) > low ({})",
            high.expected_score,
            low.expected_score
        );
    }
}
