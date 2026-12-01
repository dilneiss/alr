//! ALR V9.3 Step 2 & Track A — Read-Only Baseline Reproduction, Score-Scale Diagnosis,
//! Rejection Attribution, Calibration Audit & Oracle Ceiling Decomposition.
//!
//! Strictly read-only on dev, calibration, and validation partitions ONLY.
//! Never accesses `final_test`, `sealed_final`, or `data/datasets/raw/`.

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use alr_models::jev_playground::{JevQuestionInput, JevTypedJudgeEngine, NoulDecisionState};
use alr_models::knowledge_artifact::sha256_hex;
use alr_models::noul_evidence;
use alr_models::semantic_compiler::{SemanticCompilerModel, SemanticTrainConfig};
use alr_models::semantic_v92::{
    compute_calibration_metrics, evaluate_v92_policy, evaluate_v92_with_details, fit_platt_1d,
    fit_weighted_logistic_l2, V92EvalRow,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use v9_data::{
    collect_dev_eval_views, collect_staged_calibration_pools, rate_obj, read_json, read_jsonl,
    summarize_split_with_ranking, AssinRow, DescPair, NaturalSplits,
};

#[derive(Deserialize)]
struct KitCatalogRaw {
    apps: Vec<KitAppRaw>,
}

#[derive(Deserialize)]
struct KitAppRaw {
    id: String,
    #[serde(default)]
    modelo: bool,
    #[serde(default)]
    casos: Vec<KitCaseRaw>,
}

#[derive(Deserialize)]
struct KitCaseRaw {
    request: KitRequestRaw,
    esperado: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct KitRequestRaw {
    state: Value,
    questions: BTreeMap<String, KitQuestionRaw>,
}

#[derive(Deserialize)]
struct KitQuestionRaw {
    #[serde(rename = "type")]
    qtype: String,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    proposition: Option<String>,
    #[serde(default)]
    criteria: Option<Value>,
}

struct NoulCtrlCase {
    id: &'static str,
    language: &'static str,
    state: &'static str,
    proposition: &'static str,
    expected: &'static str,
    phenomena: &'static [&'static str],
}

const V87_NOUL_CASES: &[NoulCtrlCase] = &[
    NoulCtrlCase {
        id: "en-source-1",
        language: "en",
        state: "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
        proposition: "was the address wrong?",
        expected: "conflicting_evidence",
        phenomena: &["contradiction", "source_attribution"],
    },
    NoulCtrlCase {
        id: "en-source-2",
        language: "en",
        state: "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
        proposition: "was the parcel delivered?",
        expected: "false",
        phenomena: &["negation"],
    },
    NoulCtrlCase {
        id: "en-source-3",
        language: "en",
        state: "The parcel was not delivered. The carrier says the address was wrong; the customer confirms the address is correct.",
        proposition: "did the customer pay for express shipping?",
        expected: "unknown",
        phenomena: &["missing_context"],
    },
    NoulCtrlCase {
        id: "en-neg-1",
        language: "en",
        state: "The payment was approved. No duplicate charge exists on the statement.",
        proposition: "was there a duplicate charge?",
        expected: "false",
        phenomena: &["negation"],
    },
    NoulCtrlCase {
        id: "en-pos-1",
        language: "en",
        state: "The payment was approved. No duplicate charge exists on the statement.",
        proposition: "was the payment approved?",
        expected: "true",
        phenomena: &["positive"],
    },
    NoulCtrlCase {
        id: "en-neg-2",
        language: "en",
        state: "The refund was never issued and the customer is still waiting.",
        proposition: "was the refund issued?",
        expected: "false",
        phenomena: &["negation"],
    },
    NoulCtrlCase {
        id: "en-pos-2",
        language: "en",
        state: "The refund was never issued and the customer is still waiting.",
        proposition: "is the customer waiting for a refund?",
        expected: "true",
        phenomena: &["positive", "negation_scope"],
    },
    NoulCtrlCase {
        id: "en-hyp-1",
        language: "en",
        state: "If the parcel does not arrive by friday the customer will ask for a refund.",
        proposition: "did the parcel arrive?",
        expected: "unknown",
        phenomena: &["hypothetical"],
    },
    NoulCtrlCase {
        id: "en-quote-1",
        language: "en",
        state: "The agent wrote: \"the card was blocked\" and asked for a callback.",
        proposition: "was the card blocked?",
        expected: "true",
        phenomena: &["quoted_speech"],
    },
    NoulCtrlCase {
        id: "en-double-1",
        language: "en",
        state: "The card was not unblocked, so the customer still cannot pay.",
        proposition: "can the customer pay?",
        expected: "false",
        phenomena: &["double_negation"],
    },
    NoulCtrlCase {
        id: "en-double-2",
        language: "en",
        state: "Nothing was refunded and the charge was not reversed either.",
        proposition: "was the charge reversed?",
        expected: "false",
        phenomena: &["double_negation", "negation_scope"],
    },
    NoulCtrlCase {
        id: "en-corr-1",
        language: "en",
        state: "The address was wrong. Actually, the address is correct.",
        proposition: "was the address wrong?",
        expected: "false",
        phenomena: &["correction"],
    },
    NoulCtrlCase {
        id: "en-time-1",
        language: "en",
        state: "The parcel was not delivered yesterday. It was delivered today.",
        proposition: "was the parcel delivered?",
        expected: "true",
        phenomena: &["temporal_change"],
    },
    NoulCtrlCase {
        id: "en-entity-1",
        language: "en",
        state: "The card was blocked. The account was not blocked.",
        proposition: "was the card blocked?",
        expected: "true",
        phenomena: &["entity_scope"],
    },
    NoulCtrlCase {
        id: "en-compat-1",
        language: "en",
        state: "The refund was issued but the customer has not received it.",
        proposition: "was the refund issued?",
        expected: "true",
        phenomena: &["compatible_clauses"],
    },
    NoulCtrlCase {
        id: "en-self-1",
        language: "en",
        state: "The invoice was paid on monday. The invoice was not paid on friday.",
        proposition: "was the invoice paid?",
        expected: "conflicting_evidence",
        phenomena: &["contradiction", "self_contradiction"],
    },
    NoulCtrlCase {
        id: "en-pos-3",
        language: "en",
        state: "The password was reset and the customer can log in again.",
        proposition: "was the password reset?",
        expected: "true",
        phenomena: &["positive"],
    },
    NoulCtrlCase {
        id: "en-neg-3",
        language: "en",
        state: "The customer did not confirm the cancellation.",
        proposition: "did the customer confirm the cancellation?",
        expected: "false",
        phenomena: &["negation"],
    },
    NoulCtrlCase {
        id: "en-pos-4",
        language: "en",
        state: "The ticket was closed and the customer was notified.",
        proposition: "was the ticket closed?",
        expected: "true",
        phenomena: &["positive"],
    },
    NoulCtrlCase {
        id: "en-entity-2",
        language: "en",
        state: "The account is inactive because the payment failed.",
        proposition: "is the account active?",
        expected: "false",
        phenomena: &["antonym", "entity_scope"],
    },
    NoulCtrlCase {
        id: "en-neg-4",
        language: "en",
        state: "The payment was not approved; it was rejected by the bank.",
        proposition: "was the payment approved?",
        expected: "false",
        phenomena: &["negation", "antonym"],
    },
    NoulCtrlCase {
        id: "en-stem-1",
        language: "en",
        state: "The deployment succeeded. The service is healthy.",
        proposition: "did the deployment succeed?",
        expected: "true",
        phenomena: &["morphology"],
    },
    NoulCtrlCase {
        id: "en-stem-2",
        language: "en",
        state: "The customer never received the refund.",
        proposition: "did the customer receive the refund?",
        expected: "false",
        phenomena: &["morphology", "negation"],
    },
    NoulCtrlCase {
        id: "en-stem-3",
        language: "en",
        state: "The parcel arrived damaged.",
        proposition: "did the parcel arrive?",
        expected: "true",
        phenomena: &["morphology"],
    },
    NoulCtrlCase {
        id: "pt-source-1",
        language: "pt-BR",
        state: "A transportadora afirma que o endereco estava errado; o cliente confirma que o endereco esta correto.",
        proposition: "o endereco estava errado?",
        expected: "conflicting_evidence",
        phenomena: &["contradiction", "source_attribution"],
    },
    NoulCtrlCase {
        id: "pt-neg-1",
        language: "pt-BR",
        state: "O pagamento foi aprovado. Nao existe cobranca duplicada no extrato.",
        proposition: "houve cobranca duplicada?",
        expected: "false",
        phenomena: &["negation"],
    },
    NoulCtrlCase {
        id: "pt-compat-1",
        language: "pt-BR",
        state: "O estorno foi emitido, mas o cliente ainda nao recebeu.",
        proposition: "o estorno foi emitido?",
        expected: "true",
        phenomena: &["compatible_clauses"],
    },
    NoulCtrlCase {
        id: "pt-neg-2",
        language: "pt-BR",
        state: "O cliente nao confirmou o cancelamento.",
        proposition: "o cliente confirmou o cancelamento?",
        expected: "false",
        phenomena: &["negation"],
    },
    NoulCtrlCase {
        id: "pt-entity-1",
        language: "pt-BR",
        state: "O cartao foi bloqueado. A conta nao foi bloqueada.",
        proposition: "o cartao foi bloqueado?",
        expected: "true",
        phenomena: &["entity_scope"],
    },
    NoulCtrlCase {
        id: "pt-pos-1",
        language: "pt-BR",
        state: "O reembolso foi processado e o cliente foi avisado.",
        proposition: "o reembolso foi processado?",
        expected: "true",
        phenomena: &["positive"],
    },
    NoulCtrlCase {
        id: "pt-neg-3",
        language: "pt-BR",
        state: "O cliente nunca recebeu o reembolso.",
        proposition: "o cliente recebeu o reembolso?",
        expected: "false",
        phenomena: &["negation", "morphology"],
    },
    NoulCtrlCase {
        id: "pt-time-1",
        language: "pt-BR",
        state: "O pedido foi entregue ontem. Hoje o pedido foi cancelado.",
        proposition: "o pedido foi entregue?",
        expected: "true",
        phenomena: &["temporal_change"],
    },
    NoulCtrlCase {
        id: "pt-missing-1",
        language: "pt-BR",
        state: "O boleto venceu e o cliente foi avisado.",
        proposition: "o cliente pagou o boleto?",
        expected: "unknown",
        phenomena: &["missing_context"],
    },
];

fn kit_partition(app_id: &str) -> &'static str {
    let d1 = Sha256::digest(app_id.as_bytes());
    let b1 = u64::from_be_bytes(d1[..8].try_into().unwrap()) % 100;
    if b1 < 60 {
        return "dev";
    }
    let mut h = Sha256::new();
    h.update(b"kit-jev-v2-partitions:");
    h.update(app_id.as_bytes());
    let d2 = h.finalize();
    let b2 = u64::from_be_bytes(d2[..8].try_into().unwrap()) % 100;
    if b2 < 40 {
        "calibration"
    } else if b2 < 70 {
        "validation"
    } else {
        "sealed_final"
    }
}

