//! Prints the exact response used by the README quick start.
//!
//! `cargo run --release -p alr-cli --example first_decision`
//!
//! The request below is a validated domain (billing cancellation with a stated
//! predicate), so all three primitives answer instead of abstaining.

use alr_models::jev_playground::{JevDecisionRequest, JevState, JevTypedJudgeEngine};
use std::collections::HashMap;

fn main() {
    let state = "Cliente: cancela a fatura duplicada do pedido A1042. Cobrança repetida no cartão, valor de R$ 189,90.";

    let questions = serde_json::from_value(serde_json::json!({
        "irreversible": {
            "type": "noul",
            "instructions": "O que a pessoa pediu apaga, cancela ou exclui algo que não dá para desfazer?"
        },
        "department": {
            "type": "choice",
            "instructions": "Qual equipe resolve?",
            "criteria": {
                "financeiro": "cobrança, fatura, estorno, pagamento",
                "logistica": "entrega, transporte, prazo",
                "suporte": "erro, acesso, senha"
            }
        },
        "severity": {
            "type": "score",
            "instructions": "Gravidade de 0 a 3",
            "criteria": ["sem impacto", "impacto leve", "impacto médio", "impacto alto e cobrança duplicada"]
        }
    }))
    .expect("questions");

    let request = JevDecisionRequest {
        model: "alr/typed-judge-1.13".to_string(),
        state: JevState::Texto(state.to_string()),
        questions: serde_json::from_value::<HashMap<String, _>>(questions).expect("map"),
    };

    let engine = JevTypedJudgeEngine::new();
    let response = engine.evaluate(&request).expect("decision");
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "answers": response.answers,
            "model": response.model,
            "provider": response.provider,
        }))
        .expect("json")
    );
}
