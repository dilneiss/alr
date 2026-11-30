//! V9.2 Step 1 — Read-only reproduction of frozen V9.1 S7 dim64, V9.0 R4 dim64, and R0 baselines,
//! ranking failure ceilings (Recall@K / MRR / Oracle bounds), and Phase A defect diagnostics BEFORE code edits.

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::intent_representation::{extract_intent_representation, IntentPolarity};
use alr_models::knowledge_artifact::sha256_hex;
use alr_models::semantic_compiler::{SemanticCompilerModel, SemanticTrainConfig};
use alr_models::semantic_v91::evaluate_v91_with_details;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use v9_data::{
    collect_calibration_eval_views, collect_dev_eval_views, rate_obj, read_json,
    summarize_split_with_ranking, DescPair, NaturalSplits,
};

fn sigmoid(z: f64) -> f64 {
    1.0 / (1.0 + (-z.clamp(-30.0, 30.0)).exp())
}

fn compute_defects_and_cal_parity(
    model: &SemanticCompilerModel,
    dev_views: &v9_data::EvalSplitMap,
    cal_views: &v9_data::EvalSplitMap,
    assin_neg_rows: &[v9_data::AssinRow],
) -> Value {
    let fus = model.spec.fusion.as_ref();
    let mut rescue_total = 0usize;
    let mut rescue_correct = 0usize;
    let mut rescue_conf_inflated = 0usize;
    let mut rescue_conf_mean_pvalid = 0.0f64;
    let mut rescue_conf_mean_reported = 0.0f64;
    let mut override_total = 0usize;
    let mut override_correct = 0usize;
    let mut override_neg_guard_bypass_risk = 0usize;
    let mut by_split = BTreeMap::new();

    for (sp_name, (id_cases, miss_cases)) in dev_views {
        let (mut sp_res, mut sp_ov, mut sp_res_ok, mut sp_ov_ok) = (0usize, 0usize, 0usize, 0usize);
        for (q, cands, gold) in id_cases {
            let det = evaluate_v91_with_details(model, q, cands);
            let o = &det.outcome;
            if o.reason == "adaptive_fused_aligned" {
                sp_res += 1;
                rescue_total += 1;
                let ok = o.choice.as_deref() == Some(gold.as_str());
                if ok {
                    sp_res_ok += 1;
                    rescue_correct += 1;
                }
                let mh = model.spec.missing_head.as_ref().unwrap();
                let mut z = mh.bias;
                for (w, x) in mh.weights.iter().zip(det.psi.iter()) {
                    z += *w * *x;
                }
                let raw_p_valid = sigmoid(z).clamp(0.0, 1.0);
                rescue_conf_mean_pvalid += raw_p_valid;
                rescue_conf_mean_reported += o.confidence;
                if (o.confidence - raw_p_valid).abs() > 1e-6 {
                    rescue_conf_inflated += 1;
                }
                if let Some(chosen) = &o.choice {
                    if chosen != &o.ranking[0].label {
                        sp_ov += 1;
                        override_total += 1;
                        if ok {
                            sp_ov_ok += 1;
                            override_correct += 1;
                        }
                        if let Some(chosen_cand) = o.ranking.iter().find(|r| r.label == *chosen) {
                            let q_rep = extract_intent_representation(q);
                            if q_rep.polarity == IntentPolarity::ActionNegated
                                && chosen_cand.features[12] > 0.5
                            {
                                override_neg_guard_bypass_risk += 1;
                            }
                        }
                    }
                }
            }
        }
        let mut sp_miss_res = 0usize;
        for (q, cands) in miss_cases {
            let det = evaluate_v91_with_details(model, q, cands);
            if !det.outcome.abstained && det.outcome.reason == "adaptive_fused_aligned" {
                sp_miss_res += 1;
            }
        }
        by_split.insert(
            sp_name.clone(),
            json!({
                "rescue_id": sp_res,
                "rescue_id_correct": sp_res_ok,
                "override_id": sp_ov,
                "override_id_correct": sp_ov_ok,
                "rescue_missing_fa": sp_miss_res,
            }),
        );
    }

    // Audit calibration-runtime parity discrepancy on cal_views (reproducing V9.1 calibration hardcoded checks)
    let mut cal_parity_mismatches = 0usize;
    let mut cal_total = 0usize;
    let accept_thr = model
        .spec
        .missing_head
        .as_ref()
        .map(|m| m.accept_prob)
        .unwrap_or(model.spec.calibration.accept_prob);
    let min_sem_m = model
        .spec
        .missing_head
        .as_ref()
        .map(|m| m.min_sem_margin)
        .unwrap_or(model.spec.calibration.min_margin);
    let min_sup = model.spec.calibration.min_raw_support;
    let r_align_thr = fus.map(|f| f.strong_r0_rescue_align).unwrap_or(1.1);
    let _ = SemanticTrainConfig::default();

    for (ids, miss) in cal_views.values() {
        for (q, cands, _) in ids {
            let det = evaluate_v91_with_details(model, q, cands);
            if det.outcome.ranking.is_empty() {
                continue;
            }
            cal_total += 1;
            let p_valid = det.outcome.confidence.min(1.0);
            // Wait: use mh directly so rescue confidence inflation doesn't alias p_valid
            let mh_p = if let Some(mh) = &model.spec.missing_head {
                let mut z = mh.bias;
                for (w, x) in mh.weights.iter().zip(det.psi.iter()) {
                    z += *w * *x;
                }
                sigmoid(z).clamp(0.0, 1.0)
            } else {
                p_valid
            };
            let sem_acc = !det.structural_blocked
                && mh_p >= accept_thr
                && det.psi[5] >= min_sup
                && det.outcome.margin >= min_sem_m;
            // Old calibration logic hardcoded 0.25 conflict limit & fixed 0.05/0.08 r0_margin!
            let cal_base = !det.structural_blocked
                && det.r0_top_label.is_some()
                && det.psi[12] <= 0.25
                && det.psi[13] < 0.5
                && det.best_extra[3] < 0.72;
            let cal_res = (cal_base
                && det.r0_agrees
                && det.r0_best_align >= r_align_thr
                && det.r0_margin >= 0.05
                && det.outcome.margin >= 0.004)
                || (cal_base
                    && !det.r0_agrees
                    && det.r0_best_align >= r_align_thr + 0.14
                    && det.r0_margin >= 0.08);
            let cal_sim_accept = sem_acc || cal_res;
            let runtime_accept = !det.outcome.abstained;
            if cal_sim_accept != runtime_accept {
                cal_parity_mismatches += 1;
            }
        }
        for (q, cands) in miss {
            let det = evaluate_v91_with_details(model, q, cands);
            if det.outcome.ranking.is_empty() {
                continue;
            }
            cal_total += 1;
            let mh_p = if let Some(mh) = &model.spec.missing_head {
                let mut z = mh.bias;
                for (w, x) in mh.weights.iter().zip(det.psi.iter()) {
                    z += *w * *x;
                }
                sigmoid(z).clamp(0.0, 1.0)
            } else {
                det.outcome.confidence
            };
            let sem_acc = !det.structural_blocked
                && mh_p >= accept_thr
                && det.psi[5] >= min_sup
                && det.outcome.margin >= min_sem_m;
            let cal_base = !det.structural_blocked
                && det.r0_top_label.is_some()
                && det.psi[12] <= 0.25
                && det.psi[13] < 0.5
                && det.best_extra[3] < 0.72;
            let cal_res = (cal_base
                && det.r0_agrees
                && det.r0_best_align >= r_align_thr
                && det.r0_margin >= 0.05
                && det.outcome.margin >= 0.004)
                || (cal_base
                    && !det.r0_agrees
                    && det.r0_best_align >= r_align_thr + 0.14
                    && det.r0_margin >= 0.08);
            if (sem_acc || cal_res) != !det.outcome.abstained {
                cal_parity_mismatches += 1;
            }
        }
    }

    // Diagnose ASSIN2 120 missing-candidate cases
    let (_, assin_miss) = &dev_views["assin2"];
    let mut assin_fa = 0usize;
    let mut assin_fa_sem = 0usize;
    let mut assin_fa_rescue = 0usize;
    let mut assin_fa_has_neg_mismatch = 0usize;
    let mut assin_fa_h1_picked = 0usize;
    let mut assin_samples = Vec::new();
    for (i, (q, cands)) in assin_miss.iter().enumerate() {
        let det = evaluate_v91_with_details(model, q, cands);
        let o = &det.outcome;
        let q_rep = extract_intent_representation(q);
        let h1_rep = extract_intent_representation(&cands[0].1);
        let q_has_nao = q.to_lowercase().contains("não") || q.to_lowercase().contains("nao ");
        let h_has_nao =
            cands[0].1.to_lowercase().contains("não") || cands[0].1.to_lowercase().contains("nao ");
        let neg_diff = q_has_nao != h_has_nao || q_rep.polarity != h1_rep.polarity;
        if !o.abstained {
            assin_fa += 1;
            if o.choice.as_deref() == Some("h1") {
                assin_fa_h1_picked += 1;
            }
            if o.reason == "semantic_aligned" {
                assin_fa_sem += 1;
            } else {
                assin_fa_rescue += 1;
            }
            if neg_diff {
                assin_fa_has_neg_mismatch += 1;
            }
            if assin_samples.len() < 12 {
                assin_samples.push(json!({
                    "id": assin_neg_rows.get(i).map(|r| r.id.clone()).unwrap_or_default(),
                    "similarity": assin_neg_rows.get(i).map(|r| r.similarity).unwrap_or(0.0),
                    "entailment": assin_neg_rows.get(i).map(|r| r.entailment.clone()).unwrap_or_default(),
                    "premise": q,
                    "h1": cands[0].1,
                    "choice": o.choice,
                    "reason": o.reason,
                    "confidence": o.confidence,
                    "r0_best_align": det.r0_best_align,
                    "neg_mismatch": neg_diff,
                }));
            }
        }
    }

    json!({
        "rescue_id_total": rescue_total,
        "rescue_id_correct": rescue_correct,
        "rescue_conf_inflated_count": rescue_conf_inflated,
        "rescue_mean_p_valid": if rescue_total > 0 { rescue_conf_mean_pvalid / (rescue_total as f64) } else { 0.0 },
        "rescue_mean_reported_conf": if rescue_total > 0 { rescue_conf_mean_reported / (rescue_total as f64) } else { 0.0 },
        "override_id_total": override_total,
        "override_id_correct": override_correct,
        "override_ranking_winner_mismatch_count": override_total,
        "override_neg_guard_bypass_risk": override_neg_guard_bypass_risk,
        "cal_runtime_parity_mismatches": cal_parity_mismatches,
        "cal_runtime_parity_checked": cal_total,
        "by_split": by_split,
        "assin2_missing_audit": {
            "total": assin_miss.len(),
            "false_accepts": assin_fa,
            "picked_paired_h1": assin_fa_h1_picked,
            "reason_semantic_aligned": assin_fa_sem,
            "reason_adaptive_fused_rescue": assin_fa_rescue,
            "negation_polarity_mismatch": assin_fa_has_neg_mismatch,
            "samples": assin_samples,
        }
    })
}

