//! Shared dataset and evaluation-view loaders for V9.1 / V9.2 benchmark and diagnostic tools.
#![allow(dead_code)]

use alr_models::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use alr_models::intent_representation::fold_text;
use alr_models::semantic_compiler::{
    CalIdExample, CalOosExample, SemanticCompilerModel, SemanticScoredCandidate,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

pub type NamedCand = (String, String);
pub type IdCase = (String, Vec<NamedCand>, String);
pub type OosCase = (String, Vec<NamedCand>);
pub type EvalSplitPair = (Vec<IdCase>, Vec<OosCase>);
pub type EvalSplitMap = BTreeMap<String, EvalSplitPair>;
pub type BilingualDetailRow = (String, String, String, Vec<NamedCand>, String, Vec<String>);

#[derive(Debug, Clone, Deserialize)]
pub struct NaturalSplits {
    pub banking77: DomainIntentSplit,
    pub clinc150: DomainIntentSplit,
    pub assin2: Assin2SplitMeta,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DomainIntentSplit {
    pub train_intents: Vec<String>,
    pub calibration_intents: Vec<String>,
    pub unseen_eval_intents: Vec<String>,
    pub excluded_cal_ids: Vec<String>,
    pub excluded_val_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Assin2SplitMeta {
    pub excluded_val_ids: Vec<String>,
    #[serde(default)]
    pub excluded_cal_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct IntentRow {
    pub id: String,
    pub text: String,
    pub label: String,
    #[serde(default)]
    pub is_oos: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AssinRow {
    pub id: String,
    pub premise: String,
    pub hypothesis: String,
    pub entailment: String,
    #[serde(default)]
    pub similarity: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SuiteRow {
    pub id: String,
    pub split: String,
    pub language: String,
    pub level: String,
    #[serde(default)]
    pub domain: String,
    pub family: String,
    pub label: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub alt_description: String,
    pub text: String,
    #[serde(default)]
    pub phenomena: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DescPair {
    pub primary: String,
    pub paraphrase: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SuiteMeta {
    pub train_families: BTreeMap<String, FamilyDesc>,
    pub calibration_families: BTreeMap<String, FamilyDesc>,
    pub unseen_eval_families: BTreeMap<String, FamilyDesc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FamilyDesc {
    #[serde(default)]
    pub domain: String,
    pub desc_en: String,
    #[serde(default)]
    pub alt_en: String,
    pub desc_pt: String,
    #[serde(default)]
    pub alt_pt: String,
}

pub fn read_jsonl<T: for<'de> Deserialize<'de>>(path: &str) -> Vec<T> {
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("jsonl parse {path}: {e}")))
        .collect()
}

pub fn read_json<T: for<'de> Deserialize<'de>>(path: &str) -> T {
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("json parse {path}: {e}"))
}

pub fn rate_obj(num: usize, den: usize) -> Value {
    json!({
        "numerator": num,
        "denominator": den,
        "rate": if den > 0 { Value::from(num as f64 / den as f64) } else { Value::Null },
    })
}

pub fn rank_candidates_only(
    model: Option<&SemanticCompilerModel>,
    query: &str,
    candidates: &[NamedCand],
) -> (Option<String>, bool, String, f64, Vec<String>, bool) {
    if let Some(m) = model {
        let o = m.decide(query, candidates);
        let labels: Vec<String> = o.ranking.iter().map(|r| r.label.clone()).collect();
        let overriding = o
            .decision_evidence
            .as_ref()
            .is_some_and(|ev| ev.selected_differs_from_raw_semantic)
            || o.choice
                .as_deref()
                .zip(labels.first().map(String::as_str))
                .is_some_and(|(c, top)| c != top);
        (
            o.choice,
            o.abstained,
            o.reason,
            o.confidence,
            labels,
            overriding,
        )
    } else {
        let dc: Vec<Candidate> = candidates
            .iter()
            .map(|(l, d)| Candidate::new(l, d))
            .collect();
        let o = dynamic_choice::decide(query, &dc, None, &DynamicChoiceOptions::default());
        let labels: Vec<String> = o.ranking.iter().map(|r| r.label.clone()).collect();
        (o.choice, o.abstained, o.reason, o.confidence, labels, false)
    }
}

pub fn summarize_split_with_ranking(
    name: &str,
    model: Option<&SemanticCompilerModel>,
    id_cases: &[IdCase],
    missing_cases: &[OosCase],
) -> Value {
    let (mut top1, mut acc, mut ok, mut lats) =
        (0usize, 0usize, 0usize, Vec::with_capacity(id_cases.len()));
    let (mut r2, mut r3, mut r5, mut r10) = (0usize, 0usize, 0usize, 0usize);
    let mut mrr_sum = 0.0f64;
    let mut override_cnt = 0usize;
    for (q, cands, gold) in id_cases {
        let t0 = Instant::now();
        let (choice, abs, _, _, ranking_labels, overriding) = rank_candidates_only(model, q, cands);
        lats.push(t0.elapsed().as_secs_f64() * 1e6);
        if overriding {
            override_cnt += 1;
        }
        if let Some(pos) = ranking_labels.iter().position(|l| l == gold) {
            mrr_sum += 1.0 / ((pos + 1) as f64);
            if pos == 0 {
                top1 += 1;
            }
            if pos < 2 {
                r2 += 1;
            }
            if pos < 3 {
                r3 += 1;
            }
            if pos < 5 {
                r5 += 1;
            }
            if pos < 10 {
                r10 += 1;
            }
        }
        if !abs {
            acc += 1;
            if choice.as_deref() == Some(gold.as_str()) {
                ok += 1;
            }
        }
    }
    let mut miss_fa = 0usize;
    for (q, cands) in missing_cases {
        let (_, abs, _, _, _, _) = rank_candidates_only(model, q, cands);
        if !abs {
            miss_fa += 1;
        }
    }
    lats.sort_by(|a, b| a.total_cmp(b));
    let n = id_cases.len();
    let mn = missing_cases.len();
    let p50 = lats.get(lats.len() / 2).copied().unwrap_or(0.0);
    json!({
        "split": name,
        "top1": rate_obj(top1, n),
        "recall_at_2": rate_obj(r2, n),
        "recall_at_3": rate_obj(r3, n),
        "recall_at_5": rate_obj(r5, n),
        "recall_at_10": rate_obj(r10, n),
        "mrr": if n > 0 { Value::from(mrr_sum / (n as f64)) } else { Value::Null },
        "coverage": rate_obj(acc, n),
        "selective_accuracy": rate_obj(ok, acc),
        "correct_resolution": rate_obj(ok, n),
        "joint_70_90": n > 0 && acc > 0 && (acc as f64 / n as f64) >= 0.70 && (ok as f64 / acc as f64) >= 0.90,
        "missing_far": rate_obj(miss_fa, mn),
        "override_count": override_cnt,
        "latency_us_p50": p50,
    })
}

pub fn collect_calibration_eval_views(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> EvalSplitMap {
    let mut out = BTreeMap::new();

    let b_ex: BTreeSet<&str> = splits
        .banking77
        .excluded_cal_ids
        .iter()
        .map(String::as_str)
        .collect();
    let b_set: BTreeSet<&str> = splits
        .banking77
        .calibration_intents
        .iter()
        .map(String::as_str)
        .collect();
    let b_cands: Vec<(String, String)> = splits
        .banking77
        .calibration_intents
        .iter()
        .map(|l| (l.clone(), bank_descs[l].primary.clone()))
        .collect();
    let (mut b_id, mut b_drop) = (Vec::new(), Vec::new());
    for (i, r) in read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/calibration.jsonl")
        .into_iter()
        .filter(|r| b_set.contains(r.label.as_str()) && !b_ex.contains(r.id.as_str()))
        .enumerate()
    {
        if i.is_multiple_of(3) {
            let d: Vec<_> = b_cands
                .iter()
                .filter(|(l, _)| l != &r.label)
                .cloned()
                .collect();
            b_drop.push((r.text.clone(), d));
        }
        b_id.push((r.text, b_cands.clone(), r.label));
    }
    out.insert("banking77_cal".to_string(), (b_id, b_drop));

    let c_ex: BTreeSet<&str> = splits
        .clinc150
        .excluded_cal_ids
        .iter()
        .map(String::as_str)
        .collect();
    let c_set: BTreeSet<&str> = splits
        .clinc150
        .calibration_intents
        .iter()
        .map(String::as_str)
        .collect();
    let c_cands: Vec<(String, String)> = splits
        .clinc150
        .calibration_intents
        .iter()
        .map(|l| (l.clone(), clinc_descs[l].primary.clone()))
        .collect();
    let (mut c_id, mut c_oos) = (Vec::new(), Vec::new());
    for r in read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/calibration.jsonl") {
        if c_ex.contains(r.id.as_str()) {
            continue;
        }
        if r.is_oos {
            c_oos.push((r.text, c_cands.clone()));
        } else if c_set.contains(r.label.as_str()) {
            c_id.push((r.text, c_cands.clone(), r.label));
        }
    }
    out.insert("clinc150_cal".to_string(), (c_id, c_oos));

    let v91_suite: Vec<SuiteRow> = read_jsonl("data/eval/v9/v9_1_bilingual_suite.jsonl");
    let v91_meta: SuiteMeta = read_json("data/eval/v9/v9_1_bilingual_meta.json");
    for lang in ["en", "pt-BR"] {
        let mut cands: Vec<(String, String)> = v91_meta
            .train_families
            .iter()
            .chain(v91_meta.calibration_families.iter())
            .map(|(k, v)| {
                (
                    k.clone(),
                    if lang == "en" {
                        v.desc_en.clone()
                    } else {
                        v.desc_pt.clone()
                    },
                )
            })
            .collect();
        cands.sort_by(|a, b| a.0.cmp(&b.0));
        let (mut ids, mut miss) = (Vec::new(), Vec::new());
        for r in v91_suite
            .iter()
            .filter(|r| r.split == "calibration" && r.language == lang)
        {
            if r.label == "__missing__" {
                miss.push((r.text.clone(), cands.clone()));
            } else {
                ids.push((r.text.clone(), cands.clone(), r.label.clone()));
            }
        }
        out.insert(format!("v91_bilingual_cal_{lang}"), (ids, miss));
    }

    out
}

pub fn deterministic_fold_bucket(key: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h % 20
}

pub struct StagedCalibrationPools {
    pub fit_id: Vec<CalIdExample>,
    pub fit_oos: Vec<CalOosExample>,
    pub cal_id: Vec<CalIdExample>,
    pub cal_oos: Vec<CalOosExample>,
    pub assin2_cal_total: usize,
    pub assin2_cal_clean: usize,
    pub assin2_cal_excluded_overlap: usize,
}

/// Partition strictly disjoint calibration splits (plus non-overlapping clean ASSIN2 cal)
/// into 65% Head-Fit (`bucket < 13`) and 35% Held-Out Platt/Policy-Select (`bucket >= 13`).
pub fn collect_staged_calibration_pools(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    include_untouched_v92_cal: bool,
) -> StagedCalibrationPools {
    let views = collect_calibration_eval_views(splits, bank_descs, clinc_descs);
    let mut fit_id = Vec::new();
    let mut fit_oos = Vec::new();
    let mut cal_id = Vec::new();
    let mut cal_oos = Vec::new();

    for (name, (ids, oos)) in &views {
        for (i, ex) in ids.iter().enumerate() {
            let b = deterministic_fold_bucket(&format!("{name}:id:{i}:{}", ex.0));
            if b < 13 {
                fit_id.push(ex.clone());
            } else {
                cal_id.push(ex.clone());
            }
        }
        for (i, ex) in oos.iter().enumerate() {
            let b = deterministic_fold_bucket(&format!("{name}:oos:{i}:{}", ex.0));
            if b < 13 {
                fit_oos.push(ex.clone());
            } else {
                cal_oos.push(ex.clone());
            }
        }
    }

    // Build clean non-overlapping ASSIN2 calibration pairs (strictly disjoint from validation).
    let val_rows: Vec<AssinRow> = read_jsonl("data/datasets/dev_export/assin2/validation.jsonl");
    let mut val_texts: BTreeSet<String> = BTreeSet::new();
    for r in &val_rows {
        val_texts.insert(fold_text(r.premise.trim()));
        val_texts.insert(fold_text(r.hypothesis.trim()));
    }
    let cal_rows: Vec<AssinRow> = read_jsonl("data/datasets/dev_export/assin2/calibration.jsonl");
    let assin2_cal_total = cal_rows.len();
    let clean_rows: Vec<AssinRow> = cal_rows
        .into_iter()
        .filter(|r| {
            !val_texts.contains(&fold_text(r.premise.trim()))
                && !val_texts.contains(&fold_text(r.hypothesis.trim()))
        })
        .collect();
    let assin2_cal_clean = clean_rows.len();
    let assin2_cal_excluded_overlap = assin2_cal_total.saturating_sub(assin2_cal_clean);

    let a_ent: Vec<&AssinRow> = clean_rows
        .iter()
        .filter(|r| r.entailment == "entailment")
        .collect();
    let a_neg: Vec<&AssinRow> = clean_rows
        .iter()
        .filter(|r| r.entailment != "entailment")
        .collect();
    if !a_neg.is_empty() {
        for (idx, r) in a_ent.iter().take(180).enumerate() {
            let mut cands = vec![("gold".to_string(), r.hypothesis.clone())];
            for k in 1..=5 {
                cands.push((
                    format!("neg_{k}"),
                    a_neg[(idx * 7 + k * 5) % a_neg.len()].hypothesis.clone(),
                ));
            }
            let b = deterministic_fold_bucket(&format!("assin2:id:{}", r.id));
            if b < 13 {
                fit_id.push((r.premise.clone(), cands, "gold".to_string()));
            } else {
                cal_id.push((r.premise.clone(), cands, "gold".to_string()));
            }
        }
        for (idx, r) in a_neg.iter().take(120).enumerate() {
            let cands = vec![
                ("h1".to_string(), r.hypothesis.clone()),
                (
                    "h2".to_string(),
                    a_neg[(idx * 5 + 3) % a_neg.len()].hypothesis.clone(),
                ),
                (
                    "h3".to_string(),
                    a_neg[(idx * 11 + 7) % a_neg.len()].hypothesis.clone(),
                ),
            ];
            let b = deterministic_fold_bucket(&format!("assin2:oos:{}", r.id));
            if b < 13 {
                fit_oos.push((r.premise.clone(), cands));
            } else {
                cal_oos.push((r.premise.clone(), cands));
            }
        }
    }

    if include_untouched_v92_cal
        && std::path::Path::new("data/eval/v9/v9_2_untouched_suite.jsonl").exists()
        && std::path::Path::new("data/eval/v9/v9_2_untouched_meta.json").exists()
    {
        let suite: Vec<SuiteRow> = read_jsonl("data/eval/v9/v9_2_untouched_suite.jsonl");
        let meta: SuiteMeta = read_json("data/eval/v9/v9_2_untouched_meta.json");
        for lang in ["en", "pt-BR"] {
            let mut cands: Vec<(String, String)> = meta
                .train_families
                .iter()
                .chain(meta.calibration_families.iter())
                .map(|(k, v)| {
                    (
                        k.clone(),
                        if lang == "en" {
                            v.desc_en.clone()
                        } else {
                            v.desc_pt.clone()
                        },
                    )
                })
                .collect();
            cands.sort_by(|a, b| a.0.cmp(&b.0));
            for (i, r) in suite
                .iter()
                .filter(|r| r.split == "calibration" && r.language == lang)
                .enumerate()
            {
                let b = deterministic_fold_bucket(&format!("v92cal:{lang}:{i}:{}", r.id));
                if r.label == "__missing__" {
                    if b < 13 {
                        fit_oos.push((r.text.clone(), cands.clone()));
                    } else {
                        cal_oos.push((r.text.clone(), cands.clone()));
                    }
                } else if b < 13 {
                    fit_id.push((r.text.clone(), cands.clone(), r.label.clone()));
                } else {
                    cal_id.push((r.text.clone(), cands.clone(), r.label.clone()));
                }
            }
        }
    }

    StagedCalibrationPools {
        fit_id,
        fit_oos,
        cal_id,
        cal_oos,
        assin2_cal_total,
        assin2_cal_clean,
        assin2_cal_excluded_overlap,
    }
}

pub fn collect_dev_eval_views(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> (EvalSplitMap, Vec<BilingualDetailRow>, Vec<AssinRow>) {
    let mut views = BTreeMap::new();

    let b_ex: BTreeSet<&str> = splits
        .banking77
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let b_set: BTreeSet<&str> = splits
        .banking77
        .unseen_eval_intents
        .iter()
        .map(String::as_str)
        .collect();
    let b_rows: Vec<IntentRow> =
        read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/validation.jsonl")
            .into_iter()
            .filter(|r| {
                !r.is_oos && b_set.contains(r.label.as_str()) && !b_ex.contains(r.id.as_str())
            })
            .collect();
    for (suf, para) in [("", false), ("_paraphrase", true)] {
        let cands: Vec<(String, String)> = splits
            .banking77
            .unseen_eval_intents
            .iter()
            .map(|l| {
                (
                    l.clone(),
                    if para {
                        bank_descs[l].paraphrase.clone()
                    } else {
                        bank_descs[l].primary.clone()
                    },
                )
            })
            .collect();
        let (mut ids, mut miss) = (Vec::new(), Vec::new());
        for (i, r) in b_rows.iter().enumerate() {
            if i.is_multiple_of(3) {
                let d: Vec<_> = cands
                    .iter()
                    .filter(|(l, _)| l != &r.label)
                    .cloned()
                    .collect();
                miss.push((r.text.clone(), d));
            }
            ids.push((r.text.clone(), cands.clone(), r.label.clone()));
        }
        views.insert(format!("banking77{suf}"), (ids, miss));
    }

    let c_ex: BTreeSet<&str> = splits
        .clinc150
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let c_set: BTreeSet<&str> = splits
        .clinc150
        .unseen_eval_intents
        .iter()
        .map(String::as_str)
        .collect();
    let c_all: Vec<IntentRow> =
        read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/validation.jsonl")
            .into_iter()
            .filter(|r| !c_ex.contains(r.id.as_str()))
            .collect();
    for (suf, para) in [("", false), ("_paraphrase", true)] {
        let cands: Vec<(String, String)> = splits
            .clinc150
            .unseen_eval_intents
            .iter()
            .map(|l| {
                (
                    l.clone(),
                    if para {
                        clinc_descs[l].paraphrase.clone()
                    } else {
                        clinc_descs[l].primary.clone()
                    },
                )
            })
            .collect();
        let (mut ids, mut miss) = (Vec::new(), Vec::new());
        let mut id_idx = 0usize;
        for r in &c_all {
            if !r.is_oos && c_set.contains(r.label.as_str()) {
                if id_idx.is_multiple_of(3) {
                    let d: Vec<_> = cands
                        .iter()
                        .filter(|(l, _)| l != &r.label)
                        .cloned()
                        .collect();
                    miss.push((r.text.clone(), d));
                }
                ids.push((r.text.clone(), cands.clone(), r.label.clone()));
                id_idx += 1;
            }
        }
        views.insert(format!("clinc150{suf}"), (ids, miss));
    }
    let c_pri_cands: Vec<(String, String)> = splits
        .clinc150
        .unseen_eval_intents
        .iter()
        .map(|l| (l.clone(), clinc_descs[l].primary.clone()))
        .collect();
    let c_oos_cases: Vec<_> = c_all
        .iter()
        .filter(|r| r.is_oos)
        .map(|r| (r.text.clone(), c_pri_cands.clone()))
        .collect();
    views.insert(
        "clinc150_natural_oos".to_string(),
        (Vec::new(), c_oos_cases),
    );

    let a_ex: BTreeSet<&str> = splits
        .assin2
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let a_rows: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/validation.jsonl")
            .into_iter()
            .filter(|r| !a_ex.contains(r.id.as_str()))
            .collect();
    let a_ent: Vec<&AssinRow> = a_rows
        .iter()
        .filter(|r| r.entailment == "entailment")
        .collect();
    let a_neg: Vec<&AssinRow> = a_rows
        .iter()
        .filter(|r| r.entailment != "entailment")
        .collect();
    let mut a_id = Vec::new();
    for (idx, r) in a_ent.iter().enumerate() {
        let mut cands = vec![("gold".to_string(), r.hypothesis.clone())];
        for k in 1..=5 {
            cands.push((
                format!("neg_{k}"),
                a_neg[(idx * 11 + k * 7) % a_neg.len()].hypothesis.clone(),
            ));
        }
        a_id.push((r.premise.clone(), cands, "gold".to_string()));
    }
    let a_miss_rows: Vec<AssinRow> = a_neg.iter().take(120).copied().cloned().collect();
    let a_miss: Vec<_> = a_neg
        .iter()
        .take(120)
        .enumerate()
        .map(|(i, r)| {
            (
                r.premise.clone(),
                vec![
                    ("h1".to_string(), r.hypothesis.clone()),
                    (
                        "h2".to_string(),
                        a_neg[(i * 5 + 3) % a_neg.len()].hypothesis.clone(),
                    ),
                    (
                        "h3".to_string(),
                        a_neg[(i * 9 + 11) % a_neg.len()].hypothesis.clone(),
                    ),
                ],
            )
        })
        .collect();
    views.insert("assin2".to_string(), (a_id, a_miss));

    let leg_rows: Vec<SuiteRow> = read_jsonl("data/eval/v8.6/bilingual_suite.jsonl");
    let seen_leg: BTreeSet<String> = leg_rows
        .iter()
        .filter(|r| r.split == "train")
        .map(|r| r.family.clone())
        .collect();
    for lang in ["en", "pt-BR"] {
        let mut cands = Vec::new();
        for f in &seen_leg {
            if let Some(d) = leg_rows
                .iter()
                .find(|r| r.family == *f && r.language == lang && !r.description.is_empty())
                .map(|r| r.description.clone())
            {
                cands.push((f.clone(), d));
            }
        }
        let (mut ids, mut miss) = (Vec::new(), Vec::new());
        for r in leg_rows
            .iter()
            .filter(|r| r.split == "eval" && r.language == lang)
        {
            if seen_leg.contains(&r.label) {
                ids.push((r.text.clone(), cands.clone(), r.label.clone()));
            } else {
                miss.push((r.text.clone(), cands.clone()));
            }
        }
        views.insert(format!("legacy_{lang}"), (ids, miss));
    }

    let mut detailed_bilingual = Vec::new();
    for (tag, suite_path, meta_path) in [
        (
            "v9_controlled",
            "data/eval/v9/v9_bilingual_suite.jsonl",
            "data/eval/v9/v9_bilingual_suite_meta.json",
        ),
        (
            "v91_bilingual",
            "data/eval/v9/v9_1_bilingual_suite.jsonl",
            "data/eval/v9/v9_1_bilingual_meta.json",
        ),
        (
            "v92_untouched",
            "data/eval/v9/v9_2_untouched_suite.jsonl",
            "data/eval/v9/v9_2_untouched_meta.json",
        ),
    ] {
        let rows: Vec<SuiteRow> = read_jsonl(suite_path);
        let meta: SuiteMeta = read_json(meta_path);
        for lang in ["en", "pt-BR"] {
            let (mut ids, mut miss, mut drop_miss) = (Vec::new(), Vec::new(), Vec::new());
            let mut id_idx = 0usize;
            for r in rows
                .iter()
                .filter(|r| r.split == "eval" && r.language == lang)
            {
                let is_g5 = r.level == "G5";
                let is_g8 = r.level == "G8";
                let tgt_en = if is_g8 { lang != "en" } else { lang == "en" };
                let mut cands = Vec::new();
                let mut fams: Vec<(&String, &FamilyDesc)> = meta.train_families.iter().collect();
                if tag == "v92_untouched" {
                    fams.extend(meta.calibration_families.iter());
                }
                fams.extend(meta.unseen_eval_families.iter());
                for (k, v) in fams {
                    let d = match (tgt_en, is_g5) {
                        (true, true) if !v.alt_en.is_empty() => v.alt_en.clone(),
                        (true, _) => v.desc_en.clone(),
                        (false, true) if !v.alt_pt.is_empty() => v.alt_pt.clone(),
                        (false, _) => v.desc_pt.clone(),
                    };
                    cands.push((k.clone(), d));
                }
                if r.label == "__missing__" {
                    miss.push((r.text.clone(), cands.clone()));
                } else {
                    if (tag == "v91_bilingual" || tag == "v92_untouched")
                        && id_idx.is_multiple_of(4)
                    {
                        let dropped: Vec<_> = cands
                            .iter()
                            .filter(|(l, _)| l != &r.label)
                            .cloned()
                            .collect();
                        drop_miss.push((r.text.clone(), dropped));
                    }
                    ids.push((r.text.clone(), cands.clone(), r.label.clone()));
                    id_idx += 1;
                }
                if tag == "v91_bilingual" || tag == "v92_untouched" {
                    detailed_bilingual.push((
                        if tag == "v92_untouched" {
                            format!("v92_{lang}")
                        } else {
                            lang.to_string()
                        },
                        r.level.clone(),
                        r.text.clone(),
                        cands,
                        r.label.clone(),
                        r.phenomena.clone(),
                    ));
                }
            }
            views.insert(format!("{tag}_{lang}"), (ids, miss));
            if tag == "v91_bilingual" || tag == "v92_untouched" {
                views.insert(format!("{tag}_{lang}_dropped"), (Vec::new(), drop_miss));
            }
        }
    }

    (views, detailed_bilingual, a_miss_rows)
}

#[allow(dead_code)]
fn _touch_scored_type(_: &SemanticScoredCandidate) {}