fn extract_state_message(val: &Value) -> String {
    const KEYS: &[&str] = &[
        "texto",
        "mensagem",
        "mensagem_cliente",
        "texto_cliente",
        "message",
        "body",
        "descricao",
        "assunto",
        "query",
        "utterance",
        "input",
    ];
    match val {
        Value::String(s) => s.trim().to_string(),
        Value::Object(map) => {
            for k in KEYS {
                if let Some(Value::String(s)) = map.get(*k) {
                    if !s.trim().is_empty() {
                        return s.trim().to_string();
                    }
                }
            }
            for v in map.values() {
                if v.is_object() {
                    let sub = extract_state_message(v);
                    if !sub.is_empty() {
                        return sub;
                    }
                }
            }
            let parts: Vec<String> = map
                .values()
                .filter_map(|v| v.as_str().map(str::trim))
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect();
            if parts.is_empty() {
                serde_json::to_string(val).unwrap_or_default()
            } else {
                parts.join(". ")
            }
        }
        _ => serde_json::to_string(val).unwrap_or_default(),
    }
}

fn quantile_stats(vals: &[f64]) -> Value {
    if vals.is_empty() {
        return json!({ "n": 0 });
    }
    let mut s = vals.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let pick = |q: f64| -> f64 {
        let idx = ((s.len() - 1) as f64 * q).round() as usize;
        s[idx.min(s.len() - 1)]
    };
    let mean = s.iter().sum::<f64>() / (s.len() as f64);
    json!({
        "n": s.len(),
        "min": s[0],
        "p10": pick(0.10),
        "p25": pick(0.25),
        "p50": pick(0.50),
        "p75": pick(0.75),
        "p90": pick(0.90),
        "max": s[s.len() - 1],
        "mean": mean,
    })
}

fn roc_auc(scores: &[(f64, bool)]) -> f64 {
    let n_pos = scores.iter().filter(|(_, y)| *y).count();
    let n_neg = scores.len().saturating_sub(n_pos);
    if n_pos == 0 || n_neg == 0 {
        return 0.5;
    }
    let mut sorted = scores.to_vec();
    sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut rank_sum = 0.0f64;
    let mut i = 0usize;
    while i < sorted.len() {
        let mut j = i + 1;
        while j < sorted.len() && (sorted[j].0 - sorted[i].0).abs() <= 1e-12 {
            j += 1;
        }
        let avg_rank = 0.5 * ((i + 1 + j) as f64);
        let pos_cnt = sorted[i..j].iter().filter(|(_, y)| *y).count();
        rank_sum += avg_rank * (pos_cnt as f64);
        i = j;
    }
    (rank_sum - (n_pos * (n_pos + 1)) as f64 / 2.0) / ((n_pos * n_neg) as f64)
}

fn mean_std(vals: &[f64]) -> Value {
    if vals.is_empty() {
        return json!({ "mean": null, "std": null, "values": [] });
    }
    let mean = vals.iter().sum::<f64>() / (vals.len() as f64);
    let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (vals.len() as f64);
    json!({
        "mean": mean,
        "std": var.sqrt(),
        "values": vals,
    })
}

