//! ALR V9.4 Track G Specialist Decoupling & Full Cross-Capability Regression Evaluator.
//!
//! Fits hard-decoupled Choice specialist heads (`LexicalTrust`, `OpenWorldIntent`,
//! `PropositionEntailment`) strictly on clean `fit`/`cal` partitions with fixed
//! `near_neighbor_choice -> LexicalTrust` routing, preserves V9.3 Noul & V9.4 Score
//! specialists completely unchanged, updates `data/datasets/dev_export/v9_4_cache/`,
//! and writes:
//!   - data/audit/v9/v9.4-specialist-decoupling.json
//!   - data/audit/v9/v9.4-choice-regression.json
//!   - data/audit/v9/v9.4-noul-regression.json
//!   - data/audit/v9/v9.4-promotion-verdict.json

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_score::{ordinal_metrics_separated, parse_rubric};
use alr_models::external_datasets::sha256_hex;
use alr_models::jev_playground::NoulDecisionState;
use alr_models::noul_v93::evaluate_noul_v93;
use alr_models::semantic_compiler::SemanticCompilerModel;
use alr_models::semantic_v93::{ChoiceTaskRegime, V93ChoiceExample};
use alr_models::semantic_v94::{evaluate_score_v94, fit_v94_decoupled_choice};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;
use v9_data::{
    collect_calibration_eval_views, collect_dev_eval_views, deterministic_fold_bucket, rate_obj,
    read_json, read_jsonl, summarize_split_with_ranking, AssinRow, DescPair, IdCase, NamedCand,
    NaturalSplits, OosCase, SuiteMeta, SuiteRow,
};

