//! Fast V9.7 Track F/H failure & abstention diagnostic over `v96_primary_seed11` and `v96_pareto_p8m_seed11`.

#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::jev_playground::NoulDecisionState;
use alr_models::noul_v93::evaluate_noul_v93;
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v95::evaluate_noul_v95;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use v9_data::{
    collect_dev_eval_views, rank_candidates_only, read_json, read_jsonl, DescPair, NaturalSplits,
};

#[derive(Debug, Clone, Deserialize)]
struct V87Json {
    rows: Vec<V87Row>,
}

#[derive(Debug, Clone, Deserialize)]
struct V87Row {
    state: String,
    proposition: String,
    expected: String,
}

#[derive(Debug, Clone, Deserialize)]
struct V93Row {
    split: String,
    task: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    expected_state: String,
    #[serde(default)]
    phenomena: Vec<String>,
}

fn state_str(s: NoulDecisionState) -> &'static str {
    match s {
        NoulDecisionState::True => "TRUE",
        NoulDecisionState::False => "FALSE",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
        NoulDecisionState::Unknown => "UNKNOWN",
    }
}

fn inspect_model(
    label: &str,
    path: &str,
    v87: &V87Json,
    eval_78: &[V93Row],
    dev_views: &v9_data::EvalSplitMap,
) -> Value {
    let bytes = std::fs::read(path).expect("read alrsr1");
    let model = SemanticCompilerModel::from_bytes(&bytes).expect("decode alrsr1");
    let v95 = model.spec.v95.as_ref().expect("v95 spec");
    let g96 = v95.v96.as_ref().expect("v96 ext");

    let mut v87_fails = Vec::new();
    let mut v87_ok = 0usize;
    for (idx, r) in v87.rows.iter().enumerate() {
        let out_n = evaluate_noul_v95(&r.state, &r.proposition, &model);
        let out_b = evaluate_noul_v93(&r.state, &r.proposition, None, None);
        let pred = state_str(out_n.state);
        if pred.eq_ignore_ascii_case(&r.expected) {
            v87_ok += 1;
        } else {
            v87_fails.push(json!({
                "idx": idx,
                "expected": r.expected,
                "pred_v96": pred,
                "pred_struct": state_str(out_b.state),
                "state": r.state,
                "prop": r.proposition,
                "probs": out_n.relation_probs,
                "reason": out_n.reason,
                "slots": out_n.evidence_items.iter().map(|s| json!({
                    "src": format!("{:?}", s.source),
                    "neg": s.negated_polarity,
                    "superseded": s.superseded_by_correction,
                    "pe": (s.entail_score * 1000.0).round() / 1000.0,
                    "pc": (s.contradict_score * 1000.0).round() / 1000.0,
                    "pn": (s.neutral_score * 1000.0).round() / 1000.0,
                    "text": s.text,
                })).collect::<Vec<_>>(),
            }));
        }
    }

    let mut e78_ok = 0usize;
    let mut e78_phen_fail: BTreeMap<String, usize> = BTreeMap::new();
    let mut e78_conf: BTreeMap<String, usize> = BTreeMap::new();
    let mut e78_fails = Vec::new();
    for r in eval_78 {
        let out = evaluate_noul_v95(&r.state, &r.proposition, &model);
        let pred = state_str(out.state);
        if pred == r.expected_state {
            e78_ok += 1;
        } else {
            *e78_conf
                .entry(format!("{}->{}", r.expected_state, pred))
                .or_default() += 1;
            for p in &r.phenomena {
                *e78_phen_fail
                    .entry(format!("{p}:{}_{pred}", r.language))
                    .or_default() += 1;
            }
            if label == "v96_primary_seed11" {
                e78_fails.push(json!({
                    "lang": r.language,
                    "exp": r.expected_state,
                    "pred": pred,
                    "phenomena": r.phenomena,
                    "probs": out.relation_probs,
                    "state": r.state,
                    "prop": r.proposition,
                }));
            }
        }
    }

    let mut choice_diag = serde_json::Map::new();
    for sname in ["banking77", "clinc150"] {
        let (id_cases, oos_cases) = &dev_views[sname];
        let mut id_probs_right = Vec::new();
        let mut id_probs_wrong = Vec::new();
        let mut oos_probs = Vec::new();
        let mut top1 = 0usize;
        let mut cr = 0usize;
        for (q, cands, gold) in id_cases {
            let (ch, abs, _r, _c, ranking, _) = rank_candidates_only(Some(&model), q, cands);
            let dec = model.decide(q, cands);
            let p_app = dec
                .decision_evidence
                .as_ref()
                .and_then(|e| e.applicability_prob)
                .unwrap_or(0.0);
            if ranking.first().is_some_and(|l| l == gold) {
                top1 += 1;
                id_probs_right.push(p_app);
            } else {
                id_probs_wrong.push(p_app);
            }
            if !abs && ch.as_deref() == Some(gold.as_str()) {
                cr += 1;
            }
        }
        let mut oos_fa = 0usize;
        for (q, cands) in oos_cases {
            let (_, abs, _, _, _, _) = rank_candidates_only(Some(&model), q, cands);
            let dec = model.decide(q, cands);
            let p_app = dec
                .decision_evidence
                .as_ref()
                .and_then(|e| e.applicability_prob)
                .unwrap_or(0.0);
            oos_probs.push(p_app);
            if !abs {
                oos_fa += 1;
            }
        }
        id_probs_right.sort_by(|a, b| a.total_cmp(b));
        oos_probs.sort_by(|a, b| a.total_cmp(b));
        let pct = |xs: &[f64], p: f64| -> f64 {
            if xs.is_empty() {
                0.0
            } else {
                xs[((xs.len() as f64 * p) as usize).min(xs.len() - 1)]
            }
        };
        choice_diag.insert(sname.to_string(), json!({
            "top1": top1 as f64 / id_cases.len() as f64,
            "cr": cr as f64 / id_cases.len() as f64,
            "mfar": oos_fa as f64 / oos_cases.len().max(1) as f64,
            "id_right_p_app_p10_p50_p90": [pct(&id_probs_right, 0.1), pct(&id_probs_right, 0.5), pct(&id_probs_right, 0.9)],
            "oos_p_app_p50_p90_max": [pct(&oos_probs, 0.5), pct(&oos_probs, 0.9), oos_probs.last().copied().unwrap_or(0.0)],
        }));
    }

    json!({
        "label": label,
        "accept_threshold_v96": g96.accept_threshold_v96,
        "min_pair_app_floor": g96.min_pair_app_floor,
        "min_cos_centered_floor": g96.min_cos_centered_floor,
        "noul_cal": {
            "temp": v95.noul_cal.temp,
            "ent": v95.noul_cal.entail_threshold,
            "con": v95.noul_cal.contradict_threshold,
            "margin": v95.noul_cal.min_margin,
        },
        "v87_ok": v87_ok,
        "v87_total": v87.rows.len(),
        "v87_fails": v87_fails,
        "eval_78_ok": e78_ok,
        "eval_78_confusions": e78_conf,
        "eval_78_phen_fail": e78_phen_fail,
        "eval_78_fails": e78_fails,
        "choice": choice_diag,
    })
}

