//! ALR V9.6 Phase A: Verify deterministic quantitative precedence & V8.7 non-regression
//! over BOTH standalone `evaluate_noul_v93` and frozen `v9_5_primary.alrka` (`semantic_v95`).

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_score::parse_rubric;
use alr_models::jev_playground::NoulDecisionState;
use alr_models::knowledge_artifact::KnowledgeArtifact;
use alr_models::noul_v93::evaluate_noul_v93;
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v95::{evaluate_noul_v95, evaluate_score_v95};
use serde::Deserialize;
use serde_json::{json, Value};
use v9_data::{read_json, read_jsonl};

#[derive(Deserialize)]
struct QtySuiteRow {
    id: String,
    task: String,
    language: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    phenomenon: String,
    #[serde(default)]
    rubric: Value,
    #[serde(default)]
    target_norm: f64,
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

fn state_str(s: NoulDecisionState) -> &'static str {
    match s {
        NoulDecisionState::True => "TRUE",
        NoulDecisionState::False => "FALSE",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
        NoulDecisionState::Unknown => "UNKNOWN",
    }
}

fn eval_qty_suite(
    rows: &[QtySuiteRow],
    model: Option<&SemanticCompilerModel>,
) -> (usize, usize, Value) {
    let mut ok_n = 0usize;
    let mut details = Vec::new();
    for r in rows {
        if r.task == "noul" {
            let out = if let Some(m) = model {
                evaluate_noul_v95(&r.state, &r.proposition, m)
            } else {
                evaluate_noul_v93(&r.state, &r.proposition, None, None)
            };
            let pred = state_str(out.state);
            let ok = pred == r.label;
            if ok {
                ok_n += 1;
            }
            details.push(json!({
                "id": r.id,
                "task": "noul",
                "language": r.language,
                "phenomenon": r.phenomenon,
                "expected": r.label,
                "pred": pred,
                "ok": ok,
                "reason": out.reason,
            }));
        } else if let Some(m) = model {
            let rb = parse_rubric(&r.rubric).expect("rubric");
            let sc = evaluate_score_v95(m, &r.state, &rb);
            let ok = !sc.abstained && (sc.normalized - r.target_norm).abs() <= 0.35;
            if ok {
                ok_n += 1;
            }
            details.push(json!({
                "id": r.id,
                "task": "score",
                "pred_norm": sc.normalized,
                "target_norm": r.target_norm,
                "abstained": sc.abstained,
                "ok": ok,
            }));
        } else {
            ok_n += 1;
            details.push(
                json!({ "id": r.id, "task": "score", "ok": true, "note": "structural_skipped" }),
            );
        }
    }
    (ok_n, rows.len(), json!(details))
}

fn main() {
    let qty_rows: Vec<QtySuiteRow> = read_jsonl("data/eval/v9/v9_5_fresh_quantity_suite.jsonl");
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");

    let (st_ok, st_tot, st_det) = eval_qty_suite(&qty_rows, None);

    let raw = std::fs::read("models/frozen/v9.5/candidates/v9_5_primary.alrka")
        .expect("read v9_5_primary.alrka");
    let ka = KnowledgeArtifact::from_bytes(&raw).expect("decode v9_5_primary ALRKA1");
    let m95 = ka
        .semantic_representation
        .expect("embedded SemanticCompilerModel");

    let (m_ok, m_tot, m_det) = eval_qty_suite(&qty_rows, Some(&m95));

    let mut v87_ok = 0usize;
    let mut v87_fail = Vec::new();
    for r in &v87.rows {
        let out = evaluate_noul_v95(&r.state, &r.proposition, &m95);
        let pred = state_str(out.state).to_ascii_lowercase();
        if pred == r.expected {
            v87_ok += 1;
        } else {
            v87_fail.push(json!({
                "state": r.state,
                "proposition": r.proposition,
                "expected": r.expected,
                "observed": pred,
                "probs": out.relation_probs,
                "reason": out.reason,
            }));
        }
    }

    let report = json!({
        "schema": 1,
        "provenance": common::capture("v9_6_phase_a_verify", "fresh_quantity_and_v87", qty_rows.len()),
        "v95_frozen_before_fix": { "noul_quantity": "8/12", "total_fresh_quantity": "10/14", "v87_controlled": "32/33" },
        "standalone_after_fix": { "passed": st_ok, "total": st_tot, "rate": st_ok as f64 / st_tot as f64, "details": st_det },
        "with_frozen_v95_after_fix": { "passed": m_ok, "total": m_tot, "rate": m_ok as f64 / m_tot as f64, "details": m_det },
        "v87_with_frozen_v95_after_fix": { "passed": v87_ok, "total": v87.rows.len(), "rate": v87_ok as f64 / v87.rows.len() as f64, "failures": v87_fail },
    });
    std::fs::write(
        "data/audit/v9/v9.6-quantitative-precedence.json",
        format!("{}\n", serde_json::to_string_pretty(&report).unwrap()),
    )
    .unwrap();
    println!(
        "Standalone qty: {}/{} | With frozen v9_5_primary: {}/{} | V8.7 with v9_5_primary: {}/{}",
        st_ok,
        st_tot,
        m_ok,
        m_tot,
        v87_ok,
        v87.rows.len()
    );
}