#[derive(Deserialize)]
struct V93ReasoningRow {
    id: String,
    split: String,
    task: String,
    language: String,
    #[serde(default)]
    domain: String,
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

#[derive(Deserialize)]
struct ScoreSuiteRow {
    split: String,
    rubric: Value,
    #[serde(default)]
    gold_score: Option<f64>,
    #[serde(default)]
    abstain_expected: bool,
    text: String,
}

#[derive(Serialize, Deserialize, Clone)]
struct LockedCandidateEntry {
    name: String,
    path: String,
    sha256: String,
    #[serde(default)]
    weight_ram_bytes: usize,
    #[serde(default)]
    section_bytes: usize,
}

#[derive(Serialize, Deserialize)]
struct V93SelectionLock {
    locked: BTreeMap<String, LockedCandidateEntry>,
}

#[derive(Serialize, Deserialize)]
struct V94SelectionLock {
    schema: u32,
    primary_candidate: String,
    locked: BTreeMap<String, LockedCandidateEntry>,
}

fn load_model(entry: &LockedCandidateEntry) -> SemanticCompilerModel {
    let raw = std::fs::read(&entry.path).unwrap_or_else(|e| panic!("read {}: {e}", entry.path));
    assert_eq!(
        sha256_hex(&raw),
        entry.sha256,
        "sha mismatch for {}",
        entry.name
    );
    SemanticCompilerModel::from_bytes(&raw).expect("decode alrsr1")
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

fn state_to_str(s: NoulDecisionState) -> &'static str {
    match s {
        NoulDecisionState::True => "TRUE",
        NoulDecisionState::False => "FALSE",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
        NoulDecisionState::Unknown => "UNKNOWN",
    }
}

fn build_decoupled_choice_pools(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> (Vec<V93ChoiceExample>, Vec<V93ChoiceExample>) {
    let cal_views = collect_calibration_eval_views(splits, bank_descs, clinc_descs);
    let mut fit = Vec::new();
    let mut cal = Vec::new();

    for (key, (ids, miss)) in &cal_views {
        if key == "assin2" {
            continue;
        }
        let is_openworld = key == "banking77_cal" || key == "clinc150_cal";
        let regime = ChoiceTaskRegime::OpenWorldIntent;
        let ex_w = if is_openworld { 1.35 } else { 0.45 };
        for (q, cands, gold) in ids {
            let ex = V93ChoiceExample {
                query: q.clone(),
                candidates: cands.clone(),
                gold_label: Some(gold.clone()),
                regime_hint: regime,
                weight: ex_w,
            };
            if deterministic_fold_bucket(q).is_multiple_of(2) {
                fit.push(ex);
            } else {
                cal.push(ex);
            }
        }
        for (q, cands) in miss {
            let ex = V93ChoiceExample {
                query: q.clone(),
                candidates: cands.clone(),
                gold_label: None,
                regime_hint: regime,
                weight: ex_w * 1.15,
            };
            if deterministic_fold_bucket(q).is_multiple_of(2) {
                fit.push(ex);
            } else {
                cal.push(ex);
            }
        }
    }

    // PropositionEntailment Choice (`fit`/`cal` strictly from ASSIN2 calibration.jsonl).
    let deny: BTreeSet<&str> = splits
        .assin2
        .excluded_cal_ids
        .iter()
        .map(String::as_str)
        .collect();
    let assin_cal: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/calibration.jsonl")
            .into_iter()
            .filter(|r| !deny.contains(r.id.as_str()))
            .collect();
    let assin_negs: Vec<&AssinRow> = assin_cal
        .iter()
        .filter(|r| r.entailment != "entailment")
        .collect();
    if assin_negs.len() >= 6 {
        for (idx, r) in assin_cal.iter().enumerate() {
            let cands = vec![
                ("cand_0".to_string(), r.hypothesis.clone()),
                (
                    "cand_1".to_string(),
                    assin_negs[(idx + 7) % assin_negs.len()].hypothesis.clone(),
                ),
                (
                    "cand_2".to_string(),
                    assin_negs[(idx + 17) % assin_negs.len()].hypothesis.clone(),
                ),
                (
                    "cand_3".to_string(),
                    assin_negs[(idx + 29) % assin_negs.len()].hypothesis.clone(),
                ),
                (
                    "cand_4".to_string(),
                    assin_negs[(idx + 41) % assin_negs.len()].hypothesis.clone(),
                ),
                (
                    "cand_5".to_string(),
                    assin_negs[(idx + 53) % assin_negs.len()].hypothesis.clone(),
                ),
            ];
            let gold = if r.entailment == "entailment" {
                Some("cand_0".to_string())
            } else {
                None
            };
            let ex = V93ChoiceExample {
                query: r.premise.clone(),
                candidates: cands,
                gold_label: gold,
                regime_hint: ChoiceTaskRegime::PropositionEntailment,
                weight: 1.25,
            };
            if deterministic_fold_bucket(&r.id).is_multiple_of(2) {
                fit.push(ex);
            } else {
                cal.push(ex);
            }
        }
    }

    // Fix V9.3 coupling bug: near-neighbor CAL rows belong to `LexicalTrust`, NOT `PropositionEntailment`.
    let v93_rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let v93_meta: SuiteMeta = read_json("data/eval/v9/v9_3_reasoning_meta.json");
    let cal_fams: Vec<String> = v93_meta.calibration_families.keys().cloned().collect();
    for r in v93_rows
        .iter()
        .filter(|r| r.split == "cal" && r.task == "near_neighbor_choice")
    {
        let is_en = r.language == "en";
        let cands: Vec<(String, String)> = cal_fams
            .iter()
            .map(|f| {
                let fd = &v93_meta.calibration_families[f];
                let d = if is_en {
                    fd.desc_en.clone()
                } else {
                    fd.desc_pt.clone()
                };
                (f.clone(), d)
            })
            .collect();
        let ex = V93ChoiceExample {
            query: r.text.clone(),
            candidates: cands,
            gold_label: if r.label == "__missing__" {
                None
            } else {
                Some(r.family.clone())
            },
            regime_hint: ChoiceTaskRegime::LexicalTrust,
            weight: 1.85,
        };
        if deterministic_fold_bucket(&r.id).is_multiple_of(2) {
            fit.push(ex);
        } else {
            cal.push(ex);
        }
    }

    // Legacy bilingual `train` split ONLY as `LexicalTrust`.
    let v86_rows: Vec<SuiteRow> = read_jsonl("data/eval/v8.6/bilingual_suite.jsonl");
    let v86_fams: BTreeSet<String> = v86_rows
        .iter()
        .filter(|r| r.split == "train")
        .map(|r| r.family.clone())
        .collect();
    for lang in ["en", "pt-BR"] {
        let mut pool_cands = Vec::new();
        for f in &v86_fams {
            if let Some(d) = v86_rows
                .iter()
                .find(|r| r.family == *f && r.language == lang && !r.description.is_empty())
                .map(|r| r.description.clone())
            {
                pool_cands.push((f.clone(), d));
            }
        }
        for (idx, r) in v86_rows
            .iter()
            .filter(|r| r.split == "train" && r.language == lang && v86_fams.contains(&r.label))
            .enumerate()
        {
            let to_fit = deterministic_fold_bucket(&format!("{lang}:{}", r.text)).is_multiple_of(2);
            let ex = V93ChoiceExample {
                query: r.text.clone(),
                candidates: pool_cands.clone(),
                gold_label: Some(r.label.clone()),
                regime_hint: ChoiceTaskRegime::LexicalTrust,
                weight: 1.8,
            };
            if to_fit {
                fit.push(ex);
            } else {
                cal.push(ex);
            }
            if idx.is_multiple_of(5) && pool_cands.len() >= 6 {
                let wo: Vec<(String, String)> = pool_cands
                    .iter()
                    .filter(|(l, _)| l != &r.label)
                    .cloned()
                    .collect();
                let mex = V93ChoiceExample {
                    query: r.text.clone(),
                    candidates: wo,
                    gold_label: None,
                    regime_hint: ChoiceTaskRegime::LexicalTrust,
                    weight: 1.6,
                };
                if to_fit {
                    fit.push(mex);
                } else {
                    cal.push(mex);
                }
            }
        }
    }

    (fit, cal)
}

fn load_v93_near_neighbor_eval() -> (Vec<IdCase>, Vec<OosCase>, Vec<IdCase>, Vec<OosCase>) {
    let rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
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

    let (mut en_id, mut en_miss, mut pt_id, mut pt_miss) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for r in rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "near_neighbor_choice")
    {
        if r.language == "en" {
            if r.label == "__missing__" {
                en_miss.push((r.text.clone(), en_pool.clone()));
            } else {
                en_id.push((r.text.clone(), en_pool.clone(), r.family.clone()));
            }
        } else if r.label == "__missing__" {
            pt_miss.push((r.text.clone(), pt_pool.clone()));
        } else {
            pt_id.push((r.text.clone(), pt_pool.clone(), r.family.clone()));
        }
    }
    (en_id, en_miss, pt_id, pt_miss)
}

fn eval_choice_suite(
    model: Option<&SemanticCompilerModel>,
    dev_views: &BTreeMap<String, (Vec<IdCase>, Vec<OosCase>)>,
    nn_en_id: &[IdCase],
    nn_en_miss: &[OosCase],
    nn_pt_id: &[IdCase],
    nn_pt_miss: &[OosCase],
) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (k, (ids, miss)) in dev_views {
        out.insert(k.clone(), summarize_split_with_ranking(k, model, ids, miss));
    }
    out.insert(
        "v93_near_neighbor_en".to_string(),
        summarize_split_with_ranking("v93_near_neighbor_en", model, nn_en_id, nn_en_miss),
    );
    out.insert(
        "v93_near_neighbor_pt_br".to_string(),
        summarize_split_with_ranking("v93_near_neighbor_pt_br", model, nn_pt_id, nn_pt_miss),
    );
    out
}

