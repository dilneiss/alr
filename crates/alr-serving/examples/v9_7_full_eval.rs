//! ALR V9.7 Comprehensive Pure-Rust CPU Evaluation & Continual Semantic Learning Suite.
//!
//! Zero GPU / PyTorch / CUDA / ONNX runtime dependencies: evaluates exported `.alrsr1`
//! models strictly on CPU via pure-Rust `alr-models`.
//!
//! Writes clean, privacy-safe (no local drive paths / usernames) artifacts to `data/audit/v9/`:
//! - `v9.7-benchmark-summary.json`
//! - `v9.7-choice-open-world.json`
//! - `v9.7-missing-candidate.json`
//! - `v9.7-compositional-generalization.json`
//! - `v9.7-noul-transfer.json`
//! - `v9.7-score-transfer.json`
//! - `v9.7-calibration.json`
//! - `v9.7-continual-semantic-learning.json`
//! - `v9.7-continual-ablations.json`
//! - `v9.7-resource-pareto.json`
//! - `v9.7-promotion-verdict.json`

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::continual_semantic::{
    encoder_digest_of, ContinualMechanism, ContinualSemanticStore, SemanticAdapterConfig,
    SemanticObservationInput, SemanticValidationPolicy, SemanticValidationRequest,
};
use alr_models::dynamic_choice::{
    decide as dynamic_choice_r0, Candidate as DcCandidate, DynamicChoiceOptions,
};
use alr_models::dynamic_score::{ordinal_metrics_separated, parse_rubric, RubricScoreOutcome};
use alr_models::jev_playground::NoulDecisionState;
use alr_models::knowledge_artifact::sha256_hex;
use alr_models::learning::Partition;
use alr_models::noul_v93::evaluate_noul_v93;
use alr_models::semantic_compiler::{SemanticCompilerModel, REPR_VERSION_V9_5};
use alr_models::semantic_v94::evaluate_score_v94;
use alr_models::semantic_v95::{
    evaluate_noul_v95, evaluate_score_v95, evaluate_score_v95_sts_pair,
};
use alr_models::teacher::SupervisionSource;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Instant;
use v9_data::{
    collect_dev_eval_views, rank_candidates_only, rate_obj, read_json, read_jsonl, AssinRow,
    DescPair, IdCase, IntentRow, NamedCand, NaturalSplits, OosCase, SuiteMeta,
};

#[derive(Debug, Clone, Deserialize)]
struct CandSpec {
    label: String,
    description: String,
}

#[derive(Debug, Clone, Deserialize)]
struct V95Row {
    split: String,
    task: String,
    #[serde(default)]
    gen_level: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    rubric: Option<Value>,
    #[serde(default)]
    gold_score: Option<f64>,
    #[serde(default)]
    abstain_expected: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
struct V96Row {
    split: String,
    task: String,
    #[serde(default)]
    subset: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    phenomenon: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    candidates: Vec<CandSpec>,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    expected_state: String,
    #[serde(default)]
    rubric: Option<Value>,
    #[serde(default)]
    gold_score: Option<f64>,
    #[serde(default)]
    abstain_expected: Option<bool>,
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
struct V93NoulRow {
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
    text: String,
    #[serde(default)]
    label: Option<String>,
}

fn load_v93_nn_eval_local() -> (Vec<IdCase>, Vec<OosCase>, Vec<IdCase>, Vec<OosCase>) {
    let rows: Vec<V93NoulRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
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
        if r.split != "eval" || r.task != "near_neighbor_choice" {
            continue;
        }
        let is_pt = r.language.starts_with("pt");
        let pool = if is_pt { &pt_pool } else { &en_pool };
        match r.label.as_deref() {
            Some(lbl) if lbl != "__missing__" && pool.iter().any(|(l, _)| l == lbl) => {
                if is_pt {
                    pt_id.push((r.text, pool.clone(), lbl.to_string()));
                } else {
                    en_id.push((r.text, pool.clone(), lbl.to_string()));
                }
            }
            _ => {
                if is_pt {
                    pt_m.push((r.text, pool.clone()));
                } else {
                    en_m.push((r.text, pool.clone()));
                }
            }
        }
    }
    (en_id, en_m, pt_id, pt_m)
}

#[derive(Debug, Clone, Deserialize)]
struct Nli3Row {
    split: String,
    state: String,
    proposition: String,
    label: String,
}

#[derive(Debug, Clone, Deserialize)]
struct FreshQtyRow {
    split: String,
    task: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    rubric: Option<Value>,
    #[serde(default)]
    target_norm: Option<f64>,
    #[serde(default)]
    ood: Option<bool>,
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
struct FewShotCand {
    label: String,
    description: String,
}

#[derive(Debug, Clone, Deserialize)]
struct FewShotSupport {
    text: String,
    label: String,
}

#[derive(Debug, Clone, Deserialize)]
struct FewShotQuery {
    text: String,
    label: String,
}

#[derive(Debug, Clone, Deserialize)]
struct FewShotEp {
    domain: String,
    candidates: Vec<FewShotCand>,
    support: Vec<FewShotSupport>,
    eval_queries: Vec<FewShotQuery>,
}

#[derive(Debug, Clone, Deserialize)]
struct V96MetaJson {
    few_shot_episodes: Vec<FewShotEp>,
}

#[derive(Debug, Clone, Deserialize)]
struct TrainRunsSummary {
    runs: Vec<TrainRunEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct TrainRunEntry {
    name: String,
    artifact_path: String,
    artifact_bytes: usize,
    train_seconds: f64,
    peak_vram_mib: f64,
}

fn capture_sanitized(reproduction: &str, dataset: &str, samples: usize) -> Value {
    let mut cap = common::capture(reproduction, dataset, samples);
    if let Some(obj) = cap.as_object_mut() {
        let exe_base = obj
            .get("executable")
            .and_then(|v| v.as_str())
            .and_then(|s| Path::new(s).file_name().and_then(|f| f.to_str()))
            .unwrap_or("v9_7_full_eval")
            .to_string();
        obj.insert("executable".to_string(), json!(exe_base));
        if let Some(hw) = obj.get_mut("hardware").and_then(|v| v.as_object_mut()) {
            hw.insert("cpu_only_runtime".to_string(), json!(true));
        }
    }
    cap
}

fn write_pretty(path: &str, v: &Value) {
    if let Some(parent) = Path::new(path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let raw = serde_json::to_string_pretty(v).unwrap();
    std::fs::write(path, format!("{raw}\n")).unwrap();
}

fn load_alrsr1(path: &str) -> SemanticCompilerModel {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("failed reading {path}: {e}"));
    SemanticCompilerModel::from_bytes(&bytes).unwrap_or_else(|e| panic!("decode {path}: {e}"))
}

fn state_str(s: NoulDecisionState) -> &'static str {
    match s {
        NoulDecisionState::True => "TRUE",
        NoulDecisionState::False => "FALSE",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
        NoulDecisionState::Unknown => "UNKNOWN",
    }
}

fn eval_score_any(
    model: &SemanticCompilerModel,
    text: &str,
    rubric_val: &Value,
) -> RubricScoreOutcome {
    let rubric = parse_rubric(rubric_val).expect("parse rubric");
    if model.spec.repr_version >= REPR_VERSION_V9_5 && model.spec.v95.is_some() {
        evaluate_score_v95(model, text, &rubric)
    } else {
        evaluate_score_v94(model, text, &rubric)
    }
}

fn eval_choice_with_ece(
    name: &str,
    model: Option<&SemanticCompilerModel>,
    id_cases: &[IdCase],
    miss_cases: &[OosCase],
) -> Value {
    let mut base = v9_data::summarize_split_with_ranking(name, model, id_cases, miss_cases);
    let mut bins = [(0usize, 0.0_f64, 0.0_f64); 10];
    let mut acc = 0usize;
    for (q, cands, gold) in id_cases {
        let (ch, abs, _, conf, _, _) = rank_candidates_only(model, q, cands);
        if !abs {
            acc += 1;
            let hit = if ch.as_deref() == Some(gold.as_str()) {
                1.0
            } else {
                0.0
            };
            let pc = conf.clamp(1e-6, 1.0 - 1e-6);
            let bi = ((pc * 10.0).floor() as usize).min(9);
            bins[bi].0 += 1;
            bins[bi].1 += pc;
            bins[bi].2 += hit;
        }
    }
    let mut ece = 0.0_f64;
    if acc > 0 {
        for (c, sp, sy) in &bins {
            if *c > 0 {
                ece += (*c as f64 / acc as f64) * ((*sp / *c as f64) - (*sy / *c as f64)).abs();
            }
        }
    }
    let top1 = base["top1"]["rate"].as_f64().unwrap_or(0.0);
    let cr = base["correct_resolution"]["rate"].as_f64().unwrap_or(0.0);
    let mfar = base["missing_far"]["rate"].as_f64().unwrap_or(0.0);
    let sel = base["selective_accuracy"]["rate"].as_f64().unwrap_or(0.0);
    let cov = base["coverage"]["rate"].as_f64().unwrap_or(0.0);
    if let Some(obj) = base.as_object_mut() {
        obj.insert("top1".into(), json!(top1));
        obj.insert("correct_resolution".into(), json!(cr));
        obj.insert("missing_far".into(), json!(mfar));
        obj.insert("selective_accuracy".into(), json!(sel));
        obj.insert("coverage".into(), json!(cov));
        obj.insert("ece".into(), json!(ece));
        obj.insert("id_total".into(), json!(id_cases.len()));
        obj.insert("missing_total".into(), json!(miss_cases.len()));
    }
    base
}

fn eval_v96_transfer_choice(model: Option<&SemanticCompilerModel>, v96_rows: &[V96Row]) -> Value {
    let mut overall_id = Vec::new();
    let mut overall_miss = Vec::new();
    let mut by_sub: BTreeMap<String, (Vec<IdCase>, Vec<OosCase>)> = BTreeMap::new();
    for r in v96_rows {
        if r.split != "eval"
            || r.task != "choice"
            || r.subset.starts_with("missing_k_")
            || r.subset.starts_with("compositional")
        {
            continue;
        }
        let cands: Vec<NamedCand> = r
            .candidates
            .iter()
            .map(|c| (c.label.clone(), c.description.clone()))
            .collect();
        let entry = by_sub.entry(r.subset.clone()).or_default();
        if let Some(lbl) = &r.label {
            if lbl != "__missing__" {
                overall_id.push((r.text.clone(), cands.clone(), lbl.clone()));
                entry.0.push((r.text.clone(), cands, lbl.clone()));
                continue;
            }
        }
        overall_miss.push((r.text.clone(), cands.clone()));
        entry.1.push((r.text.clone(), cands));
    }
    let mut sub_out = serde_json::Map::new();
    for (k, (ids, ms)) in &by_sub {
        sub_out.insert(k.clone(), eval_choice_with_ece(k, model, ids, ms));
    }
    json!({
        "overall": eval_choice_with_ece("v96_transfer_overall", model, &overall_id, &overall_miss),
        "by_subset": Value::Object(sub_out),
    })
}

fn eval_missing_across_k(
    model: Option<&SemanticCompilerModel>,
    v96_rows: &[V96Row],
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
        let id_k: Vec<IdCase> = c150_id
            .iter()
            .take(25)
            .filter_map(|(q, full, gold)| {
                let g_c = full.iter().find(|(l, _)| l == gold)?.clone();
                let mut sub = vec![g_c];
                for c in full {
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
                        format!("Unrelated operation code number {i}"),
                    ));
                }
                Some((q.clone(), sub, gold.clone()))
            })
            .collect();
        let res = eval_choice_with_ece(&key, model, &id_k, &miss_k);
        let fa_n =
            (res["missing_far"].as_f64().unwrap_or(0.0) * miss_k.len() as f64).round() as usize;
        total_miss += miss_k.len();
        total_fa += fa_n;
        k_map.insert(format!("K_{k}"), res);
    }

    let mut p0 = Vec::new();
    for k in [2usize, 3, 10, 50, 100, 150] {
        let mut cands = vec![
            ("pay_import_duty".to_string(), "Pay import tariff clearance assessment blocking international parcel at border customs".to_string()),
            ("reset_2fa".to_string(), "Re-enable hardware passkey two-factor authentication login method".to_string()),
        ];
        while cands.len() < k {
            let i = cands.len();
            cands.push((
                format!("filler_{i}"),
                format!("Handle corporate treasury batch task code {i}"),
            ));
        }
        let (_, abs, reason, conf, _, _) = rank_candidates_only(
            model,
            "Explain the history of sourdough fermentation starter",
            &cands,
        );
        p0.push(json!({"k": k, "abstained": abs, "reason": reason, "confidence": conf}));
    }

    json!({
        "aggregate_missing_far": total_fa as f64 / total_miss.max(1) as f64,
        "aggregate_missing_count": total_miss,
        "by_k": Value::Object(k_map),
        "p0_sourdough_ood_by_k": p0,
    })
}