fn evaluate_noul_baseline(splits: &NaturalSplits) -> Value {
    let engine = JevTypedJudgeEngine::new();

    // 1. V8.7 33-case controlled 4-state Noul suite
    let mut v87_ok = 0usize;
    let mut v87_by_lang: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut v87_dist: BTreeMap<String, usize> = BTreeMap::new();
    for c in V87_NOUL_CASES {
        let q = JevQuestionInput {
            r#type: "noul".into(),
            instructions: None,
            proposition: Some(c.proposition.into()),
            criteria: None,
            threshold: None,
        };
        let d = engine.evaluate_dynamic_noul_detailed(c.state, &q);
        let obs = match d.assessment.decision_state() {
            NoulDecisionState::True => "true",
            NoulDecisionState::False => "false",
            NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
            NoulDecisionState::Unknown => "unknown",
        };
        *v87_dist.entry(obs.to_string()).or_default() += 1;
        let ok = obs == c.expected;
        if ok {
            v87_ok += 1;
        }
        let l = v87_by_lang.entry(c.language.into()).or_insert((0, 0));
        l.0 += 1;
        if ok {
            l.1 += 1;
        }
        let _ = (c.id, c.phenomena);
    }

    // 2. ASSIN2 validation (490 clean rows) under current noul_evidence::assess
    let a_ex: BTreeSet<&str> = splits
        .assin2
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let a_val: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/validation.jsonl")
            .into_iter()
            .filter(|r| !a_ex.contains(r.id.as_str()))
            .collect();
    let mut a_tp = 0usize;
    let mut a_fp = 0usize;
    let mut a_fn = 0usize;
    let mut a_tn = 0usize;
    let mut a_ent_pred_unk = 0usize;
    let mut a_none_pred_unk = 0usize;
    let mut a_state_hist: BTreeMap<String, usize> = BTreeMap::new();
    for r in &a_val {
        let ev = noul_evidence::assess(&r.premise, &r.hypothesis);
        let (st, _, _) = ev.outcome();
        *a_state_hist.entry(st.to_string()).or_default() += 1;
        let gold_ent = r.entailment == "entailment";
        match (gold_ent, st) {
            (true, "affirmative") => a_tp += 1,
            (true, "insufficient") => a_ent_pred_unk += 1,
            (true, _) => a_fn += 1,
            (false, "affirmative") => a_fp += 1,
            (false, "insufficient") => a_none_pred_unk += 1,
            (false, _) => a_tn += 1,
        }
    }
    let a_decided = a_tp + a_fp + a_fn + a_tn;
    let a_aff_prec = if a_tp + a_fp > 0 {
        a_tp as f64 / (a_tp + a_fp) as f64
    } else {
        0.0
    };
    let a_bin_correct = a_tp + a_tn + a_none_pred_unk; // if Unknown collapses to non-entailed None
    let a_3way_resolved = a_tp + a_tn;

    // 3. Kit-JEV dev + validation Noul checks (NEVER touch sealed_final!)
    let kit: KitCatalogRaw = read_json("data/kit_jev_100.json");
    let mut kit_stats: BTreeMap<String, Value> = BTreeMap::new();
    for target_part in ["dev", "calibration", "validation"] {
        let mut total = 0usize;
        let mut decided = 0usize;
        let mut tp = 0usize;
        let mut fp = 0usize;
        let mut fn_ = 0usize;
        let mut tn = 0usize;
        let mut with_criteria = 0usize;
        let mut with_criteria_dec = 0usize;
        let mut with_criteria_ok = 0usize;
        let mut dyn_no_criteria = 0usize;
        let mut dyn_dec = 0usize;
        let mut dyn_ok = 0usize;
        let mut leg_dec = 0usize;
        let mut leg_tp = 0usize;
        let mut leg_fp = 0usize;
        let mut leg_fn = 0usize;
        let mut leg_tn = 0usize;

        for app in kit.apps.iter().filter(|a| a.modelo) {
            let p = kit_partition(&app.id);
            if p == "sealed_final" || p != target_part {
                continue;
            }
            for c in &app.casos {
                let state_msg = extract_state_message(&c.request.state);
                let state_json = serde_json::to_string(&c.request.state).unwrap_or_default();
                for (qid, qdef) in &c.request.questions {
                    if qdef.qtype != "noul" {
                        continue;
                    }
                    let Some(exp_v) = c.esperado.get(qid) else {
                        continue;
                    };
                    let Some(truth) = exp_v.as_bool() else {
                        continue;
                    };
                    total += 1;
                    let q_in = JevQuestionInput {
                        r#type: "noul".into(),
                        instructions: qdef.instructions.clone(),
                        proposition: qdef
                            .proposition
                            .clone()
                            .or_else(|| qdef.instructions.clone()),
                        criteria: qdef.criteria.clone(),
                        threshold: None,
                    };
                    let out = engine.evaluate_dynamic_noul_detailed(&state_msg, &q_in);
                    let leg = engine.assess_noul(&state_json, &q_in);
                    let st = out.assessment.decision_state();
                    let has_crit = qdef.criteria.is_some();
                    if has_crit {
                        with_criteria += 1;
                    } else {
                        dyn_no_criteria += 1;
                    }
                    if leg.evidence_state == "affirmative" {
                        leg_dec += 1;
                        if truth {
                            leg_tp += 1;
                        } else {
                            leg_fp += 1;
                        }
                    } else if leg.evidence_state == "negative" {
                        leg_dec += 1;
                        if !truth {
                            leg_tn += 1;
                        } else {
                            leg_fn += 1;
                        }
                    }
                    match st {
                        NoulDecisionState::True => {
                            decided += 1;
                            if has_crit {
                                with_criteria_dec += 1;
                            } else {
                                dyn_dec += 1;
                            }
                            if truth {
                                tp += 1;
                                if has_crit {
                                    with_criteria_ok += 1;
                                } else {
                                    dyn_ok += 1;
                                }
                            } else {
                                fp += 1;
                            }
                        }
                        NoulDecisionState::False => {
                            decided += 1;
                            if has_crit {
                                with_criteria_dec += 1;
                            } else {
                                dyn_dec += 1;
                            }
                            if !truth {
                                tn += 1;
                                if has_crit {
                                    with_criteria_ok += 1;
                                } else {
                                    dyn_ok += 1;
                                }
                            } else {
                                fn_ += 1;
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        kit_stats.insert(
            target_part.to_string(),
            json!({
                "total": total,
                "decided": decided,
                "coverage": rate_obj(decided, total),
                "accuracy_on_decided": rate_obj(tp + tn, decided),
                "yes_precision": rate_obj(tp, tp + fp),
                "no_precision": rate_obj(tn, tn + fn_),
                "recall_yes": rate_obj(tp, tp + fn_),
                "tp": tp, "fp": fp, "fn": fn_, "tn": tn,
                "with_criteria": {
                    "total": with_criteria,
                    "decided": with_criteria_dec,
                    "correct": with_criteria_ok,
                    "coverage": rate_obj(with_criteria_dec, with_criteria),
                    "accuracy_on_decided": rate_obj(with_criteria_ok, with_criteria_dec),
                },
                "dynamic_no_criteria": {
                    "total": dyn_no_criteria,
                    "decided": dyn_dec,
                    "correct": dyn_ok,
                    "coverage": rate_obj(dyn_dec, dyn_no_criteria),
                    "accuracy_on_decided": rate_obj(dyn_ok, dyn_dec),
                },
                "legacy_assess_noul_json": {
                    "total": total,
                    "decided": leg_dec,
                    "coverage": rate_obj(leg_dec, total),
                    "accuracy_on_decided": rate_obj(leg_tp + leg_tn, leg_dec),
                    "yes_precision": rate_obj(leg_tp, leg_tp + leg_fp),
                    "no_precision": rate_obj(leg_tn, leg_tn + leg_fn),
                    "recall_yes": rate_obj(leg_tp, leg_tp + leg_fn),
                    "tp": leg_tp, "fp": leg_fp, "fn": leg_fn, "tn": leg_tn,
                },
            }),
        );
    }

    json!({
        "v8_7_controlled_33": {
            "total": V87_NOUL_CASES.len(),
            "agreeing": v87_ok,
            "agreement": v87_ok as f64 / (V87_NOUL_CASES.len() as f64),
            "distribution": v87_dist,
            "by_language": v87_by_lang.into_iter().map(|(l, (n, ok))| (l, rate_obj(ok, n))).collect::<BTreeMap<_, _>>(),
        },
        "assin2_validation_clean_490": {
            "total": a_val.len(),
            "state_histogram": a_state_hist,
            "decided_boolean": a_decided,
            "coverage": rate_obj(a_decided, a_val.len()),
            "entailment_precision": a_aff_prec,
            "strict_entailed_and_denied_acc": rate_obj(a_3way_resolved, a_val.len()),
            "binary_unknown_as_none_acc": rate_obj(a_bin_correct, a_val.len()),
            "tp": a_tp,
            "fp": a_fp,
            "fn_wrong_denial": a_fn,
            "tn_explicit_denial": a_tn,
            "entailment_abstained_unknown": a_ent_pred_unk,
            "none_abstained_unknown": a_none_pred_unk,
        },
        "kit_jev_100_noul": kit_stats,
    })
}

fn summarize_split_with_oracles(
    name: &str,
    r0_only: bool,
    model: Option<&SemanticCompilerModel>,
    id_cases: &[v9_data::IdCase],
    miss_cases: &[v9_data::OosCase],
) -> Value {
    let mut top1 = 0usize;
    let mut r2 = 0usize;
    let mut r3 = 0usize;
    let mut r5 = 0usize;
    let mut r10 = 0usize;
    let mut acc = 0usize;
    let mut ok = 0usize;
    let mut mrr_sum = 0.0f64;

    // Gate vs Ranking decomposition & Oracle ceilings
    let mut gate_reject_when_top1_right = 0usize;
    let mut gate_accept_when_top1_wrong = 0usize;
    let mut gate_reject_when_top1_wrong = 0usize;

    // Per-predicate failure diagnostics on V9.2 (or V9.1/R0 empty)
    let mut id_p_app = Vec::new();
    let mut id_p_corr = Vec::new();
    let mut id_p_joint = Vec::new();
    let mut id_raw_logit = Vec::new();
    let mut id_compat = Vec::new();
    let mut id_dense = Vec::new();
    let mut id_maxsim = Vec::new();
    let mut id_r0 = Vec::new();
    let mut id_r0_margin = Vec::new();
    let mut id_sel_margin = Vec::new();
    let mut id_c_unexpl = Vec::new();
    let mut id_q_unexpl = Vec::new();
    let mut id_rt_z = Vec::new();

    let mut miss_p_app = Vec::new();
    let mut miss_p_corr = Vec::new();
    let mut miss_p_joint = Vec::new();
    let mut miss_raw_logit = Vec::new();
    let mut miss_compat = Vec::new();
    let mut miss_maxsim = Vec::new();
    let mut miss_r0 = Vec::new();
    let mut miss_c_unexpl = Vec::new();
    let mut miss_q_unexpl = Vec::new();

    let mut excl: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut raw_fail_counts: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut reason_hist: BTreeMap<String, usize> = BTreeMap::new();
    let mut miss_reason_hist: BTreeMap<String, usize> = BTreeMap::new();

    let fh = model.and_then(|m| m.spec.factorized_heads.clone());
    let min_raw_sup = model
        .map(|m| m.spec.calibration.min_raw_support)
        .unwrap_or(0.12);

    // Track router/rerank flip damage against R0 & raw_semantic
    let mut r0_right_model_top1_wrong = 0usize;
    let mut r0_wrong_model_top1_right = 0usize;
    let mut raw_sem_right_final_top1_wrong = 0usize;
    let mut raw_sem_wrong_final_top1_right = 0usize;
    let mut oracle_r0_or_model_top1 = 0usize;
    let mut oracle_r0_or_model_cr = 0usize;

    for (q, cands, gold) in id_cases {
        // Compute R0 in parallel for Oracle Lexical-Semantic Router bound
        let r0_cands: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
        let r0_out = dynamic_choice::decide(q, &r0_cands, None, &DynamicChoiceOptions::default());
        let r0_top1_ok = r0_out.ranking.first().is_some_and(|c| c.label == *gold);
        let r0_cr_ok = !r0_out.abstained && r0_out.choice.as_deref() == Some(gold.as_str());

        if r0_only || model.is_none() {
            if let Some(pos) = r0_out.ranking.iter().position(|c| c.label == *gold) {
                mrr_sum += 1.0 / ((pos + 1) as f64);
                if pos == 0 {
                    top1 += 1;
                }
                if pos < 2 {
                    r2 += 1;
                }
                if pos < 3 {
                    r3 += 1;
                }
                if pos < 5 {
                    r5 += 1;
                }
                if pos < 10 {
                    r10 += 1;
                }
            }
            if !r0_out.abstained {
                acc += 1;
                if r0_cr_ok {
                    ok += 1;
                }
            }
            if r0_top1_ok && r0_out.abstained {
                gate_reject_when_top1_right += 1;
            } else if !r0_top1_ok && !r0_out.abstained {
                gate_accept_when_top1_wrong += 1;
            } else if !r0_top1_ok && r0_out.abstained {
                gate_reject_when_top1_wrong += 1;
            }
            *reason_hist.entry(r0_out.reason.clone()).or_default() += 1;
            continue;
        }

        let m = model.unwrap();
        let det: V92EvalRow = evaluate_v92_with_details(m, q, cands);
        let o = &det.outcome;
        let ranking_labels: Vec<&str> = o.ranking.iter().map(|c| c.label.as_str()).collect();
        let pos_opt = ranking_labels.iter().position(|l| *l == gold.as_str());
        let top1_ok = pos_opt == Some(0);
        if let Some(pos) = pos_opt {
            mrr_sum += 1.0 / ((pos + 1) as f64);
            if pos == 0 {
                top1 += 1;
            }
            if pos < 2 {
                r2 += 1;
            }
            if pos < 3 {
                r3 += 1;
            }
            if pos < 5 {
                r5 += 1;
            }
            if pos < 10 {
                r10 += 1;
            }
        }
        let cr_ok = !o.abstained && o.choice.as_deref() == Some(gold.as_str());
        if !o.abstained {
            acc += 1;
            if cr_ok {
                ok += 1;
            }
        }
        *reason_hist.entry(o.reason.clone()).or_default() += 1;

        if top1_ok && o.abstained {
            gate_reject_when_top1_right += 1;
        } else if !top1_ok && !o.abstained {
            gate_accept_when_top1_wrong += 1;
        } else if !top1_ok && o.abstained {
            gate_reject_when_top1_wrong += 1;
        }

        if r0_top1_ok && !top1_ok {
            r0_right_model_top1_wrong += 1;
        } else if !r0_top1_ok && top1_ok {
            r0_wrong_model_top1_right += 1;
        }
        if r0_top1_ok || top1_ok {
            oracle_r0_or_model_top1 += 1;
        }
        if r0_cr_ok || cr_ok {
            oracle_r0_or_model_cr += 1;
        }

        if let Some(ev) = &o.decision_evidence {
            let raw_sem_ok = ev.raw_semantic_top_label.as_deref() == Some(gold.as_str());
            if raw_sem_ok && !top1_ok {
                raw_sem_right_final_top1_wrong += 1;
            } else if !raw_sem_ok && top1_ok {
                raw_sem_wrong_final_top1_right += 1;
            }
        }

        if let Some(top_cand) = o.ranking.first() {
            let snap = &det.policy_snapshot;
            id_p_app.push(snap.p_app);
            id_p_corr.push(snap.p_corr);
            id_p_joint.push(snap.p_joint);
            id_raw_logit.push(top_cand.raw_logit);
            id_compat.push(top_cand.compatibility_prob);
            id_dense.push(top_cand.dense_cosine);
            id_maxsim.push(top_cand.maxsim_coverage);
            id_r0.push(det.r0_best_align);
            id_r0_margin.push(det.r0_margin);
            id_sel_margin.push(snap.selected_margin);
            id_c_unexpl.push(det.psi_app[9]);
            id_q_unexpl.push(det.psi_app[10]);
            if let Some(rt) = &m.spec.router {
                let mut z = rt.bias;
                for (w, x) in rt.weights.iter().zip(det.router_feats.iter()) {
                    z += *w * *x;
                }
                id_rt_z.push(z);
            }

            if o.abstained {
                if let Some(ref fhs) = fh {
                    let f_struct = snap.repr_structural_reason.is_some() || snap.cmd_neg_conflict;
                    let f_dups = snap.has_duplicates;
                    let f_papp = snap.p_app < fhs.app_threshold;
                    let f_rawsup = snap.max_support < min_raw_sup;
                    let f_margin = snap.selected_margin < fhs.min_sem_margin
                        && fhs.ablation_mode != "h1_app_only";
                    let f_pcorr = snap.p_corr < fhs.corr_threshold
                        && !matches!(fhs.ablation_mode.as_str(), "h1_app_only" | "h2_app_margin");
                    let f_pjoint = fhs.use_joint_product
                        && snap.p_joint < fhs.joint_threshold
                        && !matches!(fhs.ablation_mode.as_str(), "h1_app_only" | "h2_app_margin");
                    let checks = [
                        ("structural", f_struct),
                        ("duplicates", f_dups),
                        ("p_app", f_papp),
                        ("min_raw_support", f_rawsup),
                        ("selected_margin", f_margin),
                        ("p_corr", f_pcorr),
                        ("p_joint", f_pjoint),
                    ];
                    let failed: Vec<&'static str> = checks
                        .iter()
                        .filter(|(_, flag)| *flag)
                        .map(|(k, _)| *k)
                        .collect();
                    for k in &failed {
                        *raw_fail_counts.entry(*k).or_default() += 1;
                    }
                    if failed.len() == 1 {
                        *excl.entry(failed[0]).or_default() += 1;
                    } else if failed.len() > 1 {
                        *excl.entry("multiple").or_default() += 1;
                    }
                }
            }
        }
    }

    let mut miss_fa = 0usize;
    for (q, cands) in miss_cases {
        if r0_only || model.is_none() {
            let r0_cands: Vec<Candidate> =
                cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
            let o = dynamic_choice::decide(q, &r0_cands, None, &DynamicChoiceOptions::default());
            if !o.abstained {
                miss_fa += 1;
            }
            *miss_reason_hist.entry(o.reason).or_default() += 1;
            continue;
        }
        let m = model.unwrap();
        let det = evaluate_v92_with_details(m, q, cands);
        if !det.outcome.abstained {
            miss_fa += 1;
        }
        *miss_reason_hist
            .entry(det.outcome.reason.clone())
            .or_default() += 1;
        if let Some(top_cand) = det.outcome.ranking.first() {
            let snap = &det.policy_snapshot;
            miss_p_app.push(snap.p_app);
            miss_p_corr.push(snap.p_corr);
            miss_p_joint.push(snap.p_joint);
            miss_raw_logit.push(top_cand.raw_logit);
            miss_compat.push(top_cand.compatibility_prob);
            miss_maxsim.push(top_cand.maxsim_coverage);
            miss_r0.push(det.r0_best_align);
            miss_c_unexpl.push(det.psi_app[9]);
            miss_q_unexpl.push(det.psi_app[10]);
        }
    }

    // Oracle Acceptance Gate with FAR <= 0.08 or perfect oracle
    let n = id_cases.len();
    let oracle_rerank_current_gate = r3.min(n); // note: upper bound if rerank hits gold & gate matches
    let _ = oracle_rerank_current_gate;

    json!({
        "split": name,
        "counts": {
            "id": n,
            "missing": miss_cases.len(),
            "top1": top1,
            "r2": r2,
            "r3": r3,
            "r5": r5,
            "r10": r10,
            "accepted": acc,
            "correct_resolution": ok,
            "missing_false_accepts": miss_fa,
        },
        "rates": {
            "top1": rate_obj(top1, n),
            "recall_at_2": rate_obj(r2, n),
            "recall_at_3": rate_obj(r3, n),
            "recall_at_5": rate_obj(r5, n),
            "recall_at_10": rate_obj(r10, n),
            "mrr": if n > 0 { Value::from(mrr_sum / (n as f64)) } else { Value::Null },
            "coverage": rate_obj(acc, n),
            "selective_accuracy": rate_obj(ok, acc),
            "correct_resolution": rate_obj(ok, n),
            "missing_far": rate_obj(miss_fa, miss_cases.len()),
        },
        "gate_vs_ranking_decomposition": {
            "top1_right_accepted_ok": ok,
            "top1_right_gate_rejected": gate_reject_when_top1_right,
            "top1_wrong_gate_accepted": gate_accept_when_top1_wrong,
            "top1_wrong_gate_rejected": gate_reject_when_top1_wrong,
            "fraction_of_cr_loss_due_to_over_rejection": if n > ok { Value::from(gate_reject_when_top1_right as f64 / ((n - ok) as f64)) } else { Value::from(0.0) },
        },
        "rejection_attribution": {
            "exclusive_vs_multiple": excl,
            "raw_predicate_fail_counts": raw_fail_counts,
            "id_reasons": reason_hist,
            "missing_reasons": miss_reason_hist,
        },
        "router_and_rerank_flips": {
            "r0_right_model_top1_wrong": r0_right_model_top1_wrong,
            "r0_wrong_model_top1_right": r0_wrong_model_top1_right,
            "raw_sem_right_final_top1_wrong": raw_sem_right_final_top1_wrong,
            "raw_sem_wrong_final_top1_right": raw_sem_wrong_final_top1_right,
            "oracle_r0_or_model_top1": rate_obj(oracle_r0_or_model_top1, n),
            "oracle_r0_or_model_cr": rate_obj(oracle_r0_or_model_cr, n),
        },
        "oracle_ceilings": {
            "oracle_gate_cr_equals_top1": rate_obj(top1, n),
            "oracle_rerank3_oracle_gate": rate_obj(r3, n),
            "oracle_rerank5_oracle_gate": rate_obj(r5, n),
            "oracle_rerank10_oracle_gate": rate_obj(r10, n),
        },
        "score_distributions_id": {
            "p_app": quantile_stats(&id_p_app),
            "p_corr": quantile_stats(&id_p_corr),
            "p_joint": quantile_stats(&id_p_joint),
            "raw_logit": quantile_stats(&id_raw_logit),
            "compat_prob": quantile_stats(&id_compat),
            "dense_cosine": quantile_stats(&id_dense),
            "maxsim_cov": quantile_stats(&id_maxsim),
            "r0_best_align": quantile_stats(&id_r0),
            "r0_margin": quantile_stats(&id_r0_margin),
            "selected_margin": quantile_stats(&id_sel_margin),
            "cand_unexplained_strict": quantile_stats(&id_c_unexpl),
            "q_unexplained_strict": quantile_stats(&id_q_unexpl),
            "router_z": quantile_stats(&id_rt_z),
        },
        "score_distributions_missing": {
            "p_app": quantile_stats(&miss_p_app),
            "p_corr": quantile_stats(&miss_p_corr),
            "p_joint": quantile_stats(&miss_p_joint),
            "raw_logit": quantile_stats(&miss_raw_logit),
            "compat_prob": quantile_stats(&miss_compat),
            "maxsim_cov": quantile_stats(&miss_maxsim),
            "r0_best_align": quantile_stats(&miss_r0),
            "cand_unexplained_strict": quantile_stats(&miss_c_unexpl),
            "q_unexplained_strict": quantile_stats(&miss_q_unexpl),
        },
    })
}

fn oracle_regime_thresholds_for(
    model: &SemanticCompilerModel,
    id_cases: &[v9_data::IdCase],
    miss_cases: &[v9_data::OosCase],
    target_far: f64,
) -> Value {
    let mut fh = model.spec.factorized_heads.clone().unwrap_or_default();
    let id_rows: Vec<(V92EvalRow, bool)> = id_cases
        .iter()
        .map(|(q, c, g)| {
            let r = evaluate_v92_with_details(model, q, c);
            let top1_ok = r.outcome.ranking.first().is_some_and(|x| x.label == *g);
            (r, top1_ok)
        })
        .collect();
    let miss_rows: Vec<V92EvalRow> = miss_cases
        .iter()
        .map(|(q, c)| evaluate_v92_with_details(model, q, c))
        .collect();

    let mut best_cr = -1.0f64;
    let mut best_tuple = (0.0, 0.0, 0.0, 0.0);
    let mut best_stats = json!({});

    for &app_th in &[0.15, 0.25, 0.35, 0.45, 0.55, 0.65, 0.75, 0.80, 0.85] {
        for &corr_th in &[0.0, 0.25, 0.35, 0.45, 0.55, 0.60, 0.70] {
            for &j_th in &[0.0, 0.15, 0.25, 0.35, 0.45] {
                for &sup_th in &[0.0, 0.06, 0.12] {
                    fh.app_threshold = app_th;
                    fh.corr_threshold = corr_th;
                    fh.joint_threshold = j_th;
                    fh.min_sem_margin = 0.0;

                    let m_fa = miss_rows
                        .iter()
                        .filter(|r| evaluate_v92_policy(&fh, sup_th, &r.policy_snapshot).accepted)
                        .count();
                    let far = if miss_rows.is_empty() {
                        0.0
                    } else {
                        m_fa as f64 / miss_rows.len() as f64
                    };
                    if far > target_far && !miss_rows.is_empty() {
                        continue;
                    }
                    let mut ok = 0usize;
                    let mut acc = 0usize;
                    for (r, top1_ok) in &id_rows {
                        if evaluate_v92_policy(&fh, sup_th, &r.policy_snapshot).accepted {
                            acc += 1;
                            if *top1_ok {
                                ok += 1;
                            }
                        }
                    }
                    let n = id_rows.len().max(1) as f64;
                    let cr = ok as f64 / n;
                    let sel = if acc > 0 { ok as f64 / acc as f64 } else { 0.0 };
                    // Favor CR while breaking ties on higher selective accuracy
                    let score = cr + 0.01 * sel;
                    if score > best_cr {
                        best_cr = score;
                        best_tuple = (app_th, corr_th, j_th, sup_th);
                        best_stats = json!({
                            "app_threshold": app_th,
                            "corr_threshold": corr_th,
                            "joint_threshold": j_th,
                            "min_raw_support": sup_th,
                            "cr": cr,
                            "coverage": acc as f64 / n,
                            "selective_accuracy": sel,
                            "missing_far": far,
                        });
                    }
                }
            }
        }
    }
    let _ = best_tuple;
    best_stats
}

fn evaluate_calibration_and_oof(
    model: &SemanticCompilerModel,
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    dev_views: &v9_data::EvalSplitMap,
) -> Value {
    let pools = collect_staged_calibration_pools(splits, bank_descs, clinc_descs, true);
    let mut per_regime = BTreeMap::new();

    for sp in [
        "banking77",
        "banking77_paraphrase",
        "clinc150",
        "assin2",
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ] {
        if let Some((ids, miss)) = dev_views.get(sp) {
            let mut p_app = Vec::new();
            let mut y_app = Vec::new();
            let mut p_corr = Vec::new();
            let mut y_corr = Vec::new();
            let mut p_joint = Vec::new();
            let mut y_joint = Vec::new();
            let mut auc_joint = Vec::new();
            let mut auc_app = Vec::new();

            for (q, cands, gold) in ids {
                let r = evaluate_v92_with_details(model, q, cands);
                let ok = r.outcome.ranking.first().is_some_and(|c| c.label == *gold);
                let s = &r.policy_snapshot;
                p_app.push(s.p_app);
                y_app.push(1.0);
                auc_app.push((s.p_app, true));
                p_corr.push(s.p_corr);
                y_corr.push(if ok { 1.0 } else { 0.0 });
                p_joint.push(s.p_joint);
                y_joint.push(if ok { 1.0 } else { 0.0 });
                auc_joint.push((s.p_joint, ok));
            }
            for (q, cands) in miss {
                let r = evaluate_v92_with_details(model, q, cands);
                let s = &r.policy_snapshot;
                p_app.push(s.p_app);
                y_app.push(0.0);
                auc_app.push((s.p_app, false));
                p_joint.push(s.p_joint);
                y_joint.push(0.0);
                auc_joint.push((s.p_joint, false));
            }
            let (app_ece, app_brier, app_nll) = compute_calibration_metrics(&p_app, &y_app);
            let (corr_ece, corr_brier, corr_nll) = compute_calibration_metrics(&p_corr, &y_corr);
            let (joint_ece, joint_brier, joint_nll) =
                compute_calibration_metrics(&p_joint, &y_joint);
            per_regime.insert(
                sp.to_string(),
                json!({
                    "id_n": ids.len(),
                    "miss_n": miss.len(),
                    "app": { "ece": app_ece, "brier": app_brier, "nll": app_nll, "auroc": roc_auc(&auc_app) },
                    "corr": { "ece": corr_ece, "brier": corr_brier, "nll": corr_nll },
                    "joint": { "ece": joint_ece, "brier": joint_brier, "nll": joint_nll, "auroc": roc_auc(&auc_joint) },
                }),
            );
        }
    }

    // Genuine 5-fold cross-fitting check over the combined staged cal pool (app_x, corr_x -> honest OOF!)
    let mut all_id_rows = Vec::new();
    for (q, cands, gold) in pools.fit_id.iter().chain(pools.cal_id.iter()) {
        let r = evaluate_v92_with_details(model, q, cands);
        let ok = r.outcome.ranking.first().is_some_and(|c| c.label == *gold);
        all_id_rows.push((r.psi_corr.to_vec(), ok));
    }
    let mut oof_probs = Vec::with_capacity(all_id_rows.len());
    let mut oof_ys = Vec::with_capacity(all_id_rows.len());
    let mut insample_x = Vec::with_capacity(all_id_rows.len());
    let mut insample_y = Vec::with_capacity(all_id_rows.len());
    for (x, ok) in &all_id_rows {
        insample_x.push(x.clone());
        insample_y.push(if *ok { 1.0 } else { 0.0 });
    }
    let insample_w = vec![1.0; all_id_rows.len()];
    let (w_all, b_all) = fit_weighted_logistic_l2(&insample_x, &insample_y, &insample_w, 0.02, 240);
    let insample_logits: Vec<f64> = insample_x
        .iter()
        .map(|x| b_all + w_all.iter().zip(x.iter()).map(|(a, b)| a * b).sum::<f64>())
        .collect();
    let (pa_all, pb_all) = fit_platt_1d(&insample_logits, &insample_y, &insample_w);
    let insample_probs: Vec<f64> = insample_logits
        .iter()
        .map(|z| 1.0 / (1.0 + (-(pa_all * z + pb_all).clamp(-30.0, 30.0)).exp()))
        .collect();
    let (insample_ece, insample_brier, insample_nll) =
        compute_calibration_metrics(&insample_probs, &insample_y);

    for fold in 0..5usize {
        let mut tr_x = Vec::new();
        let mut tr_y = Vec::new();
        let mut te_idx = Vec::new();
        for (i, (x, ok)) in all_id_rows.iter().enumerate() {
            if i % 5 == fold {
                te_idx.push(i);
            } else {
                tr_x.push(x.clone());
                tr_y.push(if *ok { 1.0 } else { 0.0 });
            }
        }
        let tr_w = vec![1.0; tr_x.len()];
        let (wf, bf) = fit_weighted_logistic_l2(&tr_x, &tr_y, &tr_w, 0.02, 240);
        let tr_z: Vec<f64> = tr_x
            .iter()
            .map(|x| bf + wf.iter().zip(x.iter()).map(|(a, b)| a * b).sum::<f64>())
            .collect();
        let (pf_a, pf_b) = fit_platt_1d(&tr_z, &tr_y, &tr_w);
        for i in te_idx {
            let x = &all_id_rows[i].0;
            let z = bf + wf.iter().zip(x.iter()).map(|(a, b)| a * b).sum::<f64>();
            let p = 1.0 / (1.0 + (-(pf_a * z + pf_b).clamp(-30.0, 30.0)).exp());
            oof_probs.push(p);
            oof_ys.push(if all_id_rows[i].1 { 1.0 } else { 0.0 });
        }
    }
    let (oof_ece, oof_brier, oof_nll) = compute_calibration_metrics(&oof_probs, &oof_ys);

    json!({
        "staged_pool_counts": {
            "fit_id": pools.fit_id.len(),
            "fit_oos": pools.fit_oos.len(),
            "cal_id": pools.cal_id.len(),
            "cal_oos": pools.cal_oos.len(),
            "assin2_cal_total": pools.assin2_cal_total,
            "assin2_cal_clean": pools.assin2_cal_clean,
            "assin2_cal_excluded_overlap": pools.assin2_cal_excluded_overlap,
        },
        "per_regime_eval_calibration": per_regime,
        "head_c_insample_vs_5fold_oof": {
            "total_id_samples": all_id_rows.len(),
            "insample": { "ece": insample_ece, "brier": insample_brier, "nll": insample_nll },
            "five_fold_oof": { "ece": oof_ece, "brier": oof_brier, "nll": oof_nll },
            "ece_optimism_gap": (oof_ece - insample_ece).max(0.0),
        }
    })
}

fn load_model_raw(path: &str) -> SemanticCompilerModel {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    SemanticCompilerModel::from_bytes(&raw).unwrap_or_else(|e| panic!("decode {path}: {e}"))
}

fn main() {
    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);

    let v90_path = "models/frozen/v9.0/candidates/v9_r4_dim64.alrsr1";
    let v91_path = "models/frozen/v9.1/candidates/v9_1_s7_dim64.alrsr1";
    let v92_path = "data/datasets/dev_export/v9_2_cache/v9_2_c9_dim96_seed11.alrsr1";
    let v92_winner_path = "models/frozen/v9.2/candidates/v9_2_winner.alrka";

    let v90_m = load_model_raw(v90_path);
    let v91_m = load_model_raw(v91_path);
    let v92_m = load_model_raw(v92_path);
    let _winner_ka_sha = sha256_hex(&std::fs::read(v92_winner_path).expect("read winner.alrka"));

    let eval_suite = |m: Option<&SemanticCompilerModel>| -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        for (name, (ids, miss)) in &dev_views {
            out.insert(
                name.clone(),
                summarize_split_with_ranking(name, m, ids, miss),
            );
        }
        out
    };

    let r0_res = eval_suite(None);
    let v90_res = eval_suite(Some(&v90_m));
    let v91_res = eval_suite(Some(&v91_m));
    let v92_res = eval_suite(Some(&v92_m));

    // Also reproduce 5-seed C9 dim96 (11, 23, 37, 51, 71)
    let mut c9_5seed: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let seed_files = [
        (
            11,
            "data/datasets/dev_export/v9_2_cache/v9_2_c9_dim96_seed11.alrsr1",
        ),
        (
            23,
            "data/datasets/dev_export/v9_2_cache/v9_2_c9_dim96_seed23.alrsr1",
        ),
        (
            37,
            "data/datasets/dev_export/v9_2_cache/v9_2_c9_dim96_seed37.alrsr1",
        ),
        (
            51,
            "data/datasets/dev_export/v9_2_cache/v9_2_c9_dim96_seed51.alrsr1",
        ),
        (
            71,
            "data/datasets/dev_export/v9_2_cache/v9_2_c9_dim96_seed71.alrsr1",
        ),
    ];
    for (_, spath) in &seed_files {
        if Path::new(spath).is_file() {
            let sm = load_model_raw(spath);
            for split_key in [
                "banking77",
                "clinc150",
                "assin2",
                "legacy_en",
                "legacy_pt-BR",
                "v91_bilingual_pt-BR",
                "v92_untouched_en",
                "v92_untouched_pt-BR",
            ] {
                if let Some((ids, miss)) = dev_views.get(split_key) {
                    let s = summarize_split_with_ranking(split_key, Some(&sm), ids, miss);
                    if let Some(cr) = s["correct_resolution"]["rate"].as_f64() {
                        c9_5seed
                            .entry(format!("{split_key}_cr"))
                            .or_default()
                            .push(cr);
                    }
                    if let Some(t1) = s["top1"]["rate"].as_f64() {
                        c9_5seed
                            .entry(format!("{split_key}_top1"))
                            .or_default()
                            .push(t1);
                    }
                    if let Some(mf) = s["missing_far"]["rate"].as_f64() {
                        c9_5seed
                            .entry(format!("{split_key}_mfar"))
                            .or_default()
                            .push(mf);
                    }
                }
            }
        }
    }
    let c9_5seed_summary: BTreeMap<String, Value> = c9_5seed
        .into_iter()
        .map(|(k, v)| (k, mean_std(&v)))
        .collect();

    let noul_baseline = evaluate_noul_baseline(&splits);
    let _touch_train_cfg = SemanticTrainConfig::default();

    let baseline_json = json!({
        "schema_version": 1,
        "provenance": common::capture(
            "cargo run -p alr-serving --offline --release --example v9_3_baseline_audit",
            "dev_export + v9_dev_suites + kit_jev_100(dev/cal/val) [zero sealed_final/final_test/raw]",
            0,
        ),
        "artifacts": {
            "v9_0_r4_dim64": { "path": v90_path, "sha256": sha256_hex(&std::fs::read(v90_path).unwrap()), "bytes": std::fs::metadata(v90_path).unwrap().len() },
            "v9_1_s7_dim64": { "path": v91_path, "sha256": sha256_hex(&std::fs::read(v91_path).unwrap()), "bytes": std::fs::metadata(v91_path).unwrap().len() },
            "v9_2_c9_dim96_seed11": { "path": v92_path, "sha256": sha256_hex(&std::fs::read(v92_path).unwrap()), "bytes": std::fs::metadata(v92_path).unwrap().len() },
            "v9_2_winner_alrka": { "path": v92_winner_path, "sha256": _winner_ka_sha, "bytes": std::fs::metadata(v92_winner_path).unwrap().len() },
        },
        "r0_lexical": r0_res,
        "v9_0_r4_dim64": v90_res,
        "v9_1_s7_dim64": v91_res,
        "v9_2_c9_dim96_seed11": v92_res,
        "v9_2_c9_dim96_5seed_summary": c9_5seed_summary,
        "noul_baseline": noul_baseline,
    });
    std::fs::write(
        "data/audit/v9/v9.3-baseline.json",
        serde_json::to_string_pretty(&baseline_json).unwrap(),
    )
    .unwrap();

    // Track A Detailed Diagnostics (§5, §6, §7)
    let diag_splits = [
        "banking77",
        "banking77_paraphrase",
        "clinc150",
        "clinc150_natural_oos",
        "assin2",
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ];
    let mut per_regime_diag = BTreeMap::new();
    let mut per_regime_oracles = BTreeMap::new();
    for sp in diag_splits {
        if let Some((ids, miss)) = dev_views.get(sp) {
            let d_v92 = summarize_split_with_oracles(sp, false, Some(&v92_m), ids, miss);
            let d_r0 = summarize_split_with_oracles(sp, true, None, ids, miss);
            let oracle_th_08 = if !ids.is_empty() {
                oracle_regime_thresholds_for(&v92_m, ids, miss, 0.08)
            } else {
                Value::Null
            };
            per_regime_diag.insert(
                sp.to_string(),
                json!({
                    "v9_2_c9_dim96": d_v92,
                    "r0_lexical": d_r0,
                }),
            );
            per_regime_oracles.insert(
                sp.to_string(),
                json!({
                    "v9_2_top1_and_recall": d_v92["rates"],
                    "v9_2_oracle_ceilings": d_v92["oracle_ceilings"],
                    "v9_2_router_flips": d_v92["router_and_rerank_flips"],
                    "v9_2_gate_vs_ranking": d_v92["gate_vs_ranking_decomposition"],
                    "v9_2_oracle_per_regime_thresholds_far008": oracle_th_08,
                    "r0_rates": d_r0["rates"],
                }),
            );
        }
    }

    let cal_oof_audit =
        evaluate_calibration_and_oof(&v92_m, &splits, &bank_descs, &clinc_descs, &dev_views);

    let diag_json = json!({
        "schema_version": 1,
        "candidate": "v9_2_c9_dim96_seed11",
        "factorized_head_thresholds": v92_m.spec.factorized_heads.as_ref().map(|f| json!({
            "ablation_mode": f.ablation_mode,
            "app_threshold": f.app_threshold,
            "corr_threshold": f.corr_threshold,
            "joint_threshold": f.joint_threshold,
            "min_sem_margin": f.min_sem_margin,
            "min_raw_support": v92_m.spec.calibration.min_raw_support,
            "oof_trained": f.oof_trained,
            "cal_app_ece": f.cal_app_ece,
            "cal_corr_ece": f.cal_corr_ece,
            "cal_joint_ece": f.cal_joint_ece,
        })),
        "per_regime_diagnostics": per_regime_diag,
        "calibration_and_oof_audit": cal_oof_audit,
    });
    std::fs::write(
        "data/audit/v9/v9.3-diagnosis.json",
        serde_json::to_string_pretty(&diag_json).unwrap(),
    )
    .unwrap();

    let oracle_json = json!({
        "schema_version": 1,
        "candidate": "v9_2_c9_dim96_seed11",
        "per_regime_ceilings": per_regime_oracles,
    });
    std::fs::write(
        "data/audit/v9/v9.3-oracle-ceilings.json",
        serde_json::to_string_pretty(&oracle_json).unwrap(),
    )
    .unwrap();

    println!(
        "V9.3 baseline+diagnosis+oracles complete! v9.2 C9 B77 CR={:.2}% CLINC CR={:.2}% ASSIN2 CR={:.2}% mFAR={:.2}% | Noul V8.7={}/{} ASSIN2_3way={}/{}",
        baseline_json["v9_2_c9_dim96_seed11"]["banking77"]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0)*100.0,
        baseline_json["v9_2_c9_dim96_seed11"]["clinc150"]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0)*100.0,
        baseline_json["v9_2_c9_dim96_seed11"]["assin2"]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0)*100.0,
        baseline_json["v9_2_c9_dim96_seed11"]["assin2"]["missing_far"]["rate"].as_f64().unwrap_or(0.0)*100.0,
        noul_baseline["v8_7_controlled_33"]["agreeing"],
        noul_baseline["v8_7_controlled_33"]["total"],
        noul_baseline["assin2_validation_clean_490"]["strict_entailed_and_denied_acc"]["numerator"],
        noul_baseline["assin2_validation_clean_490"]["total"],
    );
}
