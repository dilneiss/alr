//! Transport input bounds for the dynamic primitives.
//!
//! The HTTP body limit (1 MiB by default) bounds bytes, not work. A single body
//! can still ask the runtime to align one input against thousands of candidate
//! descriptions, or build a rubric with thousands of levels. These limits bound
//! the *semantic* input so a caller cannot turn a small request into unbounded
//! CPU work, and they fail with an explicit diagnostic instead of a truncated
//! decision.

use serde_json::Value;
use std::fmt;

pub const DEFAULT_MAX_TEXT_BYTES: usize = 16 * 1024;
pub const DEFAULT_MAX_CANDIDATES: usize = 128;
pub const DEFAULT_MAX_CANDIDATE_BYTES: usize = 4096;
pub const DEFAULT_MAX_RUBRIC_LEVELS: usize = 32;
pub const DEFAULT_MAX_PROPOSITION_BYTES: usize = 4096;

#[derive(Debug, Clone)]
pub struct InputLimits {
    pub max_text_bytes: usize,
    pub max_candidates: usize,
    pub max_candidate_bytes: usize,
    pub max_rubric_levels: usize,
    pub max_proposition_bytes: usize,
}

impl Default for InputLimits {
    fn default() -> Self {
        Self {
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
            max_candidates: DEFAULT_MAX_CANDIDATES,
            max_candidate_bytes: DEFAULT_MAX_CANDIDATE_BYTES,
            max_rubric_levels: DEFAULT_MAX_RUBRIC_LEVELS,
            max_proposition_bytes: DEFAULT_MAX_PROPOSITION_BYTES,
        }
    }
}

impl InputLimits {
    /// Operator overrides. Invalid values are ignored rather than silently
    /// adopting a different policy; the defaults stay in force and are reported
    /// by `/v1/diagnostics`.
    pub fn from_env() -> Self {
        let mut limits = Self::default();
        if let Some(value) = env_usize("ALR_MAX_INPUT_BYTES") {
            limits.max_text_bytes = value.clamp(256, 1024 * 1024);
        }
        if let Some(value) = env_usize("ALR_MAX_DYNAMIC_CANDIDATES") {
            limits.max_candidates = value.clamp(1, 4096);
        }
        if let Some(value) = env_usize("ALR_MAX_CANDIDATE_BYTES") {
            limits.max_candidate_bytes = value.clamp(64, 64 * 1024);
        }
        if let Some(value) = env_usize("ALR_MAX_RUBRIC_LEVELS") {
            limits.max_rubric_levels = value.clamp(2, 1024);
        }
        limits
    }

    pub fn snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "max_text_bytes": self.max_text_bytes,
            "max_candidates": self.max_candidates,
            "max_candidate_bytes": self.max_candidate_bytes,
            "max_rubric_levels": self.max_rubric_levels,
            "max_proposition_bytes": self.max_proposition_bytes,
        })
    }
}

fn env_usize(key: &str) -> Option<usize> {
    std::env::var(key).ok()?.trim().parse().ok()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputLimitError(pub String);

impl fmt::Display for InputLimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "input limit exceeded: {}", self.0)
    }
}

impl std::error::Error for InputLimitError {}

impl InputLimits {
    pub fn check_text(&self, field: &str, text: &str) -> Result<(), InputLimitError> {
        if text.len() > self.max_text_bytes {
            return Err(InputLimitError(format!(
                "`{field}` is {} bytes; the limit is {}",
                text.len(),
                self.max_text_bytes
            )));
        }
        Ok(())
    }

    pub fn check_proposition(&self, proposition: &str) -> Result<(), InputLimitError> {
        if proposition.len() > self.max_proposition_bytes {
            return Err(InputLimitError(format!(
                "`proposition` is {} bytes; the limit is {}",
                proposition.len(),
                self.max_proposition_bytes
            )));
        }
        Ok(())
    }

    /// Validate and bound a `choice` criteria payload. Returns the candidate count.
    pub fn check_choice(&self, criteria: &Value) -> Result<usize, InputLimitError> {
        let candidates = alr_models::dynamic_choice::candidates_from_criteria(criteria)
            .map_err(|error| InputLimitError(format!("invalid `criteria`: {error}")))?;
        if candidates.len() > self.max_candidates {
            return Err(InputLimitError(format!(
                "{} candidates were supplied; the limit is {}",
                candidates.len(),
                self.max_candidates
            )));
        }
        for candidate in &candidates {
            if candidate.label.len() > 128 {
                return Err(InputLimitError(
                    "candidate labels are limited to 128 bytes".to_string(),
                ));
            }
            if candidate.description.len() > self.max_candidate_bytes {
                return Err(InputLimitError(format!(
                    "candidate `{}` description is {} bytes; the limit is {}",
                    candidate.label,
                    candidate.description.len(),
                    self.max_candidate_bytes
                )));
            }
        }
        Ok(candidates.len())
    }

