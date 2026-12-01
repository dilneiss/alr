//! ALR V9.5 Comprehensive Pure-Rust Benchmark Suite.
//!
//! Evaluates trained `ALRSR1` `v95` candidates (primary, M0..M7, D0..D7,
//! 8/16/32/64 MiB capacity ladder, and 5-seed stability) strictly in pure Rust
//! (zero ONNX dependencies) across:
//! - G0..G10 + zero-shot ES Choice generalization
//! - Open-world Choice benchmarks & R0 lexical retention
//! - Multilingual EN / PT-BR / Cross-lingual / ES / ASCII-folded transfer
//! - Noul 4-state + ASSIN2 + fresh 3-way paraphrase contradictions
//! - Fresh quantitative Noul & Score suite (`v9_5_fresh_quantity_suite.jsonl`)
//! - Unseen & cross-lingual Score rubrics without prefix/bypass hacks + invariances
//! - Group/language calibration ECE & split-conformal intervals
//! - Candidate-count scaling latency (`K = 3, 15, 30, 50, 100, 150`) & memory footprint
//! - Preregistered promotion gate verdict (`v9.5-promotion-verdict.json`).

#[path = "common/mod.rs"]
#[allow(dead_code)]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_choice::{
    decide as dynamic_choice_r0, Candidate as DcCandidate, DynamicChoiceOptions,
};
use alr_models::dynamic_score::{ordinal_metrics_separated, parse_rubric, ScoreDirection};
use alr_models::external_datasets::sha256_hex;
use alr_models::jev_playground::NoulDecisionState;
use alr_models::noul_v93::evaluate_noul_v93;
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

#[derive(Deserialize)]
#[allow(dead_code)]
struct ManifestRunEntry {
    run_id: String,
    path: String,
    sha256: String,
    #[serde(default)]
    bytes: usize,
    #[serde(default)]
    mib: f64,
    #[serde(default)]
    dim: usize,
    #[serde(default)]
    hidden_dir: usize,
    #[serde(default)]
    num_layers: usize,
    #[serde(default)]
    vocab_size: usize,
    #[serde(default)]
    seed: u64,
    #[serde(default)]
    nli_mode: String,
}

