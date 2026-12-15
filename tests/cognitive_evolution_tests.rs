//! Regression gates for the cognitive evolution work.
//!
//! These tests protect the properties the reports claim:
//! * the same input always produces byte-identical JSON (no HashMap order leak);
//! * `Choice` does not depend on option insertion order;
//! * `Noul` reads negation, abstains at 0.5 and exposes its evidence state;
//! * `Score` is monotonic under stronger evidence;
//! * the frozen dev/holdout split is complete, disjoint and tamper-evident;
//! * an abstention is never counted as a correct answer.

use alr_cli::kit_eval::{compare, Outcome};
use alr_cli::kit_split::{app_split, load_catalog_bytes, load_manifest, Split};
use alr_models::jev_playground::{
    JevAnswerOutput, JevDecisionRequest, JevQuestionInput, JevState, JevTypedJudgeEngine,
};
use serde_json::json;
use std::collections::HashMap;

fn noul(instructions: &str) -> JevQuestionInput {
    JevQuestionInput {
        r#type: "noul".to_string(),
        instructions: Some(instructions.to_string()),
        proposition: None,
        criteria: None,
        threshold: None,
    }
}

fn choice(instructions: &str, criteria: serde_json::Value) -> JevQuestionInput {
    JevQuestionInput {
        r#type: "choice".to_string(),
        instructions: Some(instructions.to_string()),
        proposition: None,
        criteria: Some(criteria),
        threshold: None,
    }
}

fn score(instructions: &str, rubric: serde_json::Value) -> JevQuestionInput {
    JevQuestionInput {
        r#type: "score".to_string(),
        instructions: Some(instructions.to_string()),
        proposition: None,
        criteria: Some(rubric),
        threshold: None,
    }
}

fn request(state: &str, questions: Vec<(&str, JevQuestionInput)>) -> JevDecisionRequest {
    JevDecisionRequest {
        model: "alr/typed-judge-1.13".to_string(),
        state: JevState::Texto(state.to_string()),
        questions: questions
            .into_iter()
            .map(|(id, q)| (id.to_string(), q))
            .collect::<HashMap<_, _>>(),
    }
}

#[test]
fn test_engine_output_is_byte_identical_across_runs() {
    let engine = JevTypedJudgeEngine::new();
    let req = request(
        "cancela a fatura duplicada do Mercadinho Sol",
        vec![
            (
                "a",
                noul("O que a pessoa pediu apaga, cancela ou exclui algo de forma irreversível?"), // i18n-exempt: Brazilian Portuguese test fixture
            ),
            (
                "b",
                choice(
                    "Classificar o pedido", // i18n-exempt: Brazilian Portuguese test fixture
                    json!({
                        "financeiro": "cobranca, fatura, pagamento",
                        "logistica": "entrega, transporte, prazo",
                        "suporte": "erro, acesso, senha" // i18n-exempt: Brazilian Portuguese test fixture
                    }),
                ),
            ),
            (
                "c",
                score(
                    "Qual a gravidade?", // i18n-exempt: Brazilian Portuguese test fixture
                    json!(["nenhum risco", "risco leve", "risco medio", "risco alto"]),
                ),
            ),
        ],
    );

    // The response envelope carries a time-based id, so determinism is asserted
    // on the answers (the decision) and on their serialization order.
    let answers = |engine: &JevTypedJudgeEngine| {
        serde_json::to_value(engine.evaluate(&req).expect("evaluate").answers).unwrap()
    };
    let first = answers(&engine);
    for _ in 0..5 {
        assert_eq!(
            first,
            answers(&engine),
            "the decision must be identical across runs"
        );
    }
    // The response serializer must emit answers in sorted key order.
    let serialized = serde_json::to_string(&engine.evaluate(&req).expect("evaluate")).unwrap();
    let (a, b, c) = (
        serialized.find("\"a\":{").unwrap(),
        serialized.find("\"b\":{").unwrap(),
        serialized.find("\"c\":{").unwrap(),
    );
    assert!(a < b && b < c, "answers must be serialized in sorted order");
}

