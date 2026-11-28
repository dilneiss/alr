// ALR V5 Rust client snippet for UnifiedDecisionService & SystemOneEngine.
// Run inside workspace via: cargo run -p alr-cli -- decide --input examples/integrations/rust/sample_request.json

use alr_agent::systemone::{
    SystemOneEngine, SystemOneQuestionDef, SystemOneQuestionType, SystemOneRequest,
};
use alr_models::decision_runtime::{DecisionBudgetProfile, RiskClass, UnifiedDecisionService};
use serde_json::json;
use std::collections::HashMap;

pub fn evaluate_support_ticket() {
    let mut criteria = serde_json::Map::new();
    criteria.insert("cancel_transfer".into(), json!("cancel pending bank transfer"));
    criteria.insert("declined_card_payment".into(), json!("card declined at terminal"));

    let mut questions = HashMap::new();
    questions.insert(
        "intent".into(),
        SystemOneQuestionDef {
            question_type: SystemOneQuestionType::Choice,
            instructions: json!("Classify ticket intent"),
            criteria: Some(serde_json::Value::Object(criteria)),
        },
    );

    let req = SystemOneRequest {
        state: json!("Please cancel my wire transfer"),
        questions,
        temperature: 1.0,
    };

    let svc = UnifiedDecisionService::from_env("alr-semantic-v4")
        .with_profile(DecisionBudgetProfile::Balanced);
    let resp = SystemOneEngine::new()
        .ask_with_service(&req, &svc, RiskClass::Financial)
        .expect("decision succeeds");
    assert!(resp
        .calibration
        .as_ref()
        .unwrap()
        .answers
        .values()
        .all(|env| !env.action_authorized));
}
