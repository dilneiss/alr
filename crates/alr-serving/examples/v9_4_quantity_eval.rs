//! V9.4 Phase B Quantitative Reasoning, Unit Conversion, Locale & Entity-Binding Verification.
//!
//! Generates:
//!   - data/audit/v9/v9.4-unit-conversion.json
//!   - data/audit/v9/v9.4-entity-quantity-binding.json

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::external_datasets::sha256_hex;
use alr_models::jev_playground::NoulDecisionState;
use alr_models::noul_predicates::{evaluate_predicate, PredicateDecision, PredicateExpr};
use alr_models::noul_v93::evaluate_noul_v93;
use alr_models::quantity::{
    convert_quantity_decimal, evaluate_quantitative_entailment, extract_quantity_evidence,
    CurrencyCode, DecimalValue, LocaleAmbiguity, QuantitativeVerdict, UnitId,
};
use alr_models::semantic_compiler::SemanticCompilerModel;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use v9_data::{rate_obj, read_json, read_jsonl};

#[derive(Deserialize)]
struct V93ReasoningRow {
    id: String,
    split: String,
    task: String,
    language: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    expected_state: String,
    #[serde(default)]
    phenomena: Vec<String>,
}

#[derive(Deserialize)]
struct V87Json {
    rows: Vec<V87Row>,
}

#[derive(Deserialize)]
struct V87Row {
    state: String,
    proposition: String,
    expected: String,
}

#[derive(Serialize, Deserialize)]
struct LockedCandidateEntry {
    name: String,
    path: String,
    sha256: String,
}

#[derive(Serialize, Deserialize)]
struct V93SelectionLock {
    locked: BTreeMap<String, LockedCandidateEntry>,
}

fn state_to_str(s: NoulDecisionState) -> &'static str {
    match s {
        NoulDecisionState::True => "TRUE",
        NoulDecisionState::False => "FALSE",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
        NoulDecisionState::Unknown => "UNKNOWN",
    }
}

fn write_pretty(path: &str, v: &Value) {
    if let Some(p) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(p).expect("mkdir");
    }
    std::fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(v).unwrap()),
    )
    .expect("write audit json");
}

