//! Causal decision-head ablation (`H0..H5`) isolated on the exact frozen V9.1 S7 encoder.
//!
//! Outputs `data/audit/v9/v9.2-decision-heads.json` comparing unified single-head V9.1 policy
//! against independent Applicability, Correctness, Top-K Reranker, and Request-Conditioned Router
//! heads fitted purely via staged 65% Head-Fit / 35% Held-Out Calibration splits.

#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::semantic_compiler::{SemanticCompilerModel, REPR_VERSION_V9_2};
use alr_models::semantic_v92::{
    fit_compact_reranker_v92, fit_factorized_heads_staged_v92, fit_router_v92,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Instant;
use v9_data::{
    collect_dev_eval_views, collect_staged_calibration_pools, read_json,
    summarize_split_with_ranking, DescPair, NaturalSplits,
};

fn main() {
    let t0 = Instant::now();
    let base_bytes = std::fs::read("models/frozen/v9.1/candidates/v9_1_s7_dim64.alrsr1")
        .expect("read frozen V9.1 S7 candidate");
    let base_model =
        SemanticCompilerModel::from_bytes(&base_bytes).expect("decode frozen V9.1 S7 model");

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");

    let pools = collect_staged_calibration_pools(&splits, &bank_descs, &clinc_descs, false);
    println!(
        "Staged pools: fit_id={}, fit_oos={}, cal_id={}, cal_oos={} (ASSIN2 cal clean {}/{}, excluded overlap {})",
        pools.fit_id.len(),
        pools.fit_oos.len(),
        pools.cal_id.len(),
        pools.cal_oos.len(),
        pools.assin2_cal_clean,
        pools.assin2_cal_total,
        pools.assin2_cal_excluded_overlap
    );

    let (views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
    let target_splits = [
        "banking77",
        "banking77_paraphrase",
        "clinc150",
        "clinc150_natural_oos",
        "assin2",
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
    ];

    let mut ablations = Vec::<Value>::new();
    let target_oos_far = 0.055;

    for &(code, label, enable_rerank, enable_router) in &[
        (
            "h0_v91_fixed",
            "H0 V9.1 single unified head (exact frozen)",
            false,
            false,
        ),
        ("h1_app_only", "H1 Applicability head only", false, false),
        (
            "h2_app_margin",
            "H2 Applicability head + heuristic margin floor",
            false,
            false,
        ),
        (
            "h3_factorized",
            "H3 Independent Applicability + Correctness heads",
            false,
            false,
        ),
        (
            "h4_factorized_rerank",
            "H4 Factorized heads + compact Top-5 reranker",
            true,
            false,
        ),
        (
            "h5_factorized_rerank_router",
            "H5 Factorized + Top-5 reranker + request router",
            true,
            true,
        ),
    ] {
        let mut m = base_model.clone();
        if code != "h0_v91_fixed" {
            m.spec.repr_version = REPR_VERSION_V9_2;
            if enable_rerank {
                fit_compact_reranker_v92(&mut m, &pools.fit_id, &pools.fit_oos, 5)
                    .expect("fit compact reranker");
            } else {
                m.spec.reranker = None;
            }
            if enable_router {
                fit_router_v92(&mut m, &pools.fit_id).expect("fit lexical-semantic router");
            } else {
                m.spec.router = None;
            }
            fit_factorized_heads_staged_v92(
                &mut m,
                &pools.fit_id,
                &pools.fit_oos,
                &pools.cal_id,
                &pools.cal_oos,
                target_oos_far,
                code,
                true,
            )
            .expect("fit factorized heads");
        }

        let mut split_results = serde_json::Map::new();
        for sp in target_splits {
            if let Some((ids, miss)) = views.get(sp) {
                split_results.insert(
                    sp.to_string(),
                    summarize_split_with_ranking(sp, Some(&m), ids, miss),
                );
            }
        }

        let cal_meta = m
            .spec
            .factorized_heads
            .as_ref()
            .map(|fh| {
                json!({
                    "app_threshold": fh.app_threshold,
                    "corr_threshold": fh.corr_threshold,
                    "joint_threshold": fh.joint_threshold,
                    "min_sem_margin": fh.min_sem_margin,
                    "cal_app_ece": fh.cal_app_ece,
                    "cal_app_brier": fh.cal_app_brier,
                    "cal_corr_ece": fh.cal_corr_ece,
                    "cal_corr_brier": fh.cal_corr_brier,
                    "cal_joint_ece": fh.cal_joint_ece,
                    "cal_joint_brier": fh.cal_joint_brier,
                    "cal_joint_nll": fh.cal_joint_nll,
                })
            })
            .unwrap_or_else(|| json!({"mode": "v91_frozen_unmodified"}));

        let b77 = &split_results["banking77"];
        let clinc = &split_results["clinc150"];
        let clinc_oos = &split_results["clinc150_natural_oos"];
        let assin = &split_results["assin2"];
        let v91_en = &split_results["v91_bilingual_en"];
        let v91_pt = &split_results["v91_bilingual_pt-BR"];
        println!(
            "[{code}] B77 CR={:.2}% Cov={:.2}% Sel={:.2}% mFAR={:.2}% | CLINC CR={:.2}% OOS_FAR={:.2}% | ASSIN2 mFAR={:.2}% | V91 EN CR={:.2}% PT CR={:.2}%",
            b77["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            b77["coverage"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            b77["selective_accuracy"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            b77["missing_far"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            clinc["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            clinc_oos["missing_far"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            assin["missing_far"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            v91_en["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            v91_pt["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
        );

        ablations.push(json!({
            "ablation_code": code,
            "description": label,
            "base_encoder": "v9_1_s7_dim64_frozen",
            "calibration_fit": cal_meta,
            "splits": Value::Object(split_results),
        }));
    }

    let report = json!({
        "schema_version": 1,
        "experiment": "v9_2_decision_head_ablation_isolated_on_v91_encoder",
        "pool_counts": {
            "fit_id": pools.fit_id.len(),
            "fit_oos": pools.fit_oos.len(),
            "cal_id": pools.cal_id.len(),
            "cal_oos": pools.cal_oos.len(),
            "assin2_cal_total": pools.assin2_cal_total,
            "assin2_cal_clean": pools.assin2_cal_clean,
            "assin2_cal_excluded_overlap": pools.assin2_cal_excluded_overlap,
        },
        "target_oos_far_budget": target_oos_far,
        "ablations": ablations,
        "elapsed_seconds": t0.elapsed().as_secs_f64(),
    });
    std::fs::write(
        "data/audit/v9/v9.2-decision-heads.json",
        serde_json::to_string_pretty(&report).unwrap(),
    )
    .expect("write v9.2-decision-heads.json");
    println!(
        "Wrote data/audit/v9/v9.2-decision-heads.json in {:.2}s",
        t0.elapsed().as_secs_f64()
    );
}