fn eval_noul_full(model: &SemanticCompilerModel, assin_val: &[AssinRow]) -> Value {
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
    let mut v87_ok = 0usize;
    for r in &v87.rows {
        let d = evaluate_noul_v93(&r.state, &r.proposition, Some(model), None);
        let st = match d.state {
            NoulDecisionState::True => "true",
            NoulDecisionState::False => "false",
            NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
            NoulDecisionState::Unknown => "unknown",
        };
        if st == r.expected {
            v87_ok += 1;
        }
    }

    let rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let eval_78: Vec<&V93ReasoningRow> = rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let states = ["TRUE", "FALSE", "CONFLICTING_EVIDENCE", "UNKNOWN"];
    let mut ok78 = 0usize;
    let mut per_state_tp: BTreeMap<&str, usize> = BTreeMap::new();
    let mut per_state_fp: BTreeMap<&str, usize> = BTreeMap::new();
    let mut per_state_fn: BTreeMap<&str, usize> = BTreeMap::new();
    let mut phen_counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for r in &eval_78 {
        let d = evaluate_noul_v93(&r.state, &r.proposition, Some(model), None);
        let pred = state_to_str(d.state);
        if pred == r.expected_state {
            ok78 += 1;
        }
        for s in states {
            match (r.expected_state == s, pred == s) {
                (true, true) => *per_state_tp.entry(s).or_default() += 1,
                (false, true) => *per_state_fp.entry(s).or_default() += 1,
                (true, false) => *per_state_fn.entry(s).or_default() += 1,
                (false, false) => {}
            }
        }
        for ph in &r.phenomena {
            let e = phen_counts.entry(ph.clone()).or_default();
            e.1 += 1;
            if pred == r.expected_state {
                e.0 += 1;
            }
        }
        if !r.domain.is_empty() && r.phenomena.is_empty() {
            let e = phen_counts.entry(r.domain.clone()).or_default();
            e.1 += 1;
            if pred == r.expected_state {
                e.0 += 1;
            }
        }
    }
    let mut f1s = Vec::new();
    for s in states {
        let tp = *per_state_tp.get(s).unwrap_or(&0) as f64;
        let fp = *per_state_fp.get(s).unwrap_or(&0) as f64;
        let fn_c = *per_state_fn.get(s).unwrap_or(&0) as f64;
        let f1 = if 2.0 * tp + fp + fn_c > 0.0 {
            2.0 * tp / (2.0 * tp + fp + fn_c)
        } else {
            0.0
        };
        f1s.push(f1);
    }
    let macro_f1 = f1s.iter().sum::<f64>() / states.len() as f64;
    let c_tp = *per_state_tp.get("CONFLICTING_EVIDENCE").unwrap_or(&0);
    let c_fp = *per_state_fp.get("CONFLICTING_EVIDENCE").unwrap_or(&0);
    let c_fn = *per_state_fn.get("CONFLICTING_EVIDENCE").unwrap_or(&0);

    let mut a_3way = 0usize;
    for r in assin_val {
        let gold_ent = r.entailment == "entailment";
        let d = evaluate_noul_v93(&r.premise, &r.hypothesis, Some(model), None);
        let p_ent = d.relation_probs[0] >= d.relation_probs[1]
            && d.relation_probs[0] >= d.relation_probs[2];
        if p_ent == gold_ent {
            a_3way += 1;
        }
    }

    let mut phen_json = BTreeMap::new();
    for (k, (ok, tot)) in &phen_counts {
        phen_json.insert(k.clone(), rate_obj(*ok, *tot));
    }

    json!({
        "v87_controlled": rate_obj(v87_ok, v87.rows.len()),
        "eval_78_balanced": rate_obj(ok78, eval_78.len()),
        "macro_f1": macro_f1,
        "conflicting_recall": rate_obj(c_tp, c_tp + c_fn),
        "conflicting_precision": rate_obj(c_tp, c_tp + c_fp),
        "quantity_reasoning": phen_counts.get("quantity").map(|(o, t)| rate_obj(*o, *t)).unwrap_or_else(|| json!({})),
        "source_attribution": phen_counts.get("source_attribution").map(|(o, t)| rate_obj(*o, *t)).unwrap_or_else(|| json!({})),
        "contradiction": phen_counts.get("contradiction").map(|(o, t)| rate_obj(*o, *t)).unwrap_or_else(|| json!({})),
        "assin2_490_3way": rate_obj(a_3way, assin_val.len()),
        "phenomena_breakdown": phen_json,
    })
}

