//! Experimental knowledge compiler.
//!
//! Turns validated examples into a compact, inspectable skill artifact so a
//! repeated problem does not need another teacher call. It deliberately reuses
//! the existing lifecycle ([`LearnedSkill`]: Proposed → Validated → Active →
//! Monitored → Degraded → Revoked) instead of introducing a second skill system.
//!
//! Two properties are enforced rather than documented:
//!
//! * **A proposal is data.** Teacher output is parsed as text. Fields that look
//!   like executable instructions (`code`, `script`, `shell`, `command`) are
//!   rejected outright — a teacher proposal must not be able to smuggle
//!   privileged code into an artifact.
//! * **A skill is not active because it compiled.** Compilation can only reach
//!   `Validated`; promotion is a separate, explicit act.

use crate::learner::{
    LabeledExample, LearnedSkill, PrototypeLearner, SkillState, ValidationReport,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const COMPILED_SCHEMA: u32 = 1;
pub const DEFAULT_MIN_ACCURACY: f32 = 0.80;

#[derive(Debug, Clone)]
pub enum CompileError {
    Rejected(String),
    ValidationFailed(String),
    NoPositives,
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(reason) => write!(f, "proposal rejected: {reason}"),
            Self::ValidationFailed(reason) => write!(f, "proposal failed validation: {reason}"),
            Self::NoPositives => write!(f, "proposal has no positive examples"),
        }
    }
}

impl std::error::Error for CompileError {}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeProposal {
    pub skill_id: String,
    pub intent: String,
    pub domain: String,
    pub origin: String,
    /// Examples the learner may fit on.
    pub examples: Vec<LabeledExample>,
    /// Held-out positives used by the validation gate.
    pub positive_checks: Vec<String>,
    /// Held-out hard negatives (must not be classified as the intent).
    pub negative_checks: Vec<String>,
    #[serde(default)]
    pub required_capabilities: Vec<String>,
    #[serde(default)]
    pub model_dependencies: Vec<String>,
}

impl KnowledgeProposal {
    pub fn from_examples(
        skill_id: impl Into<String>,
        intent: impl Into<String>,
        domain: impl Into<String>,
        examples: Vec<LabeledExample>,
    ) -> Self {
        Self {
            skill_id: skill_id.into(),
            intent: intent.into(),
            domain: domain.into(),
            origin: "runtime".to_string(),
            examples,
            positive_checks: Vec::new(),
            negative_checks: Vec::new(),
            required_capabilities: Vec::new(),
            model_dependencies: Vec::new(),
        }
    }