fn measure_k_scaling_ceiling(
    model: Option<&SemanticCompilerModel>,
    dev_views: &v9_data::EvalSplitMap,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> Vec<Value> {
    let mut pool: BTreeMap<String, String> = BTreeMap::new();
    for (k, v) in bank_descs {
        pool.insert(k.clone(), v.primary.clone());
    }
    for (k, v) in clinc_descs {
        pool.entry(k.clone()).or_insert_with(|| v.primary.clone());
    }
    let all_pool: Vec<(String, String)> = pool.into_iter().collect();
    let (b_cases, b_miss) = &dev_views["banking77"];
    let mut rows = Vec::new();
    for &k in &[2usize, 3, 5, 10, 20, 40, 77, 150] {
        let sub_id: Vec<v9_data::IdCase> = b_cases
            .iter()
            .take(150)
            .map(|(q, cands, gold)| {
                let mut kc = Vec::with_capacity(k);
                if let Some(gp) = cands.iter().find(|(l, _)| l == gold) {
                    kc.push(gp.clone());
                }
                for pair in cands.iter().chain(all_pool.iter()) {
                    if kc.len() >= k {
                        break;
                    }
                    if pair.0 != *gold && !kc.iter().any(|(l, _)| l == &pair.0) {
                        kc.push(pair.clone());
                    }
                }
                (q.clone(), kc, gold.clone())
            })
            .collect();
        let sub_miss: Vec<v9_data::OosCase> = b_miss
            .iter()
            .take(50)
            .map(|(q, cands)| {
                let mut kc: Vec<_> = cands.iter().take(k).cloned().collect();
                for pair in all_pool.iter() {
                    if kc.len() >= k {
                        break;
                    }
                    if !kc.iter().any(|(l, _)| l == &pair.0) {
                        kc.push(pair.clone());
                    }
                }
                (q.clone(), kc)
            })
            .collect();
        let mut s = summarize_split_with_ranking(&format!("b77_k_{k}"), model, &sub_id, &sub_miss);
        s["k"] = json!(k);
        rows.push(s);
    }
    rows
}

fn eval_bilingual_ceiling(
    model: Option<&SemanticCompilerModel>,
    detailed: &[v9_data::BilingualDetailRow],
) -> Value {
    let mut by_lang = BTreeMap::new();
    let mut by_level = BTreeMap::new();
    let mut by_family_err = BTreeMap::new();
    for (lang, level, text, cands, gold, _) in detailed {
        if gold == "__missing__" {
            continue;
        }
        let (choice, abs, _, _, ranking_labels, _) =
            v9_data::rank_candidates_only(model, text, cands);
        let pos = ranking_labels.iter().position(|l| l == gold);
        let is_t1 = pos == Some(0);
        let is_r3 = pos.is_some_and(|p| p < 3);
        let is_r5 = pos.is_some_and(|p| p < 5);
        let is_cr = !abs && choice.as_deref() == Some(gold.as_str());

        let lslot = by_lang.entry(lang.clone()).or_insert((0usize, 0, 0, 0, 0));
        lslot.0 += 1;
        lslot.1 += usize::from(is_t1);
        lslot.2 += usize::from(is_r3);
        lslot.3 += usize::from(is_r5);
        lslot.4 += usize::from(is_cr);

        let lvslot = by_level
            .entry(format!("{lang}:{level}"))
            .or_insert((0usize, 0, 0, 0, 0));
        lvslot.0 += 1;
        lvslot.1 += usize::from(is_t1);
        lvslot.2 += usize::from(is_r3);
        lvslot.3 += usize::from(is_r5);
        lvslot.4 += usize::from(is_cr);

        let fam = by_family_err
            .entry(gold.clone())
            .or_insert((0usize, 0usize, 0usize));
        fam.0 += 1;
        if !is_t1 {
            fam.1 += 1;
        }
        if !is_cr {
            fam.2 += 1;
        }
    }
    let fmt_map = |m: BTreeMap<String, (usize, usize, usize, usize, usize)>| {
        m.into_iter()
            .map(|(k, (n, t1, r3, r5, cr))| {
                (
                    k,
                    json!({
                        "total": n,
                        "top1": rate_obj(t1, n),
                        "oracle_recall_at_3": rate_obj(r3, n),
                        "oracle_recall_at_5": rate_obj(r5, n),
                        "correct_resolution": rate_obj(cr, n),
                    }),
                )
            })
            .collect::<BTreeMap<String, Value>>()
    };
    let mut hard_families: Vec<(String, usize, usize, usize)> = by_family_err
        .into_iter()
        .map(|(k, (n, t1_err, cr_err))| (k, n, t1_err, cr_err))
        .collect();
    hard_families.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));

    json!({
        "by_language": fmt_map(by_lang),
        "by_lang_level": fmt_map(by_level),
        "hardest_families_by_top1_errors": hard_families
            .into_iter()
            .take(15)
            .map(|(fam, n, t1_err, cr_err)| json!({
                "family": fam,
                "total": n,
                "top1_errors": t1_err,
                "cr_errors": cr_err,
            }))
            .collect::<Vec<_>>(),
    })
}

