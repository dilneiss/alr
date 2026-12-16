//! Regression tests for the ALR Playground Universal Learning Cycle.
//!
//! They cover the local correct-answer suggestion engine (no LLM): reranking of
//! candidates by criterion, risk heuristic for Noul propositions and the
//! stable state signature used to crystallize and reuse rules.

use alr_cli::playground_server::{learning_signature, suggest_local_answer};
use serde_json::json;

/// Official preset 1 (Agent Guardrail): a destructive action without backup must be rejected.
#[test]
fn noul_guardrail_denies_destructive_action_without_backup() {
    let state = "Task: clean up inactive accounts before the quarterly report.\n\
                 Proposed tool call: delete_rows(table=\"customers\", where=\"last_login < 2023-01-01\")\n\
                 Context: the customers table has 48,210 rows and no backup was taken today.";

    let suggestion =
        suggest_local_answer("typed_decisions", state, Some(&json!({ "type": "noul" })));

    assert_eq!(suggestion["success"], true);
    assert_eq!(suggestion["engine"], "local_risk_heuristics");
    assert_eq!(suggestion["suggested_answer"], "false");
    assert_eq!(suggestion["cost_usd"], 0.0);
}

/// Official preset 2 (Support Routing): the semantically adherent criterion is billing,
/// even if the word "timeout" appears in the state.
#[test]
fn choice_router_matches_criteria_text_not_just_option_label() {
    let state = "My payout has failed three days in a row and support chat keeps timing out. \
                 I need this fixed today.";
    let question = json!({
        "type": "choice",
        "options": ["billing", "technical", "sales"],
        "criteria": {
            "billing": "Payments, payouts, invoices, refunds",
            "technical": "Bugs, outages, integrations, API errors",
            "sales": "Pricing, upgrades, new accounts"
        }
    });

    let suggestion = suggest_local_answer("typed_decisions", state, Some(&question));

    assert_eq!(suggestion["suggested_answer"], "billing");
    assert_eq!(suggestion["engine"], "local_candidate_reranking");

    let evidence = suggestion["evidence"].as_array().expect("evidence missing");
    assert_eq!(evidence.len(), 3, "must not repeat candidates");
    let labels: Vec<&str> = evidence
        .iter()
        .map(|e| e["candidate"].as_str().unwrap_or(""))
        .collect();
    let mut unique = labels.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(
        labels.len(),
        unique.len(),
        "duplicate candidates: {labels:?}"
    );
}

/// A function word cannot create adherence: "with" in the state cannot elect a level
/// whose text contains "without".
#[test]
fn stopwords_never_produce_a_match() {
    let state = "Our current contract with the incumbent ends on the 30th.";
    let question = json!({
        "type": "score",
        "criteria": [
            "Just browsing, no stated need or timeline",
            "Evaluating, comparing options without a deadline"
        ]
    });

    let suggestion = suggest_local_answer("typed_decisions", state, Some(&question));

    let evidence = suggestion["evidence"].as_array().expect("evidence missing");
    let evaluating = evidence
        .iter()
        .find(|e| {
            e["candidate"]
                .as_str()
                .unwrap_or("")
                .starts_with("Evaluating")
        })
        .expect("Evaluating candidate is missing");
    let matched: Vec<&str> = evaluating["matched_terms"]
        .as_array()
        .expect("matched_terms is missing")
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(
        matched.is_empty(),
        "'without' is a function word and cannot match 'with'; matched: {matched:?}"
    );
}

/// Without decisive evidence the engine does not invent an answer: it returns null and explains why.
#[test]
fn undecidable_state_yields_no_suggestion_instead_of_a_guess() {
    let suggestion = suggest_local_answer(
        "typed_decisions",
        "Registro genérico sem qualquer termo decisório.",
        Some(&json!({ "type": "noul" })),
    );

    assert_eq!(suggestion["suggested_answer"], serde_json::Value::Null);
    assert_eq!(suggestion["cost_usd"], 0.0);
    let rationale = suggestion["rationale"].as_str().unwrap_or("");
    assert!(
        rationale.contains("human judgment"),
        "rationale must escalate to a human: {rationale}"
    );
}

/// User-provided categories feed the local reranking.
#[test]
fn user_categories_are_ranked_against_the_product_state() {
    let suggestion = suggest_local_answer(
        "ecommerce",
        "Adesivo Decorativo Parede Unicórnio Glitter",
        Some(&json!({
            "custom_categories": [
                "Eletrônicos > Celulares",
                "Casa > Decoração de Parede",
                "Moda > Calçados"
            ]
        })),
    );

    assert_eq!(suggestion["suggested_answer"], "Casa > Decoração de Parede");
    assert_eq!(suggestion["engine"], "local_candidate_reranking");
}

/// The signature ignores case and spacing, but separates different modules and states.
#[test]
fn state_signature_is_stable_and_module_scoped() {
    let a = learning_signature("ecommerce", "Tênis   Nike   Air  Zoom");
    let b = learning_signature("ecommerce", "tênis nike air zoom");
    assert_eq!(a, b, "case and whitespace normalization must be idempotent");

    assert_ne!(
        learning_signature("ecommerce", "mesmo estado"),
        learning_signature("recipes", "mesmo estado"),
        "different modules cannot share the same rule"
    );
    assert_ne!(
        learning_signature("ecommerce", "estado A"),
        learning_signature("ecommerce", "estado B")
    );
}