    /// Validate and bound a `score` rubric. Returns the level count.
    pub fn check_rubric(&self, criteria: &Value) -> Result<usize, InputLimitError> {
        // Multi-criteria Score rubric: `{ "rubric_id": ..., "min": ..., "max": ..., "criteria": [ { "rubric": ... } ] }`
        if let Some(sub_arr) = criteria.get("criteria").and_then(Value::as_array) {
            if sub_arr.len() > self.max_rubric_levels {
                return Err(InputLimitError(format!(
                    "{} criteria supplied; the limit is {}",
                    sub_arr.len(),
                    self.max_rubric_levels
                )));
            }
            let mut total_levels = 0usize;
            for item in sub_arr {
                let sub = item.get("rubric").unwrap_or(item);
                total_levels += self.check_rubric(sub)?;
            }
            alr_models::dynamic_score::parse_multi_criteria_rubric(criteria).map_err(|error| {
                InputLimitError(format!("invalid multi-criteria `criteria`: {error}"))
            })?;
            return Ok(total_levels);
        }
        let levels = rubric_levels(criteria);
        let count = levels
            .map(|items| items.len())
            .ok_or_else(|| InputLimitError("`criteria` is not a rubric".to_string()))?;
        if count > self.max_rubric_levels {
            return Err(InputLimitError(format!(
                "{count} rubric levels were supplied; the limit is {}",
                self.max_rubric_levels
            )));
        }
        if let Some(items) = levels {
            for item in items {
                let size = match item {
                    Value::String(text) => text.len(),
                    Value::Object(map) => map
                        .get("description")
                        .or_else(|| map.get("text"))
                        .and_then(|value| value.as_str())
                        .map(str::len)
                        .unwrap_or(0),
                    _ => 0,
                };
                if size > self.max_candidate_bytes {
                    return Err(InputLimitError(format!(
                        "rubric level description is {size} bytes; the limit is {}",
                        self.max_candidate_bytes
                    )));
                }
            }
        }
        alr_models::dynamic_score::parse_rubric(criteria)
            .map_err(|error| InputLimitError(format!("invalid `criteria`: {error}")))?;
        Ok(count)
    }
}

fn rubric_levels(criteria: &Value) -> Option<&Vec<Value>> {
    criteria
        .as_array()
        .or_else(|| criteria.get("levels").and_then(Value::as_array))
        .or_else(|| criteria.get("criteria").and_then(Value::as_array))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bounds_choice_candidates() {
        let limits = InputLimits {
            max_candidates: 2,
            ..Default::default()
        };
        let criteria = json!({"a": "first", "b": "second", "c": "third"});
        let error = limits.check_choice(&criteria).unwrap_err();
        assert!(error.to_string().contains("3 candidates"));
        assert_eq!(limits.check_choice(&json!({"a": "x"})).unwrap(), 1);
    }

    #[test]
    fn bounds_rubric_levels_and_validates_shape() {
        let limits = InputLimits {
            max_rubric_levels: 2,
            ..Default::default()
        };
        assert!(limits.check_rubric(&json!(["low", "high"])).is_ok());
        assert!(limits.check_rubric(&json!(["low", "mid", "high"])).is_err());
        assert!(limits.check_rubric(&json!({"levels": 4})).is_err());
    }

    #[test]
    fn rejects_malformed_critical_criterion_at_input_boundary() {
        let limits = InputLimits::default();
        for invalid in [json!("true"), json!(1), Value::Null] {
            let spec =
                json!({"criteria":[{"id":"required","critical":invalid,"rubric":["low","high"]}]});
            assert!(limits
                .check_rubric(&spec)
                .unwrap_err()
                .to_string()
                .contains("critical"));
        }
        for valid in [json!(true), json!(false)] {
            let spec =
                json!({"criteria":[{"id":"required","critical":valid,"rubric":["low","high"]}]});
            assert_eq!(limits.check_rubric(&spec).unwrap(), 2);
        }
    }

    #[test]
    fn bounds_text_and_proposition() {
        let limits = InputLimits {
            max_text_bytes: 8,
            max_proposition_bytes: 4,
            ..Default::default()
        };
        assert!(limits.check_text("state", "12345678").is_ok());
        assert!(limits.check_text("state", "123456789").is_err());
        assert!(limits.check_proposition("12345").is_err());
    }
}
