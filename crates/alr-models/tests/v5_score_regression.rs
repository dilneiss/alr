//! V5 Score regression suite (§14).
//!
//! Guards the local `score` evaluator across:
//! - Discrete & continuous rubric arrays (`criteria: [...]`)
//! - Object/map criteria (`criteria: {"0": ..., "1": ...}`)
//! - Numeric-anchored scales and rubric normalization across `[0..2]`, `[0..3]`, `[0..4]`
//! - Probability simplex integrity, finite ranges, non-regression on acceptable keys,
//!   and monotonic Spearman rank order over ordered severity/readiness inputs.

use alr_models::cognitive::{ordinal_errors, spearman};
use alr_models::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevQuestionInput, JevState, JevTypedJudgeEngine,
};
use serde_json::json;
use std::collections::HashMap;

type ScoreEvalOutput = (f32, HashMap<String, String>, HashMap<String, f64>, f32);

fn try_eval_score(
    engine: &JevTypedJudgeEngine,
    state: JevState,
    instructions: &str,
    criteria: serde_json::Value,
) -> anyhow::Result<ScoreEvalOutput> {
    let mut questions = HashMap::new();
    questions.insert(
        "q".to_string(),
        JevQuestionInput {
            r#type: "score".to_string(),
            instructions: Some(instructions.to_string()),
            proposition: None,
            criteria: Some(criteria),
            threshold: None,
        },
    );
    let req = JevDecisionRequest {
        model: "alr/typed-judge-1.13".to_string(),
        state,
        questions,
    };
    let resp = engine.evaluate(&req)?;
    match resp.answers.get("q").expect("answer present") {
        JevAnswerOutput::Score {
            score,
            legend,
            probabilities,
            confidence,
        } => Ok((*score, legend.clone(), probabilities.clone(), *confidence)),
        other => panic!("expected Score output, got {other:?}"),
    }
}

fn eval_score(
    engine: &JevTypedJudgeEngine,
    state: JevState,
    instructions: &str,
    criteria: serde_json::Value,
) -> ScoreEvalOutput {
    try_eval_score(engine, state, instructions, criteria).expect("score evaluation succeeds")
}

#[test]
fn array_rubric_maintains_legend_keys_and_probability_simplex() {
    let engine = JevTypedJudgeEngine::new();
    let criteria = json!([
        "Sem interesse, apenas curiosidade sem orçamento ou prazo",
        "Pesquisando opções iniciais sem data definida",
        "Avaliando proposta com orçamento aprovado e necessidade clara",
        "Urgente, contrato pronto para fechar esta semana com pagamento aprovado"
    ]);

    let low = eval_score(
        &engine,
        JevState::Texto(
            "Visitante apenas olhando por curiosidade, sem orçamento e sem prazo definido.".into(),
        ),
        "Qual a prontidão de compra deste lead?",
        criteria.clone(),
    );
    let high = eval_score(
        &engine,
        JevState::Texto(
            "Cliente urgente, pagamento aprovado, quer fechar contrato ainda esta semana.".into(),
        ),
        "Qual a prontidão de compra deste lead?",
        criteria,
    );

    for (score, legend, probs, conf) in [&low, &high] {
        assert!(score.is_finite(), "score must be finite");
        assert!(
            *score >= 0.0 && *score <= 3.0,
            "score out of [0,3]: {score}"
        );
        assert!(
            *conf >= 0.0 && *conf <= 1.0,
            "confidence out of [0,1]: {conf}"
        );
        assert_eq!(legend.len(), 4);
        for idx in 0..4 {
            assert!(legend.contains_key(&idx.to_string()));
        }
        let p_sum: f64 = probs.values().sum();
        assert!(
            (p_sum - 1.0).abs() < 0.05,
            "probs must sum near 1.0, got {p_sum}"
        );
    }

    assert!(
        high.0 > low.0 + 0.4,
        "urgent lead ({:.3}) must score clearly above browsing lead ({:.3})",
        high.0,
        low.0
    );
}