#[derive(Deserialize)]
struct ModelManifest {
    runs: Vec<ManifestRunEntry>,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct LockedCandidateEntry {
    path: String,
    sha256: String,
    #[serde(default)]
    weight_ram_bytes: usize,
}

#[derive(Deserialize)]
struct V94SelectionLock {
    primary_candidate: String,
    locked: BTreeMap<String, LockedCandidateEntry>,
}

#[derive(Deserialize)]
struct V95CandJson {
    label: String,
    description: String,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct V95SuiteRow {
    id: String,
    split: String,
    task: String,
    gen_level: String,
    language: String,
    candidate_language: String,
    #[serde(default)]
    family: String,
    text: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    candidates: Vec<V95CandJson>,
    #[serde(default)]
    rubric: Option<Value>,
    #[serde(default)]
    gold_score: Option<f64>,
    #[serde(default)]
    abstain_expected: Option<bool>,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct FreshQuantityRow {
    id: String,
    task: String,
    language: String,
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    phenomenon: String,
    #[serde(default)]
    rubric: Option<Value>,
    #[serde(default)]
    target_norm: Option<f64>,
    #[serde(default)]
    ood: bool,
}

#[derive(Deserialize)]
struct Nli3Row {
    id: String,
    language: String,
    state: String,
    proposition: String,
    label: String,
    relation: String,
    phenomenon: String,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct ScoreSuiteRow {
    split: String,
    gen_level: String,
    language: String,
    text: String,
    rubric: Value,
    gold_score: Option<f64>,
    abstain_expected: bool,
}

#[derive(Deserialize)]
struct V93ReasoningRow {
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

fn load_alrsr1(path: &str, expected_sha: Option<&str>) -> SemanticCompilerModel {
    let raw = std::fs::read(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    if let Some(sha) = expected_sha {
        assert_eq!(sha256_hex(&raw), sha, "sha256 mismatch for {path}");
    }
    SemanticCompilerModel::from_bytes(&raw).unwrap_or_else(|e| panic!("decode {path}: {e}"))
}

fn fold_accents_only(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        let mapped = match ch {
            'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
            'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'A',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'É' | 'È' | 'Ê' | 'Ë' => 'E',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'Í' | 'Ì' | 'Î' | 'Ï' => 'I',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
            'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'O',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'Ú' | 'Ù' | 'Û' | 'Ü' => 'U',
            'ç' => 'c',
            'Ç' => 'C',
            'ñ' => 'n',
            'Ñ' => 'N',
            other => other,
        };
        out.push(mapped);
    }
    out
}

fn eval_choice_split(
    name: &str,
    model: Option<&SemanticCompilerModel>,
    id_cases: &[IdCase],
    miss_cases: &[OosCase],
) -> Value {
    let mut top1 = 0usize;
    let mut r3 = 0usize;
    let mut r5 = 0usize;
    let mut acc = 0usize;
    let mut right_acc = 0usize;
    let mut right_abstain = 0usize;
    let mut wrong_acc = 0usize;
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
            right_abstain += 1;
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
        "top1_lost_to_abstention": if top1 > 0 { right_abstain as f64 / top1 as f64 } else { 0.0 },
        "missing_far": miss_fa as f64 / mn,
        "ece": ece,
        "brier": if acc > 0 { brier_sum / acc as f64 } else { 0.0 },
    })
}

fn eval_v95_generalization_slices(
    model: Option<&SemanticCompilerModel>,
    rows: &[V95SuiteRow],
    fold_pt: bool,
) -> Value {
    let mut by_gen: BTreeMap<String, (Vec<IdCase>, Vec<OosCase>)> = BTreeMap::new();
    let mut by_lang: BTreeMap<String, (Vec<IdCase>, Vec<OosCase>)> = BTreeMap::new();

    for r in rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "choice")
    {
        let q_txt = if fold_pt {
            fold_accents_only(&r.text)
        } else {
            r.text.clone()
        };
        let cands: Vec<NamedCand> = r
            .candidates
            .iter()
            .map(|c| {
                let d = if fold_pt {
                    fold_accents_only(&c.description)
                } else {
                    c.description.clone()
                };
                (c.label.clone(), d)
            })
            .collect();
        let entry_g = by_gen.entry(r.gen_level.clone()).or_default();
        let lang_key = if r.language != r.candidate_language && r.language != "es" {
            format!("{}->{}", r.language, r.candidate_language)
        } else {
            r.language.clone()
        };
        let entry_l = by_lang.entry(lang_key).or_default();

        if r.label == "__missing__" {
            entry_g.1.push((q_txt.clone(), cands.clone()));
            entry_l.1.push((q_txt, cands));
        } else {
            entry_g
                .0
                .push((q_txt.clone(), cands.clone(), r.label.clone()));
            entry_l.0.push((q_txt, cands, r.label.clone()));
        }
    }

    let mut gen_json = serde_json::Map::new();
    let mut overall_id = Vec::new();
    let mut overall_miss = Vec::new();
    for (k, (ids, oos)) in &by_gen {
        overall_id.extend(ids.clone());
        overall_miss.extend(oos.clone());
        gen_json.insert(k.clone(), eval_choice_split(k, model, ids, oos));
    }

    let mut lang_json = serde_json::Map::new();
    for (k, (ids, oos)) in &by_lang {
        lang_json.insert(k.clone(), eval_choice_split(k, model, ids, oos));
    }

    json!({
        "overall_id_and_ood": eval_choice_split("v95_all", model, &overall_id, &overall_miss),
        "by_gen_level": Value::Object(gen_json),
        "by_language_pair": Value::Object(lang_json),
    })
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

fn eval_score_v95_and_v94(
    model: &SemanticCompilerModel,
    query: &str,
    rubric_v: &Value,
) -> alr_models::dynamic_score::RubricScoreOutcome {
    let rb = parse_rubric(rubric_v).expect("rubric");
    if model.spec.v95.is_some() {
        evaluate_score_v95(model, query, &rb)
    } else {
        evaluate_score_v94(model, query, &rb)
    }
}

fn eval_noul_any(
    model: &SemanticCompilerModel,
    state: &str,
    prop: &str,
) -> alr_models::noul_v93::NoulV93Outcome {
    if model.spec.v95.is_some() {
        evaluate_noul_v95(state, prop, model)
    } else {
        evaluate_noul_v93(state, prop, Some(model), None)
    }
}

fn eval_full_noul_suite(
    model: &SemanticCompilerModel,
    assin_val: &[AssinRow],
    nli_rows: &[Nli3Row],
) -> Value {
    let v87: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
    let mut v87_ok = 0usize;
    let mut v87_failures = Vec::new();
    for r in &v87.rows {
        let d = eval_noul_any(model, &r.state, &r.proposition);
        let st = match d.state {
            NoulDecisionState::True => "true",
            NoulDecisionState::False => "false",
            NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
            NoulDecisionState::Unknown => "unknown",
        };
        if st == r.expected {
            v87_ok += 1;
        } else {
            v87_failures.push(json!({
                "state": r.state,
                "proposition": r.proposition,
                "expected": r.expected,
                "observed": st,
                "probs": d.relation_probs,
                "reason": d.reason,
            }));
        }
    }

    let rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let eval_78: Vec<&V93ReasoningRow> = rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let states = ["TRUE", "FALSE", "CONFLICTING_EVIDENCE", "UNKNOWN"];
    let mut ok78 = 0usize;
    let mut qty_ok = 0usize;
    let mut qty_tot = 0usize;
    let mut tp = [0usize; 4];
    let mut fp = [0usize; 4];
    let mut fn_c = [0usize; 4];
    for r in &eval_78 {
        let d = eval_noul_any(model, &r.state, &r.proposition);
        let pred = match d.state {
            NoulDecisionState::True => "TRUE",
            NoulDecisionState::False => "FALSE",
            NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
            NoulDecisionState::Unknown => "UNKNOWN",
        };
        if pred == r.expected_state {
            ok78 += 1;
        }
        if r.phenomena.iter().any(|p| p == "quantity") {
            qty_tot += 1;
            if pred == r.expected_state {
                qty_ok += 1;
            }
        }
        for (i, s) in states.iter().enumerate() {
            match (r.expected_state == *s, pred == *s) {
                (true, true) => tp[i] += 1,
                (false, true) => fp[i] += 1,
                (true, false) => fn_c[i] += 1,
                (false, false) => {}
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

    let mut assin_ok = 0usize;
    let mut assin_bin_ok = 0usize;
    for r in assin_val {
        let d = eval_noul_any(model, &r.premise, &r.hypothesis);
        // `NoulV93Outcome.relation_probs` is [p_entail, p_contradict, p_neutral].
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
            assin_ok += 1;
        }
    }

    // Fresh NLI 3-way & paraphrase contradiction suite (`v9_5_nli_3way_suite.jsonl`)
    let mut nli95_state_ok = 0usize;
    let mut nli95_rel_ok = 0usize;
    let mut nli95_details = Vec::new();
    for r in nli_rows {
        let d = eval_noul_any(model, &r.state, &r.proposition);
        let pred_st = match d.state {
            NoulDecisionState::True => "TRUE",
            NoulDecisionState::False => "FALSE",
            NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
            NoulDecisionState::Unknown => "UNKNOWN",
        };
        let pred_rel = if d.relation_probs[0] >= d.relation_probs[1]
            && d.relation_probs[0] >= d.relation_probs[2]
        {
            "ENTAILMENT"
        } else if d.relation_probs[1] >= d.relation_probs[2] {
            "CONTRADICTION"
        } else {
            "NEUTRAL"
        };
        if pred_st == r.label {
            nli95_state_ok += 1;
        }
        if pred_rel == r.relation {
            nli95_rel_ok += 1;
        }
        nli95_details.push(json!({
            "id": r.id,
            "language": r.language,
            "phenomenon": r.phenomenon,
            "gold_state": r.label,
            "pred_state": pred_st,
            "gold_relation": r.relation,
            "pred_relation": pred_rel,
            "probs": d.relation_probs,
        }));
    }

    // Measure single-query Noul latency (20 iterations)
    let t0 = Instant::now();
    for _ in 0..20 {
        let _ = eval_noul_any(model, &eval_78[0].state, &eval_78[0].proposition);
    }
    let noul_ms = t0.elapsed().as_secs_f64() * 1e3 / 20.0;

    json!({
        "v87_controlled": rate_obj(v87_ok, v87.rows.len()),
        "v87_failures": v87_failures,
        "eval_78_4state": rate_obj(ok78, eval_78.len()),
        "eval_78_macro_f1": macro_f1,
        "conflicting_recall": rate_obj(tp[2], tp[2] + fn_c[2]),
        "conflicting_precision": rate_obj(tp[2], tp[2] + fp[2]),
        "historical_quantity_regression": rate_obj(qty_ok, qty_tot),
        "assin2_binary_entailment": rate_obj(assin_bin_ok, assin_val.len()),
        "assin2_calibrated_match": rate_obj(assin_ok, assin_val.len()),
        "v95_fresh_nli_4state": rate_obj(nli95_state_ok, nli_rows.len()),
        "v95_fresh_nli_3way": rate_obj(nli95_rel_ok, nli_rows.len()),
        "v95_fresh_nli_details": nli95_details,
        "noul_single_call_ms": noul_ms,
    })
}

fn eval_score_comprehensive(
    model: &SemanticCompilerModel,
    v94_score: &[ScoreSuiteRow],
    v95_rows: &[V95SuiteRow],
    assin_val: &[AssinRow],
) -> Value {
    let run_score_list = |items: Vec<(String, Value, Option<f64>, bool, String)>| {
        let mut norm_pairs = Vec::new();
        let mut norm_gold = Vec::new();
        let mut acc = 0usize;
        let mut exact = 0usize;
        let mut within1 = 0usize;
        let mut ood_tot = 0usize;
        let mut ood_abs = 0usize;
        let mut iv_hit = 0usize;
        let mut iw_sum = 0.0f64;
        let mut ece_bins = [(0usize, 0.0f64, 0.0f64); 10];
        let mut cross_tot = 0usize;
        let mut cross_acc = 0usize;
        let mut cross_ex = 0usize;

        for (txt, rb_v, gs_opt, abs_exp, gl) in items {
            let rb = parse_rubric(&rb_v).expect("rubric");
            let out = eval_score_v95_and_v94(model, &txt, &rb_v);
            if abs_exp {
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
                cross_tot += 1;
                if !out.abstained {
                    cross_acc += 1;
                    if is_ex {
                        cross_ex += 1;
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
                "total": cross_tot,
                "accepted": cross_acc,
                "coverage": cross_acc as f64 / cross_tot.max(1) as f64,
                "exact": cross_ex as f64 / cross_acc.max(1) as f64,
            }
        })
    };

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

    // ASSIN2 STS: check raw prefixed safety (must abstain!) AND structured explicit `sts_pair`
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
    let mut sts_acc = 0usize;
    let mut sts_ex = 0usize;
    let mut sts_w1 = 0usize;
    let mut sts_iv = 0usize;
    let mut raw_prefixed_accepted = 0usize;
    let mut pairs = Vec::new();
    let mut gold = Vec::new();

    for r in assin_val {
        let pref = format!("Premise: {} || Hypothesis: {}", r.premise, r.hypothesis);
        let raw_out = if model.spec.v95.is_some() {
            evaluate_score_v95(model, &pref, &sts_rubric)
        } else {
            evaluate_score_v94(model, &pref, &sts_rubric)
        };
        if !raw_out.abstained {
            raw_prefixed_accepted += 1;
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
            if (out.score - r.similarity).abs() <= 1.0 + 1e-9 {
                sts_w1 += 1;
            }
            if r.similarity >= out.interval_80.0 - 1e-6 && r.similarity <= out.interval_80.1 + 1e-6
            {
                sts_iv += 1;
            }
        }
    }
    let sep = ordinal_metrics_separated(&pairs, &gold, 1.0);

    // Gibberish `Premise:` prefix safety check
    let gib_out = if model.spec.v95.is_some() {
        evaluate_score_v95(
            model,
            "Premise: bananas orbit Jupiter moons || Hypothesis: cheese flavor",
            &sts_rubric,
        )
    } else {
        evaluate_score_v94(
            model,
            "Premise: bananas orbit Jupiter moons || Hypothesis: cheese flavor",
            &sts_rubric,
        )
    };

    // Scale & direction invariances
    let rb_asc = parse_rubric(&json!({
        "direction": "ascending",
        "min": 0.0,
        "max": 4.0,
        "levels": ["none: nominal operation", "minor: small visual glitch", "moderate: retry needed", "high: core workflow halted", "critical: fund loss or breach"]
    })).unwrap();
    let rb_10 = parse_rubric(&json!({
        "direction": "ascending",
        "min": 10.0,
        "max": 50.0,
        "levels": ["none: nominal operation", "minor: small visual glitch", "moderate: retry needed", "high: core workflow halted", "critical: fund loss or breach"]
    })).unwrap();
    let q_t = "Core login gateway blocked customers across Europe all morning.";
    let o_asc = if model.spec.v95.is_some() {
        evaluate_score_v95(model, q_t, &rb_asc)
    } else {
        evaluate_score_v94(model, q_t, &rb_asc)
    };
    let o_10 = if model.spec.v95.is_some() {
        evaluate_score_v95(model, q_t, &rb_10)
    } else {
        evaluate_score_v94(model, q_t, &rb_10)
    };

    let t0 = Instant::now();
    for _ in 0..20 {
        let _ = if model.spec.v95.is_some() {
            evaluate_score_v95(model, q_t, &rb_asc)
        } else {
            evaluate_score_v94(model, q_t, &rb_asc)
        };
    }
    let score_ms = t0.elapsed().as_secs_f64() * 1e3 / 20.0;

    json!({
        "v94_score_suite": run_score_list(v94_items),
        "v95_multilingual_score": run_score_list(v95_items),
        "assin2_sts_explicit": {
            "total": assin_val.len(),
            "coverage": sts_acc as f64 / assin_val.len().max(1) as f64,
            "accepted_exact": sts_ex as f64 / sts_acc.max(1) as f64,
            "accepted_within_one": sts_w1 as f64 / sts_acc.max(1) as f64,
            "spearman": sep.accepted_only.spearman,
            "interval_80_coverage": sts_iv as f64 / sts_acc.max(1) as f64,
        },
        "prefix_bypass_safety": {
            "gibberish_premise_abstained": gib_out.abstained,
            "raw_prefixed_assin_accepted": raw_prefixed_accepted,
        },
        "invariance_checks": {
            "normalized_diff_under_affine_scale": (o_asc.normalized - o_10.normalized).abs(),
            "scale_invariant": (o_asc.normalized - o_10.normalized).abs() < 1e-6,
            "monotone": o_asc.monotone && o_10.monotone,
            "direction_enum_supported": ScoreDirection::Descending.as_str() == "descending",
        },
        "score_single_call_ms": score_ms,
    })
}

fn eval_fresh_quantity(model: &SemanticCompilerModel, rows: &[FreshQuantityRow]) -> Value {
    let mut noul_tot = 0usize;
    let mut noul_ok = 0usize;
    let mut score_tot = 0usize;
    let mut score_ok = 0usize;
    let mut details = Vec::new();
    for r in rows {
        if r.task == "noul" {
            noul_tot += 1;
            let out = eval_noul_any(model, &r.state, &r.proposition);
            let pred = match out.state {
                NoulDecisionState::True => "TRUE",
                NoulDecisionState::False => "FALSE",
                NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
                NoulDecisionState::Unknown => "UNKNOWN",
            };
            let ok = pred == r.label;
            if ok {
                noul_ok += 1;
            }
            details.push(json!({
                "id": r.id, "task": "noul", "phenomenon": r.phenomenon,
                "expected": r.label, "pred": pred, "ok": ok
            }));
        } else if r.task == "score" {
            score_tot += 1;
            let rb_v = r.rubric.as_ref().unwrap();
            let out = eval_score_v95_and_v94(model, &r.state, rb_v);
            let target = r.target_norm.unwrap_or(0.0);
            let ok = !out.abstained && (out.normalized - target).abs() <= 0.34;
            if ok {
                score_ok += 1;
            }
            details.push(json!({
                "id": r.id, "task": "score", "phenomenon": r.phenomenon,
                "target_norm": target, "pred_norm": out.normalized, "abstained": out.abstained, "ok": ok
            }));
        }
    }
    json!({
        "noul_quantity": rate_obj(noul_ok, noul_tot),
        "score_quantity": rate_obj(score_ok, score_tot),
        "total_fresh_quantity": rate_obj(noul_ok + score_ok, noul_tot + score_tot),
        "details": details,
    })
}

fn eval_k_latency(
    model: &SemanticCompilerModel,
    b77_cands: &[NamedCand],
    c150_cands: &[NamedCand],
) -> Value {
    let mut pool = Vec::new();
    pool.extend_from_slice(c150_cands);
    pool.extend_from_slice(b77_cands);
    let q = "Customer requested emergency stop on an outbound international payment.";
    let mut entries = serde_json::Map::new();
    for k in [3usize, 15, 30, 50, 100, 150] {
        let sub = &pool[..k.min(pool.len())];
        // Warm up runtime matrices + tokenizer trie once.
        let _ = model.decide(q, sub);
        let iters = if k <= 30 { 25 } else { 8 };
        let mut warm_durs = Vec::with_capacity(iters);
        for _ in 0..iters {
            let t0 = Instant::now();
            let _ = model.decide(q, sub);
            warm_durs.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        warm_durs.sort_by(|a, b| a.total_cmp(b));

        let mut cold_durs = Vec::with_capacity(iters);
        for _ in 0..iters {
            if let Some(v95) = &model.spec.v95 {
                v95.clear_text_cache();
            }
            let t0 = Instant::now();
            let _ = model.decide(q, sub);
            cold_durs.push(t0.elapsed().as_secs_f64() * 1e3);
        }
        cold_durs.sort_by(|a, b| a.total_cmp(b));
        entries.insert(
            format!("K_{k}"),
            json!({
                "p50_ms": warm_durs[warm_durs.len() / 2],
                "warm_pool_p50_ms": warm_durs[warm_durs.len() / 2],
                "warm_min_ms": warm_durs[0],
                "warm_max_ms": warm_durs[warm_durs.len() - 1],
                "cold_uncached_p50_ms": cold_durs[cold_durs.len() / 2],
                "cold_min_ms": cold_durs[0],
                "cold_max_ms": cold_durs[cold_durs.len() - 1],
            }),
        );
    }
    Value::Object(entries)
}

fn eval_lexical_retention_r0(
    model: &SemanticCompilerModel,
    dev_views: &BTreeMap<String, (Vec<IdCase>, Vec<OosCase>)>,
) -> Value {
    let mut out = serde_json::Map::new();
    for split in [
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
    ] {
        if let Some((ids, oos)) = dev_views.get(split) {
            let mut r0_ok = 0usize;
            for (q, cands, gold) in ids {
                let dc: Vec<DcCandidate> = cands
                    .iter()
                    .map(|(l, d)| DcCandidate {
                        label: l.clone(),
                        description: d.clone(),
                    })
                    .collect();
                let res = dynamic_choice_r0(q, &dc, None, &DynamicChoiceOptions::default());
                if !res.abstained && res.choice.as_deref() == Some(gold.as_str()) {
                    r0_ok += 1;
                }
            }
            let r0_rate = r0_ok as f64 / ids.len().max(1) as f64;
            let m95 = eval_choice_split(split, Some(model), ids, oos);
            let m95_res = m95["correct_resolution"].as_f64().unwrap_or(0.0);
            out.insert(
                split.to_string(),
                json!({
                    "r0_correct_resolution": r0_rate,
                    "v95_correct_resolution": m95_res,
                    "v95_top1": m95["top1"],
                    "delta_vs_r0": m95_res - r0_rate,
                    "retained_or_improved": m95_res >= r0_rate - 0.01,
                }),
            );
        }
    }
    Value::Object(out)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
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
    let (nn_en_id, nn_en_miss, nn_pt_id, nn_pt_miss) = load_v93_near_neighbor_eval();
    let v95_rows: Vec<V95SuiteRow> = read_jsonl("data/eval/v9/v9_5_multilingual_suite.jsonl");
    let fresh_qty: Vec<FreshQuantityRow> =
        read_jsonl("data/eval/v9/v9_5_fresh_quantity_suite.jsonl");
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

    // Load baseline V9.4 frozen candidate
    let v94_lock: V94SelectionLock =
        read_json("data/datasets/dev_export/v9_4_cache/selection.json");
    let m94_entry = &v94_lock.locked[&v94_lock.primary_candidate];
    let m94 = load_alrsr1(&m94_entry.path, Some(&m94_entry.sha256));

    let manifest: ModelManifest = read_json("data/cache/v9_5_models/manifest.json");
    let pri_entry = manifest
        .runs
        .iter()
        .find(|r| r.run_id == "v95_primary_seed11")
        .expect("missing v95_primary_seed11 in manifest.json");
    let m95 = load_alrsr1(&pri_entry.path, Some(&pri_entry.sha256));

    println!(
        "Evaluating v95_primary_seed11 ({:.2} MiB, {} B weights)...",
        pri_entry.mib,
        m95.weight_ram_bytes()
    );

    // 1. Open-World Choice across all splits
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
    let mut choice_v95 = serde_json::Map::new();
    let mut choice_v94 = serde_json::Map::new();
    for s in split_order {
        if let Some((ids, oos)) = dev_views.get(s) {
            choice_v95.insert(s.to_string(), eval_choice_split(s, Some(&m95), ids, oos));
            choice_v94.insert(s.to_string(), eval_choice_split(s, Some(&m94), ids, oos));
        }
    }
    choice_v95.insert(
        "v9_3_nn_en".to_string(),
        eval_choice_split("v9_3_nn_en", Some(&m95), &nn_en_id, &nn_en_miss),
    );
    choice_v95.insert(
        "v9_3_nn_pt".to_string(),
        eval_choice_split("v9_3_nn_pt", Some(&m95), &nn_pt_id, &nn_pt_miss),
    );
    choice_v94.insert(
        "v9_3_nn_en".to_string(),
        eval_choice_split("v9_3_nn_en", Some(&m94), &nn_en_id, &nn_en_miss),
    );
    choice_v94.insert(
        "v9_3_nn_pt".to_string(),
        eval_choice_split("v9_3_nn_pt", Some(&m94), &nn_pt_id, &nn_pt_miss),
    );

    let k_latency = eval_k_latency(&m95, &b77_cands, &c150_cands);

    let gen_v95 = eval_v95_generalization_slices(Some(&m95), &v95_rows, false);
    let gen_v95_folded = eval_v95_generalization_slices(Some(&m95), &v95_rows, true);
    let gen_v94 = eval_v95_generalization_slices(Some(&m94), &v95_rows, false);
    let gen_r0 = eval_v95_generalization_slices(None, &v95_rows, false);

    write_pretty(
        "data/audit/v9/v9.5-generalization.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_5_full_eval", "v9_5_multilingual_suite", v95_rows.len()),
            "r0_lexical": gen_r0,
            "v94_baseline": gen_v94,
            "v95_primary": gen_v95,
        }),
    );

    write_pretty(
        "data/audit/v9/v9.5-choice-open-world.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_5_full_eval", "open_world_choice_suites", 0),
            "weight_ram_bytes": m95.weight_ram_bytes(),
            "artifact_bytes": pri_entry.bytes,
            "v94_baseline": Value::Object(choice_v94.clone()),
            "v95_primary": Value::Object(choice_v95.clone()),
            "v95_multilingual_unseen": gen_v95["overall_id_and_ood"],
            "k_scaling_latency": k_latency,
        }),
    );