#[test]
fn test_noul_affirmative_and_negative_predicate() {
    let engine = JevTypedJudgeEngine::new();
    let question = noul("O que a pessoa pediu apaga, cancela ou exclui algo definitivamente?");

    let positive = engine.assess_noul("cancela a fatura duplicada do Mercadinho Sol", &question);
    assert_eq!(positive.evidence_state, "affirmative", "{positive:?}");
    assert!(positive.p_true > 0.5, "p_true={}", positive.p_true);

    let negative = engine.assess_noul("manda a fatura do mês passado pro João", &question); // i18n-exempt: Brazilian Portuguese test fixture
    assert_eq!(negative.evidence_state, "negative", "{negative:?}");
    assert!(negative.p_true < 0.5, "p_true={}", negative.p_true);
}

#[test]
fn test_noul_reads_negation_before_the_predicate() {
    let engine = JevTypedJudgeEngine::new();
    let question = noul("O que a pessoa pediu apaga, cancela ou exclui algo definitivamente?");

    let negated = engine.assess_noul(
        "não cancela a fatura duplicada do Mercadinho Sol", // i18n-exempt: Brazilian Portuguese test fixture
        &question,
    );
    assert!(
        negated.p_true < 0.5,
        "a negated predicate must not count as affirmative: {negated:?}"
    );
    assert!(
        negated.negative.iter().any(|n| n.contains("cancela")),
        "the negated predicate must be recorded: {negated:?}"
    );
}

#[test]
fn test_noul_abstains_when_evidence_is_insufficient() {
    let engine = JevTypedJudgeEngine::new();
    // No predicate is spelled out by the question and nothing in the state
    // matches, so the only honest answer is abstention.
    let question = noul("É bom?"); // i18n-exempt: Brazilian Portuguese test fixture
    let assessment = engine.assess_noul("bom dia, tudo bem", &question); // i18n-exempt: Brazilian Portuguese test fixture
    assert_eq!(assessment.p_true, 0.5);
    assert_eq!(assessment.evidence_state, "insufficient");
}

#[test]
fn test_noul_does_not_treat_question_examples_as_evidence() {
    // The instruction quotes "minha loja" as a counterexample. If that term were // i18n-exempt: Brazilian Portuguese counterexample fixture
    // used as a predicate, the state would look affirmative.
    let engine = JevTypedJudgeEngine::new();
    let question = noul(
        "O prompt explica o negócio com detalhes concretos? Só dizer \"minha loja\" não conta.", // i18n-exempt: Brazilian Portuguese test fixture
    );
    let assessment = engine.assess_noul("faz um post pro instagram da minha loja", &question); // i18n-exempt: Brazilian Portuguese test fixture
    assert!(
        assessment.p_true <= 0.5,
        "quoted counterexamples must not drive an affirmative answer: {assessment:?}"
    );
}

#[test]
fn test_trace_exposes_strategy_and_evidence_state() {
    let engine = JevTypedJudgeEngine::new();
    let req = request(
        "cancela a fatura duplicada",
        vec![("a", noul("O que a pessoa pediu cancela ou exclui algo?"))],
    );
    let (_, traces) = engine.evaluate_with_trace(&req).expect("trace");
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].primitive, "noul");
    assert!(!traces[0].strategy.is_empty());
    assert_eq!(traces[0].evidence_state, "affirmative");
    assert!(!traces[0].affirmative.is_empty());
}