    /// Parse a teacher proposal from JSON, rejecting executable-looking fields.
    ///
    /// Only text is extracted. Anything that could be executed is an error, not
    /// something to sanitize silently.
    pub fn from_teacher_json(value: &Value) -> Result<Self, CompileError> {
        for forbidden in ["code", "script", "shell", "command", "exec", "eval"] {
            if let Some(field) = value.get(forbidden) {
                if !field.is_null() && field.as_str().map(|s| !s.trim().is_empty()).unwrap_or(true)
                {
                    return Err(CompileError::Rejected(format!(
                        "teacher proposal contains an executable field `{forbidden}`"
                    )));
                }
            }
        }
        let text = |key: &str| -> Result<String, CompileError> {
            value
                .get(key)
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .ok_or_else(|| CompileError::Rejected(format!("missing `{key}`")))
        };
        let intent = text("intent")?;
        let examples = value
            .get("examples")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| {
                        let text = item.get("text")?.as_str()?.to_string();
                        let label = item.get("label")?.as_str()?.to_string();
                        Some(LabeledExample::new(text, label))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        Ok(Self {
            skill_id: value
                .get("skill_id")
                .and_then(|v| v.as_str())
                .unwrap_or("compiled-skill")
                .to_string(),
            domain: value
                .get("domain")
                .and_then(|v| v.as_str())
                .unwrap_or("general")
                .to_string(),
            origin: "teacher".to_string(),
            intent,
            examples,
            positive_checks: string_list(value, "positive_checks"),
            negative_checks: string_list(value, "negative_checks"),
            required_capabilities: string_list(value, "required_capabilities"),
            model_dependencies: string_list(value, "model_dependencies"),
        })
    }
}

fn string_list(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|i| i.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledSkill {
    pub schema: u32,
    pub skill_id: String,
    pub intent: String,
    pub domain: String,
    pub version: u32,
    /// Positive prototype: tokens and weights of the intent centroid.
    pub positive_prototype: Vec<(String, f32)>,
    /// Every other learned centroid, kept as an explicit boundary.
    pub negative_prototypes: BTreeMap<String, Vec<(String, f32)>>,
    pub decision_threshold: f32,
    pub lifecycle_state: String,
    pub validation: CompiledValidation,
    pub provenance: String,
    pub required_capabilities: Vec<String>,
    pub model_dependencies: Vec<String>,
    pub calibration_artifact: Option<String>,
    pub revoked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledValidation {
    pub min_accuracy: f32,
    pub accuracy: f32,
    pub positives_passed: usize,
    pub positives_total: usize,
    pub negatives_passed: usize,
    pub negatives_total: usize,
}

#[derive(Debug, Clone)]
pub struct KnowledgeCompiler {
    pub min_accuracy: f32,
}

impl Default for KnowledgeCompiler {
    fn default() -> Self {
        Self {
            min_accuracy: DEFAULT_MIN_ACCURACY,
        }
    }
}

impl KnowledgeCompiler {
    pub fn new(min_accuracy: f32) -> Self {
        Self { min_accuracy }
    }

    /// Compile a proposal into a validated skill artifact.
    ///
    /// Returns an error when the gate fails: a candidate is never approved by
    /// lowering the threshold.
    pub fn compile(&self, proposal: &KnowledgeProposal) -> Result<CompiledSkill, CompileError> {
        if proposal.examples.iter().all(|e| e.label != proposal.intent) {
            return Err(CompileError::NoPositives);
        }
        let mut skill = LearnedSkill::propose(
            proposal.skill_id.clone(),
            proposal.domain.clone(),
            proposal.intent.clone(),
            proposal.origin.clone(),
            &proposal.examples,
        );
        let report: ValidationReport = skill.validate(
            &proposal.positive_checks,
            &proposal.negative_checks,
            self.min_accuracy,
        );
        let state = skill.state.as_str().to_string();
        let seen = report.positives_seen + report.negatives_seen;
        let passed = report.positives_passed + report.negatives_passed;
        let accuracy = if seen == 0 {
            0.0
        } else {
            passed as f32 / seen as f32
        };
        if skill.state != SkillState::Validated || !report.accepted {
            return Err(CompileError::ValidationFailed(format!(
                "accuracy {accuracy:.2} on {}/{} positives and {}/{} negatives",
                report.positives_passed,
                report.positives_seen,
                report.negatives_passed,
                report.negatives_seen
            )));
        }

        let learner: &PrototypeLearner = &skill.learner;
        let prototypes = learner.prototypes();
        let positive = prototypes
            .iter()
            .find(|(label, _)| label == &proposal.intent)
            .map(|(_, tokens)| tokens.clone())
            .unwrap_or_default();
        let negative = prototypes
            .into_iter()
            .filter(|(label, _)| label != &proposal.intent)
            .collect::<BTreeMap<_, _>>();

        Ok(CompiledSkill {
            schema: COMPILED_SCHEMA,
            skill_id: proposal.skill_id.clone(),
            intent: proposal.intent.clone(),
            domain: proposal.domain.clone(),
            version: skill.version,
            positive_prototype: positive,
            negative_prototypes: negative,
            decision_threshold: learner.min_similarity(),
            lifecycle_state: state,
            validation: CompiledValidation {
                min_accuracy: self.min_accuracy,
                accuracy,
                positives_passed: report.positives_passed,
                positives_total: report.positives_seen,
                negatives_passed: report.negatives_passed,
                negatives_total: report.negatives_seen,
            },
            provenance: format!(
                "origin={} examples={} domain={}",
                proposal.origin,
                proposal.examples.len(),
                proposal.domain
            ),
            required_capabilities: proposal.required_capabilities.clone(),
            model_dependencies: proposal.model_dependencies.clone(),
            calibration_artifact: None,
            revoked: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn proposal() -> KnowledgeProposal {
        let examples = vec![
            LabeledExample::new("cancel the invoice for Alice", "cancel_invoice"),
            LabeledExample::new("please cancel invoice ORD-2222", "cancel_invoice"),
            LabeledExample::new("send the invoice to Bob", "send_invoice"),
            LabeledExample::new("email the invoice to the client", "send_invoice"),
        ];
        let mut proposal =
            KnowledgeProposal::from_examples("skill-cancel", "cancel_invoice", "billing", examples);
        proposal.positive_checks = vec!["cancel invoice 1234".to_string()];
        proposal.negative_checks = vec!["send the invoice to the client".to_string()];
        proposal
    }

    #[test]
    fn compiles_a_validated_artifact_with_a_visible_boundary() {
        let compiled = KnowledgeCompiler::default().compile(&proposal()).unwrap();
        assert_eq!(compiled.lifecycle_state, "validated");
        assert!(!compiled.positive_prototype.is_empty());
        assert!(compiled.negative_prototypes.contains_key("send_invoice"));
        assert!(compiled.validation.accuracy >= 0.80);
        // Compilation alone never activates a skill.
        assert_ne!(compiled.lifecycle_state, "active");
    }

    #[test]
    fn failing_gate_is_an_error_not_a_weaker_threshold() {
        let mut p = proposal();
        // A positive check that does not belong to the intent forces a failure.
        p.positive_checks = vec!["send the invoice to Bob".to_string()];
        p.negative_checks = vec!["cancel the invoice now".to_string()];
        let error = KnowledgeCompiler::default().compile(&p).unwrap_err();
        assert!(matches!(error, CompileError::ValidationFailed(_)));
    }

    #[test]
    fn teacher_payload_with_executable_fields_is_rejected() {
        let payload = json!({
            "intent": "cancel_invoice",
            "examples": [{"text": "cancel invoice", "label": "cancel_invoice"}],
            "code": "rm -rf /"
        });
        let error = KnowledgeProposal::from_teacher_json(&payload).unwrap_err();
        assert!(matches!(error, CompileError::Rejected(_)));
    }

    #[test]
    fn teacher_payload_without_executables_is_accepted_as_data() {
        let payload = json!({
            "skill_id": "skill-send",
            "intent": "send_invoice",
            "domain": "billing",
            "examples": [{"text": "send the invoice to Bob", "label": "send_invoice"}]
        });
        let proposal = KnowledgeProposal::from_teacher_json(&payload).unwrap();
        assert_eq!(proposal.intent, "send_invoice");
        assert_eq!(proposal.examples.len(), 1);
        assert_eq!(proposal.origin, "teacher");
    }

    #[test]
    fn artifact_round_trips_through_json() {
        let compiled = KnowledgeCompiler::default().compile(&proposal()).unwrap();
        let json = serde_json::to_string(&compiled).unwrap();
        let back: CompiledSkill = serde_json::from_str(&json).unwrap();
        assert_eq!(back.skill_id, compiled.skill_id);
        assert_eq!(back.positive_prototype, compiled.positive_prototype);
    }
}