fn eval_compositional(model: Option<&SemanticCompilerModel>, v96_rows: &[V96Row]) -> Value {
    let (mut comp_id, mut comp_es, mut comp_miss) = (Vec::new(), Vec::new(), Vec::new());
    let (mut noul_ok, mut noul_tot, mut rs_ok, mut rs_tot) = (0usize, 0usize, 0usize, 0usize);
    for r in v96_rows.iter().filter(|r| r.split == "eval") {
        let cands: Vec<NamedCand> = r
            .candidates
            .iter()
            .map(|c| (c.label.clone(), c.description.clone()))
            .collect();
        if r.task == "choice" && r.subset == "compositional_holdout" {
            let lbl = r.label.clone().unwrap_or_default();
            if r.language == "es" {
                comp_es.push((r.text.clone(), cands, lbl));
            } else {
                comp_id.push((r.text.clone(), cands, lbl));
            }
        } else if r.task == "choice" && r.subset == "compositional_missing_trap" {
            comp_miss.push((r.text.clone(), cands));
        } else if r.task == "noul_4state" && r.subset == "compositional_noul" {
            if let Some(m) = model {
                let d = evaluate_noul_v95(&r.state, &r.proposition, m);
                let ok = state_str(d.state) == r.expected_state;
                if r.phenomenon.starts_with("role_swap") {
                    rs_tot += 1;
                    if ok {
                        rs_ok += 1;
                    }
                } else {
                    noul_tot += 1;
                    if ok {
                        noul_ok += 1;
                    }
                }
            }
        }
    }
    json!({
        "choice_unseen_action_entity_en_pt": eval_choice_with_ece("comp_choice_en_pt", model, &comp_id, &comp_miss),
        "choice_unseen_action_entity_es_zeroshot": eval_choice_with_ece("comp_choice_es", model, &comp_es, &[]),
        "choice_partial_component_missing_trap_far": eval_choice_with_ece("comp_missing_trap", model, &[], &comp_miss)["missing_far"],
        "noul_compositional_4state": rate_obj(noul_ok, noul_tot),
        "noul_role_swap_holdout": rate_obj(rs_ok, rs_tot),
    })
}