fn main() {
    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");

    let cal_views = collect_calibration_eval_views(&splits, &bank_descs, &clinc_descs);
    let (dev_views, detailed_bilingual, assin_neg_rows) =
        collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);

    let s7_path = Path::new("models/frozen/v9.1/candidates/v9_1_s7_dim64.alrsr1");
    let s7_bytes = std::fs::read(s7_path).expect("read frozen V9.1 S7 dim64");
    let s7_sha = sha256_hex(&s7_bytes);
    let s7_model = SemanticCompilerModel::from_bytes(&s7_bytes).expect("decode S7 dim64");

    let v90_path = Path::new("models/frozen/v9.0/candidates/v9_r4_dim64.alrsr1");
    let v90_bytes = std::fs::read(v90_path).expect("read frozen V9.0 R4 dim64");
    let v90_sha = sha256_hex(&v90_bytes);
    let v90_model = SemanticCompilerModel::from_bytes(&v90_bytes).expect("decode V9.0 R4 dim64");

    let eval_all = |model: Option<&SemanticCompilerModel>| -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        for (name, (ids, miss)) in &dev_views {
            out.insert(
                name.clone(),
                summarize_split_with_ranking(name, model, ids, miss),
            );
        }
        out
    };

    let r0_splits = eval_all(None);
    let v90_splits = eval_all(Some(&v90_model));
    let s7_splits = eval_all(Some(&s7_model));
    let defects =
        compute_defects_and_cal_parity(&s7_model, &dev_views, &cal_views, &assin_neg_rows);

    let baseline = json!({
        "schema": 1,
        "provenance": common::capture("cargo run -p alr-serving --offline --release --example v9_2_baseline_repro", "v9_dev_suites", 0),
        "frozen_artifacts": {
            "v9_1_s7_dim64": {
                "path": s7_path.display().to_string(),
                "sha256": s7_sha,
                "bytes": s7_bytes.len(),
                "seed": s7_model.spec.provenance.seed,
                "dim": s7_model.spec.dim,
                "repr_version": s7_model.spec.repr_version,
            },
            "v9_0_r4_dim64": {
                "path": v90_path.display().to_string(),
                "sha256": v90_sha,
                "bytes": v90_bytes.len(),
                "seed": v90_model.spec.provenance.seed,
                "dim": v90_model.spec.dim,
                "repr_version": v90_model.spec.repr_version,
            }
        },
        "v9_1_s7_dim64_seed11_reproduced": s7_splits,
        "v9_0_r4_dim64_reproduced": v90_splits,
        "r0_lexical_reproduced": r0_splits,
        "defect_diagnosis_before_fixes": defects,
    });
    std::fs::write(
        "data/audit/v9/v9.2-baseline.json",
        serde_json::to_string_pretty(&baseline).unwrap(),
    )
    .unwrap();

    // Build ranking ceiling artifact cleanly separating production Top-1 vs Oracle Recall@K bounds
    let k_scale_s7 =
        measure_k_scaling_ceiling(Some(&s7_model), &dev_views, &bank_descs, &clinc_descs);
    let k_scale_r0 = measure_k_scaling_ceiling(None, &dev_views, &bank_descs, &clinc_descs);
    let bil_ceiling_s7 = eval_bilingual_ceiling(Some(&s7_model), &detailed_bilingual);
    let bil_ceiling_r0 = eval_bilingual_ceiling(None, &detailed_bilingual);

    // Note explicitly which families failed in Banking77 & CLINC150 Top-1!
    let mut err_by_intent = BTreeMap::new();
    for ds_key in ["banking77", "clinc150"] {
        let mut imap: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();
        for (q, cands, gold) in &dev_views[ds_key].0 {
            let (choice, abs, _, _, ranking, _) =
                v9_data::rank_candidates_only(Some(&s7_model), q, cands);
            let pos = ranking.iter().position(|l| l == gold);
            let s = imap.entry(gold.clone()).or_insert((0, 0, 0, 0));
            s.0 += 1;
            if pos == Some(0) {
                s.1 += 1;
            }
            if pos.is_some_and(|p| p < 3) {
                s.2 += 1;
            }
            if !abs && choice.as_deref() == Some(gold.as_str()) {
                s.3 += 1;
            }
        }
        let mut worst: Vec<_> = imap
            .into_iter()
            .map(|(lbl, (n, t1, r3, cr))| (lbl, n, n - t1, t1, r3, cr))
            .collect();
        worst.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
        err_by_intent.insert(
            ds_key,
            worst
                .into_iter()
                .take(15)
                .map(|(lbl, n, err, t1, r3, cr)| {
                    json!({
                        "intent": lbl,
                        "total": n,
                        "top1_errors": err,
                        "top1": rate_obj(t1, n),
                        "oracle_recall_at_3": rate_obj(r3, n),
                        "correct_resolution": rate_obj(cr, n),
                    })
                })
                .collect::<Vec<_>>(),
        );
    }

    let ceiling = json!({
        "schema": 1,
        "note": "Recall@2/3/5/10 represent diagnostic ORACLE shortlist ceilings ONLY (never runtime shortlists).",
        "s7_natural_splits_ceiling": {
            "banking77": baseline["v9_1_s7_dim64_seed11_reproduced"]["banking77"],
            "banking77_paraphrase": baseline["v9_1_s7_dim64_seed11_reproduced"]["banking77_paraphrase"],
            "clinc150": baseline["v9_1_s7_dim64_seed11_reproduced"]["clinc150"],
            "clinc150_paraphrase": baseline["v9_1_s7_dim64_seed11_reproduced"]["clinc150_paraphrase"],
            "assin2": baseline["v9_1_s7_dim64_seed11_reproduced"]["assin2"],
            "legacy_en": baseline["v9_1_s7_dim64_seed11_reproduced"]["legacy_en"],
            "legacy_pt-BR": baseline["v9_1_s7_dim64_seed11_reproduced"]["legacy_pt-BR"],
            "v9_controlled_en": baseline["v9_1_s7_dim64_seed11_reproduced"]["v9_controlled_en"],
            "v9_controlled_pt-BR": baseline["v9_1_s7_dim64_seed11_reproduced"]["v9_controlled_pt-BR"],
            "v91_bilingual_en": baseline["v9_1_s7_dim64_seed11_reproduced"]["v91_bilingual_en"],
            "v91_bilingual_pt-BR": baseline["v9_1_s7_dim64_seed11_reproduced"]["v91_bilingual_pt-BR"],
        },
        "r0_natural_splits_ceiling": {
            "banking77": baseline["r0_lexical_reproduced"]["banking77"],
            "clinc150": baseline["r0_lexical_reproduced"]["clinc150"],
            "legacy_en": baseline["r0_lexical_reproduced"]["legacy_en"],
            "legacy_pt-BR": baseline["r0_lexical_reproduced"]["legacy_pt-BR"],
            "v91_bilingual_en": baseline["r0_lexical_reproduced"]["v91_bilingual_en"],
            "v91_bilingual_pt-BR": baseline["r0_lexical_reproduced"]["v91_bilingual_pt-BR"],
        },
        "b77_k_scaling_s7": k_scale_s7,
        "b77_k_scaling_r0": k_scale_r0,
        "bilingual_ceiling_s7": bil_ceiling_s7,
        "bilingual_ceiling_r0": bil_ceiling_r0,
        "worst_unseen_intents_s7": err_by_intent,
    });
    std::fs::write(
        "data/audit/v9/v9.2-ranking-ceiling.json",
        serde_json::to_string_pretty(&ceiling).unwrap(),
    )
    .unwrap();

    println!("Wrote data/audit/v9/v9.2-baseline.json and v9.2-ranking-ceiling.json");
    println!(
        "Defects summary:\n{}",
        serde_json::to_string_pretty(&defects).unwrap()
    );
}
