//! V8.7 `Noul` reliability benchmark.
//!
//! Reproduces the exact V8.6 contradiction failure and measures the typed
//! evidence path on an authored controlled suite: negation, double negation,
//! source disagreement, self-contradiction, correction, temporal change, entity
//! scope, hypothetical/conditional statements, quoted speech, Portuguese and
//! missing context.
//!
//! The fixture is authored controlled data. It is not a licensed corpus, it is
//! not a natural-language benchmark, and it does not read any protected
//! partition. Each case names the behaviour it exercises so a failure can be
//! attributed instead of averaged away.

#[path = "common/mod.rs"]
mod common;

use alr_models::jev_playground::{JevQuestionInput, JevTypedJudgeEngine, NoulDecisionState};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

const OUT: &str = "data/audit/v8/v8.7-noul-reliability.json";

struct Case {
    id: &'static str,
    language: &'static str,
    state: &'static str,
    proposition: &'static str,
    expected: &'static str,
    phenomena: &'static [&'static str],
}

const CASES: &[Case] = &[
    Case {
        id: "en-source-1",
        language: "en",
        state: "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
        proposition: "was the address wrong?",
        expected: "conflicting_evidence",
        phenomena: &["contradiction", "source_attribution"],
    },
    Case {
        id: "en-source-2",
        language: "en",
        state: "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
        proposition: "was the parcel delivered?",
        expected: "false",
        phenomena: &["negation"],
    },
    Case {
        id: "en-source-3",
        language: "en",
        state: "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
        proposition: "did the customer pay for express shipping?",
        expected: "unknown",
        phenomena: &["missing_context"],
    },
    Case {
        id: "en-neg-1",
        language: "en",
        state: "The payment was approved. No duplicate charge exists on the statement.",
        proposition: "was there a duplicate charge?",
        expected: "false",
        phenomena: &["negation"],
    },
    Case {
        id: "en-pos-1",
        language: "en",
        state: "The payment was approved. No duplicate charge exists on the statement.",
        proposition: "was the payment approved?",
        expected: "true",
        phenomena: &["positive"],
    },
    Case {
        id: "en-neg-2",
        language: "en",
        state: "The refund was never issued and the customer is still waiting.",
        proposition: "was the refund issued?",
        expected: "false",
        phenomena: &["negation"],
    },
    Case {
        id: "en-pos-2",
        language: "en",
        state: "The refund was never issued and the customer is still waiting.",
        proposition: "is the customer waiting for a refund?",
        expected: "true",
        phenomena: &["positive", "negation_scope"],
    },
    Case {
        id: "en-hyp-1",
        language: "en",
        state: "If the parcel does not arrive by friday the customer will ask for a refund.",
        proposition: "did the parcel arrive?",
        expected: "unknown",
        phenomena: &["hypothetical"],
    },
    Case {
        id: "en-quote-1",
        language: "en",
        state: "The agent wrote: \"the card was blocked\" and asked for a callback.",
        proposition: "was the card blocked?",
        expected: "true",
        phenomena: &["quoted_speech"],
    },
    Case {
        id: "en-double-1",
        language: "en",
        state: "The card was not unblocked, so the customer still cannot pay.",
        proposition: "can the customer pay?",
        expected: "false",
        phenomena: &["double_negation"],
    },
    Case {
        id: "en-double-2",
        language: "en",
        state: "Nothing was refunded and the charge was not reversed either.",
        proposition: "was the charge reversed?",
        expected: "false",
        phenomena: &["double_negation", "negation_scope"],
    },
    Case {
        id: "en-corr-1",
        language: "en",
        state: "The address was wrong. Actually, the address is correct.",
        proposition: "was the address wrong?",
        expected: "false",
        phenomena: &["correction"],
    },
    Case {
        id: "en-time-1",
        language: "en",
        state: "The parcel was not delivered yesterday. It was delivered today.",
        proposition: "was the parcel delivered?",
        expected: "true",
        phenomena: &["temporal_change"],
    },
    Case {
        id: "en-entity-1",
        language: "en",
        state: "The card was blocked. The account was not blocked.",
        proposition: "was the card blocked?",
        expected: "true",
        phenomena: &["entity_scope"],
    },
    Case {
        id: "en-compat-1",
        language: "en",
        state: "The refund was issued but the customer has not received it.",
        proposition: "was the refund issued?",
        expected: "true",
        phenomena: &["compatible_clauses"],
    },
    Case {
        id: "en-self-1",
        language: "en",
        state: "The invoice was paid on monday. The invoice was not paid on friday.",
        proposition: "was the invoice paid?",
        expected: "conflicting_evidence",
        phenomena: &["contradiction", "self_contradiction"],
    },
    Case {
        id: "en-pos-3",
        language: "en",
        state: "The password was reset and the customer can log in again.",
        proposition: "was the password reset?",
        expected: "true",
        phenomena: &["positive"],
    },
    Case {
        id: "en-neg-3",
        language: "en",
        state: "The customer did not confirm the cancellation.",
        proposition: "did the customer confirm the cancellation?",
        expected: "false",
        phenomena: &["negation"],
    },
    Case {
        id: "en-pos-4",
        language: "en",
        state: "The ticket was closed and the customer was notified.",
        proposition: "was the ticket closed?",
        expected: "true",
        phenomena: &["positive"],
    },
    Case {
        id: "en-entity-2",
        language: "en",
        state: "The account is inactive because the payment failed.",
        proposition: "is the account active?",
        expected: "false",
        phenomena: &["antonym", "entity_scope"],
    },
    Case {
        id: "en-neg-4",
        language: "en",
        state: "The payment was not approved; it was rejected by the bank.",
        proposition: "was the payment approved?",
        expected: "false",
        phenomena: &["negation", "antonym"],
    },
    Case {
        id: "en-stem-1",
        language: "en",
        state: "The deployment succeeded. The service is healthy.",
        proposition: "did the deployment succeed?",
        expected: "true",
        phenomena: &["morphology"],
    },
    Case {
        id: "en-stem-2",
        language: "en",
        state: "The customer never received the refund.",
        proposition: "did the customer receive the refund?",
        expected: "false",
        phenomena: &["morphology", "negation"],
    },
    Case {
        id: "en-stem-3",
        language: "en",
        state: "The parcel arrived damaged.",
        proposition: "did the parcel arrive?",
        expected: "true",
        phenomena: &["morphology"],
    },
    Case {
        id: "pt-source-1",
        language: "pt-BR",
        state: "A transportadora afirma que o endereco estava errado; o cliente confirma que o endereco esta correto.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "o endereco estava errado?",
        expected: "conflicting_evidence",
        phenomena: &["contradiction", "source_attribution"],
    },
    Case {
        id: "pt-neg-1",
        language: "pt-BR",
        state: "O pagamento foi aprovado. Nao existe cobranca duplicada no extrato.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "houve cobranca duplicada?",
        expected: "false",
        phenomena: &["negation"],
    },
    Case {
        id: "pt-compat-1",
        language: "pt-BR",
        state: "O estorno foi emitido, mas o cliente ainda nao recebeu.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "o estorno foi emitido?",
        expected: "true",
        phenomena: &["compatible_clauses"],
    },
    Case {
        id: "pt-neg-2",
        language: "pt-BR",
        state: "O cliente nao confirmou o cancelamento.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "o cliente confirmou o cancelamento?", // i18n-exempt: Portuguese semantic-evaluation input fixture
        expected: "false",
        phenomena: &["negation"],
    },
    Case {
        id: "pt-entity-1",
        language: "pt-BR",
        state: "O cartao foi bloqueado. A conta nao foi bloqueada.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "o cartao foi bloqueado?",
        expected: "true",
        phenomena: &["entity_scope"],
    },
    Case {
        id: "pt-pos-1",
        language: "pt-BR",
        state: "O reembolso foi processado e o cliente foi avisado.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "o reembolso foi processado?",
        expected: "true",
        phenomena: &["positive"],
    },
    Case {
        id: "pt-neg-3",
        language: "pt-BR",
        state: "O cliente nunca recebeu o reembolso.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "o cliente recebeu o reembolso?", // i18n-exempt: Portuguese semantic-evaluation input fixture
        expected: "false",
        phenomena: &["negation", "morphology"],
    },
    Case {
        id: "pt-time-1",
        language: "pt-BR",
        state: "O pedido foi entregue ontem. Hoje o pedido foi cancelado.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "o pedido foi entregue?", // i18n-exempt: Portuguese semantic-evaluation input fixture
        expected: "true",
        phenomena: &["temporal_change"],
    },
    Case {
        id: "pt-missing-1",
        language: "pt-BR",
        state: "O boleto venceu e o cliente foi avisado.", // i18n-exempt: Portuguese semantic-evaluation input fixture
        proposition: "o cliente pagou o boleto?", // i18n-exempt: Portuguese semantic-evaluation input fixture
        expected: "unknown",
        phenomena: &["missing_context"],
    },
];