#[test]
fn ordered_rubrics_and_multiscale_normalization_preserve_ordering() {
    let engine = JevTypedJudgeEngine::new();
    let criteria_3 = json!([
        "Baixa severidade: dúvida cosmética sem impacto em produção",
        "Severidade moderada: lentidão parcial com contorno disponível",
        "Severidade crítica: sistema fora do ar afetando faturamento e clientes"
    ]);

    let cases = [
        (
            "Dúvida cosmética de cor no botão, nenhum impacto em produção.",
            0.0_f64,
        ),
        (
            "Sistema com lentidão parcial na busca, mas há contorno funcionando.",
            1.0_f64,
        ),
        (
            "Sistema completamente fora do ar, faturamento parado afetando clientes.",
            2.0_f64,
        ),
    ];

    let mut preds: Vec<f64> = Vec::new();
    let mut targets: Vec<f64> = Vec::new();
    let mut errs: Vec<f64> = Vec::new();
    for (text, target) in &cases {
        let (score, legend, probs, _) = eval_score(
            &engine,
            JevState::Texto((*text).into()),
            "Classifique a severidade do incidente",
            criteria_3.clone(),
        );
        assert_eq!(legend.len(), 3);
        assert!(score.is_finite() && (0.0..=2.0).contains(&score));
        let p_sum: f64 = probs.values().sum();
        assert!((p_sum - 1.0).abs() < 0.05);
        preds.push(score as f64);
        targets.push(*target);
        errs.push((score as f64) - *target);
    }

    let rho = spearman(&preds, &targets).unwrap_or(0.0);
    assert!(
        rho >= 0.85,
        "expected high rank correlation across ordered severities, got {rho}"
    );
    let (mae, _rmse, _bias) = ordinal_errors(errs.into_iter());
    assert!(mae < 1.1, "MAE too high on clean rubric: {mae}");

    // Normalize scores across 3-level [0..2] vs 5-level [0..4] scales using identical high-risk text.
    let crit_5 = json!([
        "Risco mínimo sem impacto",
        "Risco baixo com contorno",
        "Risco moderado acompanhado",
        "Risco alto operacional",
        "Risco crítico extremo sistema fora do ar"
    ]);
    let s3 = eval_score(
        &engine,
        JevState::Texto("Sistema completamente fora do ar afetando faturamento.".into()),
        "Avalie o nível de risco",
        criteria_3,
    )
    .0 as f64
        / 2.0;
    let s5 = eval_score(
        &engine,
        JevState::Texto("Sistema completamente fora do ar afetando faturamento.".into()),
        "Avalie o nível de risco",
        crit_5,
    )
    .0 as f64
        / 4.0;
    assert!(
        (s3 - s5).abs() <= 0.35,
        "normalized scores should align across [0..2] ({s3:.3}) and [0..4] ({s5:.3})"
    );
}

#[test]
fn numeric_tolerance_and_malformed_criteria_errors_are_safe() {
    let engine = JevTypedJudgeEngine::new();
    let num_criteria = json!([
        "0 dias de atraso, entrega antecipada ou no prazo exato",
        "1 a 2 dias de atraso leve com aviso prévio",
        "3 ou mais dias de atraso grave sem justificativa"
    ]);

    let s_ontime = eval_score(
        &engine,
        JevState::Objeto(json!({"atraso_dias": 0, "status": "no prazo exato sem atraso"})),
        "Pontue a gravidade do atraso",
        num_criteria.clone(),
    )
    .0;
    let s_late = eval_score(
        &engine,
        JevState::Objeto(json!({"atraso_dias": 5, "status": "atraso grave sem justificativa"})),
        "Pontue a gravidade do atraso",
        num_criteria,
    )
    .0;
    assert!(
        s_late >= s_ontime,
        "5 days late ({s_late}) should score >= 0 days ({s_ontime})"
    );

    // Empty list and non-list object criteria must fail cleanly with explicit validation errors.
    assert!(try_eval_score(
        &engine,
        JevState::Texto("Texto simples".into()),
        "Pontue",
        json!([]),
    )
    .is_err());
    assert!(try_eval_score(
        &engine,
        JevState::Texto("Texto simples".into()),
        "Pontue",
        json!({"0": "low", "1": "high"}),
    )
    .is_err());
}
