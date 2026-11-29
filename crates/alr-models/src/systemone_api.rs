//! Canonical System One API (`/v1/systemone`) contract types and engine.
//!
//! This module is the single definition of the REST/MCP System One contract.
//! It lives in `alr-models` so that every execution surface (full runtime,
//! headless server, MCP, CLI) uses the *same* request parsing and the same
//! [`crate::jev_playground::JevTypedJudgeEngine`] instead of re-implementing it.
//!
//! `alr-agent::systemone` re-exports this module for backwards compatibility.

use crate::decision_runtime::{CalibrationReport, RiskClass, UnifiedDecisionService};
use crate::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevQuestionInput, JevState, JevTypedJudgeEngine,
};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

/// Question type of the official JEV protocol.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemOneQuestionType {
    Choice,
    Noul,
    Score,
}

/// Definition of a single question.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemOneQuestionDef {
    #[serde(rename = "type")]
    pub question_type: SystemOneQuestionType,
    pub instructions: serde_json::Value,
    #[serde(default)]
    pub criteria: Option<serde_json::Value>,
}

/// Official request for the `/v1/systemone` endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemOneRequest {
    pub state: serde_json::Value,
    pub questions: HashMap<String, SystemOneQuestionDef>,
    #[serde(default = "default_temperature")]
    pub temperature: f32,
}

fn default_temperature() -> f32 {
    1.0
}

/// Answer for a Choice question.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceAnswer {
    #[serde(rename = "type")]
    pub answer_type: String,
    pub choice: String,
    pub probabilities: HashMap<String, f32>,
    pub confidence: f32,
}

/// Answer for a Noul (boolean) question.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NoulAnswer {
    #[serde(rename = "type")]
    pub answer_type: String,
    pub noul: f32,
    #[serde(rename = "bool")]
    pub bool_val: f32,
    pub probabilities: HashMap<String, f32>,
    pub confidence: f32,
}

/// Answer for a Score (ordinal) question.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreAnswer {
    #[serde(rename = "type")]
    pub answer_type: String,
    pub score: f32,
    pub probabilities: HashMap<String, f32>,
    pub confidence: f32,
    pub legend: HashMap<String, String>,
}

/// Encapsulated answer for one question.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SystemOneAnswer {
    Choice(ChoiceAnswer),
    Noul(NoulAnswer),
    Score(ScoreAnswer),
}

/// Full response of the `/v1/systemone` endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemOneResponse {
    pub answers: HashMap<String, SystemOneAnswer>,
    pub latency_micros: u128,
    pub model: String,
    /// Present only when a verified calibration artifact set was applied. The
    /// field is additive so existing clients keep working unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibration: Option<CalibrationReport>,
}

/// Native analytical System One inference engine.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemOneEngine;

impl SystemOneEngine {
    pub fn new() -> Self {
        Self
    }

    fn to_jev_request(req: &SystemOneRequest) -> Result<JevDecisionRequest> {
        if req.questions.is_empty() {
            bail!("The questions map must not be empty.");
        }

        let state = match &req.state {
            serde_json::Value::String(s) => JevState::Texto(s.clone()),
            other => JevState::Objeto(other.clone()),
        };

        let mut questions = HashMap::with_capacity(req.questions.len());
        for (qid, qdef) in &req.questions {
            let type_str = match qdef.question_type {
                SystemOneQuestionType::Choice => {
                    if qdef
                        .criteria
                        .as_ref()
                        .and_then(|c| c.as_object())
                        .is_none_or(|o| o.is_empty())
                    {
                        bail!("Choice questions require a non-empty 'criteria' object.");
                    }
                    "choice"
                }
                SystemOneQuestionType::Noul => "noul",
                SystemOneQuestionType::Score => {
                    let criteria_arr = qdef
                        .criteria
                        .as_ref()
                        .and_then(|c| c.as_array())
                        .ok_or_else(|| {
                            anyhow::anyhow!("Score questions require a 'criteria' array.")
                        })?;
                    if !(2..=10).contains(&criteria_arr.len()) {
                        bail!("Score questions require between 2 and 10 descriptive levels.");
                    }
                    "score"
                }
            };

            let instructions = match &qdef.instructions {
                serde_json::Value::Null => None,
                serde_json::Value::String(s) => Some(s.clone()),
                other => Some(other.to_string()),
            };

            questions.insert(
                qid.clone(),
                JevQuestionInput {
                    r#type: type_str.to_string(),
                    instructions,
                    proposition: None,
                    criteria: qdef.criteria.clone(),
                    threshold: None,
                },
            );
        }

        Ok(JevDecisionRequest {
            model: "alr-systemone-native-v1".to_string(),
            state,
            questions,
        })
    }

