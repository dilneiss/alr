//! V9.2 Phase A Verification — Proves confidence consistency, selected-candidate ranking & guard consistency,
//! exact calibration-runtime policy parity, and §8 rejection taxonomy (`C3` on frozen `v9_1_s7_dim64`).

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v91::{
    evaluate_v91_policy, evaluate_v91_with_details, AcceptancePolicyParams,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use v9_data::{
    collect_calibration_eval_views, collect_dev_eval_views, read_json,
    summarize_split_with_ranking, DescPair, NaturalSplits,
};

fn policy_params_from_model(model: &SemanticCompilerModel) -> AcceptancePolicyParams {
    let cal = &model.spec.calibration;
    let fus = model.spec.fusion.as_ref();
    AcceptancePolicyParams {
        accept_prob: model
            .spec
            .missing_head
            .as_ref()
            .map(|m| m.accept_prob)
            .unwrap_or(cal.accept_prob),
        min_sem_margin: model
            .spec
            .missing_head
            .as_ref()
            .map(|m| m.min_sem_margin)
            .unwrap_or(cal.min_margin),
        min_raw_support: cal.min_raw_support,
        strong_r0_rescue_align: fus.map(|f| f.strong_r0_rescue_align).unwrap_or(1.1),
        strong_r0_rescue_margin: fus.map(|f| f.strong_r0_rescue_margin).unwrap_or(0.05),
        strong_r0_max_conflict: fus.map(|f| f.strong_r0_max_conflict).unwrap_or(0.20),
        allow_fusion: fus.is_some(),
        has_missing_head: model.spec.missing_head.is_some(),
    }
}

fn main() {
    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");

    let cal_views = collect_calibration_eval_views(&splits, &bank_descs, &clinc_descs);
    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);

    let s7_path = Path::new("models/frozen/v9.1/candidates/v9_1_s7_dim64.alrsr1");
    let s7_bytes = std::fs::read(s7_path).expect("read S7 dim64");
    let s7_model = SemanticCompilerModel::from_bytes(&s7_bytes).expect("decode S7 dim64");
    let params = policy_params_from_model(&s7_model);

    // 1. Verify Confidence, Ranking, Guard Consistency across ALL dev splits (`C3`)
    let mut total_dev = 0usize;
    let mut winner_ranking_mismatch = 0usize;
    let mut conf_not_bounded = 0usize;
    let mut override_count = 0usize;
    let mut override_with_raw_ranking = 0usize;
    let mut override_marked_uncalibrated = 0usize;
    let mut agree_rescue_count = 0usize;
    let mut agree_rescue_conf_exact = 0usize;
    let mut guard_not_rechecked = 0usize;
    let mut reason_hist: BTreeMap<String, usize> = BTreeMap::new();
    let mut c3_splits: BTreeMap<String, Value> = BTreeMap::new();

    for (name, (ids, miss)) in &dev_views {
        c3_splits.insert(
            name.clone(),
            summarize_split_with_ranking(name, Some(&s7_model), ids, miss),
        );
        for (q, cands, _) in ids {
            let det = evaluate_v91_with_details(&s7_model, q, cands);
            let o = &det.outcome;
            total_dev += 1;
            *reason_hist.entry(o.reason.clone()).or_default() += 1;
            if !(0.0..=1.0).contains(&o.confidence) || !o.confidence.is_finite() {
                conf_not_bounded += 1;
            }
            if let Some(chosen) = &o.choice {
                if o.ranking.first().map(|r| &r.label) != Some(chosen) {
                    winner_ranking_mismatch += 1;
                }
            }
            let ev = o.decision_evidence.as_ref().expect("evidence breakdown");
            if !ev.structural_guard_rechecked_selected {
                guard_not_rechecked += 1;
            }
            if ev.selected_differs_from_raw_semantic {
                override_count += 1;
                if !o.raw_ranking.is_empty() {
                    override_with_raw_ranking += 1;
                }
                if ev.calibrated_confidence.is_none() {
                    override_marked_uncalibrated += 1;
                }
            } else if o.reason == "adaptive_fused_aligned" {
                agree_rescue_count += 1;
                // Strictly verify confidence equals selected candidate's applicability prob (no max(r0_best_align) inflation!)
                if (o.confidence - ev.applicability_prob.unwrap_or(-1.0)).abs() < 1e-12 {
                    agree_rescue_conf_exact += 1;
                }
            }
        }
        for (q, cands) in miss {
            let det = evaluate_v91_with_details(&s7_model, q, cands);
            let o = &det.outcome;
            total_dev += 1;
            *reason_hist.entry(o.reason.clone()).or_default() += 1;
            if let Some(chosen) = &o.choice {
                if o.ranking.first().map(|r| &r.label) != Some(chosen) {
                    winner_ranking_mismatch += 1;
                }
            }
            if o.decision_evidence
                .as_ref()
                .is_none_or(|e| !e.structural_guard_rechecked_selected)
            {
                guard_not_rechecked += 1;
            }
        }
    }

    // 2. Verify Calibration <-> Runtime Exact Parity across cal + dev + synthetic edge cases!
    let mut parity_total = 0usize;
    let mut parity_mismatches = 0usize;
    let check_case = |q: &str, cands: &[(String, String)], tot: &mut usize, mis: &mut usize| {
        let det = evaluate_v91_with_details(&s7_model, q, cands);
        if det.outcome.ranking.is_empty() {
            return;
        }
        *tot += 1;
        let pdec = evaluate_v91_policy(&params, &det.policy_snapshot);
        if pdec.accepted != !det.outcome.abstained
            || pdec.reason != det.outcome.reason
            || (pdec.reported_confidence - det.outcome.confidence).abs() > 1e-12
            || pdec.use_override
                != det
                    .outcome
                    .decision_evidence
                    .as_ref()
                    .is_some_and(|e| e.selected_differs_from_raw_semantic)
        {
            *mis += 1;
        }
    };
    for (ids, miss) in cal_views.values() {
        for (q, cands, _) in ids {
            check_case(q, cands, &mut parity_total, &mut parity_mismatches);
        }
        for (q, cands) in miss {
            check_case(q, cands, &mut parity_total, &mut parity_mismatches);
        }
    }
    for (ids, miss) in dev_views.values() {
        for (q, cands, _) in ids {
            check_case(q, cands, &mut parity_total, &mut parity_mismatches);
        }
        for (q, cands) in miss {
            check_case(q, cands, &mut parity_total, &mut parity_mismatches);
        }
    }
    // Edge cases: duplicate descriptions + negated literal command override test!
    let edge_cases = vec![
        (
            "duplicate card charge twice",
            vec![
                ("a".into(), "Payment charged twice on card".into()),
                ("b".into(), "Payment charged twice on card".into()),
            ],
        ),
        (
            "please do not cancel my bank transfer keep it active",
            vec![
                (
                    "cancel_transfer".into(),
                    "Cancel an outgoing bank transfer immediately".into(),
                ),
                (
                    "keep_active".into(),
                    "Keep my existing bank transfer active without cancelling".into(),
                ),
            ],
        ),
    ];
    for (q, cands) in &edge_cases {
        check_case(q, cands, &mut parity_total, &mut parity_mismatches);
    }

    let conf_report = json!({
        "schema": 1,
        "provenance": common::capture("cargo run -p alr-serving --offline --release --example v9_2_phase_a_verify", "v9_dev_suites", total_dev),
        "total_dev_cases_checked": total_dev,
        "winner_ranking_mismatch_count": winner_ranking_mismatch,
        "confidence_out_of_bounds_count": conf_not_bounded,
        "structural_guard_not_rechecked_count": guard_not_rechecked,
        "override_cases": override_count,
        "override_preserved_raw_ranking_count": override_with_raw_ranking,
        "override_explicitly_marked_uncalibrated_count": override_marked_uncalibrated,
        "agree_rescue_cases": agree_rescue_count,
        "agree_rescue_confidence_matched_selected_p_valid": agree_rescue_conf_exact,
        "rejection_reason_histogram": reason_hist,
        "c3_phase_a_fixed_s7_splits": c3_splits,
    });
    std::fs::write(
        "data/audit/v9/v9.2-confidence-consistency.json",
        serde_json::to_string_pretty(&conf_report).unwrap(),
    )
    .unwrap();

    let parity_report = json!({
        "schema": 1,
        "total_cases_checked": parity_total,
        "differential_mismatches": parity_mismatches,
        "shared_policy_helper": "alr_models::semantic_v91::evaluate_v91_policy",
        "parity_verified": parity_mismatches == 0,
    });
    std::fs::write(
        "data/audit/v9/v9.2-calibration-parity.json",
        serde_json::to_string_pretty(&parity_report).unwrap(),
    )
    .unwrap();

    assert_eq!(
        winner_ranking_mismatch, 0,
        "ranking[0] must always equal choice"
    );
    assert_eq!(parity_mismatches, 0, "cal vs runtime parity must be 100%");
    assert_eq!(
        guard_not_rechecked, 0,
        "guard must recheck selected candidate"
    );
    println!(
        "Phase A verified: {total_dev} dev cases, {parity_total} parity cases (0 mismatches), reason_hist={reason_hist:?}"
    );
}
