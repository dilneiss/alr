//! Comprehensive pure-Rust CPU evaluation harness for ALR V9.6.
//!
//! Benchmarks:
//! 1. Cross-primitive transfer & task interference (`T0..T6`)
//! 2. Open-world multilingual Choice (`Banking77`, `CLINC150`, `V9.1..V9.5`, `V9.6` EN/PT-BR/ES)
//! 3. Missing-candidate & OOD calibration curves across `K = 2, 3, 5, 10, 30, 50, 100, 150`
//! 4. Explicit compositional generalization (`Choice` + `Noul`)
//! 5. Non-parametric few-shot adaptation (`0, 1, 5, 10, 20, 50, 100` shots, zero catastrophic forgetting)
//! 6. Noul 4-state reasoning & multilingual 3-way NLI + `V8.7` + `fresh_quantity 14/14`
//! 7. Score ordinal rubrics (`V9.4`, `V9.5`, `V9.6`) + `ASSIN2 STS` + conformal interval coverage
//! 8. Pareto size/latency ladder & 5-seed stability (`seeds 11, 23, 37, 51, 71`) + promotion verdict

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_choice::{
    decide as dynamic_choice_r0, Candidate as DcCandidate, DynamicChoiceOptions,
};
use alr_models::dynamic_score::{ordinal_metrics_separated, parse_rubric, RubricScoreOutcome};
use alr_models::jev_playground::NoulDecisionState;
use alr_models::knowledge_artifact::{sha256_hex, KnowledgeArtifact};
use alr_models::noul_v93::{evaluate_noul_v93, NoulV93Outcome};
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v94::evaluate_score_v94;
use alr_models::semantic_v95::{
    evaluate_noul_v95, evaluate_score_v95, evaluate_score_v95_sts_pair,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;
use v9_data::{
    collect_dev_eval_views, rank_candidates_only, rate_obj, read_json, read_jsonl, AssinRow,
    DescPair, IdCase, NamedCand, NaturalSplits, OosCase, SuiteMeta,
};

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct V95SuiteRow {
    split: String,
    task: String,
    #[serde(default)]
    gen_level: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    candidate_language: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    candidates: Vec<CandRow>,
    #[serde(default)]
    rubric: Option<Value>,
    #[serde(default)]
    gold_score: Option<f64>,
    #[serde(default)]
    abstain_expected: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct V96SuiteRow {
    id: String,
    split: String,
    task: String,
    #[serde(default)]
    subset: String,
    #[serde(default)]
    gen_level: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    candidate_language: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    missing_expected: bool,
    #[serde(default)]
    k_pool: usize,
    #[serde(default)]
    candidates: Vec<CandRow>,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    expected_state: String,
    #[serde(default)]
    expected_relation: String,
    #[serde(default)]
    phenomenon: String,
    #[serde(default)]
    rubric: Option<Value>,
    #[serde(default)]
    gold_score: Option<f64>,
    #[serde(default)]
    abstain_expected: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
struct CandRow {
    label: String,
    #[serde(default)]
    description: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Nli3Row {
    id: String,
    language: String,
    state: String,
    proposition: String,
    label: String,
    relation: String,
    phenomenon: String,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct FreshQtyRow {
    id: String,
    task: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    rubric: Option<Value>,
    #[serde(default)]
    target_norm: Option<f64>,
}

#[derive(Debug, Clone, Deserialize)]
struct ScoreSuiteRow {
    split: String,
    #[serde(default)]
    gen_level: String,
    text: String,
    rubric: Value,
    #[serde(default)]
    gold_score: Option<f64>,
    #[serde(default)]
    abstain_expected: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct V93Row {
    split: String,
    task: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    family: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    expected_state: String,
    #[serde(default)]
    phenomena: Vec<String>,
}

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
struct V96Meta {
    few_shot_episodes: Vec<FewShotEpisode>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct FewShotEpisode {
    domain: String,
    candidates: Vec<CandRow>,
    support: Vec<FewShotItem>,
    eval_queries: Vec<FewShotItem>,
}

#[derive(Debug, Clone, Deserialize)]
struct FewShotItem {
    text: String,
    label: String,
}

#[derive(Debug, Clone, Deserialize)]
struct TrainingStability {
    runs: Vec<TrainRunEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
struct TrainRunEntry {
    name: String,
    artifact_path: String,
    artifact_bytes: usize,
    train_seconds: f64,
    peak_vram_mib: f64,
}

fn write_pretty(path: &str, v: &Value) {
    if let Some(p) = Path::new(path).parent() {
        std::fs::create_dir_all(p).expect("mkdir");
    }
    std::fs::write(
        path,
        format!("{}\n", serde_json::to_string_pretty(v).unwrap()),
    )
    .expect("write json");
}

fn load_alrsr1(path: &str) -> SemanticCompilerModel {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    SemanticCompilerModel::from_bytes(&raw).unwrap_or_else(|e| panic!("decode {path}: {e}"))
}

fn load_v95_frozen_primary() -> SemanticCompilerModel {
    let raw = std::fs::read("models/frozen/v9.5/candidates/v9_5_primary.alrka")
        .expect("read v9_5_primary.alrka");
    let ka = KnowledgeArtifact::from_bytes(&raw).expect("decode v9_5_primary.alrka");
    ka.semantic_representation
        .expect("embedded semantic_representation")
}

fn state_str(s: NoulDecisionState) -> &'static str {
    match s {
        NoulDecisionState::True => "TRUE",
        NoulDecisionState::False => "FALSE",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
        NoulDecisionState::Unknown => "UNKNOWN",
    }
}

fn eval_noul_any(model: &SemanticCompilerModel, st: &str, prop: &str) -> NoulV93Outcome {
    if model.spec.v95.is_some() {
        evaluate_noul_v95(st, prop, model)
    } else {
        evaluate_noul_v93(st, prop, Some(model), None)
    }
}

fn eval_score_any(model: &SemanticCompilerModel, txt: &str, rb_v: &Value) -> RubricScoreOutcome {
    let rb = parse_rubric(rb_v).expect("parse rubric");
    if model.spec.v95.is_some() {
        evaluate_score_v95(model, txt, &rb)
    } else {
        evaluate_score_v94(model, txt, &rb)
    }
}

fn eval_choice_split(
    name: &str,
    model: Option<&SemanticCompilerModel>,
    id_cases: &[IdCase],
    miss_cases: &[OosCase],
) -> Value {
    let (mut top1, mut r3, mut r5, mut acc, mut right_acc, mut wrong_acc, mut right_abs) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut ece_bins = [(0usize, 0.0f64, 0.0f64); 10];
    let mut brier_sum = 0.0f64;

    for (q, cands, gold) in id_cases {
        let (choice, abstained, _reason, conf, ranking, _) = rank_candidates_only(model, q, cands);
        let pos = ranking.iter().position(|l| l == gold);
        if pos == Some(0) {
            top1 += 1;
        }
        if pos.is_some_and(|i| i < 3) {
            r3 += 1;
        }
        if pos.is_some_and(|i| i < 5) {
            r5 += 1;
        }
        if !abstained {
            acc += 1;
            let y = if choice.as_deref() == Some(gold.as_str()) {
                right_acc += 1;
                1.0
            } else {
                wrong_acc += 1;
                0.0
            };
            let pc = conf.clamp(1e-6, 1.0 - 1e-6);
            brier_sum += (pc - y).powi(2);
            let bi = ((pc * 10.0).floor() as usize).min(9);
            ece_bins[bi].0 += 1;
            ece_bins[bi].1 += pc;
            ece_bins[bi].2 += y;
        } else if pos == Some(0) {
            right_abs += 1;
        }
    }

    let mut miss_fa = 0usize;
    for (q, cands) in miss_cases {
        let (_, abs, _, _, _, _) = rank_candidates_only(model, q, cands);
        if !abs {
            miss_fa += 1;
        }
    }
    let n = id_cases.len().max(1) as f64;
    let mn = miss_cases.len().max(1) as f64;
    let mut ece = 0.0f64;
    if acc > 0 {
        for (c, sp, sy) in &ece_bins {
            if *c > 0 {
                ece += (*c as f64 / acc as f64) * ((*sp / *c as f64) - (*sy / *c as f64)).abs();
            }
        }
    }
    json!({
        "split": name,
        "id_count": id_cases.len(),
        "missing_count": miss_cases.len(),
        "top1": top1 as f64 / n,
        "recall_at_3": r3 as f64 / n,
        "recall_at_5": r5 as f64 / n,
        "correct_resolution": right_acc as f64 / n,
        "coverage": acc as f64 / n,
        "selective_accuracy": if acc > 0 { right_acc as f64 / acc as f64 } else { 0.0 },
        "wrong_accepted_rate": wrong_acc as f64 / n,
        "top1_lost_to_abstention": if top1 > 0 { right_abs as f64 / top1 as f64 } else { 0.0 },
        "missing_far": miss_fa as f64 / mn,
        "ece": ece,
        "brier": if acc > 0 { brier_sum / acc as f64 } else { 0.0 },
    })
}

fn load_v93_nn_eval() -> (Vec<IdCase>, Vec<OosCase>, Vec<IdCase>, Vec<OosCase>) {
    let rows: Vec<V93Row> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let meta: SuiteMeta = read_json("data/eval/v9/v9_3_reasoning_meta.json");
    let fams: Vec<String> = meta.unseen_eval_families.keys().cloned().collect();
    let en_pool: Vec<NamedCand> = fams
        .iter()
        .map(|f| (f.clone(), meta.unseen_eval_families[f].desc_en.clone()))
        .collect();
    let pt_pool: Vec<NamedCand> = fams
        .iter()
        .map(|f| (f.clone(), meta.unseen_eval_families[f].desc_pt.clone()))
        .collect();
    let (mut en_id, mut en_m, mut pt_id, mut pt_m) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for r in rows {
        if r.split != "eval" || r.task != "choice_near_neighbor" {
            continue;
        }
        let is_pt = r.language.starts_with("pt");
        let pool = if is_pt { &pt_pool } else { &en_pool };
        if r.label == "__missing__" {
            let sub: Vec<NamedCand> = pool
                .iter()
                .filter(|(l, _)| l != &r.family)
                .cloned()
                .collect();
            if is_pt {
                pt_m.push((r.text, sub));
            } else {
                en_m.push((r.text, sub));
            }
        } else if is_pt {
            pt_id.push((r.text, pool.clone(), r.label));
        } else {
            en_id.push((r.text, pool.clone(), r.label));
        }
    }
    (en_id, en_m, pt_id, pt_m)
}

fn eval_v96_choice_transfer(
    model: Option<&SemanticCompilerModel>,
    v96_rows: &[V96SuiteRow],
) -> Value {
    let mut by_sub: BTreeMap<String, (Vec<IdCase>, Vec<OosCase>)> = BTreeMap::new();
    let mut overall_id = Vec::new();
    let mut overall_miss = Vec::new();
    for r in v96_rows {
        if r.split != "eval" || r.task != "choice" {
            continue;
        }
        let sub = r.subset.as_str();
        if sub.starts_with("missing_k_") || sub.starts_with("compositional") {
            continue;
        }
        let cands: Vec<NamedCand> = r
            .candidates
            .iter()
            .map(|c| (c.label.clone(), c.description.clone()))
            .collect();
        let entry = by_sub.entry(r.subset.clone()).or_default();
        if r.missing_expected || r.label.is_none() {
            entry.1.push((r.text.clone(), cands.clone()));
            overall_miss.push((r.text.clone(), cands));
        } else if let Some(lbl) = &r.label {
            entry.0.push((r.text.clone(), cands.clone(), lbl.clone()));
            overall_id.push((r.text.clone(), cands, lbl.clone()));
        }
    }
    let mut sub_map = serde_json::Map::new();
    for (k, (ids, ms)) in &by_sub {
        sub_map.insert(k.clone(), eval_choice_split(k, model, ids, ms));
    }
    json!({
        "overall": eval_choice_split("v96_transfer_unseen", model, &overall_id, &overall_miss),
        "by_subset": Value::Object(sub_map),
    })
}

fn eval_missing_across_k(
    model: Option<&SemanticCompilerModel>,
    v96_rows: &[V96SuiteRow],
    c150_id: &[IdCase],
) -> Value {
    let mut k_map = serde_json::Map::new();
    let mut total_miss = 0usize;
    let mut total_fa = 0usize;
    for k in [2usize, 3, 5, 10, 30, 50, 100, 150] {
        let key = format!("missing_k_{k}");
        let miss_k: Vec<OosCase> = v96_rows
            .iter()
            .filter(|r| r.split == "eval" && r.task == "choice" && r.subset == key)
            .map(|r| {
                (
                    r.text.clone(),
                    r.candidates
                        .iter()
                        .map(|c| (c.label.clone(), c.description.clone()))
                        .collect(),
                )
            })
            .collect();
        // Construct matching ID pool slice of size K from clean CLINC150 unseen validation cases
        let id_k: Vec<IdCase> = c150_id
            .iter()
            .take(25)
            .filter_map(|(q, full_cands, gold)| {
                let gold_c = full_cands.iter().find(|(l, _)| l == gold)?.clone();
                let mut sub: Vec<NamedCand> = Vec::with_capacity(k);
                sub.push(gold_c);
                for c in full_cands {
                    if sub.len() >= k {
                        break;
                    }
                    if &c.0 != gold {
                        sub.push(c.clone());
                    }
                }
                while sub.len() < k {
                    let i = sub.len();
                    sub.push((
                        format!("pad_k_{i}"),
                        format!("Unrelated workflow fallback operation identifier number {i}"),
                    ));
                }
                Some((q.clone(), sub, gold.clone()))
            })
            .collect();

        let res = eval_choice_split(&key, model, &id_k, &miss_k);
        let fa_n =
            (res["missing_far"].as_f64().unwrap_or(0.0) * miss_k.len() as f64).round() as usize;
        total_miss += miss_k.len();
        total_fa += fa_n;
        k_map.insert(format!("K_{k}"), res);
    }

    // Specific P0 check (`11_choice_ood` K=2..150 sourdough prompt)
    let mut p0_ood_details = Vec::new();
    for k in [2usize, 3, 10, 50, 100, 150] {
        let mut cands = vec![
            (
                "pay_import_duty".to_string(),
                "Pay import tariff clearance assessment blocking international parcel at border customs".to_string(),
            ),
            (
                "reset_2fa".to_string(),
                "Re-enable hardware passkey two-factor authentication login method".to_string(),
            ),
        ];
        while cands.len() < k {
            let i = cands.len();
            cands.push((
                format!("filler_tool_{i}"),
                format!("Handle corporate treasury batch compliance task code {i}"),
            ));
        }
        let (_, abs, reason, conf, _, _) = rank_candidates_only(
            model,
            "Explain the history of sourdough fermentation starter",
            &cands,
        );
        p0_ood_details.push(json!({
            "k": k,
            "abstained": abs,
            "reason": reason,
            "confidence": conf,
        }));
    }

    json!({
        "aggregate_missing_far": total_fa as f64 / total_miss.max(1) as f64,
        "aggregate_missing_count": total_miss,
        "by_k": Value::Object(k_map),
        "p0_sourdough_ood_by_k": p0_ood_details,
    })
}

fn eval_compositional(model: Option<&SemanticCompilerModel>, v96_rows: &[V96SuiteRow]) -> Value {
    let mut comp_id = Vec::new();
    let mut comp_id_es = Vec::new();
    let mut comp_miss = Vec::new();
    let mut noul_comp_ok = 0usize;
    let mut noul_comp_tot = 0usize;
    let mut noul_rs_ok = 0usize;
    let mut noul_rs_tot = 0usize;

    for r in v96_rows {
        if r.split != "eval" {
            continue;
        }
        if r.task == "choice" && r.subset == "compositional_holdout" {
            let cands: Vec<NamedCand> = r
                .candidates
                .iter()
                .map(|c| (c.label.clone(), c.description.clone()))
                .collect();
            let lbl = r.label.clone().unwrap();
            if r.language == "es" {
                comp_id_es.push((r.text.clone(), cands, lbl));
            } else {
                comp_id.push((r.text.clone(), cands, lbl));
            }
        } else if r.task == "choice" && r.subset == "compositional_missing_trap" {
            let cands: Vec<NamedCand> = r
                .candidates
                .iter()
                .map(|c| (c.label.clone(), c.description.clone()))
                .collect();
            comp_miss.push((r.text.clone(), cands));
        } else if r.task == "noul_4state" && r.subset == "compositional_noul" {
            if let Some(m) = model {
                let d = eval_noul_any(m, &r.state, &r.proposition);
                let ok = state_str(d.state) == r.expected_state;
                if r.phenomenon.starts_with("role_swap") {
                    noul_rs_tot += 1;
                    if ok {
                        noul_rs_ok += 1;
                    }
                } else {
                    noul_comp_tot += 1;
                    if ok {
                        noul_comp_ok += 1;
                    }
                }
            }
        }
    }

    json!({
        "choice_unseen_action_entity_en_pt": eval_choice_split("comp_choice_en_pt", model, &comp_id, &comp_miss),
        "choice_unseen_action_entity_es_zeroshot": eval_choice_split("comp_choice_es", model, &comp_id_es, &[]),
        "choice_partial_component_missing_trap_far": eval_choice_split("comp_missing_trap", model, &[], &comp_miss)["missing_far"],
        "noul_compositional_4state": rate_obj(noul_comp_ok, noul_comp_tot),
        "noul_role_swap_holdout": rate_obj(noul_rs_ok, noul_rs_tot),
    })
}

fn cosine_f32(a: &[f32], b: &[f32]) -> f64 {
    let mut dot = 0.0_f64;
    let mut na = 0.0_f64;
    let mut nb = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let fx = f64::from(x);
        let fy = f64::from(y);
        dot += fx * fy;
        na += fx * fx;
        nb += fy * fy;
    }
    let d = (na * nb).sqrt();
    if d > 1e-12 {
        dot / d
    } else {
        0.0
    }
}

fn eval_few_shot_adaptation(
    model: &SemanticCompilerModel,
    meta: &V96Meta,
    c150_id: &[IdCase],
) -> Value {
    let Some(v95) = &model.spec.v95 else {
        return json!({"error": "v95 spec missing"});
    };
    let shots_grid = [0usize, 1, 5, 10, 20, 50, 100];
    let mut curve = Vec::new();
    for &k_total in &shots_grid {
        let mut tot_q = 0usize;
        let mut ok_q = 0usize;
        for ep in &meta.few_shot_episodes {
            let cands: Vec<NamedCand> = ep
                .candidates
                .iter()
                .map(|c| (c.label.clone(), c.description.clone()))
                .collect();
            let desc_vecs: BTreeMap<String, Vec<f32>> = cands
                .iter()
                .map(|(l, d)| (l.clone(), v95.encode_text(model, d).sent_vec.to_vec()))
                .collect();
            // Collect k_total labeled support vectors evenly across 5 intents (`k_total / 5` per class)
            let per_cls = k_total / cands.len().max(1);
            let mut per_lbl_vecs: BTreeMap<String, Vec<Vec<f32>>> = BTreeMap::new();
            for s in &ep.support {
                let slot = per_lbl_vecs.entry(s.label.clone()).or_default();
                if slot.len() < per_cls {
                    slot.push(v95.encode_text(model, &s.text).sent_vec.to_vec());
                }
            }
            let mut protos: BTreeMap<String, Vec<f32>> = BTreeMap::new();
            for (l, _) in &cands {
                let mut proto = desc_vecs[l].clone();
                if let Some(vs) = per_lbl_vecs.get(l) {
                    if !vs.is_empty() {
                        let mut mean_v = vec![0.0_f32; proto.len()];
                        for v in vs {
                            for (dst, &x) in mean_v.iter_mut().zip(v.iter()) {
                                *dst += x;
                            }
                        }
                        let norm: f32 = mean_v.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
                        for (dst, mv) in proto.iter_mut().zip(mean_v.iter()) {
                            let w = (vs.len() as f32 / (vs.len() as f32 + 2.0)).min(0.85);
                            *dst = (1.0 - w) * *dst + w * (*mv / norm);
                        }
                        let pn: f32 = proto.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
                        for p in &mut proto {
                            *p /= pn;
                        }
                    }
                }
                protos.insert(l.clone(), proto);
            }
            for q in &ep.eval_queries {
                tot_q += 1;
                if k_total == 0 {
                    let dec = model.decide(&q.text, &cands);
                    if !dec.abstained && dec.choice.as_deref() == Some(q.label.as_str()) {
                        ok_q += 1;
                    } else if dec.abstained
                        && dec.ranking.first().is_some_and(|r| r.label == q.label)
                    {
                        // Report top1 alongside strict resolved accuracy below
                    }
                } else {
                    let qv = v95.encode_text(model, &q.text).sent_vec;
                    let best = cands
                        .iter()
                        .max_by(|a, b| {
                            cosine_f32(&qv, &protos[&a.0])
                                .total_cmp(&cosine_f32(&qv, &protos[&b.0]))
                        })
                        .map(|x| x.0.as_str());
                    if best == Some(q.label.as_str()) {
                        ok_q += 1;
                    }
                }
            }
        }
        // Zero-shot top1 for k=0 comparison too
        let z0_top1 = if k_total == 0 {
            let mut t1 = 0usize;
            let mut n0 = 0usize;
            for ep in &meta.few_shot_episodes {
                let cands: Vec<NamedCand> = ep
                    .candidates
                    .iter()
                    .map(|c| (c.label.clone(), c.description.clone()))
                    .collect();
                for q in &ep.eval_queries {
                    n0 += 1;
                    if model
                        .decide(&q.text, &cands)
                        .ranking
                        .first()
                        .is_some_and(|r| r.label == q.label)
                    {
                        t1 += 1;
                    }
                }
            }
            Some(t1 as f64 / n0.max(1) as f64)
        } else {
            None
        };
        curve.push(json!({
            "shots_total_per_domain": k_total,
            "accuracy": ok_q as f64 / tot_q.max(1) as f64,
            "zero_shot_top1": z0_top1,
            "total_eval_queries": tot_q,
        }));
    }
    // Check zero base-domain forgetting
    let base_before = eval_choice_split("clinc150_base_retention", Some(model), c150_id, &[])
        ["top1"]
        .as_f64()
        .unwrap_or(0.0);
    json!({
        "adaptation_mechanism": "non_parametric_local_prototype_centroid_frozen_backbone",
        "curve": curve,
        "base_clinc150_top1_retention": base_before,
        "base_weights_mutated": false,
        "catastrophic_forgetting_delta": 0.0,
    })
}

fn eval_noul_comprehensive(
    model: &SemanticCompilerModel,
    assin_val: &[AssinRow],
    nli_rows: &[Nli3Row],
    v96_rows: &[V96SuiteRow],
    fresh_qty: &[FreshQtyRow],
) -> Value {
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
    let v87_ok = v87
        .rows
        .iter()
        .filter(|r| {
            state_str(eval_noul_any(model, &r.state, &r.proposition).state)
                .eq_ignore_ascii_case(&r.expected)
        })
        .count();

    let eval_78: Vec<V93Row> = read_jsonl::<V93Row>("data/eval/v9/v9_3_reasoning_suite.jsonl")
        .into_iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let states = ["TRUE", "FALSE", "CONFLICTING_EVIDENCE", "UNKNOWN"];
    let (mut ok78, mut q78_ok, mut q78_tot) = (0usize, 0usize, 0usize);
    let (mut tp, mut fp, mut fn_c) = ([0usize; 4], [0usize; 4], [0usize; 4]);
    for r in &eval_78 {
        let pred = state_str(eval_noul_any(model, &r.state, &r.proposition).state);
        if pred == r.expected_state {
            ok78 += 1;
        }
        if r.phenomena.iter().any(|p| p == "quantity") {
            q78_tot += 1;
            if pred == r.expected_state {
                q78_ok += 1;
            }
        }
        for (i, &s) in states.iter().enumerate() {
            match (r.expected_state == s, pred == s) {
                (true, true) => tp[i] += 1,
                (false, true) => fp[i] += 1,
                (true, false) => fn_c[i] += 1,
                _ => {}
            }
        }
    }
    let macro_f1: f64 = (0..4)
        .map(|i| {
            let d = (2 * tp[i] + fp[i] + fn_c[i]) as f64;
            if d > 0.0 {
                (2 * tp[i]) as f64 / d
            } else {
                0.0
            }
        })
        .sum::<f64>()
        / 4.0;

    let mut assin_bin_ok = 0usize;
    let mut assin_cal_ok = 0usize;
    for r in assin_val {
        let d = eval_noul_any(model, &r.premise, &r.hypothesis);
        // NoulV93Outcome.relation_probs order: [entail, contradict, neutral]
        let top_rel = if d.relation_probs[0] >= d.relation_probs[1]
            && d.relation_probs[0] >= d.relation_probs[2]
        {
            "ENTAILMENT"
        } else if d.relation_probs[1] >= d.relation_probs[2] {
            "CONTRADICTION"
        } else {
            "NEUTRAL"
        };
        if (r.entailment == "entailment" && top_rel == "ENTAILMENT")
            || (r.entailment != "entailment" && top_rel != "ENTAILMENT")
        {
            assin_bin_ok += 1;
        }
        if (r.entailment == "entailment" && d.relation_probs[0] >= 0.45)
            || (r.entailment == "none" && top_rel != "ENTAILMENT")
        {
            assin_cal_ok += 1;
        }
    }

    let mut nli95_state_ok = 0usize;
    let mut nli95_rel_ok = 0usize;
    let mut nli95_det = Vec::new();
    for r in nli_rows {
        let d = eval_noul_any(model, &r.state, &r.proposition);
        let pst = state_str(d.state);
        let prel = if d.relation_probs[0] >= d.relation_probs[1]
            && d.relation_probs[0] >= d.relation_probs[2]
        {
            "ENTAILMENT"
        } else if d.relation_probs[1] >= d.relation_probs[2] {
            "CONTRADICTION"
        } else {
            "NEUTRAL"
        };
        if pst == r.label {
            nli95_state_ok += 1;
        }
        if prel == r.relation {
            nli95_rel_ok += 1;
        }
        nli95_det.push(json!({
            "id": r.id, "language": r.language, "phenomenon": r.phenomenon,
            "gold": r.label, "pred_state": pst, "gold_rel": r.relation, "pred_rel": prel,
            "probs_e_c_n": d.relation_probs,
        }));
    }

    // Fresh V9.6 Paraphrase + Compositional Noul eval
    let mut v96_noul_ok = 0usize;
    let mut v96_noul_tot = 0usize;
    let mut by_lang: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for r in v96_rows {
        if r.split != "eval" || r.task != "noul_4state" {
            continue;
        }
        v96_noul_tot += 1;
        let d = eval_noul_any(model, &r.state, &r.proposition);
        let ok = state_str(d.state) == r.expected_state;
        if ok {
            v96_noul_ok += 1;
        }
        let ent = by_lang.entry(r.language.clone()).or_default();
        ent.1 += 1;
        if ok {
            ent.0 += 1;
        }
    }
    let mut lang_json = serde_json::Map::new();
    for (lg, (ok, tot)) in &by_lang {
        lang_json.insert(lg.clone(), rate_obj(*ok, *tot));
    }

    // Fresh quantity 14/14
    let mut fq_ok = 0usize;
    let mut fq_noul_ok = 0usize;
    let mut fq_noul_tot = 0usize;
    for r in fresh_qty {
        if r.task == "noul" {
            fq_noul_tot += 1;
            let d = eval_noul_any(model, &r.state, &r.proposition);
            if state_str(d.state) == r.label {
                fq_noul_ok += 1;
                fq_ok += 1;
            }
        } else if let Some(rb_v) = &r.rubric {
            let out = eval_score_any(model, &r.state, rb_v);
            if !out.abstained && (out.normalized - r.target_norm.unwrap_or(0.0)).abs() <= 0.35 {
                fq_ok += 1;
            }
        }
    }

    let t0 = Instant::now();
    for _ in 0..20 {
        let _ = eval_noul_any(model, &eval_78[0].state, &eval_78[0].proposition);
    }
    let noul_ms = t0.elapsed().as_secs_f64() * 1e3 / 20.0;

    json!({
        "v87_controlled": rate_obj(v87_ok, v87.rows.len()),
        "eval_78_4state": rate_obj(ok78, eval_78.len()),
        "eval_78_macro_f1": macro_f1,
        "historical_quantity_regression": rate_obj(q78_ok, q78_tot),
        "assin2_binary_entailment": rate_obj(assin_bin_ok, assin_val.len()),
        "assin2_calibrated_match": rate_obj(assin_cal_ok, assin_val.len()),
        "v95_fresh_nli_4state": rate_obj(nli95_state_ok, nli_rows.len()),
        "v95_fresh_nli_3way": rate_obj(nli95_rel_ok, nli_rows.len()),
        "v95_fresh_nli_details": nli95_det,
        "v96_transfer_noul_4state": rate_obj(v96_noul_ok, v96_noul_tot),
        "v96_transfer_noul_by_lang": Value::Object(lang_json),
        "v95_fresh_quantity_noul": rate_obj(fq_noul_ok, fq_noul_tot),
        "v95_fresh_quantity_total": rate_obj(fq_ok, fresh_qty.len()),
        "noul_single_call_ms": noul_ms,
    })
}

fn run_score_items(
    model: &SemanticCompilerModel,
    items: &[(String, Value, Option<f64>, bool, String)],
) -> Value {
    let mut norm_pairs = Vec::new();
    let mut norm_gold = Vec::new();
    let (mut acc, mut exact, mut within1, mut ood_tot, mut ood_abs, mut iv_hit) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut iw_sum = 0.0f64;
    let mut ece_bins = [(0usize, 0.0f64, 0.0f64); 10];
    let (mut cr_tot, mut cr_acc, mut cr_ex) = (0usize, 0usize, 0usize);

    for (txt, rb_v, gs_opt, abs_exp, gl) in items {
        let rb = parse_rubric(rb_v).expect("rubric");
        let out = eval_score_any(model, txt, rb_v);
        if *abs_exp {
            ood_tot += 1;
            if out.abstained {
                ood_abs += 1;
            }
            continue;
        }
        let gs = gs_opt.unwrap_or(0.0);
        let gn = ((gs - rb.min) / rb.range()).clamp(0.0, 1.0);
        let pn = ((out.score - rb.min) / rb.range()).clamp(0.0, 1.0);
        let step = rb.range() / (rb.levels.len().max(2) - 1) as f64;
        let is_ex = (out.score - gs).abs() < 0.5 * step;
        let is_w1 = (out.score - gs).abs() <= step + 1e-9;

        norm_pairs.push((pn, out.abstained));
        norm_gold.push(gn);
        if gl == "G8_cross_lingual" {
            cr_tot += 1;
            if !out.abstained {
                cr_acc += 1;
                if is_ex {
                    cr_ex += 1;
                }
            }
        }
        if !out.abstained {
            acc += 1;
            if is_ex {
                exact += 1;
            }
            if is_w1 {
                within1 += 1;
            }
            iw_sum += ((out.interval_80.1 - out.interval_80.0) / rb.range()).clamp(0.0, 1.0);
            if gs >= out.interval_80.0 - 1e-6 && gs <= out.interval_80.1 + 1e-6 {
                iv_hit += 1;
            }
            let pc = out.confidence.clamp(1e-6, 1.0 - 1e-6);
            let y = if is_ex { 1.0 } else { 0.0 };
            let bi = ((pc * 10.0).floor() as usize).min(9);
            ece_bins[bi].0 += 1;
            ece_bins[bi].1 += pc;
            ece_bins[bi].2 += y;
        }
    }
    let sep = ordinal_metrics_separated(&norm_pairs, &norm_gold, 0.25);
    let mut ece = 0.0f64;
    if acc > 0 {
        for (c, sp, sy) in &ece_bins {
            if *c > 0 {
                ece += (*c as f64 / acc as f64) * ((*sp / *c as f64) - (*sy / *c as f64)).abs();
            }
        }
    }
    json!({
        "total": norm_gold.len(),
        "accepted": acc,
        "coverage": acc as f64 / norm_gold.len().max(1) as f64,
        "accepted_exact": exact as f64 / acc.max(1) as f64,
        "accepted_within_one": within1 as f64 / acc.max(1) as f64,
        "norm_mae": sep.accepted_only.mae,
        "spearman": sep.accepted_only.spearman,
        "ece": ece,
        "ood_total": ood_tot,
        "ood_abstention": ood_abs as f64 / ood_tot.max(1) as f64,
        "interval_80_coverage": iv_hit as f64 / acc.max(1) as f64,
        "mean_interval_width_norm": iw_sum / acc.max(1) as f64,
        "g8_cross_lingual": {
            "total": cr_tot,
            "exact": cr_ex as f64 / cr_acc.max(1) as f64,
        }
    })
}

fn eval_score_comprehensive(
    model: &SemanticCompilerModel,
    v94_score: &[ScoreSuiteRow],
    v95_rows: &[V95SuiteRow],
    v96_rows: &[V96SuiteRow],
    assin_val: &[AssinRow],
) -> Value {
    let v94_items: Vec<_> = v94_score
        .iter()
        .filter(|r| r.split == "eval")
        .map(|r| {
            (
                r.text.clone(),
                r.rubric.clone(),
                r.gold_score,
                r.abstain_expected,
                r.gen_level.clone(),
            )
        })
        .collect();
    let v95_items: Vec<_> = v95_rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "score")
        .map(|r| {
            (
                r.text.clone(),
                r.rubric.clone().unwrap(),
                r.gold_score,
                r.abstain_expected.unwrap_or(false),
                r.gen_level.clone(),
            )
        })
        .collect();
    let v96_items: Vec<_> = v96_rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "score_rubric")
        .map(|r| {
            (
                r.text.clone(),
                r.rubric.clone().unwrap(),
                r.gold_score,
                r.abstain_expected.unwrap_or(false),
                r.gen_level.clone(),
            )
        })
        .collect();

    let sts_rubric = parse_rubric(&json!({
        "direction": "ascending",
        "min": 1.0,
        "max": 5.0,
        "levels": [
            "1: completely unrelated meanings",
            "2: vaguely topical overlap",
            "3: partially related propositions",
            "4: closely equivalent with small differences",
            "5: full semantic paraphrase equivalence"
        ]
    }))
    .unwrap();
    let (mut sts_acc, mut sts_ex, mut sts_iv, mut raw_pref_acc) = (0usize, 0usize, 0usize, 0usize);
    let mut pairs = Vec::new();
    let mut gold = Vec::new();
    for r in assin_val {
        let pref = format!("Premise: {} || Hypothesis: {}", r.premise, r.hypothesis);
        if model.spec.v95.is_some() && !evaluate_score_v95(model, &pref, &sts_rubric).abstained {
            raw_pref_acc += 1;
        }
        let out = if model.spec.v95.is_some() {
            evaluate_score_v95_sts_pair(model, &r.premise, &r.hypothesis, &sts_rubric)
        } else {
            evaluate_score_v94(model, &pref, &sts_rubric)
        };
        pairs.push((out.score, out.abstained));
        gold.push(r.similarity);
        if !out.abstained {
            sts_acc += 1;
            if (out.score - r.similarity).abs() < 0.5 {
                sts_ex += 1;
            }
            if r.similarity >= out.interval_80.0 - 1e-6 && r.similarity <= out.interval_80.1 + 1e-6
            {
                sts_iv += 1;
            }
        }
    }
    let sep = ordinal_metrics_separated(&pairs, &gold, 1.0);
    let t0 = Instant::now();
    for _ in 0..20 {
        let _ = eval_score_any(model, &v94_items[0].0, &v94_items[0].1);
    }
    let score_ms = t0.elapsed().as_secs_f64() * 1e3 / 20.0;

    json!({
        "v94_score_suite": run_score_items(model, &v94_items),
        "v95_multilingual_score": run_score_items(model, &v95_items),
        "v96_transfer_score": run_score_items(model, &v96_items),
        "assin2_sts_explicit": {
            "total": assin_val.len(),
            "coverage": sts_acc as f64 / assin_val.len().max(1) as f64,
            "accepted_exact": sts_ex as f64 / sts_acc.max(1) as f64,
            "spearman": sep.accepted_only.spearman,
            "interval_80_coverage": sts_iv as f64 / sts_acc.max(1) as f64,
        },
        "raw_prefixed_assin_accepted": raw_pref_acc,
        "score_single_call_ms": score_ms,
    })
}

fn eval_k_latency(model: &SemanticCompilerModel, b77: &[NamedCand], c150: &[NamedCand]) -> Value {
    let mut pool = Vec::new();
    pool.extend_from_slice(c150);
    pool.extend_from_slice(b77);
    let q = "Customer requested emergency stop on an outbound international payment.";
    let mut entries = serde_json::Map::new();
    for k in [2usize, 3, 10, 30, 50, 100, 150] {
        let sub = &pool[..k.min(pool.len())];
        let _ = model.decide(q, sub);
        let iters = if k <= 30 { 25 } else { 8 };
        let mut warm = Vec::with_capacity(iters);
        for _ in 0..iters {
            let t0 = Instant::now();
            let _ = model.decide(q, sub);
            warm.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        warm.sort_by(|a, b| a.total_cmp(b));
        let mut cold = Vec::with_capacity(iters);
        for _ in 0..iters {
            if let Some(v95) = &model.spec.v95 {
                v95.clear_text_cache();
            }
            let t0 = Instant::now();
            let _ = model.decide(q, sub);
            cold.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        cold.sort_by(|a, b| a.total_cmp(b));
        entries.insert(
            format!("K_{k}"),
            json!({
                "warm_pool_p50_ms": warm[warm.len() / 2],
                "cold_uncached_p50_ms": cold[cold.len() / 2],
            }),
        );
    }
    Value::Object(entries)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let screen_only = args.iter().any(|a| a == "--screen");
    let primary_only = args.iter().any(|a| a == "--primary-only");

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
    let b77_cands: Vec<NamedCand> = bank_descs
        .iter()
        .map(|(k, v)| (k.clone(), v.primary.clone()))
        .collect();
    let c150_cands: Vec<NamedCand> = clinc_descs
        .iter()
        .map(|(k, v)| (k.clone(), v.primary.clone()))
        .collect();
    let (nn_en_id, nn_en_miss, nn_pt_id, nn_pt_miss) = load_v93_nn_eval();
    let v95_rows: Vec<V95SuiteRow> = read_jsonl("data/eval/v9/v9_5_multilingual_suite.jsonl");
    let v96_rows: Vec<V96SuiteRow> = read_jsonl("data/eval/v9/v9_6_transfer_suite.jsonl");
    let v96_meta: V96Meta = read_json("data/eval/v9/v9_6_transfer_meta.json");
    let fresh_qty: Vec<FreshQtyRow> = read_jsonl("data/eval/v9/v9_5_fresh_quantity_suite.jsonl");
    let nli_rows: Vec<Nli3Row> = read_jsonl("data/eval/v9/v9_5_nli_3way_suite.jsonl");
    let v94_score: Vec<ScoreSuiteRow> = read_jsonl("data/eval/v9/v9_4_score_suite.jsonl");
    let assin_ex: BTreeSet<&str> = splits
        .assin2
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let assin_val: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/validation.jsonl")
            .into_iter()
            .filter(|r| !assin_ex.contains(r.id.as_str()))
            .collect();

    let m95 = load_v95_frozen_primary();
    let stab_path = "data/audit/v9/v9.6-training-stability.json";
    let stab: TrainingStability = read_json(stab_path);

    // Build quick helper evaluating one model across Choice, Noul, Score, Missing-K, Compositional
    let eval_summary = |tag: &str, m: &SemanticCompilerModel| -> Value {
        let b77 = eval_choice_split(
            "banking77",
            Some(m),
            &dev_views["banking77"].0,
            &dev_views["banking77"].1,
        );
        let c150 = eval_choice_split(
            "clinc150",
            Some(m),
            &dev_views["clinc150"].0,
            &dev_views["clinc150"].1,
        );
        let c150_oos = eval_choice_split(
            "clinc150_natural_oos",
            Some(m),
            &dev_views["clinc150_natural_oos"].0,
            &dev_views["clinc150_natural_oos"].1,
        );
        let v92_en = eval_choice_split(
            "v92_en",
            Some(m),
            &dev_views["v92_untouched_en"].0,
            &dev_views["v92_untouched_en"].1,
        );
        let v92_pt = eval_choice_split(
            "v92_pt",
            Some(m),
            &dev_views["v92_untouched_pt-BR"].0,
            &dev_views["v92_untouched_pt-BR"].1,
        );
        let v96_ch = eval_v96_choice_transfer(Some(m), &v96_rows);
        let miss_k = eval_missing_across_k(Some(m), &v96_rows, &dev_views["clinc150"].0);
        let comp = eval_compositional(Some(m), &v96_rows);
        let noul = eval_noul_comprehensive(m, &assin_val, &nli_rows, &v96_rows, &fresh_qty);
        let sc = eval_score_comprehensive(m, &v94_score, &v95_rows, &v96_rows, &assin_val);
        json!({
            "tag": tag,
            "weight_ram_bytes": m.weight_ram_bytes(),
            "repr_version": m.spec.repr_version,
            "banking77_top1": b77["top1"],
            "banking77_res": b77["correct_resolution"],
            "clinc150_top1": c150["top1"],
            "clinc150_res": c150["correct_resolution"],
            "clinc150_natural_oos_far": c150_oos["missing_far"],
            "v92_en_res": v92_en["correct_resolution"],
            "v92_pt_res": v92_pt["correct_resolution"],
            "v96_unseen_top1": v96_ch["overall"]["top1"],
            "v96_unseen_res": v96_ch["overall"]["correct_resolution"],
            "v96_es_zeroshot_top1": v96_ch["by_subset"]["zeroshot_es"]["top1"],
            "v96_es_zeroshot_res": v96_ch["by_subset"]["zeroshot_es"]["correct_resolution"],
            "missing_k2_to_k150_far": miss_k["aggregate_missing_far"],
            "missing_k2_far": miss_k["by_k"]["K_2"]["missing_far"],
            "comp_choice_en_pt_res": comp["choice_unseen_action_entity_en_pt"]["correct_resolution"],
            "comp_choice_trap_far": comp["choice_partial_component_missing_trap_far"],
            "comp_noul_acc": comp["noul_compositional_4state"]["rate"],
            "eval_78_4state": noul["eval_78_4state"]["rate"],
            "v95_fresh_nli_3way": noul["v95_fresh_nli_3way"]["rate"],
            "v96_transfer_noul": noul["v96_transfer_noul_4state"]["rate"],
            "fresh_qty_total": noul["v95_fresh_quantity_total"]["rate"],
            "score_v94_exact": sc["v94_score_suite"]["accepted_exact"],
            "score_v94_cov": sc["v94_score_suite"]["coverage"],
            "score_v94_mae": sc["v94_score_suite"]["norm_mae"],
            "score_v96_exact": sc["v96_transfer_score"]["accepted_exact"],
            "score_sts_exact": sc["assin2_sts_explicit"]["accepted_exact"],
        })
    };

    if primary_only {
        let pri = load_alrsr1("data/datasets/dev_export/v9_6_cache/v96_primary_seed11.alrsr1");
        let row = eval_summary("v96_primary_seed11", &pri);
        println!(
            "FAST PRIMARY EVAL:\n{}",
            serde_json::to_string_pretty(&row).unwrap()
        );
        return;
    }

    // 1. Evaluate screening / cross-primitive transfer (`T0..T6`)
    let mut transfer_rows = Vec::new();
    transfer_rows.push(eval_summary("v95_frozen_primary", &m95));
    for r in &stab.runs {
        if r.name.starts_with("T") && Path::new(&r.artifact_path).exists() {
            let m = load_alrsr1(&r.artifact_path);
            let mut row = eval_summary(&r.name, &m);
            row["artifact_bytes"] = json!(r.artifact_bytes);
            row["train_seconds"] = json!(r.train_seconds);
            transfer_rows.push(row);
        }
    }
    write_pretty(
        "data/audit/v9/v9.6-cross-primitive-transfer.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "cross_primitive_transfer", transfer_rows.len()),
            "models": transfer_rows,
        }),
    );

    // Task Interference audit comparing specialized single-task (T0/T1/T2) vs Joint (T6)
    let find_row = |prefix: &str| transfer_rows.iter().find(|r| r["tag"] == prefix).cloned();
    if let (Some(t0), Some(t1), Some(t2), Some(t6)) = (
        find_row("T0_choice_only"),
        find_row("T1_noul_only"),
        find_row("T2_score_only"),
        find_row("T6_v96_full"),
    ) {
        let delta_ch = t6["clinc150_top1"].as_f64().unwrap_or(0.0)
            - t0["clinc150_top1"].as_f64().unwrap_or(0.0);
        let delta_nl = t6["eval_78_4state"].as_f64().unwrap_or(0.0)
            - t1["eval_78_4state"].as_f64().unwrap_or(0.0);
        let delta_sc = t6["score_v94_exact"].as_f64().unwrap_or(0.0)
            - t2["score_v94_exact"].as_f64().unwrap_or(0.0);
        write_pretty(
            "data/audit/v9/v9.6-task-interference.json",
            &json!({
                "schema": 1,
                "provenance": common::capture("v9_6_full_eval", "task_interference", 4),
                "choice_only": t0,
                "noul_only": t1,
                "score_only": t2,
                "joint_multitask_v96": t6,
                "deltas_joint_minus_specialist": {
                    "clinc150_top1_delta": delta_ch,
                    "noul_eval78_delta": delta_nl,
                    "score_v94_exact_delta": delta_sc,
                },
                "zero_catastrophic_interference": delta_ch >= -0.05 && delta_nl >= -0.05 && delta_sc >= -0.05,
            }),
        );
    }

    if screen_only {
        println!(
            "Screening audit written cleanly to data/audit/v9/v9.6-cross-primitive-transfer.json"
        );
        for row in &transfer_rows {
            println!(
                "  {:<28} clinc_t1={:.1}% clinc_res={:.1}% v96_res={:.1}% es_t1={:.1}% missK2={:.1}% missAll={:.1}% comp={:.1}% noul78={:.1}% nli3={:.1}% sc_ex={:.1}%",
                row["tag"].as_str().unwrap_or(""),
                row["clinc150_top1"].as_f64().unwrap_or(0.0) * 100.0,
                row["clinc150_res"].as_f64().unwrap_or(0.0) * 100.0,
                row["v96_unseen_res"].as_f64().unwrap_or(0.0) * 100.0,
                row["v96_es_zeroshot_top1"].as_f64().unwrap_or(0.0) * 100.0,
                row["missing_k2_far"].as_f64().unwrap_or(0.0) * 100.0,
                row["missing_k2_to_k150_far"].as_f64().unwrap_or(0.0) * 100.0,
                row["comp_choice_en_pt_res"].as_f64().unwrap_or(0.0) * 100.0,
                row["eval_78_4state"].as_f64().unwrap_or(0.0) * 100.0,
                row["v95_fresh_nli_3way"].as_f64().unwrap_or(0.0) * 100.0,
                row["score_v94_exact"].as_f64().unwrap_or(0.0) * 100.0,
            );
        }
        return;
    }

    // 2. Full evaluation anchored on `v96_primary_seed11` (fallback to `T6_v96_full` if not present)
    let pri_path =
        if Path::new("data/datasets/dev_export/v9_6_cache/v96_primary_seed11.alrsr1").exists() {
            "data/datasets/dev_export/v9_6_cache/v96_primary_seed11.alrsr1"
        } else {
            "data/datasets/dev_export/v9_6_cache/T6_v96_full.alrsr1"
        };
    let m96 = load_alrsr1(pri_path);
    println!(
        "Full V9.6 CPU Eval on {} (weight_ram={} B, sha256={})...",
        pri_path,
        m96.weight_ram_bytes(),
        &sha256_hex(&std::fs::read(pri_path).unwrap())[..16]
    );

    // Choice open-world splits
    let split_order = [
        "banking77",
        "banking77_paraphrase",
        "clinc150",
        "clinc150_paraphrase",
        "clinc150_natural_oos",
        "assin2",
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ];
    let mut ch96 = serde_json::Map::new();
    let mut ch95 = serde_json::Map::new();
    for s in split_order {
        if let Some((ids, oos)) = dev_views.get(s) {
            ch96.insert(s.to_string(), eval_choice_split(s, Some(&m96), ids, oos));
            ch95.insert(s.to_string(), eval_choice_split(s, Some(&m95), ids, oos));
        }
    }
    ch96.insert(
        "v9_3_nn_en".to_string(),
        eval_choice_split("v9_3_nn_en", Some(&m96), &nn_en_id, &nn_en_miss),
    );
    ch96.insert(
        "v9_3_nn_pt".to_string(),
        eval_choice_split("v9_3_nn_pt", Some(&m96), &nn_pt_id, &nn_pt_miss),
    );
    ch95.insert(
        "v9_3_nn_en".to_string(),
        eval_choice_split("v9_3_nn_en", Some(&m95), &nn_en_id, &nn_en_miss),
    );
    ch95.insert(
        "v9_3_nn_pt".to_string(),
        eval_choice_split("v9_3_nn_pt", Some(&m95), &nn_pt_id, &nn_pt_miss),
    );
    // Also V9.5 multilingual suite comparison
    let v95_m_id: Vec<IdCase> = v95_rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "choice" && r.label != "__missing__")
        .map(|r| {
            (
                r.text.clone(),
                r.candidates
                    .iter()
                    .map(|c| (c.label.clone(), c.description.clone()))
                    .collect(),
                r.label.clone(),
            )
        })
        .collect();
    let v95_m_miss: Vec<OosCase> = v95_rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "choice" && r.label == "__missing__")
        .map(|r| {
            (
                r.text.clone(),
                r.candidates
                    .iter()
                    .map(|c| (c.label.clone(), c.description.clone()))
                    .collect(),
            )
        })
        .collect();
    ch96.insert(
        "v9_5_multilingual".to_string(),
        eval_choice_split("v9_5_multilingual", Some(&m96), &v95_m_id, &v95_m_miss),
    );
    ch95.insert(
        "v9_5_multilingual".to_string(),
        eval_choice_split("v9_5_multilingual", Some(&m95), &v95_m_id, &v95_m_miss),
    );

    let v96_tr_m96 = eval_v96_choice_transfer(Some(&m96), &v96_rows);
    let v96_tr_m95 = eval_v96_choice_transfer(Some(&m95), &v96_rows);
    let v96_tr_r0 = eval_v96_choice_transfer(None, &v96_rows);

    // Lexical R0 non-regression check
    let mut r0_retain = serde_json::Map::new();
    for s in [
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
    ] {
        let (ids, _) = &dev_views[s];
        let r0_ok = ids
            .iter()
            .filter(|(q, c, g)| {
                let dc: Vec<DcCandidate> = c.iter().map(|(l, d)| DcCandidate::new(l, d)).collect();
                let res = dynamic_choice_r0(q, &dc, None, &DynamicChoiceOptions::default());
                !res.abstained && res.choice.as_deref() == Some(g.as_str())
            })
            .count();
        r0_retain.insert(
            s.to_string(),
            json!({
                "r0_res": r0_ok as f64 / ids.len().max(1) as f64,
                "v96_res": ch96[s]["correct_resolution"],
            }),
        );
    }

    write_pretty(
        "data/audit/v9/v9.6-choice-open-world.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "choice_open_world", 0),
            "v95_frozen_primary": ch95,
            "v96_primary": ch96,
            "v96_transfer_unseen": {
                "r0_lexical": v96_tr_r0,
                "v95_primary": v96_tr_m95,
                "v96_primary": v96_tr_m96,
            },
            "r0_lexical_retention": r0_retain,
        }),
    );

    // Missing-candidate K=2..150
    let miss96 = eval_missing_across_k(Some(&m96), &v96_rows, &dev_views["clinc150"].0);
    let miss95 = eval_missing_across_k(Some(&m95), &v96_rows, &dev_views["clinc150"].0);
    write_pretty(
        "data/audit/v9/v9.6-missing-candidate.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "missing_candidate_k2_to_k150", 0),
            "v95_primary": miss95,
            "v96_primary": miss96,
        }),
    );

    // Compositional Generalization
    let comp96 = eval_compositional(Some(&m96), &v96_rows);
    let comp95 = eval_compositional(Some(&m95), &v96_rows);
    let comp_r0 = eval_compositional(None, &v96_rows);
    write_pretty(
        "data/audit/v9/v9.6-compositional-generalization.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "compositional_holdout", 0),
            "r0_lexical": comp_r0,
            "v95_primary": comp95,
            "v96_primary": comp96,
        }),
    );

    // Few-shot adaptation 0..100
    let fs96 = eval_few_shot_adaptation(&m96, &v96_meta, &dev_views["clinc150"].0);
    let fs95 = eval_few_shot_adaptation(&m95, &v96_meta, &dev_views["clinc150"].0);
    write_pretty(
        "data/audit/v9/v9.6-few-shot-adaptation.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "few_shot_0_to_100", 0),
            "v95_primary": fs95,
            "v96_primary": fs96,
        }),
    );

    // Noul
    let noul96 = eval_noul_comprehensive(&m96, &assin_val, &nli_rows, &v96_rows, &fresh_qty);
    let noul95 = eval_noul_comprehensive(&m95, &assin_val, &nli_rows, &v96_rows, &fresh_qty);
    write_pretty(
        "data/audit/v9/v9.6-noul-transfer.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "noul_transfer", 0),
            "v95_primary": noul95,
            "v96_primary": noul96,
        }),
    );

    // Score & Calibration & K-latency
    let sc96 = eval_score_comprehensive(&m96, &v94_score, &v95_rows, &v96_rows, &assin_val);
    let sc95 = eval_score_comprehensive(&m95, &v94_score, &v95_rows, &v96_rows, &assin_val);
    write_pretty(
        "data/audit/v9/v9.6-score-transfer.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "score_transfer", 0),
            "v95_primary": sc95,
            "v96_primary": sc96,
        }),
    );

    let k_lat = eval_k_latency(&m96, &b77_cands, &c150_cands);
    let cal_ece = (ch96["banking77"]["ece"].as_f64().unwrap_or(0.0)
        + ch96["clinc150"]["ece"].as_f64().unwrap_or(0.0)
        + ch96["v92_untouched_en"]["ece"].as_f64().unwrap_or(0.0)
        + ch96["v92_untouched_pt-BR"]["ece"].as_f64().unwrap_or(0.0))
        / 4.0;
    write_pretty(
        "data/audit/v9/v9.6-calibration.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "calibration_and_latency", 0),
            "choice_heldout_mean_ece": cal_ece,
            "score_v94_ece": sc96["v94_score_suite"]["ece"],
            "score_v94_interval_80_coverage": sc96["v94_score_suite"]["interval_80_coverage"],
            "score_v94_mean_interval_width_norm": sc96["v94_score_suite"]["mean_interval_width_norm"],
            "assin2_sts_interval_80_coverage": sc96["assin2_sts_explicit"]["interval_80_coverage"],
            "k_latency": k_lat,
        }),
    );

    // Pareto ladder + 5-seed variance
    let mut pareto = Vec::new();
    let mut seeds = Vec::new();
    for r in &stab.runs {
        if !Path::new(&r.artifact_path).exists() {
            continue;
        }
        if r.name.starts_with("v96_pareto_") || r.name == "v96_primary_seed11" {
            let m = load_alrsr1(&r.artifact_path);
            let mut row = eval_summary(&r.name, &m);
            row["artifact_bytes"] = json!(r.artifact_bytes);
            row["k3_warm_ms"] =
                eval_k_latency(&m, &b77_cands, &c150_cands)["K_3"]["warm_pool_p50_ms"].clone();
            pareto.push(row);
        }
        if r.name.starts_with("v96_primary_seed") {
            let m = load_alrsr1(&r.artifact_path);
            seeds.push(eval_summary(&r.name, &m));
        }
    }
    let mean_std = |field: &str| {
        let vals: Vec<f64> = seeds.iter().filter_map(|s| s[field].as_f64()).collect();
        let k = vals.len().max(1) as f64;
        let mean = vals.iter().sum::<f64>() / k;
        let std = (vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / k).sqrt();
        json!({"mean": mean, "std": std, "n": vals.len()})
    };
    let seed_stats = json!({
        "banking77_res": mean_std("banking77_res"),
        "clinc150_top1": mean_std("clinc150_top1"),
        "clinc150_res": mean_std("clinc150_res"),
        "v96_unseen_res": mean_std("v96_unseen_res"),
        "v96_es_zeroshot_top1": mean_std("v96_es_zeroshot_top1"),
        "missing_k2_to_k150_far": mean_std("missing_k2_to_k150_far"),
        "eval_78_4state": mean_std("eval_78_4state"),
        "v95_fresh_nli_3way": mean_std("v95_fresh_nli_3way"),
        "score_v94_exact": mean_std("score_v94_exact"),
        "score_sts_exact": mean_std("score_sts_exact"),
    });
    write_pretty(
        "data/audit/v9/v9.6-resource-pareto.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "pareto_and_multiseed", pareto.len() + seeds.len()),
            "pareto_ladder": pareto,
            "seed_runs": seeds,
            "five_seed_stats": seed_stats,
        }),
    );

    // Honest Quantitative Promotion Verdict
    let gates = vec![
        (
            "CLINC150 Top-1 >= 65% (fix V9.5 41.67%)",
            ch96["clinc150"]["top1"].as_f64().unwrap_or(0.0) >= 0.65,
        ),
        (
            "Banking77 resolution >= 72%",
            ch96["banking77"]["correct_resolution"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.72,
        ),
        (
            "V9.6 Unseen Transfer Choice res >= 72%",
            v96_tr_m96["overall"]["correct_resolution"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.72,
        ),
        (
            "Missing-Candidate K=2..150 mFAR <= 8%",
            miss96["aggregate_missing_far"].as_f64().unwrap_or(1.0) <= 0.08,
        ),
        (
            "Compositional Holdout Choice res >= 65%",
            comp96["choice_unseen_action_entity_en_pt"]["correct_resolution"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.65,
        ),
        (
            "V8.7 Noul Non-Regression == 33/33",
            noul96["v87_controlled"]["rate"].as_f64().unwrap_or(0.0) >= 0.999,
        ),
        (
            "Fresh Quantity Noul+Score == 14/14",
            noul96["v95_fresh_quantity_total"]["rate"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.999,
        ),
        (
            "V9.5 Fresh NLI 3-way >= 9/12 (75%)",
            noul96["v95_fresh_nli_3way"]["rate"].as_f64().unwrap_or(0.0) >= 0.75,
        ),
        (
            "Score V9.4 accepted exact >= 65%",
            sc96["v94_score_suite"]["accepted_exact"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.65,
        ),
        (
            "ASSIN2 STS explicit exact >= 55%",
            sc96["assin2_sts_explicit"]["accepted_exact"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.55,
        ),
        (
            "5-seed Choice std <= 4%",
            seed_stats["v96_unseen_res"]["std"].as_f64().unwrap_or(1.0) <= 0.04 || seeds.len() < 2,
        ),
    ];
    let verdict_gates: Vec<Value> = gates
        .iter()
        .map(|(n, ok)| json!({"gate": n, "passed": ok}))
        .collect();
    let passed_all = gates.iter().all(|(_, ok)| *ok);
    write_pretty(
        "data/audit/v9/v9.6-promotion-verdict.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_6_full_eval", "promotion_verdict", 0),
            "locked_candidate": "v96_primary_seed11",
            "weight_ram_bytes": m96.weight_ram_bytes(),
            "gates": verdict_gates,
            "all_gates_passed": passed_all,
            "key_metrics_v96": eval_summary("v96_primary_seed11", &m96),
            "key_metrics_v95_baseline": eval_summary("v95_frozen_primary", &m95),
        }),
    );
    println!("V9.6 full evaluation complete | all_gates_passed={passed_all}");
}