    fn from_jev_response(
        jev: crate::jev_playground::JevDecisionResponse,
        latency_micros: u128,
        calibration: Option<CalibrationReport>,
    ) -> SystemOneResponse {
        let mut answers = HashMap::with_capacity(jev.answers.len());
        for (qid, ans) in jev.answers {
            match ans {
                JevAnswerOutput::Choice {
                    choice,
                    probabilities,
                    confidence,
                } => {
                    answers.insert(
                        qid,
                        SystemOneAnswer::Choice(ChoiceAnswer {
                            answer_type: "choice".to_string(),
                            choice,
                            probabilities: probabilities
                                .into_iter()
                                .map(|(k, v)| (k, v as f32))
                                .collect(),
                            confidence: (confidence * 100.0).round() / 100.0,
                        }),
                    );
                }
                JevAnswerOutput::Noul { noul } => {
                    let p_true = (noul * 100.0).round() / 100.0;
                    let p_false = ((1.0 - p_true) * 100.0).round() / 100.0;
                    let mut probabilities = HashMap::with_capacity(2);
                    probabilities.insert("true".to_string(), p_true);
                    probabilities.insert("false".to_string(), p_false);
                    answers.insert(
                        qid,
                        SystemOneAnswer::Noul(NoulAnswer {
                            answer_type: "noul".to_string(),
                            noul: p_true,
                            bool_val: p_true,
                            probabilities,
                            confidence: (p_true.max(p_false) * 100.0).round() / 100.0,
                        }),
                    );
                }
                JevAnswerOutput::Score {
                    score,
                    legend,
                    probabilities,
                    confidence,
                } => {
                    answers.insert(
                        qid,
                        SystemOneAnswer::Score(ScoreAnswer {
                            answer_type: "score".to_string(),
                            score: (score * 100.0).round() / 100.0,
                            probabilities: probabilities
                                .into_iter()
                                .map(|(k, v)| (k, v as f32))
                                .collect(),
                            confidence: (confidence * 100.0).round() / 100.0,
                            legend,
                        }),
                    );
                }
            }
        }

        SystemOneResponse {
            answers,
            latency_micros,
            model: jev.model,
            calibration,
        }
    }

    /// Evaluates a `/v1/systemone` request through the canonical [`JevTypedJudgeEngine`].
    pub fn ask(&self, req: &SystemOneRequest) -> Result<SystemOneResponse> {
        let t0 = Instant::now();
        let jev_req = Self::to_jev_request(req)?;
        let jev_resp = JevTypedJudgeEngine::new().evaluate_headless(&jev_req)?;
        Ok(Self::from_jev_response(
            jev_resp,
            t0.elapsed().as_micros(),
            None,
        ))
    }

    /// Same canonical decision path, with the versioned calibrator applied and reported.
    pub fn ask_calibrated(
        &self,
        req: &SystemOneRequest,
        runtime: Option<&crate::decision_runtime::CalibrationRuntime>,
    ) -> Result<SystemOneResponse> {
        let Some(runtime) = runtime else {
            return self.ask(req);
        };
        let svc = UnifiedDecisionService::with_calibration(
            "alr-systemone-native-v1",
            Some(runtime.clone()),
        );
        self.ask_with_service(req, &svc, RiskClass::Informational)
    }

    /// Canonical `/v1/systemone`, MCP, CLI and `/api/v1/decisions` handler backed by
    /// [`UnifiedDecisionService`].
    pub fn ask_with_service(
        &self,
        req: &SystemOneRequest,
        service: &UnifiedDecisionService,
        risk: RiskClass,
    ) -> Result<SystemOneResponse> {
        let t0 = Instant::now();
        let jev_req = Self::to_jev_request(req)?;
        let (jev_resp, cal_report, _traces, _cache_hit, _usage) =
            JevTypedJudgeEngine::new().evaluate_with_service_headless(&jev_req, service, risk)?;
        Ok(Self::from_jev_response(
            jev_resp,
            t0.elapsed().as_micros(),
            Some(cal_report),
        ))
    }
}

/// Official TypeSafe JEV confidence formula for Choice:
/// `(max(p) - uniform) / (1.0 - uniform)`
pub fn choice_confidence(probs: &[f32]) -> f32 {
    let count = probs.len();
    if count <= 1 {
        return 1.0;
    }
    let uniform = 1.0 / count as f32;
    let max_p = probs.iter().cloned().fold(0.0f32, f32::max);
    if max_p <= uniform {
        return 0.0;
    }
    ((max_p - uniform) / (1.0 - uniform)).clamp(0.0, 1.0)
}