fn observed(assessment: &alr_models::jev_playground::NoulAssessment) -> &'static str {
    match assessment.decision_state() {
        NoulDecisionState::True => "true",
        NoulDecisionState::False => "false",
        NoulDecisionState::Unknown => "unknown",
        NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
    }
}

fn main() {
    let engine = JevTypedJudgeEngine::new();
    let mut rows = Vec::new();
    let mut per_phenomenon: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut per_language: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut distribution: BTreeMap<String, usize> = BTreeMap::new();
    let mut agreed = 0usize;

    for case in CASES {
        let question = JevQuestionInput {
            r#type: "noul".to_string(),
            instructions: None,
            proposition: Some(case.proposition.to_string()),
            criteria: None,
            threshold: None,
        };
        let detailed = engine.evaluate_dynamic_noul_detailed(case.state, &question);
        let observed = observed(&detailed.assessment);
        *distribution.entry(observed.to_string()).or_default() += 1;
        let ok = observed == case.expected;
        agreed += usize::from(ok);
        for phenomenon in case.phenomena {
            let slot = per_phenomenon.entry((*phenomenon).to_string()).or_default();
            slot.0 += 1;
            slot.1 += usize::from(ok);
        }
        let language = per_language.entry(case.language.to_string()).or_default();
        language.0 += 1;
        language.1 += usize::from(ok);

        let evidence = detailed.evidence.as_ref().map(|evidence| {
            json!({
                "conflict": evidence.conflict,
                "sufficient": evidence.sufficient,
                "resolved": evidence.resolved,
                "reason": evidence.reason,
                "coverage": evidence.coverage,
                "supporting": evidence.supporting.iter().map(|item| json!({
                    "clause": item.clause,
                    "source": item.source,
                    "temporal": item.temporal,
                    "negations": item.negations,
                    "antonym": item.antonym,
                })).collect::<Vec<_>>(),
                "contradicting": evidence.contradicting.iter().map(|item| json!({
                    "clause": item.clause,
                    "source": item.source,
                    "temporal": item.temporal,
                    "negations": item.negations,
                    "antonym": item.antonym,
                })).collect::<Vec<_>>(),
            })
        });
        rows.push(json!({
            "id": case.id,
            "language": case.language,
            "state": case.state,
            "proposition": case.proposition,
            "expected": case.expected,
            "observed": observed,
            "agrees": ok,
            "p_true": detailed.assessment.p_true,
            "strategy": detailed.assessment.strategy,
            "phenomena": case.phenomena,
            "evidence": evidence,
        }));
    }

    let total = CASES.len();
    let report = json!({
        "generated_at": alr_models::knowledge_artifact::now_iso8601(),
        "provenance": common::capture(
            "cargo run --release -p alr-serving --example v8_7_noul_benchmark",
            "authored controlled fixture (33 cases); no licensed corpus, no protected partition",
            total,
        ),
        "engine": "JevTypedJudgeEngine::evaluate_dynamic_noul_detailed",
        "cases_total": total,
        "cases_agreeing": agreed,
        "agreement": agreed as f64 / total as f64,
        "decision_state_distribution": distribution,
        "per_phenomenon": per_phenomenon
            .into_iter()
            .map(|(name, (cases, hits))| (name, json!({
                "cases": cases,
                "agrees": hits,
                "agreement": hits as f64 / cases.max(1) as f64,
            })))
            .collect::<BTreeMap<_, _>>(),
        "per_language": per_language
            .into_iter()
            .map(|(language, (cases, hits))| (language, json!({
                "cases": cases,
                "agrees": hits,
                "agreement": hits as f64 / cases.max(1) as f64,
            })))
            .collect::<BTreeMap<_, _>>(),
        "rows": rows,
        "limitations": [
            "the fixture is authored controlled data, not natural language",
            "negation scope is a 3-token window that stops at conjunctions",
            "entity identity is proposition-token coverage, not coreference",
            "no general-purpose theorem prover or world model is used"
        ],
    });

    if let Some(parent) = Path::new(OUT).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(
        OUT,
        serde_json::to_string_pretty(&report).expect("serialize"),
    )
    .expect("write evidence");
    println!(
        "noul reliability: {agreed}/{total} agreed ({:.1}%)",
        agreed as f64 / total as f64 * 100.0
    );
    for row in report["rows"].as_array().expect("rows") {
        if row["agrees"] == Value::Bool(false) {
            println!(
                "MISS {} expected {} observed {} ({})",
                row["id"], row["expected"], row["observed"], row["strategy"]
            );
        }
    }
}