fn main() {
    let _ = common::capture("v9.4", "phase_b_quantity_verification", 0);
    let lock_doc: V93SelectionLock =
        read_json("data/datasets/dev_export/v9_3_cache/selection.json");
    let entry = &lock_doc.locked["v93_dim96_seed11"];
    let raw = std::fs::read(&entry.path).expect("read model");
    assert_eq!(sha256_hex(&raw), entry.sha256);
    let model = SemanticCompilerModel::from_bytes(&raw).expect("decode v93_dim96_seed11");

    // 1. Unit Conversion, Decimal, Currency Isolation, Percentage-vs-PP, and Locale Safety Matrix
    let unit_cases = vec![
        (
            "duration_min_to_hr",
            "90",
            UnitId::Minute,
            UnitId::Hour,
            Some(1.5),
        ),
        (
            "duration_hr_to_sec",
            "2.5",
            UnitId::Hour,
            UnitId::Second,
            Some(9000.0),
        ),
        (
            "mass_kg_to_g",
            "2",
            UnitId::Kilogram,
            UnitId::Gram,
            Some(2000.0),
        ),
        (
            "mass_lb_to_kg",
            "10",
            UnitId::Pound,
            UnitId::Kilogram,
            Some(4.5359237),
        ),
        (
            "dist_mi_to_km",
            "5",
            UnitId::Mile,
            UnitId::Kilometer,
            Some(8.04672),
        ),
        (
            "data_gib_to_mib",
            "2",
            UnitId::Gibibyte,
            UnitId::Mebibyte,
            Some(2048.0),
        ),
        (
            "data_gb_to_mb",
            "10",
            UnitId::Gigabyte,
            UnitId::Megabyte,
            Some(10000.0),
        ),
        (
            "temp_c_to_f",
            "8",
            UnitId::Celsius,
            UnitId::Fahrenheit,
            Some(46.4),
        ),
        (
            "temp_f_to_c",
            "68",
            UnitId::Fahrenheit,
            UnitId::Celsius,
            Some(20.0),
        ),
        (
            "temp_c_to_k",
            "0",
            UnitId::Celsius,
            UnitId::Kelvin,
            Some(273.15),
        ),
        (
            "cents_to_usd",
            "2599",
            UnitId::CurrencyCents(CurrencyCode::Usd),
            UnitId::CurrencyMajor(CurrencyCode::Usd),
            Some(25.99),
        ),
        (
            "cross_currency_brl_to_usd_rejected",
            "100",
            UnitId::CurrencyMajor(CurrencyCode::Brl),
            UnitId::CurrencyMajor(CurrencyCode::Usd),
            None,
        ),
        (
            "cross_family_pct_to_pp_rejected",
            "10",
            UnitId::Percent,
            UnitId::PercentagePoint,
            None,
        ),
        (
            "cross_family_mass_to_distance_rejected",
            "5",
            UnitId::Kilogram,
            UnitId::Meter,
            None,
        ),
    ];

    let mut conv_ok = 0usize;
    let mut conv_records = Vec::new();
    for (name, val_s, src, dst, expected) in &unit_cases {
        let dec = DecimalValue::from_str_exact(val_s).unwrap();
        let res = convert_quantity_decimal(dec, *src, *dst);
        let passed = match (&res, expected) {
            (Ok(got), Some(exp)) => (got.to_f64() - exp).abs() < 1e-4,
            (Err(_), None) => true,
            _ => false,
        };
        if passed {
            conv_ok += 1;
        }
        conv_records.push(json!({
            "case": name,
            "expected": expected,
            "actual": res.ok().map(|d| d.to_f64()),
            "passed": passed,
        }));
    }

    // Predicate USD vs BRL cross-currency rejection check
    let pred_cross_cur = evaluate_predicate(
        &PredicateExpr::GreaterThan {
            field: "total".into(),
            value: 50.0,
            unit: Some("usd".into()),
        },
        r#"{"total": "R$ 100,00"}"#,
    );
    let pred_currency_abstained = pred_cross_cur.decision == PredicateDecision::Abstain;

    // Locale ambiguity checks
    let amb_ev = extract_quantity_evidence("Measured latency threshold is 1.500");
    let amb_detected = amb_ev
        .first()
        .is_some_and(|e| e.locale_ambiguity == LocaleAmbiguity::Ambiguous);
    let unam_pt = extract_quantity_evidence("O total e R$ 1.250,50");
    let pt_exact_ok = unam_pt
        .first()
        .is_some_and(|e| (e.canonical_f64 - 1250.50).abs() < 1e-6);

    let rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let qty_rows: Vec<&V93ReasoningRow> = rows
        .iter()
        .filter(|r| {
            r.split == "eval"
                && r.task == "noul_4state"
                && r.phenomena.iter().any(|p| p == "quantity")
        })
        .collect();
    let mut noul_qty_d0_ok = 0usize;
    let mut noul_qty_d5_ok = 0usize;
    let mut qty_eval_records = Vec::new();
    for r in &qty_rows {
        let d0 = evaluate_noul_v93(&r.state, &r.proposition, None, None);
        let d5 = evaluate_noul_v93(&r.state, &r.proposition, Some(&model), None);
        let s0 = state_to_str(d0.state);
        let s5 = state_to_str(d5.state);
        if s0 == r.expected_state {
            noul_qty_d0_ok += 1;
        }
        if s5 == r.expected_state {
            noul_qty_d5_ok += 1;
        }
        qty_eval_records.push(json!({
            "id": r.id,
            "language": r.language,
            "domain": r.domain,
            "expected": r.expected_state,
            "d0": s0,
            "d5": s5,
            "d0_reason": d0.reason,
            "d5_reason": d5.reason,
        }));
    }

    // Verify all 78 V9.3 Noul eval rows & 33 V8.7 controlled rows
    let eval_78: Vec<&V93ReasoningRow> = rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let mut eval78_d5_ok = 0usize;
    let mut eval78_d0_ok = 0usize;
    for r in &eval_78 {
        if state_to_str(evaluate_noul_v93(&r.state, &r.proposition, Some(&model), None).state)
            == r.expected_state
        {
            eval78_d5_ok += 1;
        }
        if state_to_str(evaluate_noul_v93(&r.state, &r.proposition, None, None).state)
            == r.expected_state
        {
            eval78_d0_ok += 1;
        }
    }
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
    let mut v87_ok = 0usize;
    for r in &v87.rows {
        let st = match evaluate_noul_v93(&r.state, &r.proposition, Some(&model), None).state {
            NoulDecisionState::True => "true",
            NoulDecisionState::False => "false",
            NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
            NoulDecisionState::Unknown => "unknown",
        };
        if st == r.expected {
            v87_ok += 1;
        }
    }

    write_pretty(
        "data/audit/v9/v9.4-unit-conversion.json",
        &json!({
            "schema": 1,
            "conversion_matrix": {
                "passed": conv_ok,
                "total": unit_cases.len(),
                "rate": conv_ok as f64 / unit_cases.len() as f64,
                "cases": conv_records,
            },
            "predicate_cross_currency_abstained": pred_currency_abstained,
            "locale_1_500_ambiguous": amb_detected,
            "locale_pt_brl_1250_50_exact": pt_exact_ok,
            "noul_eval_quantity_10": {
                "d0": rate_obj(noul_qty_d0_ok, qty_rows.len()),
                "d5": rate_obj(noul_qty_d5_ok, qty_rows.len()),
                "rows": qty_eval_records,
            },
            "noul_v93_eval_78": {
                "d0": rate_obj(eval78_d0_ok, eval_78.len()),
                "d5": rate_obj(eval78_d5_ok, eval_78.len()),
            },
            "noul_v87_controlled_33": rate_obj(v87_ok, v87.rows.len()),
        }),
    );

    // 2. Entity-Quantity Binding, Multi-Entity Isolation, PP vs %, Temporal Scope & Genuine Conflict Matrix
    let binding_cases = vec![
        (
            "primary_vs_secondary_usd_false",
            "Primary account balance is $500; secondary account balance is $2,000.",
            "Is the primary account balance above $1,000?",
            "FALSE",
        ),
        (
            "secondary_vs_primary_usd_true",
            "Primary account balance is $500; secondary account balance is $2,000.",
            "Is the secondary account balance above $1,000?",
            "TRUE",
        ),
        (
            "pp_vs_relative_pct_false",
            "Churn rate moved from 10% to 12%.",
            "Did churn increase by 20 percentage points?",
            "FALSE",
        ),
        (
            "pp_delta_true",
            "Churn rate moved from 10% to 12%.",
            "Did churn increase by 2 percentage points?",
            "TRUE",
        ),
        (
            "rel_pct_delta_true",
            "Churn rate moved from 10% to 12%.",
            "Did churn increase by 20%?",
            "TRUE",
        ),
        (
            "usd_vs_brl_isolation_false",
            "The invoice total is R$ 100,00.",
            "The invoice total is $100.",
            "FALSE",
        ),
        (
            "celsius_fahrenheit_bound_false",
            "Storage temperature is 8 C.",
            "Is storage temperature above 46.4 F?",
            "FALSE",
        ),
        (
            "celsius_fahrenheit_equal_true",
            "Storage temperature is 8 C.",
            "Is storage temperature 46.4 F?",
            "TRUE",
        ),
        (
            "locale_ambiguous_1_500_unknown",
            "Measured latency threshold is 1.500",
            "Measured latency exceeds 200.",
            "UNKNOWN",
        ),
        (
            "genuine_same_entity_conflict",
            "Billing log states invoice charge is $120. Payment gateway states invoice charge is $185.",
            "Is invoice charge $120?",
            "CONFLICTING_EVIDENCE",
        ),
        (
            "pt_br_entity_scoping",
            "O saldo da conta principal e R$ 400,00; o saldo da conta reserva e R$ 3.500,00.",
            "A conta principal tem saldo acima de R$ 1.000,00?",
            "FALSE",
        ),
        (
            "pt_br_pp_vs_percent",
            "A inadimplencia subiu de 4% para 5%.",
            "A inadimplencia aumentou 1 ponto percentual?",
            "TRUE",
        ),
    ];

    let mut bind_ok = 0usize;
    let mut bind_records = Vec::new();
    for (name, st, prop, expected) in &binding_cases {
        let qv = evaluate_quantitative_entailment(st, prop);
        let d5 = evaluate_noul_v93(st, prop, Some(&model), None);
        let s5 = state_to_str(d5.state);
        let ok = s5 == *expected;
        if ok {
            bind_ok += 1;
        }
        bind_records.push(json!({
            "case": name,
            "state": st,
            "proposition": prop,
            "expected": expected,
            "noul_v94_state": s5,
            "noul_reason": d5.reason,
            "quant_verdict": qv.verdict,
            "quant_reason": qv.reason,
            "passed": ok,
        }));
    }

    write_pretty(
        "data/audit/v9/v9.4-entity-quantity-binding.json",
        &json!({
            "schema": 1,
            "passed": bind_ok,
            "total": binding_cases.len(),
            "rate": bind_ok as f64 / binding_cases.len() as f64,
            "cases": bind_records,
        }),
    );

    println!(
        "Phase B quantity verification: unit_matrix={}/{}, entity_binding={}/{}, Noul_qty={}/{}, eval_78={}/{}, V8.7={}/{}",
        conv_ok,
        unit_cases.len(),
        bind_ok,
        binding_cases.len(),
        noul_qty_d5_ok,
        qty_rows.len(),
        eval78_d5_ok,
        eval_78.len(),
        v87_ok,
        v87.rows.len(),
    );
    let _ = QuantitativeVerdict::True;
}
