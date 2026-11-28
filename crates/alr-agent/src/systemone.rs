//! Motor e API Canônica `/v1/systemone` (Consolidated onto Canonical [`JevTypedJudgeEngine`]).
//!
//! Eliminates split Choice/Noul/Score heuristics: every request across `/v1/systemone`,
//! `/api/v1/decisions`, MCP `alr.decide`, CLI `alr decide`, and Playground executes through
//! `alr_models::jev_playground::JevTypedJudgeEngine` + `UnifiedDecisionService`.

use alr_models::decision_runtime::{CalibrationReport, RiskClass, UnifiedDecisionService};
use alr_models::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevQuestionInput, JevState, JevTypedJudgeEngine,
};
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::Instant;

/// Tipo da pergunta conforme o protocolo oficial JEV
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SystemOneQuestionType {
    Choice,
    Noul,
    Score,
}

/// Definição de uma pergunta individual
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemOneQuestionDef {
    #[serde(rename = "type")]
    pub question_type: SystemOneQuestionType,
    pub instructions: serde_json::Value,
    #[serde(default)]
    pub criteria: Option<serde_json::Value>,
}

/// Requisição oficial para o endpoint /v1/systemone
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

/// Resposta para uma pergunta do tipo Choice
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceAnswer {
    #[serde(rename = "type")]
    pub answer_type: String,
    pub choice: String,
    pub probabilities: HashMap<String, f32>,
    pub confidence: f32,
}

/// Resposta para uma pergunta do tipo Noul (Booleana)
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

/// Resposta para uma pergunta do tipo Score (Ordinal)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScoreAnswer {
    #[serde(rename = "type")]
    pub answer_type: String,
    pub score: f32,
    pub probabilities: HashMap<String, f32>,
    pub confidence: f32,
    pub legend: HashMap<String, String>,
}

/// Resposta encapsulada de uma pergunta
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SystemOneAnswer {
    Choice(ChoiceAnswer),
    Noul(NoulAnswer),
    Score(ScoreAnswer),
}

/// Resposta completa do endpoint /v1/systemone
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemOneResponse {
    pub answers: HashMap<String, SystemOneAnswer>,
    pub latency_micros: u128,
    pub model: String,
    /// Present only when a verified calibration artifact set was applied. The
    /// field is additive so existing clients keep working unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub calibration: Option<alr_models::decision_runtime::CalibrationReport>,
}

/// Motor Analítico Nativo de Inferência System One do ALR
pub struct SystemOneEngine;

impl Default for SystemOneEngine {
    fn default() -> Self {
        Self::new()
    }
}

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
        jev: alr_models::jev_playground::JevDecisionResponse,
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
        runtime: Option<&alr_models::decision_runtime::CalibrationRuntime>,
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

    /// Canonical `/v1/systemone`, MCP, CLI, and `/api/v1/decisions` handler backed by [`UnifiedDecisionService`].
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

/// Fórmula canônica oficial de confiança do TypeSafe Jev para Choice:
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