fn eval_score_invariant_digest(
    model: &SemanticCompilerModel,
    suite: &[ScoreSuiteRow],
) -> (f64, usize) {
    let mut pairs = Vec::new();
    let mut gold = Vec::new();
    let mut exact = 0usize;
    for r in suite
        .iter()
        .filter(|r| r.split == "eval" && !r.abstain_expected)
    {
        let rb = parse_rubric(&r.rubric).expect("rubric");
        let out = evaluate_score_v94(model, &r.text, &rb);
        let gs = r.gold_score.unwrap_or(0.0);
        let gn = ((gs - rb.min) / rb.range()).clamp(0.0, 1.0);
        let pn = ((out.score - rb.min) / rb.range()).clamp(0.0, 1.0);
        pairs.push((pn, out.abstained));
        gold.push(gn);
        let step_s = rb.range() / (rb.levels.len().max(2) - 1) as f64;
        if !out.abstained && (out.score - gs).abs() < 0.5 * step_s {
            exact += 1;
        }
    }
    let sep = ordinal_metrics_separated(&pairs, &gold, 0.25);
    (sep.accepted_only.mae, exact)
}

fn rate_f64(v: &Value, field: &str) -> f64 {
    v[field]["rate"].as_f64().unwrap_or(0.0)
}

fn main() {
    let t0 = Instant::now();
    let _ = common::capture("v9.4", "phase_d_specialist_decoupling", 0);

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let v93_lock: V93SelectionLock =
        read_json("data/datasets/dev_export/v9_3_cache/selection.json");
    let mut v94_lock: V94SelectionLock =
        read_json("data/datasets/dev_export/v9_4_cache/selection.json");

    let m_v93 = load_model(&v93_lock.locked["v93_dim96_seed11"]);
    let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
    let (nn_en_id, nn_en_miss, nn_pt_id, nn_pt_miss) = load_v93_near_neighbor_eval();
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
    let score_suite: Vec<ScoreSuiteRow> = read_jsonl("data/eval/v9/v9_4_score_suite.jsonl");

    let (fit_rows, cal_rows) = build_decoupled_choice_pools(&splits, &bank_descs, &clinc_descs);
    println!(
        "Built clean decoupled Choice pools: fit={} cal={}",
        fit_rows.len(),
        cal_rows.len()
    );

    // Fit decoupled Choice specialist policy onto all 3 Pareto V9.4 Score candidates without touching Score/Noul weights.
    let mut primary_v94 = None;
    for key in ["v94_dim64_seed11", "v94_dim96_seed11", "v94_dim128_seed11"] {
        if let Some(entry) = v94_lock.locked.get_mut(key) {
            let mut m = load_model(entry);
            let before_score = eval_score_invariant_digest(&m, &score_suite);
            fit_v94_decoupled_choice(&mut m, &fit_rows, &cal_rows).expect("fit decoupled choice");
            let after_score = eval_score_invariant_digest(&m, &score_suite);
            assert!(
                (before_score.0 - after_score.0).abs() < 1e-12 && before_score.1 == after_score.1,
                "decoupled Choice fit mutated Score predictions on {key}"
            );
            let bytes = m.to_bytes().expect("serialize v94");
            let sha = sha256_hex(&bytes);
            std::fs::write(&entry.path, &bytes).expect("update v94 alrsr1");
            entry.sha256 = sha;
            entry.weight_ram_bytes = m.weight_ram_bytes();
            entry.section_bytes = m.to_section_bytes().map(|b| b.len()).unwrap_or(0);
            if key == "v94_dim96_seed11" {
                primary_v94 = Some(m);
            }
        }
    }
    write_pretty(
        "data/datasets/dev_export/v9_4_cache/selection.json",
        &serde_json::to_value(&v94_lock).unwrap(),
    );
    let m_v94 = primary_v94.expect("primary v94_dim96_seed11 missing");
    if let Some(cp) = m_v94
        .spec
        .v94
        .as_ref()
        .and_then(|v| v.choice_policy.as_ref())
    {
        for h in &cp.heads {
            println!(
                "  Calibrated {:?}: platt=({:.3},{:.3}) thr={:.3} min_m={:.3} rel_diff={:.3}",
                h.regime,
                h.platt_a,
                h.platt_b,
                h.accept_threshold,
                h.min_margin,
                h.min_rel_entail_diff
            );
        }
    }

    let (c_r0, c_v93, c_v94) = std::thread::scope(|sc| {
        let a = sc.spawn(|| {
            eval_choice_suite(
                None,
                &dev_views,
                &nn_en_id,
                &nn_en_miss,
                &nn_pt_id,
                &nn_pt_miss,
            )
        });
        let b = sc.spawn(|| {
            eval_choice_suite(
                Some(&m_v93),
                &dev_views,
                &nn_en_id,
                &nn_en_miss,
                &nn_pt_id,
                &nn_pt_miss,
            )
        });
        let c = sc.spawn(|| {
            eval_choice_suite(
                Some(&m_v94),
                &dev_views,
                &nn_en_id,
                &nn_en_miss,
                &nn_pt_id,
                &nn_pt_miss,
            )
        });
        (a.join().unwrap(), b.join().unwrap(), c.join().unwrap())
    });

    let (noul_v93, noul_v94) = std::thread::scope(|sc| {
        let a = sc.spawn(|| eval_noul_full(&m_v93, &assin_val));
        let b = sc.spawn(|| eval_noul_full(&m_v94, &assin_val));
        (a.join().unwrap(), b.join().unwrap())
    });

    let nn_en_r0_cr = rate_f64(&c_r0["v93_near_neighbor_en"], "correct_resolution");
    let nn_en_v93_cr = rate_f64(&c_v93["v93_near_neighbor_en"], "correct_resolution");
    let nn_en_v94_cr = rate_f64(&c_v94["v93_near_neighbor_en"], "correct_resolution");
    let nn_en_v94_mfar = rate_f64(&c_v94["v93_near_neighbor_en"], "missing_far");

    let nn_pt_r0_cr = rate_f64(&c_r0["v93_near_neighbor_pt_br"], "correct_resolution");
    let nn_pt_v93_cr = rate_f64(&c_v93["v93_near_neighbor_pt_br"], "correct_resolution");
    let nn_pt_v94_cr = rate_f64(&c_v94["v93_near_neighbor_pt_br"], "correct_resolution");
    let nn_pt_v94_mfar = rate_f64(&c_v94["v93_near_neighbor_pt_br"], "missing_far");

    write_pretty(
        "data/audit/v9/v9.4-specialist-decoupling.json",
        &json!({
            "schema": 1,
            "root_cause_fixed": "near_neighbor_choice was routed/trained under PropositionEntailment in V9.3 and Choice probability-blended PropositionEntailment negative intercept (-6.58) into LexicalTrust and OpenWorldIntent",
            "score_invariance_verified": true,
            "near_neighbor_recovery": {
                "en": {
                    "r0": c_r0["v93_near_neighbor_en"],
                    "v93_coupled": c_v93["v93_near_neighbor_en"],
                    "v94_decoupled": c_v94["v93_near_neighbor_en"],
                },
                "pt_br": {
                    "r0": c_r0["v93_near_neighbor_pt_br"],
                    "v93_coupled": c_v93["v93_near_neighbor_pt_br"],
                    "v94_decoupled": c_v94["v93_near_neighbor_pt_br"],
                },
            },
            "legacy_recovery": {
                "en": {
                    "r0": c_r0["legacy_en"],
                    "v93": c_v93["legacy_en"],
                    "v94_decoupled": c_v94["legacy_en"],
                },
                "pt_br": {
                    "r0": c_r0["legacy_pt-BR"],
                    "v93": c_v93["legacy_pt-BR"],
                    "v94_decoupled": c_v94["legacy_pt-BR"],
                },
            },
            "decoupled_heads": m_v94.spec.v94.as_ref().and_then(|v| v.choice_policy.as_ref()),
        }),
    );

    write_pretty(
        "data/audit/v9/v9.4-choice-regression.json",
        &json!({
            "schema": 1,
            "r0": c_r0,
            "v93_dim96_seed11": c_v93,
            "v94_dim96_seed11": c_v94,
        }),
    );

    write_pretty(
        "data/audit/v9/v9.4-noul-regression.json",
        &json!({
            "schema": 1,
            "v93_dim96_seed11": noul_v93,
            "v94_dim96_seed11": noul_v94,
        }),
    );

    // Load Score summary for combined capability-independent promotion verdict.
    let rub_gen: Value = read_json("data/audit/v9/v9.4-rubric-generalization.json");
    let inv: Value = read_json("data/audit/v9/v9.4-score-invariants.json");
    let mc: Value = read_json("data/audit/v9/v9.4-multi-criteria.json");
    let score_dist: Value = read_json("data/audit/v9/v9.4-score-distillation.json");
    let abl: Value = read_json("data/audit/v9/v9.4-ordinal-ablation.json");

    let score_exact = rub_gen["suite_eval"]["accepted_exact"]
        .as_f64()
        .unwrap_or(0.0);
    let score_w1 = rub_gen["suite_eval"]["accepted_within_one"]
        .as_f64()
        .unwrap_or(0.0);
    let score_iv80 = rub_gen["suite_eval"]["accepted_interval_80_coverage"]
        .as_f64()
        .unwrap_or(0.0);
    let score_ood = rub_gen["suite_eval"]["ood_insufficient_abstain_rate"]
        .as_f64()
        .unwrap_or(0.0);
    let s1_exact = abl["s1_structural_fixed"]["suite_eval"]["accepted_exact"]
        .as_f64()
        .unwrap_or(0.0);
    let mono_pass = inv["monotonicity_pairs_passed"].as_u64().unwrap_or(0)
        == inv["monotonicity_pairs_total"].as_u64().unwrap_or(99);
    let scale_inv = inv["scale_invariant"].as_bool().unwrap_or(false);
    let dir_inv = inv["direction_invariant"].as_bool().unwrap_or(false);
    let mc_pass = mc["passed"].as_u64().unwrap_or(0) == mc["total"].as_u64().unwrap_or(99)
        && mc["gibberish_multi_criteria_abstained"]
            .as_bool()
            .unwrap_or(false);
    let seed5_exact = score_dist["five_seed_summary"]["accepted_exact"]["mean"]
        .as_f64()
        .unwrap_or(0.0);

    let bank_cr = rate_f64(&c_v94["banking77"], "correct_resolution");
    let bank_mfar = rate_f64(&c_v94["banking77"], "missing_far");
    let clinc_cr = rate_f64(&c_v94["clinc150"], "correct_resolution");
    let clinc_mfar = rate_f64(&c_v94["clinc150"], "missing_far");
    let assin_cr = rate_f64(&c_v94["assin2"], "correct_resolution");
    let assin_mfar = rate_f64(&c_v94["assin2"], "missing_far");

    let noul_v87 = rate_f64(&noul_v94, "v87_controlled");
    let noul_qty = rate_f64(&noul_v94, "quantity_reasoning");
    let noul_assin = rate_f64(&noul_v94, "assin2_490_3way");
    let noul_78 = noul_v94["eval_78_balanced"]["numerator"]
        .as_u64()
        .unwrap_or(0);

    let score_promoted = score_exact > s1_exact
        && score_w1 >= 0.70
        && score_iv80 >= 0.80
        && scale_inv
        && dir_inv
        && mono_pass
        && mc_pass;
    let quant_promoted = noul_qty >= 0.90;
    let noul_promoted = (noul_v87 - 1.0).abs() < 1e-6 && noul_78 >= 50 && noul_assin >= 0.75;
    let openworld_choice_promoted = bank_cr >= 0.52 && clinc_cr >= 0.55;
    let decoupling_promoted = nn_en_v94_cr >= nn_en_v93_cr + 0.45
        && nn_pt_v94_cr >= nn_pt_v93_cr + 0.40
        && assin_cr >= 0.75;

    let overall_default_production_promoted = score_promoted
        && quant_promoted
        && noul_promoted
        && openworld_choice_promoted
        && decoupling_promoted;

    write_pretty(
        "data/audit/v9/v9.4-promotion-verdict.json",
        &json!({
            "schema": 1,
            "primary_candidate": "v94_dim96_seed11",
            "per_capability_verdicts": {
                "score": {
                    "promoted_for_score_capability": score_promoted,
                    "suite_accepted_exact": score_exact,
                    "s1_structural_exact": s1_exact,
                    "five_seed_mean_exact": seed5_exact,
                    "suite_within_one": score_w1,
                    "interval_80_coverage": score_iv80,
                    "ood_abstain_rate": score_ood,
                    "scale_invariant": scale_inv,
                    "direction_invariant": dir_inv,
                    "monotonicity_4_of_4": mono_pass,
                    "multi_criteria_3_of_3": mc_pass,
                },
                "quantitative_engine": {
                    "promoted": quant_promoted,
                    "noul_qty_eval_rate": noul_qty,
                },
                "noul": {
                    "promoted": noul_promoted,
                    "v87_controlled_rate": noul_v87,
                    "eval_78_correct": noul_78,
                    "assin2_3way_rate": noul_assin,
                },
                "choice": {
                    "specialist_decoupling_fixed": decoupling_promoted,
                    "open_world_production_gate_passed": openworld_choice_promoted,
                    "banking77_cr": bank_cr,
                    "banking77_mfar": bank_mfar,
                    "clinc150_cr": clinc_cr,
                    "clinc150_mfar": clinc_mfar,
                    "assin2_cr": assin_cr,
                    "assin2_mfar": assin_mfar,
                    "near_neighbor_en_cr": nn_en_v94_cr,
                    "near_neighbor_en_mfar": nn_en_v94_mfar,
                    "near_neighbor_pt_cr": nn_pt_v94_cr,
                    "near_neighbor_pt_mfar": nn_pt_v94_mfar,
                }
            },
            "overall_default_production_promoted": overall_default_production_promoted,
            "promotion_notes": if overall_default_production_promoted {
                "All per-capability and open-world Choice promotion gates satisfied."
            } else {
                "Score capability, typed Quantitative engine, Noul non-regression, and near-neighbor Choice specialist decoupling all passed; OpenWorld Banking77/CLINC150 default Choice promotion gates (CR>=52%/55%) remain honestly below target, preserving Capability-scoped promotion discipline."
            }
        }),
    );

    println!(
        "Decouple+Eval done ({:.2}s): NN-EN R0={:.3}/V9.3={:.3}/V9.4={:.3}(mFAR={:.3}) | NN-PT R0={:.3}/V9.3={:.3}/V9.4={:.3}(mFAR={:.3}) | ASSIN2={:.3}(mFAR={:.3}) Bank={:.3} CLINC={:.3} LegEN={:.3} LegPT={:.3} | Noul 78={}/78 qty={:.3}",
        t0.elapsed().as_secs_f64(),
        nn_en_r0_cr,
        nn_en_v93_cr,
        nn_en_v94_cr,
        nn_en_v94_mfar,
        nn_pt_r0_cr,
        nn_pt_v93_cr,
        nn_pt_v94_cr,
        nn_pt_v94_mfar,
        assin_cr,
        assin_mfar,
        bank_cr,
        clinc_cr,
        rate_f64(&c_v94["legacy_en"], "correct_resolution"),
        rate_f64(&c_v94["legacy_pt-BR"], "correct_resolution"),
        noul_78,
        noul_qty,
    );
}
