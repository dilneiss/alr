//! Development-only retention and applicability diagnostic on fresh authored cases.
use alr_models::{
    decisions::{
        attribute_record, evaluate_decisions, CitationPolarity, DecisionsEvalContext,
        DecisionsRequest,
    },
    jev_playground::NoulDecisionState,
    noul_v93::{evaluate_noul_open_world_records_scoped, NoulCalibrationProfile},
    semantic_compiler::SemanticCompilerModel,
};
use anyhow::{ensure, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

struct Case {
    id: &'static str,
    kind: &'static str,
    options: [&'static str; 2],
    records: &'static [&'static str],
    gold: Option<&'static str>,
}

fn main() -> Result<()> {
    let path = std::env::args()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("expected artifact path"))?;
    let raw = std::fs::read(path)?;
    let model = SemanticCompilerModel::from_bytes(&raw)?;
    ensure!(model.spec.v95.is_some(), "expected V95 model");
    let ctx = DecisionsEvalContext {
        semantic_model: Some(&model),
        ..Default::default()
    };
    let profile = NoulCalibrationProfile::conservative();
    let cases = [
        Case {
            id: "door_closed",
            kind: "factual",
            options: ["The door 73 is open", "The door 73 is closed"],
            records: &["The door 73 is closed"],
            gold: Some("b"),
        },
        Case {
            id: "door_negation",
            kind: "factual",
            options: ["The door 73 is open", "The door 73 is closed"],
            records: &["The door 73 is not open"],
            gold: Some("b"),
        },
        Case {
            id: "door_other_subject",
            kind: "factual",
            options: ["The door 73 is open", "The door 73 is closed"],
            records: &["The door 74 is closed"],
            gold: None,
        },
        Case {
            id: "door_alternative",
            kind: "factual",
            options: ["The door 73 is open", "The door 73 is closed"],
            records: &["The door 73 is open or closed"],
            gold: None,
        },
        Case {
            id: "port_offline",
            kind: "factual",
            options: ["A porta 83 está online", "A porta 83 está offline"], // i18n-exempt: Portuguese factual-evaluation input fixture
            records: &["A porta 83 está offline"], // i18n-exempt: Portuguese factual-evaluation input fixture
            gold: Some("b"),
        },
        Case {
            id: "port_negation",
            kind: "factual",
            options: ["A porta 83 está online", "A porta 83 está offline"], // i18n-exempt: Portuguese factual-evaluation input fixture
            records: &["A porta 83 não está offline"], // i18n-exempt: Portuguese factual-evaluation input fixture
            gold: Some("a"),
        },
        Case {
            id: "port_uncertain",
            kind: "factual",
            options: ["A porta 83 está online", "A porta 83 está offline"], // i18n-exempt: Portuguese factual-evaluation input fixture
            records: &["Talvez a porta 83 esteja offline"],
            gold: None,
        },
        Case {
            id: "port_conflict",
            kind: "factual",
            options: ["A porta 83 está online", "A porta 83 está offline"], // i18n-exempt: Portuguese factual-evaluation input fixture
            records: &["A porta 83 está online", "A porta 83 está offline"], // i18n-exempt: Portuguese factual-evaluation input fixture
            gold: None,
        },
        Case {
            id: "roles_forward",
            kind: "factual",
            options: ["Morgan approved Riley", "Riley approved Morgan"],
            records: &["Morgan approved Riley"],
            gold: Some("a"),
        },
        Case {
            id: "roles_passive",
            kind: "factual",
            options: ["Morgan approved Riley", "Riley approved Morgan"],
            records: &["Morgan was approved by Riley"],
            gold: Some("b"),
        },
        Case {
            id: "roles_unrelated",
            kind: "factual",
            options: ["Morgan approved Riley", "Riley approved Morgan"],
            records: &["Morgan spoke to Riley"],
            gold: None,
        },
        Case {
            id: "roles_both",
            kind: "factual",
            options: ["Morgan approved Riley", "Riley approved Morgan"],
            records: &["Morgan approved Riley", "Riley approved Morgan"],
            gold: None,
        },
        Case {
            id: "intent_password",
            kind: "intent",
            options: ["Reset forgotten password", "Change billing address"],
            records: &["I cannot remember my password and need access to my account"],
            gold: Some("a"),
        },
        Case {
            id: "intent_address",
            kind: "intent",
            options: ["Reset forgotten password", "Change billing address"],
            records: &["Please update my billing address"],
            gold: Some("b"),
        },
        Case {
            id: "intent_absent",
            kind: "intent",
            options: ["Reset forgotten password", "Change billing address"],
            records: &["Where can I download the invoice?"],
            gold: None,
        },
        Case {
            id: "intent_refund",
            kind: "intent",
            options: [
                "Solicitar reembolso de cobrança duplicada", // i18n-exempt: Portuguese factual-evaluation input fixture
                "Atualizar endereço de entrega", // i18n-exempt: Portuguese factual-evaluation input fixture
            ],
            records: &["Fui cobrado duas vezes, quero meu dinheiro de volta"], // i18n-exempt: Portuguese factual-evaluation input fixture
            gold: Some("a"),
        },
        Case {
            id: "intent_delivery",
            kind: "intent",
            options: [
                "Solicitar reembolso de cobrança duplicada", // i18n-exempt: Portuguese factual-evaluation input fixture
                "Atualizar endereço de entrega", // i18n-exempt: Portuguese factual-evaluation input fixture
            ],
            records: &["Preciso mudar o endereço de entrega"], // i18n-exempt: Portuguese factual-evaluation input fixture
            gold: Some("b"),
        },
        Case {
            id: "intent_unrelated",
            kind: "intent",
            options: [
                "Solicitar reembolso de cobrança duplicada", // i18n-exempt: Portuguese factual-evaluation input fixture
                "Atualizar endereço de entrega", // i18n-exempt: Portuguese factual-evaluation input fixture
            ],
            records: &["Qual é o horário de atendimento?"], // i18n-exempt: Portuguese factual-evaluation input fixture
            gold: None,
        },
    ];
    let mut rows = Vec::new();
    for case in cases {
        let mut concordant = Vec::new();
        let mut conflict = false;
        let mut relations = Vec::new();
        for (id, claim) in ["a", "b"].into_iter().zip(case.options) {
            let attributed: Vec<_> = case
                .records
                .iter()
                .map(|r| attribute_record(r, claim))
                .collect();
            let supporting = attributed
                .iter()
                .any(|(p, c)| *p == CitationPolarity::Supporting && *c >= 1.0);
            let opposing = attributed
                .iter()
                .any(|(p, c)| *p == CitationPolarity::Contradicting && *c >= 1.0);
            conflict |= attributed
                .iter()
                .any(|(p, c)| *p == CitationPolarity::Conflicting && *c >= 1.0)
                || (supporting && opposing);
            let joint = evaluate_noul_open_world_records_scoped(
                case.records,
                claim,
                None,
                Some(&profile),
                None,
            );
            ensure!(!joint.action_authorized, "unexpected authorization");
            if supporting && !opposing && joint.decided && joint.state == NoulDecisionState::True {
                concordant.push(id);
            }
            relations.push(json!({"id":id,"attributed":attributed,"joint_state":joint.state,"joint_reason":joint.reason}));
        }
        let factual = if !conflict && concordant.len() == 1 {
            json!(concordant[0])
        } else {
            Value::Null
        };
        for reverse in [false, true] {
            let mut options = vec![
                json!({"id":"a","description":case.options[0]}),
                json!({"id":"b","description":case.options[1]}),
            ];
            if reverse {
                options.reverse();
            }
            let evidence: Vec<_> = case
                .records
                .iter()
                .enumerate()
                .map(|(i, r)| json!({"id":format!("e{i}"),"excerpt":r}))
                .collect();
            let req: DecisionsRequest = serde_json::from_value(
                json!({"profile":"balanced","reference_time":"2026-12-02T00:00:00Z","evidence":evidence,"questions":{"q":{"type":"choice","criteria":options}}}),
            )?;
            let response = evaluate_decisions(&req, &ctx)?;
            let answer = &response.answers["q"];
            ensure!(!answer.action_authorized, "unexpected authorization");
            let veto = if answer.answer == factual {
                factual.clone()
            } else {
                Value::Null
            };
            // Explicit caller-declared scope is simulated by fixture kind only;
            // this is not an automatic task classifier or a production API.
            let scoped_veto = if case.kind == "factual" {
                veto.clone()
            } else {
                answer.answer.clone()
            };
            let scoped_recovery = if case.kind == "factual" {
                factual.clone()
            } else {
                answer.answer.clone()
            };
            rows.push(json!({"id":case.id,"kind":case.kind,"reverse":reverse,"gold":case.gold,"baseline":answer.answer,"global_veto":veto,"scoped_veto":scoped_veto,"scoped_recovery":scoped_recovery,"relations":relations,"conflict":conflict,"action_authorized":answer.action_authorized}));
        }
    }
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"development_only":true,"formal_qualification":false,"candidate_sha256":hex::encode(Sha256::digest(&raw)),"debug_assertions":cfg!(debug_assertions),"rows":rows}),
    )?;
    Ok(())
}