/// Official TypeSafe JEV confidence formula for ordinal Score:
/// `max(0.0, 1.0 - distance / uniform_deviation)`
pub fn score_confidence(probs: &[f32]) -> f32 {
    let count = probs.len();
    if count <= 1 {
        return 1.0;
    }
    let mode = probs
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.partial_cmp(b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(idx, _)| idx)
        .unwrap_or(0);

    let distance: f32 = probs
        .iter()
        .enumerate()
        .map(|(idx, &p)| p * ((idx as isize - mode as isize).abs() as f32))
        .sum();

    let center = (count - 1) as f32 / 2.0;
    let uniform_dev: f32 =
        (0..count).map(|i| (i as f32 - center).abs()).sum::<f32>() / count as f32;

    if uniform_dev <= 0.0 {
        return 1.0;
    }
    (1.0 - (distance / uniform_dev)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn objection_questions() -> HashMap<String, SystemOneQuestionDef> {
        let mut questions = HashMap::new();
        questions.insert(
            "has_objection".to_string(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Noul,
                instructions: json!(
                    "Does the customer express an objection, resistance, hesitation, or pushback?"
                ),
                criteria: None,
            },
        );
        questions.insert(
            "objection".to_string(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Choice,
                instructions: json!("Which objection did the customer raise?"),
                criteria: Some(json!({
                    "too_expensive": "tá caro, preço alto, orçamento estourado, sem dinheiro, valor elevado",
                    "will_it_work_for_me": "será que funciona pra mim, meu nicho, empresa pequena, específico",
                    "not_the_right_time": "não é o momento, agora não, ano que vem, depois, sem tempo",
                    "need_to_talk_to_partner": "preciso falar com meu sócio, esposa, marido, diretoria, alinhar",
                    "tried_before_and_failed": "já tentei e não deu certo, outra empresa, deu errado, frustrado",
                    "will_think_about_it": "vou pensar, analisar com calma, te dou um retorno depois",
                    "does_not_trust": "não confio, inteligência artificial alucina, medo de errar com cliente",
                    "none": "nenhuma objeção, cliente neutro ou concordando com a proposta"
                })),
            },
        );
        questions.insert(
            "phase".to_string(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Choice,
                instructions: json!("What phase is the sales call currently in?"),
                criteria: Some(json!({
                    "opening": "Abertura, saudações e conexão inicial",
                    "pain_discovery": "Diagnóstico de dor e problemas do cliente",
                    "presentation": "Apresentação da solução e demonstração",
                    "objection": "Objeções, dúvidas, resistências e hesitação",
                    "closing": "Fechamento, valores, contrato e próximos passos"
                })),
            },
        );
        questions.insert(
            "finished_speaking".to_string(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Noul,
                instructions: json!(
                    "Has the customer finished speaking their complete sentence or thought?"
                ),
                criteria: None,
            },
        );
        questions
    }

    #[test]
    fn sales_copilot_objection_decisions_are_routed_locally() {
        let engine = SystemOneEngine::new();
        let questions = objection_questions();

        // Case 1: clear, complete price objection.
        let req1 = SystemOneRequest {
            state: json!("Cliente: Achei a proposta legal, mas cinco mil reais tá muito caro pro meu orçamento agora, não tenho como pagar isso."),
            questions: questions.clone(),
            temperature: 1.0,
        };
        let res1 = engine.ask(&req1).expect("ask req1");

        if let SystemOneAnswer::Noul(n) = &res1.answers["has_objection"] {
            assert!(
                n.noul >= 0.60,
                "has_objection must be >= 0.60, got {}",
                n.noul
            );
        } else {
            panic!("has_objection should be Noul");
        }

        if let SystemOneAnswer::Choice(c) = &res1.answers["objection"] {
            assert_eq!(
                c.choice, "too_expensive",
                "expected the price objection, got {}",
                c.choice
            );
            assert!(
                c.confidence >= 0.50,
                "confidence must be >= 0.50, got {}",
                c.confidence
            );
        } else {
            panic!("objection should be Choice");
        }

        if let SystemOneAnswer::Noul(n) = &res1.answers["finished_speaking"] {
            assert!(
                n.noul >= 0.60,
                "finished_speaking must be >= 0.60, got {}",
                n.noul
            );
        } else {
            panic!("finished_speaking should be Noul");
        }

        // Case 2: speech interrupted mid-sentence.
        let req2 = SystemOneRequest {
            state: json!("Cliente: Mas é que a gente tava pensando em..."),
            questions: questions.clone(),
            temperature: 1.0,
        };
        let res2 = engine.ask(&req2).expect("ask req2");
        if let SystemOneAnswer::Noul(n) = &res2.answers["finished_speaking"] {
            assert!(
                n.noul < 0.50,
                "finished_speaking must be < 0.50 for a cut-off sentence, got {}",
                n.noul
            );
        }

        // Case 3: agreement / closing without objection.
        let req3 = SystemOneRequest {
            state: json!("Cliente: Perfeito, adorei a proposta! Vamos fechar sim, onde eu assino o contrato?"),
            questions,
            temperature: 1.0,
        };
        let res3 = engine.ask(&req3).expect("ask req3");
        if let SystemOneAnswer::Noul(n) = &res3.answers["has_objection"] {
            assert!(
                n.noul < 0.40,
                "has_objection must be low for a positive closing, got {}",
                n.noul
            );
        }
        if let SystemOneAnswer::Choice(c) = &res3.answers["objection"] {
            assert_eq!(c.choice, "none", "expected no objection, got {}", c.choice);
        }
        if let SystemOneAnswer::Choice(c) = &res3.answers["phase"] {
            assert_eq!(c.choice, "closing", "expected closing, got {}", c.choice);
        }
    }
}