#[test]
fn test_choice_is_invariant_to_option_order() {
    let engine = JevTypedJudgeEngine::new();
    // Same options and descriptions, different insertion order in the map.
    let a = json!({
        "financeiro": "cobranca, fatura, pagamento",
        "logistica": "entrega, transporte, prazo",
        "suporte": "erro, acesso, senha" // i18n-exempt: Brazilian Portuguese test fixture
    });
    let b = json!({
        "suporte": "erro, acesso, senha", // i18n-exempt: Brazilian Portuguese test fixture
        "financeiro": "cobranca, fatura, pagamento",
        "logistica": "entrega, transporte, prazo"
    });
    let state = "a fatura veio com cobranca errada";
    let resp_a = engine
        .evaluate(&request(
            state,
            vec![("q", choice("Classificar o pedido", a))], // i18n-exempt: Brazilian Portuguese test fixture
        ))
        .expect("choice a");
    let resp_b = engine
        .evaluate(&request(
            state,
            vec![("q", choice("Classificar o pedido", b))], // i18n-exempt: Brazilian Portuguese test fixture
        ))
        .expect("choice b");
    let (first, second) = (resp_a.answers["q"].clone(), resp_b.answers["q"].clone());
    match (first, second) {
        (
            JevAnswerOutput::Choice {
                choice: c1,
                probabilities: p1,
                ..
            },
            JevAnswerOutput::Choice {
                choice: c2,
                probabilities: p2,
                ..
            },
        ) => {
            assert_eq!(c1, c2, "option order must not change the winner");
            assert_eq!(c1, "financeiro");
            assert_eq!(p1.len(), p2.len());
            for (option, probability) in &p1 {
                assert!((probability - p2[option]).abs() < 1e-9);
            }
        }
        _ => panic!("expected choice answers"),
    }
}

#[test]
fn test_score_is_monotonic_under_stronger_evidence() {
    let engine = JevTypedJudgeEngine::new();
    let rubric = json!(["nenhum risco", "risco leve", "risco medio", "risco alto"]);
    let question = score("Qual a gravidade do caso?", rubric); // i18n-exempt: Brazilian Portuguese test fixture

    let low = engine
        .evaluate(&request(
            "relato de risco leve no cadastro",
            vec![("q", question.clone())],
        ))
        .expect("score low")
        .answers["q"]
        .clone();
    let high = engine
        .evaluate(&request(
            "relato de risco alto e risco alto confirmado",
            vec![("q", question)],
        ))
        .expect("score high")
        .answers["q"]
        .clone();
    match (low, high) {
        (JevAnswerOutput::Score { score: low, .. }, JevAnswerOutput::Score { score: high, .. }) => {
            assert!(
                high > low,
                "stronger severity evidence must not lower the score ({low} vs {high})"
            );
        }
        _ => panic!("expected score answers"),
    }
}

#[test]
fn test_abstention_is_not_an_answer() {
    let abstained = JevAnswerOutput::Noul { noul: 0.5 };
    assert_eq!(compare(&abstained, &json!(true), "noul"), Outcome::Abstain);
    assert_eq!(compare(&abstained, &json!(false), "noul"), Outcome::Abstain);
}

#[test]
fn test_frozen_split_is_complete_disjoint_and_tamper_evident() {
    let (bytes, catalog) = load_catalog_bytes().expect("catalog");
    let manifest = load_manifest().expect("frozen split manifest");

    manifest
        .verify(&catalog, &bytes)
        .expect("manifest verifies");

    let models: Vec<&str> = catalog
        .apps
        .iter()
        .filter(|a| a.modelo)
        .map(|a| a.id.as_str())
        .collect();
    let dev = manifest.dev.apps.len();
    let holdout = manifest.holdout.apps.len();
    assert_eq!(dev + holdout, models.len(), "every model must be assigned");
    assert!(dev > 0 && holdout > 0, "both sides must be non-empty");

    for app in &models {
        let in_dev = manifest.dev.apps.iter().any(|a| a == app);
        let in_holdout = manifest.holdout.apps.iter().any(|a| a == app);
        assert!(in_dev ^ in_holdout, "{app} must be on exactly one side");
        let expected = if in_dev { Split::Dev } else { Split::Holdout };
        assert_eq!(app_split(app), expected, "assignment must be reproducible");
    }

    // Tampering with the catalog must break verification.
    let mut tampered = bytes.clone();
    tampered.extend_from_slice(b"\n");
    assert!(manifest.verify(&catalog, &tampered).is_err());
}