/// Fórmula canônica oficial de confiança do TypeSafe Jev para Score Ordinal:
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

    #[test]
    fn test_sales_copilot_objection_decisions() {
        let engine = SystemOneEngine::new();

        let mut questions = HashMap::new();
        questions.insert(
            "tem_objecao".to_string(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Noul,
                instructions: json!(
                    "Does the customer express an objection, resistance, hesitation, or pushback?"
                ),
                criteria: None,
            },
        );
        questions.insert(
            "objecao".to_string(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Choice,
                instructions: json!("Which objection did the customer raise?"),
                criteria: Some(json!({
                    "ta_caro": "tá caro, preço alto, orçamento estourado, sem dinheiro, valor elevado",
                    "sera_que_funciona_pra_mim": "será que funciona pra mim, meu nicho, empresa pequena, específico",
                    "nao_e_o_momento": "não é o momento, agora não, ano que vem, depois, sem tempo",
                    "preciso_falar_com_meu_socio": "preciso falar com meu sócio, esposa, marido, diretoria, alinhar",
                    "ja_tentei_e_nao_deu_certo": "já tentei e não deu certo, outra empresa, deu errado, frustrado",
                    "vou_pensar": "vou pensar, analisar com calma, te dou um retorno depois",
                    "nao_confio": "não confio, inteligência artificial alucina, medo de errar com cliente",
                    "nenhuma": "nenhuma objeção, cliente neutro ou concordando com a proposta"
                })),
            },
        );
        questions.insert(
            "fase".to_string(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Choice,
                instructions: json!("What phase is the sales call currently in?"),
                criteria: Some(json!({
                    "abertura": "Abertura, saudações e conexão inicial",
                    "diagnostico_de_dor": "Diagnóstico de dor e problemas do cliente",
                    "apresentacao": "Apresentação da solução e demonstração",
                    "objecao": "Objeções, dúvidas, resistências e hesitação",
                    "fechamento": "Fechamento, valores, contrato e próximos passos"
                })),
            },
        );
        questions.insert(
            "terminou_de_falar".to_string(),
            SystemOneQuestionDef {
                question_type: SystemOneQuestionType::Noul,
                instructions: json!(
                    "Has the customer finished speaking their complete sentence or thought?"
                ),
                criteria: None,
            },
        );

        // Caso 1: Objeção de Preço clara e completa
        let req1 = SystemOneRequest {
            state: json!("Cliente: Achei a proposta legal, mas cinco mil reais tá muito caro pro meu orçamento agora, não tenho como pagar isso."),
            questions: questions.clone(),
            temperature: 1.0,
        };
        let res1 = engine.ask(&req1).expect("ask req1");

        if let SystemOneAnswer::Noul(n) = &res1.answers["tem_objecao"] {
            assert!(
                n.noul >= 0.60,
                "tem_objecao deve ser >= 0.60, deu {}",
                n.noul
            );
        } else {
            panic!("tem_objecao should be Noul");
        }

        if let SystemOneAnswer::Choice(c) = &res1.answers["objecao"] {
            assert_eq!(
                c.choice, "ta_caro",
                "Objeção esperada é ta_caro, deu {}",
                c.choice
            );
            assert!(
                c.confidence >= 0.50,
                "Confiança deve ser >= 0.50, deu {}",
                c.confidence
            );
        } else {
            panic!("objecao should be Choice");
        }

        if let SystemOneAnswer::Noul(n) = &res1.answers["terminou_de_falar"] {
            assert!(
                n.noul >= 0.60,
                "terminou_de_falar deve ser >= 0.60, deu {}",
                n.noul
            );
        } else {
            panic!("terminou_de_falar should be Noul");
        }

        // Caso 2: Fala interrompida no meio
        let req2 = SystemOneRequest {
            state: json!("Cliente: Mas é que a gente tava pensando em..."),
            questions: questions.clone(),
            temperature: 1.0,
        };
        let res2 = engine.ask(&req2).expect("ask req2");
        if let SystemOneAnswer::Noul(n) = &res2.answers["terminou_de_falar"] {
            assert!(
                n.noul < 0.50,
                "terminou_de_falar deve ser < 0.50 para fala cortada, deu {}",
                n.noul
            );
        }

        // Caso 3: Acordo / Fechamento sem objeção
        let req3 = SystemOneRequest {
            state: json!("Cliente: Perfeito, adorei a proposta! Vamos fechar sim, onde eu assino o contrato?"),
            questions,
            temperature: 1.0,
        };
        let res3 = engine.ask(&req3).expect("ask req3");
        if let SystemOneAnswer::Noul(n) = &res3.answers["tem_objecao"] {
            assert!(
                n.noul < 0.40,
                "tem_objecao deve ser baixa para fechamento positivo, deu {}",
                n.noul
            );
        }
        if let SystemOneAnswer::Choice(c) = &res3.answers["objecao"] {
            assert_eq!(
                c.choice, "nenhuma",
                "Deveria ser nenhuma objeção, deu {}",
                c.choice
            );
        }
        if let SystemOneAnswer::Choice(c) = &res3.answers["fase"] {
            assert_eq!(
                c.choice, "fechamento",
                "Fase esperada é fechamento, deu {}",
                c.choice
            );
        }
    }
}