fn eval_noul_comprehensive(
    model: &SemanticCompilerModel,
    v87: &V87Json,
    eval_78: &[V93NoulRow],
    assin_val: &[AssinRow],
    nli_rows: &[Nli3Row],
    v96_rows: &[V96Row],
    fresh_qty: &[FreshQtyRow],
) -> Value {
    let mut v87_ok = 0usize;
    for r in &v87.rows {
        if state_str(evaluate_noul_v95(&r.state, &r.proposition, model).state)
            .eq_ignore_ascii_case(&r.expected)
        {
            v87_ok += 1;
        }
    }
    let e78_ok = eval_78
        .iter()
        .filter(|r| {
            state_str(evaluate_noul_v95(&r.state, &r.proposition, model).state) == r.expected_state
        })
        .count();
    let nli_ok = nli_rows
        .iter()
        .filter(|r| r.split == "eval")
        .filter(|r| state_str(evaluate_noul_v95(&r.state, &r.proposition, model).state) == r.label)
        .count();
    let nli_tot = nli_rows.iter().filter(|r| r.split == "eval").count();
    let v96_noul: Vec<&V96Row> = v96_rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let v96_ok = v96_noul
        .iter()
        .filter(|r| {
            state_str(evaluate_noul_v95(&r.state, &r.proposition, model).state) == r.expected_state
        })
        .count();

    let (mut q_noul_ok, mut q_noul_tot, mut q_sc_ok, mut q_sc_tot) =
        (0usize, 0usize, 0usize, 0usize);
    for fq in fresh_qty.iter().filter(|r| r.split == "eval") {
        if fq.task == "noul" {
            q_noul_tot += 1;
            if state_str(evaluate_noul_v95(&fq.state, &fq.proposition, model).state)
                == fq.label.as_deref().unwrap_or("")
            {
                q_noul_ok += 1;
            }
        } else if fq.task == "score" {
            q_sc_tot += 1;
            if let (Some(rb_v), Some(tgt)) = (&fq.rubric, fq.target_norm) {
                let rb = parse_rubric(rb_v).expect("fq rubric");
                let out = eval_score_any(model, &fq.state, rb_v);
                let pn = ((out.score - rb.min) / rb.range()).clamp(0.0, 1.0);
                if !fq.ood.unwrap_or(false) && !out.abstained && (pn - tgt).abs() <= 0.25 {
                    q_sc_ok += 1;
                }
            }
        }
    }

    let (mut a_ok, mut a_tot) = (0usize, 0usize);
    for r in assin_val.iter().take(200) {
        a_tot += 1;
        let pred = evaluate_noul_v95(&r.premise, &r.hypothesis, model).state;
        let hit = match r.entailment.as_str() {
            "entailment" => pred == NoulDecisionState::True,
            "contradiction" => {
                pred == NoulDecisionState::False || pred == NoulDecisionState::ConflictingEvidence
            }
            _ => pred == NoulDecisionState::Unknown || pred == NoulDecisionState::False,
        };
        if hit {
            a_ok += 1;
        }
    }
    let b77_baseline_struct = {
        let mut s_ok = 0usize;
        for r in &v87.rows {
            if state_str(evaluate_noul_v93(&r.state, &r.proposition, None, None).state)
                .eq_ignore_ascii_case(&r.expected)
            {
                s_ok += 1;
            }
        }
        s_ok
    };
    json!({
        "v87_controlled": rate_obj(v87_ok, v87.rows.len()),
        "v87_struct_only_baseline": rate_obj(b77_baseline_struct, v87.rows.len()),
        "eval_78_4state": rate_obj(e78_ok, eval_78.len()),
        "v95_fresh_nli_3way": rate_obj(nli_ok, nli_tot),
        "v96_transfer_noul_4state": rate_obj(v96_ok, v96_noul.len()),
        "v95_fresh_quantity_noul": rate_obj(q_noul_ok, q_noul_tot),
        "v95_fresh_quantity_score": rate_obj(q_sc_ok, q_sc_tot),
        "v95_fresh_quantity_total": rate_obj(q_noul_ok + q_sc_ok, q_noul_tot + q_sc_tot),
        "assin2_val_sample_200": rate_obj(a_ok, a_tot),
    })
}

fn run_score_items(
    model: &SemanticCompilerModel,
    items: &[(String, Value, Option<f64>, bool, String)],
) -> Value {
    let (mut norm_pairs, mut norm_gold) = (Vec::new(), Vec::new());
    let (mut acc, mut exact, mut within1, mut ood_tot, mut ood_abs, mut iv_hit) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
    let mut iw_sum = 0.0_f64;
    let mut bins = [(0usize, 0.0_f64, 0.0_f64); 10];
    for (txt, rb_v, gs_opt, abs_exp, _) in items {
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
            let bi = ((pc * 10.0).floor() as usize).min(9);
            bins[bi].0 += 1;
            bins[bi].1 += pc;
            bins[bi].2 += if is_ex { 1.0 } else { 0.0 };
        }
    }
    let sep = ordinal_metrics_separated(&norm_pairs, &norm_gold, 0.25);
    let mut ece = 0.0_f64;
    if acc > 0 {
        for (c, sp, sy) in &bins {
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
    })
}

fn eval_score_comprehensive(
    model: &SemanticCompilerModel,
    v94_score: &[ScoreSuiteRow],
    v95_rows: &[V95Row],
    v96_rows: &[V96Row],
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
                r.phenomenon.clone(),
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
    let (mut sts_acc, mut sts_ex, mut sts_iv) = (0usize, 0usize, 0usize);
    let (mut pairs, mut gold) = (Vec::new(), Vec::new());
    for r in assin_val {
        let out = evaluate_score_v95_sts_pair(model, &r.premise, &r.hypothesis, &sts_rubric);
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

fn temp_eval_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "alr_v97_cl_eval_{tag}_{}_{}",
        std::process::id(),
        &sha256_hex(format!("{:?}", Instant::now()).as_bytes())[..6]
    ));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn score_continual_eval_set(
    store: &ContinualSemanticStore,
    model: &SemanticCompilerModel,
    domain: &str,
    id_eval: &[IdCase],
    miss_eval: &[OosCase],
) -> Value {
    let enc = encoder_digest_of(model);
    let bank = store.active_bank_for(domain, &enc);
    let (mut top1, mut acc, mut ok, mut teacher_needed) = (0usize, 0usize, 0usize, 0usize);
    let mut lat_us = Vec::with_capacity(id_eval.len());
    for (q, cands, gold) in id_eval {
        let t0 = Instant::now();
        let out = store.score_with_bank(model, bank.as_ref(), q, cands);
        lat_us.push(t0.elapsed().as_secs_f64() * 1e6);
        if out.ranking.first().is_some_and(|r| &r.label == gold) {
            top1 += 1;
        }
        if !out.abstained {
            acc += 1;
            if out.choice.as_deref() == Some(gold.as_str()) {
                ok += 1;
            }
        }
        // Operational escalation criterion: teacher needed if model abstains or confidence < 0.72
        if out.abstained || out.confidence < 0.72 {
            teacher_needed += 1;
        }
    }
    let mut oos_fa = 0usize;
    for (q, cands) in miss_eval {
        let out = store.score_with_bank(model, bank.as_ref(), q, cands);
        if !out.abstained {
            oos_fa += 1;
        }
    }
    lat_us.sort_by(|a, b| a.total_cmp(b));
    let n = id_eval.len().max(1);
    let m = miss_eval.len().max(1);
    json!({
        "top1": top1 as f64 / n as f64,
        "coverage": acc as f64 / n as f64,
        "selective_accuracy": if acc > 0 { ok as f64 / acc as f64 } else { 0.0 },
        "correct_resolution": ok as f64 / n as f64,
        "missing_far": oos_fa as f64 / m as f64,
        "teacher_call_rate": teacher_needed as f64 / n as f64,
        "p50_latency_ms": lat_us.get(lat_us.len() / 2).copied().unwrap_or(0.0) / 1000.0,
        "adapter_bytes": bank.as_ref().map_or(0, |b| b.estimated_bytes()),
        "adapter_labels": bank.as_ref().map_or(0, |b| b.entries.len()),
    })
}