fn main() {
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
    let eval_78: Vec<V93Row> = read_jsonl::<V93Row>("data/eval/v9/v9_3_reasoning_suite.jsonl")
        .into_iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);

    let mut targets: Vec<(String, String)> = vec![
        (
            "v96_primary_seed11".into(),
            "models/frozen/v9.6/candidates/v9_6_primary.alrsr1".into(),
        ),
        (
            "v96_pareto_p8m_seed11".into(),
            "data/datasets/dev_export/v9_6_cache/v96_pareto_p8m_seed11.alrsr1".into(),
        ),
    ];
    for (lbl, p) in [
        (
            "v97_pareto_p5m_seed11",
            "data/models/v9_7/v97_pareto_p5m_seed11.alrsr1",
        ),
        (
            "v97_pareto_p8m_seed11",
            "data/models/v9_7/v97_pareto_p8m_seed11.alrsr1",
        ),
        (
            "v97_primary_seed11",
            "data/models/v9_7/v97_primary_seed11.alrsr1",
        ),
    ] {
        targets.push((lbl.into(), p.into()));
    }

    let mut out = Vec::new();
    for (lbl, p) in &targets {
        if Path::new(p).exists() {
            out.push(inspect_model(lbl, p, &v87, &eval_78, &dev_views));
        }
    }
    let text = serde_json::to_string_pretty(&out).unwrap();
    let out_p = Path::new("data/audit/v9/v9.7-baseline-diagnostics.json");
    std::fs::write(out_p, format!("{text}\n")).unwrap();
    println!("Wrote {} entries to {}", out.len(), out_p.display());
    for entry in &out {
        println!(
            "=== {} | v87={}/{} | e78={}/78 | thr={:.3} pa_fl={:.3} cc_fl={:.3} ===",
            entry["label"],
            entry["v87_ok"],
            entry["v87_total"],
            entry["eval_78_ok"],
            entry["accept_threshold_v96"].as_f64().unwrap_or(0.0),
            entry["min_pair_app_floor"].as_f64().unwrap_or(0.0),
            entry["min_cos_centered_floor"].as_f64().unwrap_or(0.0),
        );
        println!("  choice={}", entry["choice"]);
        println!("  e78_conf={}", entry["eval_78_confusions"]);
    }
}