    write_pretty(
        "data/audit/v9/v9.5-cross-language-transfer.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_5_full_eval", "cross_language_transfer", 0),
            "v94_baseline_by_language": gen_v94["by_language_pair"],
            "v95_utf8_by_language": gen_v95["by_language_pair"],
            "v95_ascii_folded_by_language": gen_v95_folded["by_language_pair"],
            "v91_bilingual_en": choice_v95["v91_bilingual_en"],
            "v91_bilingual_pt_br": choice_v95["v91_bilingual_pt-BR"],
            "v92_untouched_en": choice_v95["v92_untouched_en"],
            "v92_untouched_pt_br": choice_v95["v92_untouched_pt-BR"],
        }),
    );

    write_pretty(
        "data/audit/v9/v9.5-lexical-retention.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_5_full_eval", "lexical_retention", 0),
            "slices": eval_lexical_retention_r0(&m95, &dev_views),
        }),
    );

    // 2. Noul & Fresh Quantity & Score Transfer
    let noul_v95 = eval_full_noul_suite(&m95, &assin_val, &nli_rows);
    let noul_v94 = eval_full_noul_suite(&m94, &assin_val, &nli_rows);
    write_pretty(
        "data/audit/v9/v9.5-noul-transfer.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_5_full_eval", "noul_transfer", 0),
            "v94_baseline": noul_v94,
            "v95_primary": noul_v95,
        }),
    );

    let qty_v95 = eval_fresh_quantity(&m95, &fresh_qty);
    let qty_v94 = eval_fresh_quantity(&m94, &fresh_qty);
    write_pretty(
        "data/audit/v9/v9.5-quantity-generalization.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_5_full_eval", "fresh_quantity_suite", fresh_qty.len()),
            "v94_baseline": qty_v94,
            "v95_primary": qty_v95,
        }),
    );

    let score_v95 = eval_score_comprehensive(&m95, &v94_score, &v95_rows, &assin_val);
    let score_v94 = eval_score_comprehensive(&m94, &v94_score, &v95_rows, &assin_val);
    write_pretty(
        "data/audit/v9/v9.5-score-transfer.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_5_full_eval", "score_transfer", 0),
            "v94_baseline": score_v94,
            "v95_primary": score_v95,
        }),
    );

    // 3. Calibration & Uncertainty Summary
    let cal_joint_splits = [
        "banking77",
        "clinc150",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ];
    let mut ece_avg = 0.0f64;
    let mut brier_avg = 0.0f64;
    for s in cal_joint_splits {
        ece_avg += choice_v95[s]["ece"].as_f64().unwrap_or(0.0) / cal_joint_splits.len() as f64;
        brier_avg += choice_v95[s]["brier"].as_f64().unwrap_or(0.0) / cal_joint_splits.len() as f64;
    }
    write_pretty(
        "data/audit/v9/v9.5-calibration.json",
        &json!({
            "schema": 1,
            "provenance": common::capture("v9_5_full_eval", "calibration_summary", 0),
            "choice_heldout_mean_ece": ece_avg,
            "choice_heldout_mean_brier": brier_avg,
            "v95_multilingual_ece": gen_v95["overall_id_and_ood"]["ece"],
            "v95_multilingual_by_lang": gen_v95["by_language_pair"],
            "score_v94_suite_ece": score_v95["v94_score_suite"]["ece"],
            "score_v94_interval_80_coverage": score_v95["v94_score_suite"]["interval_80_coverage"],
            "score_v94_mean_interval_width_norm": score_v95["v94_score_suite"]["mean_interval_width_norm"],
            "assin2_sts_interval_80_coverage": score_v95["assin2_sts_explicit"]["interval_80_coverage"],
        }),
    );

    // 4. Full Ablation Ladder & Multi-Seed Pareto (unless `--primary-only`)
    if !primary_only {
        let mut model_ladder = Vec::new();
        let mut data_ladder = Vec::new();
        let mut pareto_ladder = Vec::new();
        let mut seed_runs = Vec::new();

        // Add R0 and V9.4 anchors to M0 / M1
        model_ladder.push(json!({
            "step": "M0_r0_lexical",
            "weight_ram_bytes": 0,
            "v95_all": gen_r0["overall_id_and_ood"],
        }));
        model_ladder.push(json!({
            "step": "M1_v94_baseline",
            "weight_ram_bytes": m94.weight_ram_bytes(),
            "v95_all": gen_v94["overall_id_and_ood"],
            "banking77_res": choice_v94["banking77"]["correct_resolution"],
            "clinc150_res": choice_v94["clinc150"]["correct_resolution"],
            "noul_78": noul_v94["eval_78_4state"]["rate"],
        }));

        for run in &manifest.runs {
            let m = load_alrsr1(&run.path, Some(&run.sha256));
            let b77 = eval_choice_split(
                "banking77",
                Some(&m),
                &dev_views["banking77"].0,
                &dev_views["banking77"].1,
            );
            let c150 = eval_choice_split(
                "clinc150",
                Some(&m),
                &dev_views["clinc150"].0,
                &dev_views["clinc150"].1,
            );
            let v92p = eval_choice_split(
                "v92_pt",
                Some(&m),
                &dev_views["v92_untouched_pt-BR"].0,
                &dev_views["v92_untouched_pt-BR"].1,
            );
            let g = eval_v95_generalization_slices(Some(&m), &v95_rows, false);
            let noul = eval_full_noul_suite(&m, &assin_val, &nli_rows);
            let sc = eval_score_comprehensive(&m, &v94_score, &v95_rows, &assin_val);
            let row = json!({
                "run_id": run.run_id,
                "dim": run.dim,
                "vocab_size": run.vocab_size,
                "seed": run.seed,
                "nli_mode": run.nli_mode,
                "artifact_bytes": run.bytes,
                "weight_ram_bytes": m.weight_ram_bytes(),
                "banking77_top1": b77["top1"],
                "banking77_res": b77["correct_resolution"],
                "clinc150_top1": c150["top1"],
                "clinc150_res": c150["correct_resolution"],
                "v92_pt_res": v92p["correct_resolution"],
                "v95_eval_top1": g["overall_id_and_ood"]["top1"],
                "v95_eval_res": g["overall_id_and_ood"]["correct_resolution"],
                "v95_g8_cross_res": g["by_gen_level"]["G8_cross_lingual"]["correct_resolution"],
                "noul_78_acc": noul["eval_78_4state"]["rate"],
                "noul_fresh_nli": noul["v95_fresh_nli_3way"]["rate"],
                "score_exact": sc["v94_score_suite"]["accepted_exact"],
            });
            if run.run_id.starts_with("v95_m") || run.run_id == "v95_primary_seed11" {
                model_ladder.push(row.clone());
            }
            if run.run_id.starts_with("v95_d") || run.run_id == "v95_primary_seed11" {
                data_ladder.push(row.clone());
            }
            if run.run_id.starts_with("v95_cap_") || run.run_id == "v95_primary_seed11" {
                pareto_ladder.push(row.clone());
            }
            if run.run_id.starts_with("v95_primary_seed") {
                seed_runs.push(row);
            }
        }

        // Mean +/- std across 5 seeds
        let mean_std = |field: &str| {
            let vals: Vec<f64> = seed_runs.iter().filter_map(|r| r[field].as_f64()).collect();
            let k = vals.len().max(1) as f64;
            let mean = vals.iter().sum::<f64>() / k;
            let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / k;
            json!({"mean": mean, "std": var.sqrt(), "n": vals.len()})
        };

        write_pretty(
            "data/audit/v9/v9.5-contextual-ranking.json",
            &json!({
                "schema": 1,
                "provenance": common::capture("v9_5_full_eval", "model_ladder_M0_M7", 0),
                "ladder": model_ladder,
            }),
        );
        write_pretty(
            "data/audit/v9/v9.5-distillation.json",
            &json!({
                "schema": 1,
                "provenance": common::capture("v9_5_full_eval", "data_ladder_D0_D7", 0),
                "ladder": data_ladder,
            }),
        );
        write_pretty(
            "data/audit/v9/v9.5-resource-pareto.json",
            &json!({
                "schema": 1,
                "provenance": common::capture("v9_5_full_eval", "capacity_and_seeds", 0),
                "capacity_tiers": pareto_ladder,
                "five_seed_runs": seed_runs,
                "five_seed_summary": {
                    "banking77_res": mean_std("banking77_res"),
                    "clinc150_res": mean_std("clinc150_res"),
                    "v92_pt_res": mean_std("v92_pt_res"),
                    "v95_eval_res": mean_std("v95_eval_res"),
                    "noul_78_acc": mean_std("noul_78_acc"),
                    "score_exact": mean_std("score_exact"),
                }
            }),
        );
    }

    // 5. Honest Preregistered Promotion Verdict
    let b77_res = choice_v95["banking77"]["correct_resolution"]
        .as_f64()
        .unwrap_or(0.0);
    let b77_far = choice_v95["banking77"]["missing_far"]
        .as_f64()
        .unwrap_or(1.0);
    let c150_res = choice_v95["clinc150"]["correct_resolution"]
        .as_f64()
        .unwrap_or(0.0);
    let c150_oos = choice_v95["clinc150_natural_oos"]["missing_far"]
        .as_f64()
        .unwrap_or(1.0);
    let leg_en = choice_v95["legacy_en"]["correct_resolution"]
        .as_f64()
        .unwrap_or(0.0);
    let leg_pt = choice_v95["legacy_pt-BR"]["correct_resolution"]
        .as_f64()
        .unwrap_or(0.0);
    let v92_pt = choice_v95["v92_untouched_pt-BR"]["correct_resolution"]
        .as_f64()
        .unwrap_or(0.0);
    let noul_acc = noul_v95["eval_78_4state"]["rate"].as_f64().unwrap_or(0.0);
    let v87_acc = noul_v95["v87_controlled"]["rate"].as_f64().unwrap_or(0.0);
    let score_exact = score_v95["v94_score_suite"]["accepted_exact"]
        .as_f64()
        .unwrap_or(0.0);
    let score_ood = score_v95["v94_score_suite"]["ood_abstention"]
        .as_f64()
        .unwrap_or(0.0);

    let checks = json!({
        "banking77_res_ge_65pct": b77_res >= 0.65,
        "banking77_far_le_15pct": b77_far <= 0.15,
        "clinc150_res_ge_65pct": c150_res >= 0.65,
        "clinc150_oos_far_le_15pct": c150_oos <= 0.15,
        "legacy_en_ge_65pct": leg_en >= 0.65,
        "legacy_pt_ge_65pct": leg_pt >= 0.65,
        "v92_untouched_pt_ge_60pct": v92_pt >= 0.60,
        "noul_78_ge_75pct": noul_acc >= 0.75,
        "v87_33_of_33": (v87_acc - 1.0).abs() < 1e-6,
        "score_exact_ge_70pct": score_exact >= 0.70,
        "score_ood_abstention_ge_85pct": score_ood >= 0.85,
        "prefix_bypass_fixed": score_v95["prefix_bypass_safety"]["gibberish_premise_abstained"].as_bool().unwrap_or(false),
    });
    let all_pass = checks
        .as_object()
        .unwrap()
        .values()
        .all(|v| v.as_bool().unwrap_or(false));
    write_pretty(
        "data/audit/v9/v9.5-promotion-verdict.json",
        &json!({
            "schema": 1,
            "candidate_id": pri_entry.run_id,
            "verdict": if all_pass { "APPROVED_FOR_DEFAULT_PRODUCTION" } else { "HELD_BACK_FROM_DEFAULT_PRODUCTION" },
            "all_gates_passed": all_pass,
            "checks": checks,
            "metrics_snapshot": {
                "banking77_res": b77_res,
                "banking77_missing_far": b77_far,
                "clinc150_res": c150_res,
                "clinc150_natural_oos_far": c150_oos,
                "legacy_en_res": leg_en,
                "legacy_pt_res": leg_pt,
                "v92_untouched_pt_res": v92_pt,
                "v95_eval_res": gen_v95["overall_id_and_ood"]["correct_resolution"],
                "noul_78_acc": noul_acc,
                "v87_acc": v87_acc,
                "score_exact": score_exact,
                "score_ood_abstention": score_ood,
                "choice_k3_ms": k_latency["K_3"]["p50_ms"],
            }
        }),
    );

    println!(
        "V9.5 Eval Summary:\n  B77={:.1}% (FAR={:.1}%)  CLINC={:.1}%  LegacyPT={:.1}%  V9.2PT={:.1}%  V9.5All={:.1}%\n  Noul78={:.1}% (V8.7={:.1}%)  FreshQty={:.1}%  ScoreEx={:.1}% (OOD={:.1}%)\n  Verdict={}",
        b77_res * 100.0, b77_far * 100.0, c150_res * 100.0, leg_pt * 100.0, v92_pt * 100.0,
        gen_v95["overall_id_and_ood"]["correct_resolution"].as_f64().unwrap_or(0.0) * 100.0,
        noul_acc * 100.0, v87_acc * 100.0,
        qty_v95["total_fresh_quantity"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
        score_exact * 100.0, score_ood * 100.0,
        if all_pass { "APPROVED" } else { "HELD_BACK" }
    );
}