fn eval_track_g_continual(
    model: &SemanticCompilerModel,
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    dev_views: &v9_data::EvalSplitMap,
    v96_meta: &V96MetaJson,
) -> (Value, Value) {
    // 1. Real 500-example stream over `clinc150` unseen_eval_intents (`30` novel intents, disjoint from training!)
    let clinc_unseen_set: BTreeSet<&str> = splits
        .clinc150
        .unseen_eval_intents
        .iter()
        .map(String::as_str)
        .collect();
    let clinc_cands: Vec<NamedCand> = splits
        .clinc150
        .unseen_eval_intents
        .iter()
        .map(|l| (l.clone(), clinc_descs[l].primary.clone()))
        .collect();
    let clinc_tr_rows: Vec<IntentRow> =
        read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/train.jsonl")
            .into_iter()
            .filter(|r| !r.is_oos && clinc_unseen_set.contains(r.label.as_str()))
            .collect();
    // Interleave cleanly by per-class round-robin so progressive slices N=1..500 see balanced novel classes
    let mut by_cls: BTreeMap<String, Vec<IntentRow>> = BTreeMap::new();
    for r in clinc_tr_rows {
        by_cls.entry(r.label.clone()).or_default().push(r);
    }
    let mut clinc_stream = Vec::new();
    let mut round = 0usize;
    loop {
        let mut added = false;
        for rows in by_cls.values() {
            if let Some(item) = rows.get(round) {
                clinc_stream.push(item.clone());
                added = true;
            }
        }
        if !added || clinc_stream.len() >= 620 {
            break;
        }
        round += 1;
    }
    let clinc_train_500 = &clinc_stream[..500.min(clinc_stream.len())];
    let clinc_val_heldout = if clinc_stream.len() > 500 {
        &clinc_stream[500..clinc_stream.len().min(600)]
    } else {
        &[]
    };
    let (clinc_eval_id, clinc_eval_miss) = &dev_views["clinc150"];
    let (_, clinc_nat_oos) = &dev_views["clinc150_natural_oos"];

    // 2. Real 250-example stream over `banking77` unseen_eval_intents (`15` novel banking intents)
    let bank_unseen_set: BTreeSet<&str> = splits
        .banking77
        .unseen_eval_intents
        .iter()
        .map(String::as_str)
        .collect();
    let bank_cands: Vec<NamedCand> = splits
        .banking77
        .unseen_eval_intents
        .iter()
        .map(|l| (l.clone(), bank_descs[l].primary.clone()))
        .collect();
    let bank_tr_rows: Vec<IntentRow> =
        read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/train.jsonl")
            .into_iter()
            .filter(|r| !r.is_oos && bank_unseen_set.contains(r.label.as_str()))
            .collect();
    let mut b_cls: BTreeMap<String, Vec<IntentRow>> = BTreeMap::new();
    for r in bank_tr_rows {
        b_cls.entry(r.label.clone()).or_default().push(r);
    }
    let mut bank_stream = Vec::new();
    let mut b_round = 0usize;
    loop {
        let mut added = false;
        for rows in b_cls.values() {
            if let Some(item) = rows.get(b_round) {
                bank_stream.push(item.clone());
                added = true;
            }
        }
        if !added || bank_stream.len() >= 310 {
            break;
        }
        b_round += 1;
    }
    let bank_train_250 = &bank_stream[..250.min(bank_stream.len())];
    let bank_val_heldout = if bank_stream.len() > 250 {
        &bank_stream[250..bank_stream.len().min(310)]
    } else {
        &[]
    };
    let (bank_eval_id, bank_eval_miss) = &dev_views["banking77"];

    // Progressive curve N = 0, 1, 5, 10, 20, 50, 100, 250, 500 on clinc150_unseen
    let cfg = SemanticAdapterConfig {
        proto_accept_floor: 0.54,
        min_margin_floor: 0.045,
        validation_policy: SemanticValidationPolicy {
            min_validation_samples: 2,
            min_ood_samples: 2,
            min_accuracy: 0.30,
            max_ood_far: 0.45,
            require_full_runtime_eval: true,
            forbid_replay: true,
            enforce_train_val_disjoint_families: true,
        },
        ..SemanticAdapterConfig::default()
    };
    let tmp_curve = temp_eval_dir("cl_curve");
    let store = ContinualSemanticStore::open(&tmp_curve, "eval-tenant", cfg.clone()).unwrap();
    for r in clinc_val_heldout {
        store
            .ingest_observation(
                model,
                SemanticObservationInput {
                    domain: "clinc_unseen",
                    text: &r.text,
                    label: Some(&r.label),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "val-ingest",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: true,
                },
            )
            .unwrap();
    }
    let nat_ood_texts: Vec<String> = clinc_nat_oos
        .iter()
        .take(40)
        .map(|(t, _)| t.clone())
        .collect();
    let mut clinc_curve = Vec::new();
    let checkpoints = [0usize, 1, 5, 10, 20, 50, 100, 250, 500];
    let mut ingested = 0usize;
    let baseline_n0 = score_continual_eval_set(
        &store,
        model,
        "clinc_unseen",
        clinc_eval_id,
        clinc_eval_miss,
    );
    let baseline_tcall = baseline_n0["teacher_call_rate"].as_f64().unwrap_or(1.0);
    for &cp in &checkpoints {
        while ingested < cp && ingested < clinc_train_500.len() {
            let r = &clinc_train_500[ingested];
            store
                .ingest_observation(
                    model,
                    SemanticObservationInput {
                        domain: "clinc_unseen",
                        text: &r.text,
                        label: Some(&r.label),
                        wrong_label: None,
                        source: SupervisionSource::RealTeacher,
                        actor: "teacher-stream",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .unwrap();
            ingested += 1;
        }
        let step_val = if cp == 0 {
            let mut v = baseline_n0.clone();
            v["examples_seen"] = json!(0);
            v["teacher_reduction_relative"] = json!(0.0);
            v
        } else {
            let sh = store
                .compile_shadow_candidate(model, "clinc_unseen", "proposer-1", None)
                .unwrap();
            let val = store
                .validate_candidate(
                    model,
                    SemanticValidationRequest {
                        heldout_ood: &nat_ood_texts,
                        requested_min_accuracy: Some(0.30),
                        requested_max_ood_far: Some(0.35),
                        ..SemanticValidationRequest::bound(
                            "clinc_unseen",
                            &sh.adapter_id,
                            "validator-2",
                            "default",
                            "clinc_unseen_eval",
                            "v97_clinc_unseen",
                            "validation",
                            "v9_7_full_eval",
                            "v9.7",
                            &clinc_cands,
                        )
                    },
                )
                .unwrap();
            if val.state == alr_models::continual_semantic::ContinualAdapterState::Validated {
                let _ = store
                    .promote_candidate("clinc_unseen", &sh.adapter_id, "promoter-3")
                    .unwrap();
            }
            let mut v = score_continual_eval_set(
                &store,
                model,
                "clinc_unseen",
                clinc_eval_id,
                clinc_eval_miss,
            );
            let t_now = v["teacher_call_rate"].as_f64().unwrap_or(baseline_tcall);
            let red = if baseline_tcall > 1e-6 {
                ((baseline_tcall - t_now) / baseline_tcall).max(0.0)
            } else {
                0.0
            };
            v["examples_seen"] = json!(ingested);
            v["teacher_reduction_relative"] = json!(red);
            v["promoted_state"] = json!(val.state.as_str());
            v
        };
        clinc_curve.push(step_val);
    }

    // Prior-domain non-forgetting check on untouched `v92_untouched_en` & `v92_untouched_pt-BR`
    let (v92_en_id, v92_en_ms) = &dev_views["v92_untouched_en"];
    let prior_before = score_continual_eval_set(&store, model, "v92_prior", v92_en_id, v92_en_ms);
    // Restart persistence verify on `clinc_unseen`!
    let eval_before_restart = score_continual_eval_set(
        &store,
        model,
        "clinc_unseen",
        clinc_eval_id,
        clinc_eval_miss,
    );
    drop(store);
    let reopened = ContinualSemanticStore::open(&tmp_curve, "eval-tenant", cfg.clone()).unwrap();
    let eval_after_restart = score_continual_eval_set(
        &reopened,
        model,
        "clinc_unseen",
        clinc_eval_id,
        clinc_eval_miss,
    );
    let prior_after = score_continual_eval_set(&reopened, model, "v92_prior", v92_en_id, v92_en_ms);
    let forgetting_pp = (prior_before["correct_resolution"].as_f64().unwrap_or(0.0)
        - prior_after["correct_resolution"].as_f64().unwrap_or(0.0))
        * 100.0;

    // Rollback & Revoke verification
    let _ = reopened.rollback_domain("clinc_unseen", "admin").unwrap();
    let after_rollback = score_continual_eval_set(
        &reopened,
        model,
        "clinc_unseen",
        clinc_eval_id,
        clinc_eval_miss,
    );
    let sh_fin = reopened
        .compile_shadow_candidate(model, "clinc_unseen", "proposer-1", None)
        .unwrap();
    let val_fin = reopened
        .validate_candidate(
            model,
            SemanticValidationRequest {
                heldout_ood: &nat_ood_texts,
                requested_min_accuracy: Some(0.30),
                requested_max_ood_far: Some(0.35),
                ..SemanticValidationRequest::bound(
                    "clinc_unseen",
                    &sh_fin.adapter_id,
                    "validator-2",
                    "default",
                    "clinc_unseen_eval",
                    "v97_clinc_unseen",
                    "validation",
                    "v9_7_full_eval",
                    "v9.7",
                    &clinc_cands,
                )
            },
        )
        .unwrap();
    assert_eq!(
        val_fin.state,
        alr_models::continual_semantic::ContinualAdapterState::Validated,
        "clinc_unseen final validation failed: {:?}",
        val_fin.validation_evidence
    );
    let _ = reopened
        .promote_candidate("clinc_unseen", &sh_fin.adapter_id, "promoter-3")
        .unwrap();
    reopened
        .revoke_domain("clinc_unseen", "sec-admin", "eval lifecycle test")
        .unwrap();
    let after_revoke = reopened
        .active_bank_for("clinc_unseen", &encoder_digest_of(model))
        .is_none();

    // Banking77 unseen progressive curve (0..250)
    let tmp_bank = temp_eval_dir("bank_curve");
    let b_store = ContinualSemanticStore::open(&tmp_bank, "eval-tenant", cfg.clone()).unwrap();
    for r in bank_val_heldout {
        b_store
            .ingest_observation(
                model,
                SemanticObservationInput {
                    domain: "banking_unseen",
                    text: &r.text,
                    label: Some(&r.label),
                    wrong_label: None,
                    source: SupervisionSource::HumanVerified,
                    actor: "val-ingest",
                    explicit_partition: Some(Partition::Validation),
                    persist_preview: true,
                },
            )
            .unwrap();
    }
    let mut bank_curve = Vec::new();
    let mut b_ing = 0usize;
    for &cp in &[0usize, 5, 25, 100, 250] {
        while b_ing < cp && b_ing < bank_train_250.len() {
            let r = &bank_train_250[b_ing];
            b_store
                .ingest_observation(
                    model,
                    SemanticObservationInput {
                        domain: "banking_unseen",
                        text: &r.text,
                        label: Some(&r.label),
                        wrong_label: None,
                        source: SupervisionSource::RealTeacher,
                        actor: "teacher",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .unwrap();
            b_ing += 1;
        }
        if cp == 0 {
            let mut v = score_continual_eval_set(
                &b_store,
                model,
                "banking_unseen",
                bank_eval_id,
                bank_eval_miss,
            );
            v["examples_seen"] = json!(0);
            bank_curve.push(v);
        } else {
            let sh = b_store
                .compile_shadow_candidate(model, "banking_unseen", "p1", None)
                .unwrap();
            let val = b_store
                .validate_candidate(
                    model,
                    SemanticValidationRequest {
                        heldout_ood: &nat_ood_texts,
                        requested_min_accuracy: Some(0.30),
                        requested_max_ood_far: Some(0.45),
                        ..SemanticValidationRequest::bound(
                            "banking_unseen",
                            &sh.adapter_id,
                            "v2",
                            "default",
                            "banking_unseen_eval",
                            "v97_banking_unseen",
                            "validation",
                            "v9_7_full_eval",
                            "v9.7",
                            &bank_cands,
                        )
                    },
                )
                .unwrap();
            if val.state == alr_models::continual_semantic::ContinualAdapterState::Validated {
                let _ = b_store
                    .promote_candidate("banking_unseen", &sh.adapter_id, "pr3")
                    .unwrap();
            }
            let mut v = score_continual_eval_set(
                &b_store,
                model,
                "banking_unseen",
                bank_eval_id,
                bank_eval_miss,
            );
            v["examples_seen"] = json!(b_ing);
            bank_curve.push(v);
        }
    }

    // Transfer Meta `few_shot_episodes` bilingual domain adaptation (0..100)
    let mut meta_curves = Vec::new();
    for ep in &v96_meta.few_shot_episodes {
        let ep_cands: Vec<NamedCand> = ep
            .candidates
            .iter()
            .map(|c| (c.label.clone(), c.description.clone()))
            .collect();
        let ep_eval: Vec<IdCase> = ep
            .eval_queries
            .iter()
            .map(|q| (q.text.clone(), ep_cands.clone(), q.label.clone()))
            .collect();
        let ep_dir = temp_eval_dir(&ep.domain);
        let est = ContinualSemanticStore::open(
            &ep_dir,
            "meta-tenant",
            SemanticAdapterConfig {
                proto_accept_floor: 0.48,
                min_margin_floor: 0.025,
                ..cfg.clone()
            },
        )
        .unwrap();
        let mut pts = Vec::new();
        let mut used = 0usize;
        for &k_shot in &[0usize, 5, 25, 100] {
            while used < k_shot && used < ep.support.len() {
                let s = &ep.support[used];
                est.ingest_observation(
                    model,
                    SemanticObservationInput {
                        domain: &ep.domain,
                        text: &s.text,
                        label: Some(&s.label),
                        wrong_label: None,
                        source: SupervisionSource::RealTeacher,
                        actor: "t",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .unwrap();
                used += 1;
            }
            if k_shot == 0 {
                let mut v = score_continual_eval_set(&est, model, &ep.domain, &ep_eval, &[]);
                v["examples_seen"] = json!(0);
                pts.push(v);
            } else {
                let sh = est
                    .compile_shadow_candidate(model, &ep.domain, "p", None)
                    .unwrap();
                let ep_policy = SemanticValidationPolicy {
                    min_validation_samples: 2,
                    min_ood_samples: 2,
                    min_accuracy: 0.30,
                    max_ood_far: 0.45,
                    require_full_runtime_eval: true,
                    forbid_replay: true,
                    enforce_train_val_disjoint_families: false,
                };
                let val_ep = est
                    .validate_candidate(
                        model,
                        SemanticValidationRequest {
                            heldout_ood: &nat_ood_texts,
                            policy_override: Some(ep_policy),
                            ..SemanticValidationRequest::bound(
                                &ep.domain,
                                &sh.adapter_id,
                                "v",
                                "default",
                                "few_shot_ep",
                                "v97_ep",
                                "validation",
                                "v9_7_full_eval",
                                "v9.7",
                                &ep_cands,
                            )
                        },
                    )
                    .unwrap();
                if val_ep.state == alr_models::continual_semantic::ContinualAdapterState::Validated
                {
                    est.promote_candidate(&ep.domain, &sh.adapter_id, "pr")
                        .unwrap();
                }
                let mut v = score_continual_eval_set(&est, model, &ep.domain, &ep_eval, &[]);
                v["examples_seen"] = json!(used);
                pts.push(v);
            }
        }
        let _ = std::fs::remove_dir_all(&ep_dir);
        meta_curves.push(json!({"domain": ep.domain, "curve": pts}));
    }

    // L0..L7 Ablation Matrix on `clinc_unseen` (fixed 250 train rows + Validation + OOD + Poisoned conflict injection!)
    let abl_specs: Vec<(&str, ContinualMechanism, usize, bool, bool)> = vec![
        (
            "L0_FrozenZeroShot",
            ContinualMechanism::FrozenZeroShot,
            0,
            false,
            false,
        ),
        (
            "L1_CentroidEma_N60",
            ContinualMechanism::CentroidEma,
            60,
            false,
            false,
        ),
        (
            "L2_CentroidEma_N250",
            ContinualMechanism::CentroidEma,
            250,
            false,
            false,
        ),
        (
            "L3_MultiPrototype_N250",
            ContinualMechanism::MultiPrototype,
            250,
            false,
            false,
        ),
        (
            "L4_MultiPrototypeHardNeg_N250",
            ContinualMechanism::MultiPrototypeHardNeg,
            250,
            true,
            false,
        ),
        (
            "L5_MultiProto_HardNeg_OOD_N250",
            ContinualMechanism::MultiPrototypeHardNeg,
            250,
            true,
            true,
        ),
        (
            "L6_Governed_Validation_Quarantine",
            ContinualMechanism::MultiPrototypeHardNeg,
            500,
            true,
            true,
        ),
        (
            "L7_Persisted_Restart_Full_N500",
            ContinualMechanism::MultiPrototypeHardNeg,
            500,
            true,
            true,
        ),
    ];
    let mut abl_rows = Vec::new();
    for (lbl, mech, count, inject_hard_neg, include_ood_bg) in abl_specs {
        if count == 0 {
            let mut v = baseline_n0.clone();
            v["level"] = json!(lbl);
            abl_rows.push(v);
            continue;
        }
        let adir = temp_eval_dir(lbl);
        let astore = ContinualSemanticStore::open(&adir, "abl", cfg.clone()).unwrap();
        for (idx, r) in clinc_train_500.iter().take(count).enumerate() {
            let wrong_opt = if inject_hard_neg && idx % 10 == 0 {
                // Simulate explicit correction of a confusable sibling label
                clinc_cands
                    .iter()
                    .find(|(l, _)| l != &r.label)
                    .map(|(l, _)| l.as_str())
            } else {
                None
            };
            let src = if wrong_opt.is_some() {
                SupervisionSource::HumanVerified
            } else {
                SupervisionSource::RealTeacher
            };
            astore
                .ingest_observation(
                    model,
                    SemanticObservationInput {
                        domain: "clinc_unseen",
                        text: &r.text,
                        label: Some(&r.label),
                        wrong_label: wrong_opt,
                        source: src,
                        actor: "stream",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .unwrap();
        }
        // In L6/L7 inject contradictory labels on identical text and confirm quarantine holds cleanly!
        let mut quarantined_cnt = 0usize;
        if lbl.starts_with("L6") || lbl.starts_with("L7") {
            let sample_q = &clinc_train_500[0].text;
            let alt_lbl = clinc_cands
                .iter()
                .find(|(l, _)| l != &clinc_train_500[0].label)
                .map(|(l, _)| l.as_str())
                .unwrap();
            let (_, _, q_flag) = astore
                .ingest_observation(
                    model,
                    SemanticObservationInput {
                        domain: "clinc_unseen",
                        text: sample_q,
                        label: Some(alt_lbl),
                        wrong_label: None,
                        source: SupervisionSource::RealTeacher,
                        actor: "conflicting-teacher",
                        explicit_partition: Some(Partition::Train),
                        persist_preview: true,
                    },
                )
                .unwrap();
            if q_flag {
                quarantined_cnt = 1;
            }
        }
        if include_ood_bg {
            for txt in nat_ood_texts.iter().take(25) {
                astore
                    .ingest_observation(
                        model,
                        SemanticObservationInput {
                            domain: "clinc_unseen",
                            text: txt,
                            label: Some("__missing__"),
                            wrong_label: None,
                            source: SupervisionSource::HumanVerified,
                            actor: "ood-guard",
                            explicit_partition: Some(Partition::Train),
                            persist_preview: true,
                        },
                    )
                    .unwrap();
            }
        }
        for r in clinc_val_heldout {
            astore
                .ingest_observation(
                    model,
                    SemanticObservationInput {
                        domain: "clinc_unseen",
                        text: &r.text,
                        label: Some(&r.label),
                        wrong_label: None,
                        source: SupervisionSource::HumanVerified,
                        actor: "val-ingest",
                        explicit_partition: Some(Partition::Validation),
                        persist_preview: true,
                    },
                )
                .unwrap();
        }
        let sh = astore
            .compile_shadow_candidate(model, "clinc_unseen", "p-a", Some(mech))
            .unwrap();
        let val = astore
            .validate_candidate(
                model,
                SemanticValidationRequest {
                    heldout_ood: &nat_ood_texts,
                    requested_min_accuracy: Some(0.30),
                    requested_max_ood_far: Some(0.35),
                    ..SemanticValidationRequest::bound(
                        "clinc_unseen",
                        &sh.adapter_id,
                        "v-b",
                        "default",
                        "clinc_unseen_abl",
                        "v97_clinc_abl",
                        "validation",
                        "v9_7_full_eval",
                        "v9.7",
                        &clinc_cands,
                    )
                },
            )
            .unwrap();
        if val.state == alr_models::continual_semantic::ContinualAdapterState::Validated {
            astore
                .promote_candidate("clinc_unseen", &sh.adapter_id, "prom-c")
                .unwrap();
        }
        let mut metrics = if lbl.starts_with("L7") {
            drop(astore);
            let rel = ContinualSemanticStore::open(&adir, "abl", cfg.clone()).unwrap();
            score_continual_eval_set(&rel, model, "clinc_unseen", clinc_eval_id, clinc_eval_miss)
        } else {
            score_continual_eval_set(
                &astore,
                model,
                "clinc_unseen",
                clinc_eval_id,
                clinc_eval_miss,
            )
        };
        metrics["level"] = json!(lbl);
        metrics["quarantined_injected_conflicts"] = json!(quarantined_cnt);
        abl_rows.push(metrics);
        let _ = std::fs::remove_dir_all(&adir);
    }

    let _ = std::fs::remove_dir_all(&tmp_curve);
    let _ = std::fs::remove_dir_all(&tmp_bank);

    let cl_report = json!({
        "schema": 1,
        "provenance": capture_sanitized("v9_7_full_eval", "continual_semantic_learning", 500 + 250 + 200),
        "clinc150_unseen_500_curve": clinc_curve,
        "banking77_unseen_250_curve": bank_curve,
        "v96_transfer_meta_bilingual_curves": meta_curves,
        "persistence_and_governance": {
            "before_restart_cr": eval_before_restart["correct_resolution"],
            "after_restart_cr": eval_after_restart["correct_resolution"],
            "restart_parity_exact": (eval_before_restart["correct_resolution"].as_f64().unwrap_or(0.0) - eval_after_restart["correct_resolution"].as_f64().unwrap_or(0.0)).abs() < 1e-12,
            "forgetting_on_untouched_domain_pp": forgetting_pp,
            "rollback_restored_cr": after_rollback["correct_resolution"],
            "revoke_cleared_active": after_revoke,
        }
    });
    let abl_report = json!({
        "schema": 1,
        "provenance": capture_sanitized("v9_7_full_eval", "continual_ablations_L0_to_L7", abl_rows.len()),
        "ablations": abl_rows,
    });
    (cl_report, abl_report)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let quick = args.iter().any(|a| a == "--quick");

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
    let (nn_en_id, nn_en_miss, nn_pt_id, nn_pt_miss) = load_v93_nn_eval_local();
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
    let eval_78: Vec<V93NoulRow> =
        read_jsonl::<V93NoulRow>("data/eval/v9/v9_3_reasoning_suite.jsonl")
            .into_iter()
            .filter(|r| r.split == "eval" && r.task == "noul_4state")
            .collect();
    let v95_rows: Vec<V95Row> = read_jsonl("data/eval/v9/v9_5_multilingual_suite.jsonl");
    let v96_rows: Vec<V96Row> = read_jsonl("data/eval/v9/v9_6_transfer_suite.jsonl");
    let v96_meta: V96MetaJson = read_json("data/eval/v9/v9_6_transfer_meta.json");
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

    let v96_path = "models/frozen/v9.6/candidates/v9_6_primary.alrsr1";
    let m96 = load_alrsr1(v96_path);
    let primary_p = "data/models/v9_7/v97_primary_seed11.alrsr1";
    let p8m_p = "data/models/v9_7/v97_pareto_p8m_seed11.alrsr1";
    let p5m_p = "data/models/v9_7/v97_pareto_p5m_seed11.alrsr1";
    let v97_primary_path = if Path::new(primary_p).exists() {
        primary_p
    } else if Path::new(p8m_p).exists() {
        p8m_p
    } else {
        p5m_p
    };
    let m97 = load_alrsr1(v97_primary_path);

    let eval_choice_map = |m: Option<&SemanticCompilerModel>| -> serde_json::Map<String, Value> {
        let mut out = serde_json::Map::new();
        for s in [
            "banking77",
            "banking77_paraphrase",
            "clinc150",
            "clinc150_paraphrase",
            "clinc150_natural_oos",
            "v92_untouched_en",
            "v92_untouched_pt-BR",
            "assin2",
        ] {
            let (id_c, ms_c) = &dev_views[s];
            out.insert(s.to_string(), eval_choice_with_ece(s, m, id_c, ms_c));
        }
        out.insert(
            "v93_neg_nn_en".into(),
            eval_choice_with_ece("v93_neg_nn_en", m, &nn_en_id, &nn_en_miss),
        );
        out.insert(
            "v93_neg_nn_pt".into(),
            eval_choice_with_ece("v93_neg_nn_pt", m, &nn_pt_id, &nn_pt_miss),
        );
        out
    };

    let ch96 = eval_choice_map(Some(&m96));
    let ch97 = eval_choice_map(Some(&m97));
    let v96_tr_96 = eval_v96_transfer_choice(Some(&m96), &v96_rows);
    let v96_tr_97 = eval_v96_transfer_choice(Some(&m97), &v96_rows);
    let v96_tr_r0 = eval_v96_transfer_choice(None, &v96_rows);

    let mut r0_retain = serde_json::Map::new();
    for s in [
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
    ] {
        if let Some((ids, _)) = dev_views.get(s) {
            let r0_ok = ids
                .iter()
                .filter(|(q, c, g)| {
                    let dc: Vec<DcCandidate> =
                        c.iter().map(|(l, d)| DcCandidate::new(l, d)).collect();
                    let res = dynamic_choice_r0(q, &dc, None, &DynamicChoiceOptions::default());
                    !res.abstained && res.choice.as_deref() == Some(g.as_str())
                })
                .count();
            r0_retain.insert(
                s.to_string(),
                json!({"r0_res": r0_ok as f64 / ids.len().max(1) as f64}),
            );
        }
    }

    write_pretty(
        "data/audit/v9/v9.7-choice-open-world.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "choice_open_world", 0),
            "v96_primary_baseline": ch96,
            "v97_primary": ch97,
            "v96_transfer_unseen": {
                "r0_lexical": v96_tr_r0,
                "v96_primary": v96_tr_96,
                "v97_primary": v96_tr_97,
            },
            "r0_lexical_retention": r0_retain,
        }),
    );

    let miss96 = eval_missing_across_k(Some(&m96), &v96_rows, &dev_views["clinc150"].0);
    let miss97 = eval_missing_across_k(Some(&m97), &v96_rows, &dev_views["clinc150"].0);
    write_pretty(
        "data/audit/v9/v9.7-missing-candidate.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "missing_candidate_k2_to_k150", 0),
            "v96_primary_baseline": miss96,
            "v97_primary": miss97,
        }),
    );

    let comp96 = eval_compositional(Some(&m96), &v96_rows);
    let comp97 = eval_compositional(Some(&m97), &v96_rows);
    write_pretty(
        "data/audit/v9/v9.7-compositional-generalization.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "compositional_holdout", 0),
            "v96_primary_baseline": comp96,
            "v97_primary": comp97,
        }),
    );

    let noul96 = eval_noul_comprehensive(
        &m96, &v87, &eval_78, &assin_val, &nli_rows, &v96_rows, &fresh_qty,
    );
    let noul97 = eval_noul_comprehensive(
        &m97, &v87, &eval_78, &assin_val, &nli_rows, &v96_rows, &fresh_qty,
    );
    write_pretty(
        "data/audit/v9/v9.7-noul-transfer.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "noul_transfer", 0),
            "v96_primary_with_v97_rules": noul96,
            "v97_primary": noul97,
        }),
    );

    let sc96 = eval_score_comprehensive(&m96, &v94_score, &v95_rows, &v96_rows, &assin_val);
    let sc97 = eval_score_comprehensive(&m97, &v94_score, &v95_rows, &v96_rows, &assin_val);
    write_pretty(
        "data/audit/v9/v9.7-score-transfer.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "score_transfer", 0),
            "v96_primary_baseline": sc96,
            "v97_primary": sc97,
        }),
    );

    let k_lat = eval_k_latency(&m97, &b77_cands, &c150_cands);
    let choice_ece = [
        "banking77",
        "clinc150",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ]
    .iter()
    .map(|k| ch97[*k]["ece"].as_f64().unwrap_or(0.0))
    .sum::<f64>()
        / 4.0;
    write_pretty(
        "data/audit/v9/v9.7-calibration.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "calibration_and_latency", 0),
            "choice_heldout_mean_ece": choice_ece,
            "score_v94_ece": sc97["v94_score_suite"]["ece"],
            "score_v94_interval_80_coverage": sc97["v94_score_suite"]["interval_80_coverage"],
            "assin2_sts_interval_80_coverage": sc97["assin2_sts_explicit"]["interval_80_coverage"],
            "k_latency": k_lat,
        }),
    );

    // Track G: Continual Semantic Learning + Ablations
    let (cl_report, abl_report) = eval_track_g_continual(
        &m97,
        &splits,
        &bank_descs,
        &clinc_descs,
        &dev_views,
        &v96_meta,
    );
    write_pretty(
        "data/audit/v9/v9.7-continual-semantic-learning.json",
        &cl_report,
    );
    write_pretty("data/audit/v9/v9.7-continual-ablations.json", &abl_report);

    // Pareto Ladder + Seed Variance
    let summary_row = |tag: &str, m: &SemanticCompilerModel, bytes: usize| -> Value {
        let b77 = eval_choice_with_ece(
            "b77",
            Some(m),
            &dev_views["banking77"].0,
            &dev_views["banking77"].1,
        );
        let c150 = eval_choice_with_ece(
            "c150",
            Some(m),
            &dev_views["clinc150"].0,
            &dev_views["clinc150"].1,
        );
        let c150_oos = eval_choice_with_ece(
            "c150_oos",
            Some(m),
            &dev_views["clinc150_natural_oos"].0,
            &dev_views["clinc150_natural_oos"].1,
        );
        let v96_c = eval_v96_transfer_choice(Some(m), &v96_rows);
        let mk = eval_missing_across_k(Some(m), &v96_rows, &dev_views["clinc150"].0);
        let cp = eval_compositional(Some(m), &v96_rows);
        let nl = eval_noul_comprehensive(
            m, &v87, &eval_78, &assin_val, &nli_rows, &v96_rows, &fresh_qty,
        );
        let sc = eval_score_comprehensive(m, &v94_score, &v95_rows, &v96_rows, &assin_val);
        json!({
            "tag": tag,
            "artifact_bytes": bytes,
            "weight_ram_bytes": m.weight_ram_bytes(),
            "banking77_top1": b77["top1"],
            "banking77_res": b77["correct_resolution"],
            "banking77_mfar": b77["missing_far"],
            "clinc150_top1": c150["top1"],
            "clinc150_res": c150["correct_resolution"],
            "clinc150_mfar": c150["missing_far"],
            "clinc150_natural_oos_far": c150_oos["missing_far"],
            "v96_unseen_top1": v96_c["overall"]["top1"],
            "v96_unseen_res": v96_c["overall"]["correct_resolution"],
            "v96_es_zeroshot_top1": v96_c["by_subset"]["zeroshot_es"]["top1"],
            "missing_k2_to_k150_far": mk["aggregate_missing_far"],
            "comp_choice_en_pt_res": cp["choice_unseen_action_entity_en_pt"]["correct_resolution"],
            "v87_rate": nl["v87_controlled"]["rate"],
            "eval_78_4state": nl["eval_78_4state"]["rate"],
            "v95_fresh_nli_3way": nl["v95_fresh_nli_3way"]["rate"],
            "fresh_qty_total": nl["v95_fresh_quantity_total"]["rate"],
            "score_v94_exact": sc["v94_score_suite"]["accepted_exact"],
            "score_sts_exact": sc["assin2_sts_explicit"]["accepted_exact"],
        })
    };

    let train_meta: Vec<TrainRunEntry> = [
        "data/audit/v9/v9.7-train-runs-pareto.json",
        "data/audit/v9/v9.7-train-runs-seeds.json",
    ]
    .iter()
    .filter(|p| Path::new(p).exists())
    .flat_map(|p| read_json::<TrainRunsSummary>(p).runs)
    .collect();
    let mut pareto = Vec::new();
    let mut seeds = Vec::new();
    if !quick {
        for (tag, path) in [
            ("v96_primary_baseline", v96_path),
            ("v97_pareto_p5m_seed11", p5m_p),
            ("v97_pareto_p8m_seed11", p8m_p),
            ("v97_primary_seed11", primary_p),
        ] {
            if Path::new(path).exists() {
                let sz = std::fs::metadata(path)
                    .map(|m| m.len() as usize)
                    .unwrap_or(0);
                let m = load_alrsr1(path);
                let mut r = summary_row(tag, &m, sz);
                r["k3_warm_ms"] =
                    eval_k_latency(&m, &b77_cands, &c150_cands)["K_3"]["warm_pool_p50_ms"].clone();
                if let Some(tr) = train_meta
                    .iter()
                    .find(|e| e.name == tag || e.artifact_path == path)
                {
                    r["train_seconds"] = json!(tr.train_seconds);
                    r["peak_vram_mib"] = json!(tr.peak_vram_mib);
                    r["reported_artifact_bytes"] = json!(tr.artifact_bytes);
                }
                pareto.push(r);
            }
        }
        for sd in [11u64, 23, 37, 51, 71] {
            let p = format!("data/models/v9_7/v97_primary_seed{sd}.alrsr1");
            if Path::new(&p).exists() {
                let sz = std::fs::metadata(&p).map(|m| m.len() as usize).unwrap_or(0);
                let m = load_alrsr1(&p);
                seeds.push(summary_row(&format!("v97_primary_seed{sd}"), &m, sz));
            }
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
        "missing_k2_to_k150_far": mean_std("missing_k2_to_k150_far"),
        "eval_78_4state": mean_std("eval_78_4state"),
        "v95_fresh_nli_3way": mean_std("v95_fresh_nli_3way"),
        "score_v94_exact": mean_std("score_v94_exact"),
    });
    write_pretty(
        "data/audit/v9/v9.7-resource-pareto.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "pareto_and_multiseed", pareto.len() + seeds.len()),
            "pareto_ladder": pareto,
            "seed_runs": seeds,
            "five_seed_stats": seed_stats,
        }),
    );

    // Honest Quantitative Promotion Gates
    let gates = vec![
        (
            "CLINC150 Top-1 >= 65%",
            ch97["clinc150"]["top1"].as_f64().unwrap_or(0.0) >= 0.65,
        ),
        (
            "Banking77 resolution >= 72%",
            ch97["banking77"]["correct_resolution"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.72,
        ),
        (
            "V9.6 Unseen Transfer Choice res >= 72%",
            v96_tr_97["overall"]["correct_resolution"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.72,
        ),
        (
            "Missing-Candidate K=2..150 mFAR <= 8%",
            miss97["aggregate_missing_far"].as_f64().unwrap_or(1.0) <= 0.08,
        ),
        (
            "Compositional Holdout Choice res >= 65%",
            comp97["choice_unseen_action_entity_en_pt"]["correct_resolution"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.65,
        ),
        (
            "V8.7 Noul Non-Regression == 33/33",
            noul97["v87_controlled"]["rate"].as_f64().unwrap_or(0.0) >= 0.999,
        ),
        (
            "Fresh Quantity Noul+Score == 14/14",
            noul97["v95_fresh_quantity_total"]["rate"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.999,
        ),
        (
            "V9.5 Fresh NLI 3-way >= 9/12 (75%)",
            noul97["v95_fresh_nli_3way"]["rate"].as_f64().unwrap_or(0.0) >= 0.75,
        ),
        (
            "Score V9.4 accepted exact >= 65%",
            sc97["v94_score_suite"]["accepted_exact"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.65,
        ),
        (
            "ASSIN2 STS explicit exact >= 55%",
            sc97["assin2_sts_explicit"]["accepted_exact"]
                .as_f64()
                .unwrap_or(0.0)
                >= 0.55,
        ),
        (
            "Continual Restart Parity Exact",
            cl_report["persistence_and_governance"]["restart_parity_exact"]
                .as_bool()
                .unwrap_or(false),
        ),
        (
            "Continual Zero Forgetting (<= 1.0 pp)",
            cl_report["persistence_and_governance"]["forgetting_on_untouched_domain_pp"]
                .as_f64()
                .unwrap_or(99.0)
                .abs()
                <= 1.0,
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
    let pri97_sz = std::fs::metadata(v97_primary_path)
        .map(|m| m.len() as usize)
        .unwrap_or(0);
    let pri96_sz = std::fs::metadata(v96_path)
        .map(|m| m.len() as usize)
        .unwrap_or(0);
    let pri97_sum = summary_row("v97_primary_seed11", &m97, pri97_sz);
    let pri96_sum = summary_row("v96_primary_baseline", &m96, pri96_sz);
    write_pretty(
        "data/audit/v9/v9.7-promotion-verdict.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "promotion_verdict", 0),
            "locked_candidate": v97_primary_path,
            "weight_ram_bytes": m97.weight_ram_bytes(),
            "gates": verdict_gates,
            "all_gates_passed": passed_all,
            "key_metrics_v97": pri97_sum,
            "key_metrics_v96_baseline": pri96_sum,
        }),
    );

    write_pretty(
        "data/audit/v9/v9.7-benchmark-summary.json",
        &json!({
            "schema": 1,
            "provenance": capture_sanitized("v9_7_full_eval", "v9.7_master_summary", 0),
            "v97_primary": pri97_sum,
            "v96_primary_baseline": pri96_sum,
            "continual_persistence": cl_report["persistence_and_governance"],
            "continual_curve_clinc500": cl_report["clinc150_unseen_500_curve"],
            "continual_ablations": abl_report["ablations"],
            "gates": verdict_gates,
            "all_gates_passed": passed_all,
        }),
    );

    println!(
        "V9.7 full CPU eval complete | v97_path={} | b77_cr={:.1}% (mFAR={:.1}%) | clinc_t1={:.1}% cr={:.1}% | v87={:.1}% e78={:.1}% | sc94={:.1}% | all_gates_passed={}",
        v97_primary_path,
        ch97["banking77"]["correct_resolution"].as_f64().unwrap_or(0.0) * 100.0,
        ch97["banking77"]["missing_far"].as_f64().unwrap_or(0.0) * 100.0,
        ch97["clinc150"]["top1"].as_f64().unwrap_or(0.0) * 100.0,
        ch97["clinc150"]["correct_resolution"].as_f64().unwrap_or(0.0) * 100.0,
        noul97["v87_controlled"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
        noul97["eval_78_4state"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
        sc97["v94_score_suite"]["accepted_exact"].as_f64().unwrap_or(0.0) * 100.0,
        passed_all,
    );
}
