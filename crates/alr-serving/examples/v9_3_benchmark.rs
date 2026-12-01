//! ALR V9.3 Staged Distillation, Sequence Context, Pareto Scale & Task-Conditioned Choice Runner.
//!
//! Strictly enforces V9.3 anti-leakage guarantees:
//!   - `--stage fit_and_lock` trains D1..D5, Pareto dims [48, 64, 96, 128, 192], 5 seeds [11, 23, 37, 51, 71],
//!     and T1..T6 Choice specialists purely on TRAIN + disjoint FIT/CAL splits, locks SHA-256 selection
//!     in `data/datasets/dev_export/v9_3_cache/selection.json`.
//!   - `--stage eval_locked` reads ONLY SHA-verified locked models from `selection.json` and runs
//!     read-only evaluation on held-out dev/val/unseen benchmarks (NEVER reading `final_test`,
//!     `sealed_final`, or `data/datasets/raw/*`).

#[path = "common/mod.rs"]
mod common;
#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use alr_models::external_datasets::sha256_hex;
use alr_models::intent_representation::fold_text;
use alr_models::jev_playground::NoulDecisionState;
use alr_models::noul_evidence;
use alr_models::noul_v93::{evaluate_noul_v93, NoulV93Outcome};
use alr_models::semantic_compiler::{
    ContrastiveGroup, DenseTeacherTarget, RepresentationFlavor, SemanticCompilerModel,
    SemanticTrainConfig, REPR_VERSION_V9_2, REPR_VERSION_V9_3,
};
use alr_models::semantic_v93::{
    calibrate_v93_relation_temperature, fit_task_conditioned_choice_v93,
    predict_relation_with_model, train_semantic_v93_model, ChoiceTaskRegime, V93ChoiceExample,
    V93ChoiceFitMode, V93RelationPair, V93TrainConfig,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;
use v9_data::{
    collect_calibration_eval_views, collect_dev_eval_views, deterministic_fold_bucket, rate_obj,
    read_json, read_jsonl, AssinRow, DescPair, IdCase, IntentRow, NaturalSplits, OosCase,
    SuiteMeta, SuiteRow,
};

#[derive(Deserialize)]
struct TeacherInit128 {
    pca_dim: usize,
    vocab: Vec<String>,
    vocab_vecs_128: Vec<f32>,
}

#[derive(Deserialize)]
struct TrainSupervision {
    b77_train_intents: Vec<String>,
    b77_train_e5_sims: BTreeMap<String, Vec<f32>>,
    clinc_train_intents: Vec<String>,
    clinc_train_e5_sims: BTreeMap<String, Vec<f32>>,
    text_vecs_128: BTreeMap<String, Vec<f32>>,
}

#[derive(Deserialize)]
struct RelationTrainCache {
    records: Vec<RelationTrainRec>,
}

#[derive(Deserialize)]
#[allow(non_snake_case)]
struct RelationTrainRec {
    source: String,
    lang: String,
    premise: String,
    hypothesis: String,
    e5_cos: f64,
    minilmv2_ecN: [f32; 3],
    mdeberta_ecN: [f32; 3],
    d4_multi_teacher_ecN: [f32; 3],
    target_ecN: [f32; 3],
    gold_relation: Option<String>,
    #[allow(dead_code)]
    gold_4state: Option<String>,
}

#[derive(Deserialize)]
struct V93ReasoningRow {
    id: String,
    split: String,
    task: String,
    language: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    proposition: String,
    #[serde(default)]
    expected_state: String,
    #[serde(default)]
    expected_relation: String,
    #[serde(default)]
    family: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    phenomena: Vec<String>,
}

#[derive(Deserialize)]
struct V87Json {
    rows: Vec<V87Row>,
}

#[derive(Deserialize)]
struct V87Row {
    id: String,
    language: String,
    state: String,
    proposition: String,
    expected: String,
    phenomena: Vec<String>,
}

#[derive(Deserialize)]
struct KitCatalogRaw {
    apps: Vec<KitAppRaw>,
}

#[derive(Deserialize)]
struct KitAppRaw {
    id: String,
    #[serde(default)]
    modelo: bool,
    #[serde(default)]
    casos: Vec<KitCaseRaw>,
}

#[derive(Deserialize)]
struct KitCaseRaw {
    request: KitRequestRaw,
    esperado: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
struct KitRequestRaw {
    state: Value,
    questions: BTreeMap<String, KitQuestionRaw>,
}

#[derive(Deserialize)]
struct KitQuestionRaw {
    #[serde(rename = "type")]
    qtype: String,
    #[serde(default)]
    instructions: Option<String>,
    #[serde(default)]
    proposition: Option<String>,
    #[serde(default)]
    criteria: Option<Value>,
}

#[derive(Serialize, Deserialize)]
struct LockedCandidateEntry {
    name: String,
    path: String,
    sha256: String,
    weight_ram_bytes: usize,
    section_bytes: usize,
}

#[derive(Serialize, Deserialize)]
struct V93SelectionLock {
    schema: u32,
    generated_at: String,
    primary_candidate: String,
    locked: BTreeMap<String, LockedCandidateEntry>,
    selected_thresholds: Value,
}

fn kit_holdout_partition(app_id: &str) -> &'static str {
    let mut h = Sha256::new();
    h.update(b"alr-v9-kit-partition:");
    h.update(app_id.as_bytes());
    let d = h.finalize();
    let b = u64::from_be_bytes(d[..8].try_into().unwrap()) % 100;
    if b < 40 {
        "calibration"
    } else if b < 70 {
        "validation"
    } else {
        "sealed_final"
    }
}

fn slice_pad_vec(v: &[f32], dim: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; dim];
    let take = v.len().min(dim);
    out[..take].copy_from_slice(&v[..take]);
    let n = out.iter().map(|x| *x * *x).sum::<f32>().sqrt().max(1e-9);
    for x in &mut out {
        *x /= n;
    }
    out
}

fn init_vocab_for_dim(init: &TeacherInit128, dim: usize) -> Vec<(String, Vec<f32>)> {
    init.vocab
        .iter()
        .enumerate()
        .map(|(i, tok)| {
            let off = i * init.pca_dim;
            (
                tok.clone(),
                slice_pad_vec(&init.vocab_vecs_128[off..off + init.pca_dim], dim),
            )
        })
        .collect()
}

fn dense_targets_for_dim(sup: &TrainSupervision, dim: usize) -> Vec<DenseTeacherTarget> {
    sup.text_vecs_128
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(t, v)| DenseTeacherTarget {
            text: t.clone(),
            target_vec: slice_pad_vec(v, dim),
        })
        .collect()
}

fn softmax_slice(vals: &[f32], temp: f32) -> Vec<f32> {
    if vals.is_empty() {
        return Vec::new();
    }
    let mx = vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let exps: Vec<f32> = vals.iter().map(|x| ((*x - mx) / temp).exp()).collect();
    let s = exps.iter().sum::<f32>().max(1e-9);
    exps.into_iter().map(|e| e / s).collect()
}

fn build_clean_choice_train_groups(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    sup: &TrainSupervision,
) -> Vec<ContrastiveGroup> {
    let mut groups = Vec::new();
    let b_set: BTreeSet<&str> = splits
        .banking77
        .train_intents
        .iter()
        .map(String::as_str)
        .collect();
    let mut b_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (idx, r) in read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/train.jsonl")
        .into_iter()
        .enumerate()
    {
        if !b_set.contains(r.label.as_str()) {
            continue;
        }
        let c = b_counts.entry(r.label.clone()).or_default();
        if *c >= 90 {
            continue;
        }
        *c += 1;
        let use_alt = (*c).is_multiple_of(3);
        let desc_of = |lbl: &str| {
            if use_alt {
                bank_descs[lbl].paraphrase.clone()
            } else {
                bank_descs[lbl].primary.clone()
            }
        };
        let pos_i = sup
            .b77_train_intents
            .iter()
            .position(|l| l == &r.label)
            .unwrap_or(0);
        let sims_opt = sup.b77_train_e5_sims.get(&r.id);
        let mut negs = Vec::new();
        if let Some(sims) = sims_opt {
            let mut order: Vec<(usize, f32)> = (0..sup.b77_train_intents.len())
                .filter(|&i| i != pos_i)
                .map(|i| (i, sims[i]))
                .collect();
            order.sort_by(|a, b| b.1.total_cmp(&a.1));
            negs.extend(order.into_iter().take(10).map(|(i, _)| i));
            for step in [11usize, 29] {
                negs.push((pos_i + step) % sup.b77_train_intents.len());
            }
        } else {
            for step in 1..=10 {
                negs.push((pos_i + step * 3) % sup.b77_train_intents.len());
            }
        }
        let mut cands = vec![desc_of(&r.label)];
        let mut raw_s = sims_opt.map(|s| vec![s[pos_i]]).unwrap_or_default();
        for ni in negs {
            cands.push(desc_of(&sup.b77_train_intents[ni]));
            if let Some(s) = sims_opt {
                raw_s.push(s[ni]);
            }
        }
        let tp = (!raw_s.is_empty()).then(|| softmax_slice(&raw_s, 0.09));
        groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: tp,
        });
        if idx.is_multiple_of(6) && cands.len() > 5 {
            groups.push(ContrastiveGroup {
                query: r.text,
                candidate_descriptions: cands[1..].to_vec(),
                positive_index: None,
                teacher_probs: None,
            });
        }
    }

    let c_set: BTreeSet<&str> = splits
        .clinc150
        .train_intents
        .iter()
        .map(String::as_str)
        .collect();
    let mut c_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut oos_n = 0usize;
    for r in read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/train.jsonl") {
        if r.is_oos {
            oos_n += 1;
            let off = (oos_n * 7) % sup.clinc_train_intents.len();
            let negs: Vec<String> = (0..10)
                .map(|k| {
                    clinc_descs
                        [&sup.clinc_train_intents[(off + k * 9) % sup.clinc_train_intents.len()]]
                        .primary
                        .clone()
                })
                .collect();
            groups.push(ContrastiveGroup {
                query: r.text,
                candidate_descriptions: negs,
                positive_index: None,
                teacher_probs: None,
            });
            continue;
        }
        if !c_set.contains(r.label.as_str()) {
            continue;
        }
        let c = c_counts.entry(r.label.clone()).or_default();
        if *c >= 80 {
            continue;
        }
        *c += 1;
        let desc_of = |lbl: &str| {
            if (*c).is_multiple_of(3) {
                clinc_descs[lbl].paraphrase.clone()
            } else {
                clinc_descs[lbl].primary.clone()
            }
        };
        let pos_i = sup
            .clinc_train_intents
            .iter()
            .position(|l| l == &r.label)
            .unwrap_or(0);
        let sims_opt = sup.clinc_train_e5_sims.get(&r.id);
        let mut negs = Vec::new();
        if let Some(sims) = sims_opt {
            let mut order: Vec<(usize, f32)> = (0..sup.clinc_train_intents.len())
                .filter(|&i| i != pos_i)
                .map(|i| (i, sims[i]))
                .collect();
            order.sort_by(|a, b| b.1.total_cmp(&a.1));
            negs.extend(order.into_iter().take(10).map(|(i, _)| i));
        } else {
            for step in 1..=10 {
                negs.push((pos_i + step * 5) % sup.clinc_train_intents.len());
            }
        }
        let mut cands = vec![desc_of(&r.label)];
        let mut raw_s = sims_opt.map(|s| vec![s[pos_i]]).unwrap_or_default();
        for ni in negs {
            cands.push(desc_of(&sup.clinc_train_intents[ni]));
            if let Some(s) = sims_opt {
                raw_s.push(s[ni]);
            }
        }
        let tp = (!raw_s.is_empty()).then(|| softmax_slice(&raw_s, 0.09));
        groups.push(ContrastiveGroup {
            query: r.text,
            candidate_descriptions: cands,
            positive_index: Some(0),
            teacher_probs: tp,
        });
    }

    // ASSIN2 train (strictly disjoint from cal + val)
    let mut assin_deny = BTreeSet::new();
    for p in [
        "data/datasets/dev_export/assin2/calibration.jsonl",
        "data/datasets/dev_export/assin2/validation.jsonl",
    ] {
        for r in read_jsonl::<AssinRow>(p) {
            assin_deny.insert(fold_text(&r.premise));
            assin_deny.insert(fold_text(&r.hypothesis));
        }
    }
    let assin_tr: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/train.jsonl")
            .into_iter()
            .filter(|r| {
                !assin_deny.contains(&fold_text(&r.premise))
                    && !assin_deny.contains(&fold_text(&r.hypothesis))
            })
            .collect();
    let neg_pool: Vec<&str> = assin_tr
        .iter()
        .filter(|r| r.entailment != "entailment")
        .map(|r| r.hypothesis.as_str())
        .collect();
    for (idx, r) in assin_tr
        .iter()
        .filter(|r| r.entailment == "entailment")
        .take(360)
        .enumerate()
    {
        if neg_pool.is_empty() {
            continue;
        }
        let mut cands = vec![r.hypothesis.clone()];
        for off in [1usize, 7, 19, 41, 73] {
            cands.push(neg_pool[(idx + off) % neg_pool.len()].to_string());
        }
        groups.push(ContrastiveGroup {
            query: r.premise.clone(),
            candidate_descriptions: cands,
            positive_index: Some(0),
            teacher_probs: None,
        });
    }

    // V9.0 + V9.1 + V9.2 bilingual + V9.3 near-neighbor Choice TRAIN splits ONLY
    for (sp, mp) in [
        (
            "data/eval/v9/v9_bilingual_suite.jsonl",
            "data/eval/v9/v9_bilingual_suite_meta.json",
        ),
        (
            "data/eval/v9/v9_1_bilingual_suite.jsonl",
            "data/eval/v9/v9_1_bilingual_meta.json",
        ),
        (
            "data/eval/v9/v9_2_untouched_suite.jsonl",
            "data/eval/v9/v9_2_untouched_meta.json",
        ),
    ] {
        let rows: Vec<SuiteRow> = read_jsonl(sp);
        let meta: SuiteMeta = read_json(mp);
        let fams: Vec<String> = meta.train_families.keys().cloned().collect();
        for r in rows.iter().filter(|r| r.split == "train") {
            let is_en = r.language == "en";
            if r.label == "__missing__" || !meta.train_families.contains_key(&r.family) {
                let cands: Vec<String> = fams
                    .iter()
                    .take(8)
                    .map(|f| {
                        let fd = &meta.train_families[f];
                        if is_en {
                            fd.desc_en.clone()
                        } else {
                            fd.desc_pt.clone()
                        }
                    })
                    .collect();
                groups.push(ContrastiveGroup {
                    query: r.text.clone(),
                    candidate_descriptions: cands,
                    positive_index: None,
                    teacher_probs: None,
                });
                continue;
            }
            let pf = &meta.train_families[&r.family];
            let mut cs = vec![if is_en {
                pf.desc_en.clone()
            } else {
                pf.desc_pt.clone()
            }];
            let mut cx = vec![if is_en {
                pf.desc_pt.clone()
            } else {
                pf.desc_en.clone()
            }];
            for fam in &fams {
                if fam == &r.family {
                    continue;
                }
                let fd = &meta.train_families[fam];
                cs.push(if is_en {
                    fd.desc_en.clone()
                } else {
                    fd.desc_pt.clone()
                });
                cx.push(if is_en {
                    fd.desc_pt.clone()
                } else {
                    fd.desc_en.clone()
                });
            }
            groups.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: cs,
                positive_index: Some(0),
                teacher_probs: None,
            });
            groups.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: cx,
                positive_index: Some(0),
                teacher_probs: None,
            });
        }
    }

    // V9.3 near-neighbor Choice TRAIN split ONLY
    let v93_rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
    let v93_meta: SuiteMeta = read_json("data/eval/v9/v9_3_reasoning_meta.json");
    let nn_fams: Vec<String> = v93_meta.train_families.keys().cloned().collect();
    for r in v93_rows
        .iter()
        .filter(|r| r.split == "train" && r.task == "near_neighbor_choice")
    {
        let is_en = r.language == "en";
        if r.label == "__missing__" || !v93_meta.train_families.contains_key(&r.family) {
            let cs: Vec<String> = nn_fams
                .iter()
                .map(|f| {
                    let fd = &v93_meta.train_families[f];
                    if is_en {
                        fd.desc_en.clone()
                    } else {
                        fd.desc_pt.clone()
                    }
                })
                .collect();
            groups.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: cs,
                positive_index: None,
                teacher_probs: None,
            });
        } else {
            let pf = &v93_meta.train_families[&r.family];
            let mut cs = vec![if is_en {
                pf.desc_en.clone()
            } else {
                pf.desc_pt.clone()
            }];
            for f in &nn_fams {
                if f != &r.family {
                    let fd = &v93_meta.train_families[f];
                    cs.push(if is_en {
                        fd.desc_en.clone()
                    } else {
                        fd.desc_pt.clone()
                    });
                }
            }
            groups.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: cs,
                positive_index: Some(0),
                teacher_probs: None,
            });
        }
    }

    groups
}

/// Build relation distillation dataset for ablation tier `D1..D5` strictly from `train` data.
fn build_relation_train_pairs(cache: &RelationTrainCache, tier: &str) -> Vec<V93RelationPair> {
    let mut out = Vec::with_capacity(cache.records.len() + 450);
    for rec in &cache.records {
        let mut target = match tier {
            "d2_minilm" => rec.minilmv2_ecN,
            "d3_mdeberta" => rec.mdeberta_ecN,
            "d5_full" => {
                if rec.source == "assin2_train_clean" && rec.lang == "pt-BR" {
                    // Blend strongly toward mDeBERTa on long PT-BR NLI where it outperforms MiniLMv2.
                    [
                        0.50 * rec.target_ecN[0] + 0.50 * rec.mdeberta_ecN[0],
                        0.50 * rec.target_ecN[1] + 0.50 * rec.mdeberta_ecN[1],
                        0.50 * rec.target_ecN[2] + 0.50 * rec.mdeberta_ecN[2],
                    ]
                } else {
                    rec.target_ecN
                }
            }
            _ => rec.d4_multi_teacher_ecN,
        };
        let sum = (target[0] + target[1] + target[2]).max(1e-6);
        target = [target[0] / sum, target[1] / sum, target[2] / sum];

        let is_curated_noul = rec.source == "v93_noul_train";
        let weight = if tier == "d5_full" && is_curated_noul {
            5.5
        } else if tier == "d5_full" && rec.gold_relation.as_deref() == Some("CONTRADICTION") {
            1.45
        } else if tier == "d5_full" && target[1] > target[0] && target[1] > target[2] {
            1.35
        } else {
            1.0
        };
        let _ = (rec.e5_cos, &rec.lang);
        out.push(V93RelationPair {
            premise: rec.premise.clone(),
            hypothesis: rec.hypothesis.clone(),
            target_probs: target,
            weight,
        });
    }

    if tier == "d5_full" {
        // Synthesize strictly train-only counterfactuals from clean ASSIN2 & V9.3 train pairs
        // so BiGRU + CrossAttn masters polar questions, conditional uncertainty, negation,
        // quoted logs, shared-noun neutral distractors, quantities, and explicit corrections.
        let clean_ent: Vec<&RelationTrainRec> = cache
            .records
            .iter()
            .filter(|r| {
                r.source == "assin2_train_clean" && r.gold_relation.as_deref() == Some("ENTAILMENT")
            })
            .collect();
        for (idx, r) in clean_ent.iter().take(160).enumerate() {
            let h_clean = r.hypothesis.trim_end_matches(['.', '?']);
            out.push(V93RelationPair {
                premise: r.premise.clone(),
                hypothesis: format!("{h_clean}?"),
                target_probs: [0.91, 0.03, 0.06],
                weight: 1.4,
            });
            out.push(V93RelationPair {
                premise: r.premise.clone(),
                hypothesis: format!("Não é verdade que {h_clean}"),
                target_probs: [0.03, 0.91, 0.06],
                weight: 1.5,
            });
            out.push(V93RelationPair {
                premise: format!("Se fosse possível, {}", r.premise),
                hypothesis: r.hypothesis.clone(),
                target_probs: [0.05, 0.05, 0.90],
                weight: 1.5,
            });
            let other = clean_ent[(idx + 37) % clean_ent.len()];
            out.push(V93RelationPair {
                premise: format!(
                    "Inicialmente parecia outro caso: {}. Na verdade, {}",
                    other.hypothesis, r.premise
                ),
                hypothesis: r.hypothesis.clone(),
                target_probs: [0.90, 0.04, 0.06],
                weight: 1.4,
            });
        }
        // English syntactic equivalents (train-only synthetic domain frames)
        for (p_en, h_en, tp, w) in [
            (
                "The system log recorded: \"the payment succeeded\"",
                "Did the payment succeed?",
                [0.92, 0.03, 0.05],
                2.0,
            ),
            (
                "No duplicate fee exists. The address was verified.",
                "Was the address verified?",
                [0.92, 0.03, 0.05],
                2.0,
            ),
            (
                "No duplicate fee exists on the ledger.",
                "Did the customer update the phone number?",
                [0.03, 0.04, 0.93],
                2.0,
            ),
            (
                "Alice transferred $250 to Bob.",
                "Did Bob transfer money to Alice?",
                [0.03, 0.92, 0.05],
                2.0,
            ),
            (
                "Order total is $190; limit is $150.",
                "Did the order exceed $150?",
                [0.92, 0.03, 0.05],
                2.0,
            ),
            (
                "Order total is $120; minimum is $150.",
                "Did the order meet the $150 minimum?",
                [0.03, 0.92, 0.05],
                2.0,
            ),
            (
                "If the shipment delays, the fee is waived.",
                "Was the fee waived?",
                [0.04, 0.04, 0.92],
                2.0,
            ),
        ] {
            out.push(V93RelationPair {
                premise: p_en.to_string(),
                hypothesis: h_en.to_string(),
                target_probs: tp,
                weight: w,
            });
        }
        // Extra weight pass on V9.3 hard reasoning train pairs (`v93_noul_train`) in both
        // question and declarative form so 13 phenomena aren't drowned by ~4,000 ASSIN2/Choice pairs.
        for rec in cache
            .records
            .iter()
            .filter(|r| r.source == "v93_noul_train")
        {
            let mut t = rec.target_ecN;
            let s = (t[0] + t[1] + t[2]).max(1e-6);
            t = [t[0] / s, t[1] / s, t[2] / s];
            let decl = alr_models::noul_v93::content_stems(&rec.hypothesis).join(" ");
            if !decl.is_empty() {
                out.push(V93RelationPair {
                    premise: rec.premise.clone(),
                    hypothesis: rec.hypothesis.trim_end_matches('?').to_string(),
                    target_probs: t,
                    weight: 5.0,
                });
            }
        }
    }
    out
}

struct StagedChoicePoolsV93 {
    fit: Vec<V93ChoiceExample>,
    cal: Vec<V93ChoiceExample>,
}

fn build_staged_choice_pools_v93(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> StagedChoicePoolsV93 {
    let cal_views = collect_calibration_eval_views(splits, bank_descs, clinc_descs);
    let mut fit = Vec::new();
    let mut cal = Vec::new();

    for (key, (ids, miss)) in &cal_views {
        if key == "assin2" {
            // ASSIN2 missing-candidate cases handled explicitly below from assin2/calibration.jsonl
            continue;
        }
        let regime = ChoiceTaskRegime::OpenWorldIntent;
        let is_openworld_hard = key == "banking77_cal" || key == "clinc150_cal";
        let ex_weight = if is_openworld_hard { 1.35 } else { 0.45 };
        for (q, cands, gold) in ids {
            let ex = V93ChoiceExample {
                query: q.clone(),
                candidates: cands.clone(),
                gold_label: Some(gold.clone()),
                regime_hint: regime,
                weight: ex_weight,
            };
            let to_fit = deterministic_fold_bucket(q).is_multiple_of(2);
            if to_fit {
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
                weight: ex_weight * 1.15,
            };
            if deterministic_fold_bucket(q).is_multiple_of(2) {
                fit.push(ex);
            } else {
                cal.push(ex);
            }
        }
    }

    // Build PropositionEntailment Choice fit/cal from disjoint ASSIN2 calibration rows,
    // KEEPING real hard non-entailing hypotheses `r.hypothesis` inside missing candidate pools!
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
            let to_fit = deterministic_fold_bucket(&r.id).is_multiple_of(2);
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
            if to_fit {
                fit.push(ex);
            } else {
                cal.push(ex);
            }
        }
    }

    // Add V9.3 near-neighbor Choice CAL split -> split 50/50 into fit & cal (never touches eval!)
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
            regime_hint: ChoiceTaskRegime::PropositionEntailment,
            weight: 1.6,
        };
        if deterministic_fold_bucket(&r.id).is_multiple_of(2) {
            fit.push(ex);
        } else {
            cal.push(ex);
        }
    }

    // Add v8.6 compact TRAIN split (`split == "train"` ONLY, never `"eval"`) + Kit-JEV CALIBRATION
    // (`part == "calibration"` ONLY, never `validation` / `sealed_final`) split 50/50 into `fit`/`cal`
    // as `LexicalTrust` so the continuous router + LexicalTrust specialist actually train & calibrate!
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
                weight: 2.0,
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
                    weight: 1.8,
                };
                if to_fit {
                    fit.push(mex);
                } else {
                    cal.push(mex);
                }
            }
        }
    }

    let kit: KitCatalogRaw = read_json("data/kit_jev_100.json");
    let mut kit_idx = 0usize;
    for app in &kit.apps {
        if !app.modelo || app.casos.is_empty() {
            continue;
        }
        let part = kit_holdout_partition(&app.id);
        if part != "calibration" {
            continue;
        }
        for c in &app.casos {
            let state_str = alr_models::noul_v93::normalize_state_text_for_noul(
                &serde_json::to_string(&c.request.state).unwrap_or_default(),
            );
            for (qid, qdef) in &c.request.questions {
                if qdef.qtype != "choice" {
                    continue;
                }
                let Some(crit) = &qdef.criteria else { continue };
                let Ok(cand_specs) = dynamic_choice::candidates_from_criteria(crit) else {
                    continue;
                };
                let cands: Vec<(String, String)> = cand_specs
                    .into_iter()
                    .map(|cd| (cd.label, cd.description))
                    .collect();
                let gold = c
                    .esperado
                    .get(qid)
                    .and_then(|v| v.as_str())
                    .map(str::to_string);
                if gold.is_none() || cands.len() < 2 {
                    continue;
                }
                kit_idx += 1;
                let to_fit = deterministic_fold_bucket(&format!("{}:{qid}:{kit_idx}", app.id))
                    .is_multiple_of(2);
                if to_fit {
                    fit.push(V93ChoiceExample {
                        query: state_str.clone(),
                        candidates: cands,
                        gold_label: gold,
                        regime_hint: ChoiceTaskRegime::LexicalTrust,
                        weight: 0.15,
                    });
                }
            }
        }
    }

    StagedChoicePoolsV93 { fit, cal }
}

fn load_heldout_noul_cal_pairs() -> Vec<V93RelationPair> {
    let mut pairs = Vec::new();
    for r in read_jsonl::<V93ReasoningRow>("data/eval/v9/v9_3_reasoning_suite.jsonl") {
        if r.split == "cal" && r.task == "noul_4state" {
            let target = match r.expected_relation.as_str() {
                "ENTAILMENT" => [0.94f32, 0.03, 0.03],
                "CONTRADICTION" => [0.03f32, 0.94, 0.03],
                _ => [0.04f32, 0.04, 0.92],
            };
            pairs.push(V93RelationPair {
                premise: r.state,
                hypothesis: r.proposition,
                target_probs: target,
                weight: 1.0,
            });
        }
    }
    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let deny: BTreeSet<&str> = splits
        .assin2
        .excluded_cal_ids
        .iter()
        .map(String::as_str)
        .collect();
    for r in read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/calibration.jsonl") {
        if deny.contains(r.id.as_str()) || r.entailment != "entailment" {
            continue;
        }
        pairs.push(V93RelationPair {
            premise: r.premise,
            hypothesis: r.hypothesis,
            target_probs: [0.95f32, 0.025, 0.025],
            weight: 1.0,
        });
    }
    pairs
}

fn save_locked_model(
    cache_dir: &Path,
    name: &str,
    m: &SemanticCompilerModel,
) -> LockedCandidateEntry {
    let p = cache_dir.join(format!("{name}.alrsr1"));
    let bytes = m.to_bytes().expect("serialize alrsr1");
    let sha = sha256_hex(&bytes);
    std::fs::write(&p, &bytes).expect("write alrsr1");
    LockedCandidateEntry {
        name: name.to_string(),
        path: p.to_string_lossy().replace('\\', "/"),
        sha256: sha,
        weight_ram_bytes: m.weight_ram_bytes(),
        section_bytes: m.to_section_bytes().map(|s| s.len()).unwrap_or(0),
    }
}

fn load_verified_model(entry: &LockedCandidateEntry) -> SemanticCompilerModel {
    let raw = std::fs::read(&entry.path).unwrap_or_else(|e| panic!("read {}: {e}", entry.path));
    assert_eq!(
        sha256_hex(&raw),
        entry.sha256,
        "SHA-256 verification failed on {}",
        entry.path
    );
    SemanticCompilerModel::from_bytes(&raw).expect("decode locked alrsr1")
}

fn compute_ece_brier_nll(probs: &[f64], ys: &[f64]) -> (f64, f64, f64) {
    if probs.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let n = probs.len() as f64;
    let mut brier = 0.0f64;
    let mut nll = 0.0f64;
    let mut bins = vec![(0usize, 0.0f64, 0.0f64); 10];
    for (&p, &y) in probs.iter().zip(ys.iter()) {
        let pc = p.clamp(1e-6, 1.0 - 1e-6);
        brier += (pc - y).powi(2);
        nll -= y * pc.ln() + (1.0 - y) * (1.0 - pc).ln();
        let bi = ((pc * 10.0).floor() as usize).min(9);
        bins[bi].0 += 1;
        bins[bi].1 += pc;
        bins[bi].2 += y;
    }
    let mut ece = 0.0f64;
    for (cnt, sp, sy) in bins {
        if cnt > 0 {
            ece += (cnt as f64 / n) * ((sp / cnt as f64) - (sy / cnt as f64)).abs();
        }
    }
    (ece, brier / n, nll / n)
}

fn roc_auc(scores: &[(f64, bool)]) -> f64 {
    let n_pos = scores.iter().filter(|(_, y)| *y).count();
    let n_neg = scores.len().saturating_sub(n_pos);
    if n_pos == 0 || n_neg == 0 {
        return 0.5;
    }
    let mut s = scores.to_vec();
    s.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut rank_sum = 0.0f64;
    let mut i = 0usize;
    while i < s.len() {
        let mut j = i + 1;
        while j < s.len() && (s[j].0 - s[i].0).abs() <= 1e-12 {
            j += 1;
        }
        let avg = 0.5 * ((i + 1 + j) as f64);
        let pos = s[i..j].iter().filter(|(_, y)| *y).count();
        rank_sum += avg * (pos as f64);
        i = j;
    }
    (rank_sum - (n_pos * (n_pos + 1)) as f64 / 2.0) / ((n_pos * n_neg) as f64)
}

fn pr_auc(scores: &[(f64, bool)]) -> f64 {
    let total_pos = scores.iter().filter(|(_, y)| *y).count();
    if total_pos == 0 {
        return 0.0;
    }
    let mut s = scores.to_vec();
    s.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut prev_rec = 0.0f64;
    let mut area = 0.0f64;
    for (_, y) in s {
        if y {
            tp += 1;
        } else {
            fp += 1;
        }
        let prec = tp as f64 / (tp + fp) as f64;
        let rec = tp as f64 / total_pos as f64;
        area += prec * (rec - prev_rec);
        prev_rec = rec;
    }
    area
}

fn state_to_str(s: NoulDecisionState) -> &'static str {
    match s {
        NoulDecisionState::True => "TRUE",
        NoulDecisionState::False => "FALSE",
        NoulDecisionState::Unknown => "UNKNOWN",
        NoulDecisionState::ConflictingEvidence => "CONFLICTING_EVIDENCE",
    }
}

fn evaluate_noul_suite(
    model_opt: Option<&SemanticCompilerModel>,
    v87_rows: &[V87Row],
    v93_rows: &[V93ReasoningRow],
    assin_val: &[AssinRow],
    kit_eval: &[(String, String, String, bool)], // (partition, text, prop, gold_bool)
    legacy_assess_baseline: bool,
) -> Value {
    // 1. V8.7 Controlled 33-case suite
    let mut v87_ok = 0usize;
    let mut v87_en_ok = 0usize;
    let mut v87_en_n = 0usize;
    let mut v87_pt_ok = 0usize;
    let mut v87_pt_n = 0usize;
    for r in v87_rows {
        let pred = if legacy_assess_baseline {
            let (st, _, _) = noul_evidence::assess(&r.state, &r.proposition).outcome();
            match st {
                "affirmative" => "true",
                "negative" => "false",
                "conflicting" => "conflicting_evidence",
                _ => "unknown",
            }
        } else {
            match evaluate_noul_v93(&r.state, &r.proposition, model_opt, None).state {
                NoulDecisionState::True => "true",
                NoulDecisionState::False => "false",
                NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
                NoulDecisionState::Unknown => "unknown",
            }
        };
        let _ = (&r.id, &r.phenomena);
        let hit = pred == r.expected;
        if hit {
            v87_ok += 1;
        }
        if r.language == "en" {
            v87_en_n += 1;
            v87_en_ok += usize::from(hit);
        } else {
            v87_pt_n += 1;
            v87_pt_ok += usize::from(hit);
        }
    }

    // 2. Disjoint V9.3 Noul Eval (`78` unseen propositions across 13 phenomena, EN + PT-BR)
    let eval_noul: Vec<&V93ReasoningRow> = v93_rows
        .iter()
        .filter(|r| r.split == "eval" && r.task == "noul_4state")
        .collect();
    let states_4 = ["TRUE", "FALSE", "UNKNOWN", "CONFLICTING_EVIDENCE"];
    let mut cm_4state: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut phen_ok: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut ok_4state_bal = 0usize;
    let mut ok_4state_cons = 0usize;
    let mut ok_3way = 0usize;
    let mut en_4state = 0usize;
    let mut en_total = 0usize;
    let mut pt_4state = 0usize;
    let mut pt_total = 0usize;
    let mut noul_failures = Vec::new();
    let mut rel_probs_gold = Vec::new();
    let mut rel_ys_gold = Vec::new();

    for r in &eval_noul {
        let (pred_bal, pred_cons, pred_rel, p_top) = if legacy_assess_baseline {
            let (st, p, _) = noul_evidence::assess(&r.state, &r.proposition).outcome();
            let s4 = match st {
                "affirmative" => "TRUE",
                "negative" => "FALSE",
                "conflicting" => "CONFLICTING_EVIDENCE",
                _ => "UNKNOWN",
            };
            let rel = match st {
                "affirmative" => "ENTAILMENT",
                "negative" => "CONTRADICTION",
                _ => "NEUTRAL",
            };
            (s4, s4, rel, p as f64)
        } else {
            let out: NoulV93Outcome = evaluate_noul_v93(&r.state, &r.proposition, model_opt, None);
            let s_bal = state_to_str(out.balanced.state);
            let s_cons = state_to_str(out.conservative.state);
            let mut best_i = 0usize;
            for c in 1..3 {
                if out.relation_probs[c] > out.relation_probs[best_i] {
                    best_i = c;
                }
            }
            let rel = match best_i {
                0 => "ENTAILMENT",
                1 => "CONTRADICTION",
                _ => "NEUTRAL",
            };
            (s_bal, s_cons, rel, out.confidence)
        };

        let hit_bal = pred_bal == r.expected_state;
        let hit_cons = pred_cons == r.expected_state;
        let hit_rel = pred_rel == r.expected_relation;
        if hit_bal {
            ok_4state_bal += 1;
        } else if noul_failures.len() < 15 {
            noul_failures.push(json!({
                "id": r.id,
                "lang": r.language,
                "domain": r.domain,
                "phenomena": r.phenomena,
                "expected": r.expected_state,
                "predicted": pred_bal,
                "conf": p_top,
            }));
        }
        if hit_cons {
            ok_4state_cons += 1;
        }
        if hit_rel {
            ok_3way += 1;
        }
        if r.language == "en" {
            en_total += 1;
            en_4state += usize::from(hit_bal);
        } else {
            pt_total += 1;
            pt_4state += usize::from(hit_bal);
        }
        *cm_4state
            .entry(r.expected_state.clone())
            .or_default()
            .entry(pred_bal.to_string())
            .or_default() += 1;
        for ph in &r.phenomena {
            let ent = phen_ok.entry(ph.clone()).or_insert((0, 0));
            ent.0 += usize::from(hit_bal);
            ent.1 += 1;
        }
        rel_probs_gold.push(p_top);
        rel_ys_gold.push(if hit_bal { 1.0 } else { 0.0 });
    }

    // Macro F1 across canonical 4 states
    let mut f1_sum = 0.0f64;
    let mut state_metrics = BTreeMap::new();
    for st in states_4 {
        let tp = cm_4state
            .get(st)
            .and_then(|m| m.get(st))
            .copied()
            .unwrap_or(0);
        let fp: usize = cm_4state
            .iter()
            .filter(|(g, _)| g.as_str() != st)
            .map(|(_, m)| m.get(st).copied().unwrap_or(0))
            .sum();
        let fn_c: usize = cm_4state
            .get(st)
            .map(|m| {
                m.iter()
                    .filter(|(p, _)| p.as_str() != st)
                    .map(|(_, c)| *c)
                    .sum()
            })
            .unwrap_or(0);
        let prec = if tp + fp > 0 {
            tp as f64 / (tp + fp) as f64
        } else {
            0.0
        };
        let rec = if tp + fn_c > 0 {
            tp as f64 / (tp + fn_c) as f64
        } else {
            0.0
        };
        let f1 = if prec + rec > 0.0 {
            2.0 * prec * rec / (prec + rec)
        } else {
            0.0
        };
        f1_sum += f1;
        state_metrics.insert(
            st.to_string(),
            json!({ "tp": tp, "fp": fp, "fn": fn_c, "precision": prec, "recall": rec, "f1": f1 }),
        );
    }
    let macro_f1 = f1_sum / 4.0;
    let (noul_ece, noul_brier, noul_nll) = compute_ece_brier_nll(&rel_probs_gold, &rel_ys_gold);

    // 3. ASSIN2 Clean 490 Validation Rows
    let mut a_tp = 0usize;
    let mut a_fp = 0usize;
    let mut a_fn = 0usize;
    let mut a_tn = 0usize;
    let mut a_ent_unk = 0usize;
    let mut a_none_unk = 0usize;
    let mut a_3way_ok = 0usize;
    let mut a_probs = Vec::new();
    let mut a_ys = Vec::new();
    let mut a_scores_ent = Vec::new();

    for r in assin_val {
        let gold_ent = r.entailment == "entailment";
        if legacy_assess_baseline {
            let (st, pt, _) = noul_evidence::assess(&r.premise, &r.hypothesis).outcome();
            let p_ent = pt as f64;
            a_scores_ent.push((p_ent, gold_ent));
            a_probs.push(if st == "affirmative" {
                p_ent
            } else {
                1.0 - p_ent
            });
            a_ys.push(if (st == "affirmative") == gold_ent {
                1.0
            } else {
                0.0
            });
            match (gold_ent, st) {
                (true, "affirmative") => {
                    a_tp += 1;
                    a_3way_ok += 1;
                }
                (true, "insufficient") => a_ent_unk += 1,
                (true, _) => a_fn += 1,
                (false, "affirmative") => a_fp += 1,
                (false, "insufficient") => a_none_unk += 1,
                (false, _) => {
                    a_tn += 1;
                    a_3way_ok += 1;
                }
            }
        } else {
            let out = evaluate_noul_v93(&r.premise, &r.hypothesis, model_opt, None);
            let p_ent = out.relation_probs[0];
            a_scores_ent.push((p_ent, gold_ent));
            // For ASSIN2 binary entailment-vs-none detection, neutral OR contradiction counts as non-entailed!
            let pred_ent_3way = out.relation_probs[0] >= out.relation_probs[1]
                && out.relation_probs[0] >= out.relation_probs[2];
            if pred_ent_3way == gold_ent {
                a_3way_ok += 1;
            }
            a_probs.push(if gold_ent { p_ent } else { 1.0 - p_ent });
            a_ys.push(1.0);
            match (gold_ent, out.state) {
                (true, NoulDecisionState::True) => a_tp += 1,
                (true, NoulDecisionState::False) => a_fn += 1,
                (true, _) => a_ent_unk += 1,
                (false, NoulDecisionState::True) => a_fp += 1,
                (false, NoulDecisionState::False) => a_tn += 1,
                (false, _) => a_none_unk += 1,
            }
        }
    }
    let a_decided = a_tp + a_fp + a_fn + a_tn;
    let a_bin_acc = a_tp + a_tn + a_none_unk;
    let a_aff_prec = if a_tp + a_fp > 0 {
        a_tp as f64 / (a_tp + a_fp) as f64
    } else {
        0.0
    };
    let (a_ece, a_brier, a_nll) = compute_ece_brier_nll(&a_probs, &a_ys);

    // 4. Kit-JEV calibration + validation read-only Noul checks
    let mut kit_tot = 0usize;
    let mut kit_decided = 0usize;
    let mut kit_ok = 0usize;
    let mut kit_yes_tp = 0usize;
    let mut kit_yes_fp = 0usize;
    for (part, state, prop, gold_yes) in kit_eval {
        if part == "sealed_final" {
            continue;
        }
        kit_tot += 1;
        let pred = if legacy_assess_baseline {
            let (st, _, _) = noul_evidence::assess(state, prop).outcome();
            match st {
                "affirmative" => Some(true),
                "negative" => Some(false),
                _ => None,
            }
        } else {
            let out = evaluate_noul_v93(state, prop, model_opt, None);
            match out.state {
                NoulDecisionState::True => Some(true),
                NoulDecisionState::False => Some(false),
                _ => None,
            }
        };
        if let Some(py) = pred {
            kit_decided += 1;
            if py == *gold_yes {
                kit_ok += 1;
            }
            if py {
                if *gold_yes {
                    kit_yes_tp += 1;
                } else {
                    kit_yes_fp += 1;
                }
            }
        }
    }

    let phen_map: BTreeMap<String, Value> = phen_ok
        .into_iter()
        .map(|(k, (ok, n))| (k, rate_obj(ok, n)))
        .collect();

    json!({
        "v8_7_controlled_33": {
            "agreement": rate_obj(v87_ok, v87_rows.len()),
            "en": rate_obj(v87_en_ok, v87_en_n),
            "pt_br": rate_obj(v87_pt_ok, v87_pt_n),
        },
        "v9_3_reasoning_eval_78": {
            "balanced_4state_acc": rate_obj(ok_4state_bal, eval_noul.len()),
            "conservative_4state_acc": rate_obj(ok_4state_cons, eval_noul.len()),
            "relation_3way_acc": rate_obj(ok_3way, eval_noul.len()),
            "en_4state_acc": rate_obj(en_4state, en_total),
            "pt_4state_acc": rate_obj(pt_4state, pt_total),
            "macro_f1": macro_f1,
            "per_state": state_metrics,
            "per_phenomenon": phen_map,
            "confusion_matrix": cm_4state,
            "calibration": { "ece": noul_ece, "brier": noul_brier, "nll": noul_nll },
            "sample_failures": noul_failures,
        },
        "assin2_clean_490": {
            "total": assin_val.len(),
            "binary_entailed_vs_non_3way": rate_obj(a_3way_ok, assin_val.len()),
            "binary_unknown_as_none_acc": rate_obj(a_bin_acc, assin_val.len()),
            "coverage_4state_decided": rate_obj(a_decided, assin_val.len()),
            "entailment_precision": a_aff_prec,
            "auroc_entailment": roc_auc(&a_scores_ent),
            "auprc_entailment": pr_auc(&a_scores_ent),
            "tp": a_tp,
            "fp": a_fp,
            "fn": a_fn,
            "tn": a_tn,
            "ent_abstained": a_ent_unk,
            "none_abstained": a_none_unk,
            "calibration": { "ece": a_ece, "brier": a_brier, "nll": a_nll },
        },
        "kit_jev_cal_val": {
            "total": kit_tot,
            "coverage": rate_obj(kit_decided, kit_tot),
            "decided_acc": rate_obj(kit_ok, kit_decided),
            "yes_prec": rate_obj(kit_yes_tp, kit_yes_tp + kit_yes_fp),
            "action_authorized": false,
        }
    })
}

fn evaluate_choice_split(
    name: &str,
    r0_only: bool,
    model_opt: Option<&SemanticCompilerModel>,
    id_cases: &[IdCase],
    miss_cases: &[OosCase],
) -> Value {
    let mut top1 = 0usize;
    let mut r3 = 0usize;
    let mut r5 = 0usize;
    let mut acc = 0usize;
    let mut ok = 0usize;
    let mut miss_fa = 0usize;
    let mut conf_vec = Vec::new();
    let mut y_vec = Vec::new();
    let mut auc_scores = Vec::new();
    let mut route_hist: BTreeMap<String, usize> = BTreeMap::new();
    let mut sample_fails = Vec::new();

    for (q, cands, gold) in id_cases {
        let out = match (r0_only, model_opt) {
            (false, Some(m)) => {
                let sem = m.decide(q, cands);
                let route = sem
                    .decision_evidence
                    .as_ref()
                    .and_then(|e| e.route_mode.clone())
                    .unwrap_or_else(|| "v92".to_string());
                let rlabels: Vec<String> = sem.ranking.into_iter().map(|c| c.label).collect();
                (sem.choice, sem.abstained, sem.confidence, rlabels, route)
            }
            _ => {
                let cs: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
                let dy = dynamic_choice::decide(q, &cs, None, &DynamicChoiceOptions::default());
                let rlabels: Vec<String> = dy.ranking.into_iter().map(|c| c.label).collect();
                (
                    dy.choice,
                    dy.abstained,
                    dy.confidence,
                    rlabels,
                    "r0".to_string(),
                )
            }
        };
        *route_hist.entry(out.4).or_default() += 1;

        let t1 = out.3.first().is_some_and(|l| l == gold);
        let in3 = out.3.iter().take(3).any(|l| l == gold);
        let in5 = out.3.iter().take(5).any(|l| l == gold);
        top1 += usize::from(t1);
        r3 += usize::from(in3);
        r5 += usize::from(in5);
        let accepted = !out.1;
        let corr = accepted && out.0.as_deref() == Some(gold.as_str());
        acc += usize::from(accepted);
        ok += usize::from(corr);
        conf_vec.push(out.2);
        y_vec.push(if t1 { 1.0 } else { 0.0 });
        auc_scores.push((out.2, t1));
        if accepted && !corr && sample_fails.len() < 8 {
            sample_fails.push(json!({
                "query": q,
                "gold": gold,
                "predicted": out.0,
                "confidence": out.2,
            }));
        }
    }

    for (q, cands) in miss_cases {
        let out = match (r0_only, model_opt) {
            (false, Some(m)) => {
                let sem = m.decide(q, cands);
                (sem.abstained, sem.confidence)
            }
            _ => {
                let cs: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
                let dy = dynamic_choice::decide(q, &cs, None, &DynamicChoiceOptions::default());
                (dy.abstained, dy.confidence)
            }
        };
        if !out.0 {
            miss_fa += 1;
        }
        conf_vec.push(out.1);
        y_vec.push(0.0);
        auc_scores.push((out.1, false));
    }

    let n = id_cases.len();
    let (ece, brier, nll) = compute_ece_brier_nll(&conf_vec, &y_vec);

    // Risk-coverage: Selective Accuracy @ 50%, Coverage @ 85% SelAcc, Coverage @ 90% SelAcc
    let mut sorted_id = auc_scores[..id_cases.len()].to_vec();
    sorted_id.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut cov_at_85 = 0.0f64;
    let mut cov_at_90 = 0.0f64;
    let mut c_ok = 0usize;
    for (idx, (_, is_ok)) in sorted_id.iter().enumerate() {
        c_ok += usize::from(*is_ok);
        let cnt = idx + 1;
        let sel = c_ok as f64 / cnt as f64;
        let cov = cnt as f64 / (n.max(1) as f64);
        if sel >= 0.85 {
            cov_at_85 = cov;
        }
        if sel >= 0.90 {
            cov_at_90 = cov;
        }
    }

    json!({
        "split": name,
        "top1": rate_obj(top1, n),
        "recall_at_3": rate_obj(r3, n),
        "recall_at_5": rate_obj(r5, n),
        "correct_resolution": rate_obj(ok, n),
        "coverage": rate_obj(acc, n),
        "selective_accuracy": rate_obj(ok, acc),
        "missing_far": rate_obj(miss_fa, miss_cases.len()),
        "calibration": {
            "ece": ece,
            "brier": brier,
            "nll": nll,
            "auroc": roc_auc(&auc_scores),
            "auprc": pr_auc(&auc_scores),
            "cov_at_sel85": cov_at_85,
            "cov_at_sel90": cov_at_90,
        },
        "route_hist": route_hist,
        "sample_high_conf_errors": sample_fails,
    })
}

fn eval_choice_suite_all(
    r0_only: bool,
    model_opt: Option<&SemanticCompilerModel>,
    dev_views: &BTreeMap<String, (Vec<IdCase>, Vec<OosCase>)>,
    nn_en_id: &[IdCase],
    nn_en_miss: &[OosCase],
    nn_pt_id: &[IdCase],
    nn_pt_miss: &[OosCase],
) -> Value {
    let mut splits_map = BTreeMap::new();
    for k in [
        "banking77",
        "banking77_paraphrase",
        "clinc150",
        "assin2",
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ] {
        if let Some((ids, miss)) = dev_views.get(k) {
            splits_map.insert(
                k.to_string(),
                evaluate_choice_split(k, r0_only, model_opt, ids, miss),
            );
        }
    }
    splits_map.insert(
        "v93_near_neighbor_en".to_string(),
        evaluate_choice_split(
            "v93_near_neighbor_en",
            r0_only,
            model_opt,
            nn_en_id,
            nn_en_miss,
        ),
    );
    splits_map.insert(
        "v93_near_neighbor_pt_br".to_string(),
        evaluate_choice_split(
            "v93_near_neighbor_pt_br",
            r0_only,
            model_opt,
            nn_pt_id,
            nn_pt_miss,
        ),
    );

    // Check order & identifier invariance directly on 15 multi-domain dev examples
    let mut order_ok = true;
    let mut id_ok = true;
    if let Some(m) = model_opt {
        for (q, cands, _) in dev_views
            .get("banking77")
            .map(|(ids, _)| &ids[..ids.len().min(8)])
            .unwrap_or(&[])
            .iter()
            .chain(nn_en_id.iter().take(7))
        {
            let fwd = m.decide(q, cands);
            let mut rev_c = cands.clone();
            rev_c.reverse();
            let rev = m.decide(q, &rev_c);
            if fwd.choice != rev.choice || fwd.abstained != rev.abstained {
                order_ok = false;
            }
            let renamed: Vec<(String, String)> = cands
                .iter()
                .enumerate()
                .map(|(i, (_, d))| (format!("cand_{i}"), d.clone()))
                .collect();
            let orig_idx = fwd
                .choice
                .as_ref()
                .and_then(|l| cands.iter().position(|(cl, _)| cl == l));
            let ren = m.decide(q, &renamed);
            let ren_idx = ren
                .choice
                .as_ref()
                .and_then(|l| renamed.iter().position(|(cl, _)| cl == l));
            if orig_idx != ren_idx || fwd.abstained != ren.abstained {
                id_ok = false;
            }
        }
    }

    json!({
        "splits": splits_map,
        "invariants": {
            "order_invariant": order_ok,
            "identifier_invariant": id_ok,
            "action_authorized": false,
        }
    })
}

fn cr_of(v: &Value, split: &str) -> f64 {
    v["splits"][split]["correct_resolution"]["rate"]
        .as_f64()
        .unwrap_or(0.0)
}

fn far_of(v: &Value, split: &str) -> f64 {
    v["splits"][split]["missing_far"]["rate"]
        .as_f64()
        .unwrap_or(0.0)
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

type NamedCand = (String, String);

fn load_kit_noul_eval() -> Vec<(String, String, String, bool)> {
    let kit: KitCatalogRaw = read_json("data/kit_jev_100.json");
    let mut out = Vec::new();
    for app in &kit.apps {
        if app.casos.is_empty() {
            continue;
        }
        let part = kit_holdout_partition(&app.id);
        if part == "sealed_final" {
            continue;
        }
        for c in &app.casos {
            let state_raw = serde_json::to_string(&c.request.state).unwrap_or_default();
            for (qid, qdef) in &c.request.questions {
                if qdef.qtype != "noul" {
                    continue;
                }
                let prop = qdef
                    .proposition
                    .as_deref()
                    .or(qdef.instructions.as_deref())
                    .unwrap_or("");
                if prop.trim().is_empty() {
                    continue;
                }
                if let Some(gold) = c.esperado.get(qid).and_then(|v| v.as_bool()) {
                    out.push((part.to_string(), state_raw.clone(), prop.to_string(), gold));
                }
            }
        }
    }
    out
}

fn mean_std_val(vals: &[f64]) -> Value {
    if vals.is_empty() {
        return json!({ "mean": 0.0, "std": 0.0 });
    }
    let m = vals.iter().sum::<f64>() / vals.len() as f64;
    let var = vals.iter().map(|v| (v - m).powi(2)).sum::<f64>() / vals.len() as f64;
    json!({ "mean": m, "std": var.sqrt(), "values": vals })
}

fn main() {
    let t0 = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    let stage = args
        .windows(2)
        .find(|w| w[0] == "--stage")
        .map(|w| w[1].as_str())
        .unwrap_or("all");
    assert!(
        matches!(
            stage,
            "fit_and_lock" | "eval_locked" | "refit_choices" | "all" | "diag"
        ),
        "expected --stage fit_and_lock | eval_locked | refit_choices | all | diag"
    );

    let _ = common::capture("v9.3", "dev_and_validation_only", 0);
    std::fs::create_dir_all("data/datasets/dev_export/v9_3_cache").expect("mkdir v9_3_cache");
    std::fs::create_dir_all("data/audit/v9").expect("mkdir audit/v9");

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let cache_dir = Path::new("data/datasets/dev_export/v9_3_cache");
    let lock_path = cache_dir.join("selection.json");

    if stage == "diag" {
        let v87_json: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
        let lock_doc: V93SelectionLock = read_json(lock_path.to_str().unwrap());
        let m96_s11 = load_verified_model(&lock_doc.locked["v93_dim96_seed11"]);

        println!("=== DIAG 1: V8.7 CONTROLLED 33 CASES (D0_struct & D5_full misses) ===");
        for r in &v87_json.rows {
            let d0 = evaluate_noul_v93(&r.state, &r.proposition, None, None);
            let d5 = evaluate_noul_v93(&r.state, &r.proposition, Some(&m96_s11), None);
            let s0 = match d0.state {
                NoulDecisionState::True => "true",
                NoulDecisionState::False => "false",
                NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
                NoulDecisionState::Unknown => "unknown",
            };
            let s5 = match d5.state {
                NoulDecisionState::True => "true",
                NoulDecisionState::False => "false",
                NoulDecisionState::ConflictingEvidence => "conflicting_evidence",
                NoulDecisionState::Unknown => "unknown",
            };
            if s0 != r.expected || s5 != r.expected {
                let ev_desc: Vec<String> =
                    d0.evidence_items.iter().map(|e| format!("{e:?}")).collect();
                println!(
                    "MISS [{}] exp={} | D0={} ({}) | D5={} (rel=[{:.2},{:.2},{:.2}]) | ev={:?} | PROP={}",
                    r.id,
                    r.expected,
                    s0,
                    d0.reason,
                    s5,
                    d5.relation_probs[0],
                    d5.relation_probs[1],
                    d5.relation_probs[2],
                    ev_desc,
                    r.proposition
                );
            }
        }

        println!("\n=== DIAG 2: KIT-JEV CHOICE & NOUL PARTITION AUDIT ===");
        let kit: KitCatalogRaw = read_json("data/kit_jev_100.json");
        let mut kit_choice_counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for app in &kit.apps {
            let part = kit_holdout_partition(&app.id);
            for c in &app.casos {
                for (qid, qdef) in &c.request.questions {
                    if qdef.qtype == "choice" {
                        let key = format!("modelo={}_part={}", app.modelo, part);
                        let e = kit_choice_counts.entry(key).or_default();
                        e.0 += 1;
                        if c.esperado.get(qid).and_then(|v| v.as_str()).is_some() {
                            e.1 += 1;
                        }
                    }
                }
            }
        }
        for (k, (tot, str_gold)) in &kit_choice_counts {
            println!("  kit choice {k}: total={tot}, str_gold={str_gold}");
        }

        println!("\n=== DIAG 3: STAGED CHOICE POOLS FIT & CAL COUNTS + ROUTER + SINGLE-FEATURE AUROC ===");
        let choice_pools = build_staged_choice_pools_v93(&splits, &bank_descs, &clinc_descs);
        for (split_name, list) in [("fit", &choice_pools.fit), ("cal", &choice_pools.cal)] {
            let mut by_hint: BTreeMap<(String, usize), (usize, usize)> = BTreeMap::new();
            for ex in list {
                let k = (format!("{:?}", ex.regime_hint), ex.candidates.len());
                let e = by_hint.entry(k).or_default();
                e.0 += usize::from(ex.gold_label.is_some());
                e.1 += usize::from(ex.gold_label.is_none());
            }
            println!("  Choice pool {split_name} (total={}):", list.len());
            for ((hint, nc), (id_n, miss_n)) in by_hint {
                println!("    hint={hint} n_cands={nc}: id={id_n}, miss={miss_n}");
            }
        }

        if let Some(v93) = &m96_s11.spec.v93 {
            println!("  Locked V93 Regimes:");
            for rh in &v93.regimes {
                println!(
                    "    regime={:?} bias={:.3} platt=({:.3},{:.3}) thr={:.3} min_m={:.3} rel_diff={:.3} w={:?}",
                    rh.regime,
                    rh.bias,
                    rh.platt_a,
                    rh.platt_b,
                    rh.accept_threshold,
                    rh.min_margin,
                    rh.min_rel_entail_diff,
                    rh.weights.iter().map(|v| (*v * 100.0).round() / 100.0).collect::<Vec<_>>()
                );
            }
        }

        // Single-feature AUROC on cal OpenWorld (n_cands==46 Banking77-like cal & n_cands==3 ASSIN2 cal)
        let feat_names = [
            "r0_align",
            "r0_margin",
            "raw_logit",
            "sem_margin",
            "z_pool",
            "max_support",
            "maxsim_cov",
            "rel_diff",
            "rel_neu",
            "rel_margin",
            "exact_cov",
            "act_conf",
            "f12",
            "f20",
            "dense_cos",
            "struct_diff",
        ];
        for (slice_name, nc_min, nc_max, target_hint) in [
            (
                "Banking77 cal (n==14..15)",
                14usize,
                15usize,
                ChoiceTaskRegime::OpenWorldIntent,
            ),
            (
                "CLINC cal (n==29..30)",
                29usize,
                30usize,
                ChoiceTaskRegime::OpenWorldIntent,
            ),
            (
                "Kit Lexical cal (n<=12)",
                2usize,
                12usize,
                ChoiceTaskRegime::LexicalTrust,
            ),
            (
                "ASSIN2 cal (n==3)",
                3usize,
                3usize,
                ChoiceTaskRegime::PropositionEntailment,
            ),
        ] {
            let sub: Vec<V93ChoiceExample> = choice_pools
                .cal
                .iter()
                .filter(|e| {
                    e.regime_hint == target_hint
                        && e.candidates.len() >= nc_min
                        && e.candidates.len() <= nc_max
                })
                .cloned()
                .collect();
            let an_sub: Vec<_> = sub
                .iter()
                .map(|ex| {
                    let cspecs: Vec<Candidate> = ex
                        .candidates
                        .iter()
                        .map(|(l, d)| Candidate::new(l, d))
                        .collect();
                    let opts = DynamicChoiceOptions::default();
                    let r0_out = dynamic_choice::decide(&ex.query, &cspecs, None, &opts);
                    let b_row = alr_models::semantic_v92::evaluate_v92_with_details(
                        &m96_s11,
                        &ex.query,
                        &ex.candidates,
                    );
                    let an = alr_models::semantic_v93::analyze_choice_for_v93(
                        &m96_s11,
                        &ex.query,
                        &ex.candidates,
                        &r0_out,
                        &b_row.outcome.ranking,
                    );
                    (ex, an)
                })
                .collect();
            let top1_ok = an_sub
                .iter()
                .filter(|(ex, an)| ex.gold_label.as_deref() == Some(an.top1_label.as_str()))
                .count();
            let id_n = an_sub
                .iter()
                .filter(|(ex, _)| ex.gold_label.is_some())
                .count();
            println!(
                "  Cal slice `{slice_name}`: total={} id={} top1_ok={} ({:.1}%)",
                an_sub.len(),
                id_n,
                top1_ok,
                100.0 * top1_ok as f64 / id_n.max(1) as f64
            );
            for (fi, fname) in feat_names.iter().enumerate() {
                let pairs: Vec<(f64, bool)> = an_sub
                    .iter()
                    .map(|(ex, an)| {
                        (
                            an.feats[fi],
                            ex.gold_label.as_deref() == Some(an.top1_label.as_str()),
                        )
                    })
                    .collect();
                let auc = roc_auc(&pairs);
                println!("    feat[{fi:2}] {fname:12} AUROC = {auc:.4}");
            }
        }
        return;
    }

    if stage == "fit_and_lock" || stage == "all" {
        println!("[Stage fit_and_lock] Loading V9.3 train cache + fit/cal partitions...");
        let init128: TeacherInit128 =
            read_json("data/datasets/dev_export/v9_3_cache/v9_3_teacher_init_128.json");
        let sup: TrainSupervision =
            read_json("data/datasets/dev_export/v9_2_cache/v9_2_train_supervision.json");
        let rel_cache: RelationTrainCache =
            read_json("data/datasets/dev_export/v9_3_cache/v9_3_relation_train.json");

        let groups = build_clean_choice_train_groups(&splits, &bank_descs, &clinc_descs, &sup);
        let choice_pools = build_staged_choice_pools_v93(&splits, &bank_descs, &clinc_descs);
        let noul_cal_pairs = load_heldout_noul_cal_pairs();
        println!(
            "Clean train Choice groups={}, rel pairs={}, Choice fit={}, Choice cal={}, Noul cal={}",
            groups.len(),
            rel_cache.records.len(),
            choice_pools.fit.len(),
            choice_pools.cal.len(),
            noul_cal_pairs.len()
        );

        let mk_base_cfg = |dim: usize, seed: u64, tag: &str| SemanticTrainConfig {
            flavor: RepresentationFlavor::DistilledContextualV91,
            dim,
            subword_buckets: 16_384,
            max_vocab: 56_000,
            seed,
            epochs: 10,
            learning_rate: 0.017,
            weight_decay: 1e-4,
            temperature: 0.12,
            distill_weight: 0.38,
            oos_loss_weight: 0.65,
            train_embeddings: true,
            train_projections: true,
            trained_on: format!("v9_3_clean_{tag}"),
            teacher_id: "e5-small+v93-teachers".to_string(),
            repr_version: REPR_VERSION_V9_2,
            enable_contextual: true,
            enable_fusion: true,
            teacher_kl_weight: 0.50,
        };

        let retrain_base = args.iter().any(|a| a == "--retrain-base");
        let load_or_train_base = |dim: usize, seed: u64, tag: &str| -> SemanticCompilerModel {
            let v92_path = match dim {
                96 => Some(format!(
                    "data/datasets/dev_export/v9_2_cache/v9_2_c9_dim96_seed{seed}.alrsr1"
                )),
                64 if seed == 11 => Some(
                    "data/datasets/dev_export/v9_2_cache/v9_2_c7_dim64_seed11.alrsr1".to_string(),
                ),
                128 if seed == 11 => Some(
                    "data/datasets/dev_export/v9_2_cache/v9_2_pareto_dim128_seed11.alrsr1"
                        .to_string(),
                ),
                _ => None,
            };
            if !retrain_base {
                for p in [
                    v92_path,
                    Some(
                        cache_dir
                            .join(format!("v93_dim{dim}_seed{seed}.alrsr1"))
                            .to_string_lossy()
                            .into_owned(),
                    ),
                ]
                .into_iter()
                .flatten()
                {
                    if let Ok(raw) = std::fs::read(&p) {
                        if let Ok(mut m) = SemanticCompilerModel::from_bytes(&raw) {
                            m.spec.v93 = None;
                            m.spec.repr_version = REPR_VERSION_V9_2;
                            let extra_init = init_vocab_for_dim(&init128, dim);
                            let _ = m.augment_vocab_from_vectors(&extra_init);
                            return m;
                        }
                    }
                }
            }
            let init = init_vocab_for_dim(&init128, dim);
            let dt = dense_targets_for_dim(&sup, dim);
            alr_models::semantic_v92::train_semantic_model_v92(
                &groups,
                Some(&init),
                &dt,
                &mk_base_cfg(dim, seed, tag),
            )
            .expect("train base semantic encoder")
        };

        let build_full_v93 = |dim: usize,
                              seed: u64,
                              seq_h: usize,
                              mlp_h: usize,
                              use_seq: bool,
                              distill_tier: &str,
                              choice_mode: V93ChoiceFitMode|
         -> SemanticCompilerModel {
            let base = load_or_train_base(dim, seed, distill_tier);
            let pairs = build_relation_train_pairs(&rel_cache, distill_tier);
            let tcfg = V93TrainConfig {
                use_sequence_encoder: use_seq,
                seq_hidden: seq_h,
                attn_dim: seq_h,
                mlp_hidden: mlp_h,
                epochs: 16,
                batch_size: 32,
                learning_rate: 0.0028,
                weight_decay: 1e-4,
                seed,
                teacher_id: format!("v93-{distill_tier}"),
            };
            let mut m = train_semantic_v93_model(&base, &pairs, &tcfg).expect("distill v93");
            calibrate_v93_relation_temperature(&mut m, &noul_cal_pairs);
            fit_task_conditioned_choice_v93(
                &mut m,
                &choice_pools.fit,
                &choice_pools.cal,
                choice_mode,
            )
            .expect("fit choice v93");
            m.spec.repr_version = REPR_VERSION_V9_3;
            m
        };

        let mut locked: BTreeMap<String, LockedCandidateEntry> = BTreeMap::new();

        // Wave 1: Train D5 Primary Dim=96 across 5 seeds [11, 23, 37, 51, 71] in parallel!
        println!("[Fit Wave 1] Training V9.3 Primary Dim=96 across 5 seeds [11,23,37,51,71]...");
        let (m96_s11, m96_s23, m96_s37, m96_s51, m96_s71) = std::thread::scope(|sc| {
            let s11 = sc.spawn(|| {
                build_full_v93(96, 11, 48, 96, true, "d5_full", V93ChoiceFitMode::T6FullV93)
            });
            let s23 = sc.spawn(|| {
                build_full_v93(96, 23, 48, 96, true, "d5_full", V93ChoiceFitMode::T6FullV93)
            });
            let s37 = sc.spawn(|| {
                build_full_v93(96, 37, 48, 96, true, "d5_full", V93ChoiceFitMode::T6FullV93)
            });
            let s51 = sc.spawn(|| {
                build_full_v93(96, 51, 48, 96, true, "d5_full", V93ChoiceFitMode::T6FullV93)
            });
            let s71 = sc.spawn(|| {
                build_full_v93(96, 71, 48, 96, true, "d5_full", V93ChoiceFitMode::T6FullV93)
            });
            (
                s11.join().unwrap(),
                s23.join().unwrap(),
                s37.join().unwrap(),
                s51.join().unwrap(),
                s71.join().unwrap(),
            )
        });
        locked.insert(
            "v93_dim96_seed11".into(),
            save_locked_model(cache_dir, "v93_dim96_seed11", &m96_s11),
        );
        locked.insert(
            "v93_dim96_seed23".into(),
            save_locked_model(cache_dir, "v93_dim96_seed23", &m96_s23),
        );
        locked.insert(
            "v93_dim96_seed37".into(),
            save_locked_model(cache_dir, "v93_dim96_seed37", &m96_s37),
        );
        locked.insert(
            "v93_dim96_seed51".into(),
            save_locked_model(cache_dir, "v93_dim96_seed51", &m96_s51),
        );
        locked.insert(
            "v93_dim96_seed71".into(),
            save_locked_model(cache_dir, "v93_dim96_seed71", &m96_s71),
        );

        // Wave 2: Pareto scale sweep [dim=48, dim=64, dim=128, dim=192] + Distillation ablations [D1..D4]
        println!("[Fit Wave 2] Pareto scale [48,64,128,192] + Distillation D1..D4 on seed 11...");
        let (m48, m64, m128, m192) = std::thread::scope(|sc| {
            let t1 = sc.spawn(|| {
                build_full_v93(48, 11, 32, 64, true, "d5_full", V93ChoiceFitMode::T6FullV93)
            });
            let t2 = sc.spawn(|| {
                build_full_v93(64, 11, 40, 80, true, "d5_full", V93ChoiceFitMode::T6FullV93)
            });
            let t3 = sc.spawn(|| {
                build_full_v93(
                    128,
                    11,
                    64,
                    128,
                    true,
                    "d5_full",
                    V93ChoiceFitMode::T6FullV93,
                )
            });
            let t4 = sc.spawn(|| {
                build_full_v93(
                    192,
                    11,
                    96,
                    160,
                    true,
                    "d5_full",
                    V93ChoiceFitMode::T6FullV93,
                )
            });
            (
                t1.join().unwrap(),
                t2.join().unwrap(),
                t3.join().unwrap(),
                t4.join().unwrap(),
            )
        });
        locked.insert(
            "v93_dim48_seed11".into(),
            save_locked_model(cache_dir, "v93_dim48_seed11", &m48),
        );
        locked.insert(
            "v93_dim64_seed11".into(),
            save_locked_model(cache_dir, "v93_dim64_seed11", &m64),
        );
        locked.insert(
            "v93_dim128_seed11".into(),
            save_locked_model(cache_dir, "v93_dim128_seed11", &m128),
        );
        locked.insert(
            "v93_dim192_seed11".into(),
            save_locked_model(cache_dir, "v93_dim192_seed11", &m192),
        );

        // Reuse trained base from m96_s11 (`v93=None`) to cleanly isolate D1..D4 & T1..T5!
        let mut base96 = m96_s11.clone();
        base96.spec.v93 = None;
        base96.spec.repr_version = REPR_VERSION_V9_2;

        println!(
            "[Fit Wave 3] Isolating Distillation D1..D4 + Bag-vs-Seq + Task-Routing T1..T5..."
        );
        let run_d = |use_seq: bool, tier: &str| {
            let p = build_relation_train_pairs(&rel_cache, tier);
            let cfg = V93TrainConfig {
                use_sequence_encoder: use_seq,
                seq_hidden: 48,
                attn_dim: 48,
                mlp_hidden: 96,
                epochs: 12,
                seed: 11,
                teacher_id: tier.to_string(),
                ..Default::default()
            };
            train_semantic_v93_model(&base96, &p, &cfg).expect("train d")
        };
        let (d1_bag, d2_mini, d3_mdeb, d4_multi) = std::thread::scope(|sc| {
            let rd = &run_d;
            let t1 = sc.spawn(move || rd(false, "d4_multi"));
            let t2 = sc.spawn(move || rd(true, "d2_minilm"));
            let t3 = sc.spawn(move || rd(true, "d3_mdeberta"));
            let t4 = sc.spawn(move || rd(true, "d4_multi"));
            (
                t1.join().unwrap(),
                t2.join().unwrap(),
                t3.join().unwrap(),
                t4.join().unwrap(),
            )
        });
        locked.insert(
            "v93_d1_bag_dim96".into(),
            save_locked_model(cache_dir, "v93_d1_bag_dim96", &d1_bag),
        );
        locked.insert(
            "v93_d2_minilm_dim96".into(),
            save_locked_model(cache_dir, "v93_d2_minilm_dim96", &d2_mini),
        );
        locked.insert(
            "v93_d3_mdeberta_dim96".into(),
            save_locked_model(cache_dir, "v93_d3_mdeberta_dim96", &d3_mdeb),
        );
        locked.insert(
            "v93_d4_multiteacher_dim96".into(),
            save_locked_model(cache_dir, "v93_d4_multiteacher_dim96", &d4_multi),
        );

        // Pareto Bag-of-Units vs Sequence at dims 48, 64, 128 on `d5_full`
        for (tag, bm) in [("dim48", &m48), ("dim64", &m64), ("dim128", &m128)] {
            let mut bare = bm.clone();
            bare.spec.v93 = None;
            bare.spec.repr_version = REPR_VERSION_V9_2;
            let pairs = build_relation_train_pairs(&rel_cache, "d5_full");
            let mut bag_m = train_semantic_v93_model(
                &bare,
                &pairs,
                &V93TrainConfig {
                    use_sequence_encoder: false,
                    seq_hidden: 32,
                    attn_dim: 32,
                    mlp_hidden: 80,
                    epochs: 12,
                    seed: 11,
                    teacher_id: format!("{tag}_bag"),
                    ..Default::default()
                },
            )
            .expect("train bag");
            calibrate_v93_relation_temperature(&mut bag_m, &noul_cal_pairs);
            locked.insert(
                format!("v93_bag_{tag}"),
                save_locked_model(cache_dir, &format!("v93_bag_{tag}"), &bag_m),
            );
        }

        // Choice T1..T5 ablations initialized from the exact same `m96_s11` D5 neural student!
        for (tag, mode) in [
            ("v93_t1_openworld", V93ChoiceFitMode::T1OpenWorldHead),
            ("v93_t2_lexrouter", V93ChoiceFitMode::T2LexicalTrustRouter),
            ("v93_t3_propentail", V93ChoiceFitMode::T3PropEntailChoice),
            (
                "v93_t4_jointuncal",
                V93ChoiceFitMode::T4JointRouterUncalibrated,
            ),
            (
                "v93_t5_jointcal",
                V93ChoiceFitMode::T5JointRouterOOFCalibrated,
            ),
        ] {
            let mut mt = m96_s11.clone();
            fit_task_conditioned_choice_v93(&mut mt, &choice_pools.fit, &choice_pools.cal, mode)
                .expect("fit choice ablation");
            locked.insert(tag.to_string(), save_locked_model(cache_dir, tag, &mt));
        }

        // Summarize locked thresholds from primary candidate strictly on `cal`
        let lock_doc = V93SelectionLock {
            schema: 1,
            generated_at: format!("elapsed_s:{:.2}", t0.elapsed().as_secs_f64()),
            primary_candidate: "v93_dim96_seed11".to_string(),
            locked,
            selected_thresholds: json!({
                "rel_temperature": m96_s11.spec.v93.as_ref().map(|v| v.rel_temperature),
                "regime_heads": m96_s11.spec.v93.as_ref().map(|v| &v.regimes),
            }),
        };
        std::fs::write(&lock_path, serde_json::to_string_pretty(&lock_doc).unwrap())
            .expect("write selection.json");
        println!(
            "[Stage fit_and_lock] Locked {} SHA-verified V9.3 candidates in {:.2}s",
            lock_doc.locked.len(),
            t0.elapsed().as_secs_f64()
        );
    }

    if stage == "refit_choices" {
        println!("[Stage refit_choices] Refitting Choice heads across locked V9.3 models...");
        let choice_pools = build_staged_choice_pools_v93(&splits, &bank_descs, &clinc_descs);
        let mut lock_doc: V93SelectionLock = read_json(lock_path.to_str().unwrap());

        let t6_keys = [
            "v93_dim96_seed11",
            "v93_dim96_seed23",
            "v93_dim96_seed37",
            "v93_dim96_seed51",
            "v93_dim96_seed71",
            "v93_dim48_seed11",
            "v93_dim64_seed11",
            "v93_dim128_seed11",
            "v93_dim192_seed11",
        ];
        let mut refitted: Vec<(String, SemanticCompilerModel)> = std::thread::scope(|sc| {
            let handles: Vec<_> = t6_keys
                .iter()
                .map(|&key| {
                    let pools = &choice_pools;
                    let art = &lock_doc.locked[key];
                    sc.spawn(move || {
                        let mut m = load_verified_model(art);
                        fit_task_conditioned_choice_v93(
                            &mut m,
                            &pools.fit,
                            &pools.cal,
                            V93ChoiceFitMode::T6FullV93,
                        )
                        .expect("refit T6FullV93");
                        (key.to_string(), m)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        let m96_s11 = refitted
            .iter()
            .find(|(k, _)| k == "v93_dim96_seed11")
            .map(|(_, m)| m.clone())
            .expect("v93_dim96_seed11 present");

        let ablations = [
            ("v93_t1_openworld", V93ChoiceFitMode::T1OpenWorldHead),
            ("v93_t2_lexrouter", V93ChoiceFitMode::T2LexicalTrustRouter),
            ("v93_t3_propentail", V93ChoiceFitMode::T3PropEntailChoice),
            (
                "v93_t4_jointuncal",
                V93ChoiceFitMode::T4JointRouterUncalibrated,
            ),
            (
                "v93_t5_jointcal",
                V93ChoiceFitMode::T5JointRouterOOFCalibrated,
            ),
        ];
        let ab_refitted: Vec<(String, SemanticCompilerModel)> = std::thread::scope(|sc| {
            let handles: Vec<_> = ablations
                .iter()
                .map(|&(tag, mode)| {
                    let pools = &choice_pools;
                    let base = &m96_s11;
                    sc.spawn(move || {
                        let mut mt = base.clone();
                        fit_task_conditioned_choice_v93(&mut mt, &pools.fit, &pools.cal, mode)
                            .expect("refit choice ablation");
                        (tag.to_string(), mt)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        refitted.extend(ab_refitted);

        for (key, m) in &refitted {
            lock_doc
                .locked
                .insert(key.clone(), save_locked_model(cache_dir, key, m));
        }
        lock_doc.generated_at =
            format!("refit_choices_elapsed_s:{:.2}", t0.elapsed().as_secs_f64());
        lock_doc.selected_thresholds = json!({
            "rel_temperature": m96_s11.spec.v93.as_ref().map(|v| v.rel_temperature),
            "regime_heads": m96_s11.spec.v93.as_ref().map(|v| &v.regimes),
        });
        std::fs::write(&lock_path, serde_json::to_string_pretty(&lock_doc).unwrap())
            .expect("write selection.json");
        println!(
            "[Stage refit_choices] Refitted & locked {} Choice heads in {:.2}s",
            refitted.len(),
            t0.elapsed().as_secs_f64()
        );
    }

    if matches!(stage, "eval_locked" | "refit_choices" | "all") {
        let lock_doc: V93SelectionLock = read_json(lock_path.to_str().unwrap());
        println!(
            "[Stage eval_locked] Verifying SHA-256 & evaluating {} locked models...",
            lock_doc.locked.len()
        );

        let v87_json: V87Json = read_json("data/audit/v8/v8.7-noul-reliability.json");
        let v93_rows: Vec<V93ReasoningRow> = read_jsonl("data/eval/v9/v9_3_reasoning_suite.jsonl");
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
        let kit_eval = load_kit_noul_eval();
        let (dev_views, _, _) = collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
        let (nn_en_id, nn_en_miss, nn_pt_id, nn_pt_miss) = load_v93_near_neighbor_eval();

        // Load historical V9.2 C9 baseline read-only
        let v92_c9_raw =
            std::fs::read("data/datasets/dev_export/v9_2_cache/v9_2_c9_dim96_seed11.alrsr1")
                .expect("read frozen v9.2 c9");
        let v92_c9 = SemanticCompilerModel::from_bytes(&v92_c9_raw).expect("decode c9");

        let m96_s11 = load_verified_model(&lock_doc.locked["v93_dim96_seed11"]);
        let m96_s23 = load_verified_model(&lock_doc.locked["v93_dim96_seed23"]);
        let m96_s37 = load_verified_model(&lock_doc.locked["v93_dim96_seed37"]);
        let m96_s51 = load_verified_model(&lock_doc.locked["v93_dim96_seed51"]);
        let m96_s71 = load_verified_model(&lock_doc.locked["v93_dim96_seed71"]);
        let m48 = load_verified_model(&lock_doc.locked["v93_dim48_seed11"]);
        let m64 = load_verified_model(&lock_doc.locked["v93_dim64_seed11"]);
        let m128 = load_verified_model(&lock_doc.locked["v93_dim128_seed11"]);
        let m192 = load_verified_model(&lock_doc.locked["v93_dim192_seed11"]);

        let m_d1 = load_verified_model(&lock_doc.locked["v93_d1_bag_dim96"]);
        let m_d2 = load_verified_model(&lock_doc.locked["v93_d2_minilm_dim96"]);
        let m_d3 = load_verified_model(&lock_doc.locked["v93_d3_mdeberta_dim96"]);
        let m_d4 = load_verified_model(&lock_doc.locked["v93_d4_multiteacher_dim96"]);
        let m_bag48 = load_verified_model(&lock_doc.locked["v93_bag_dim48"]);
        let m_bag64 = load_verified_model(&lock_doc.locked["v93_bag_dim64"]);
        let m_bag128 = load_verified_model(&lock_doc.locked["v93_bag_dim128"]);
        let m_t1 = load_verified_model(&lock_doc.locked["v93_t1_openworld"]);
        let m_t2 = load_verified_model(&lock_doc.locked["v93_t2_lexrouter"]);
        let m_t3 = load_verified_model(&lock_doc.locked["v93_t3_propentail"]);
        let m_t4 = load_verified_model(&lock_doc.locked["v93_t4_jointuncal"]);
        let m_t5 = load_verified_model(&lock_doc.locked["v93_t5_jointcal"]);

        // 1. Noul D0..D5 + Pareto + Seeds (parallel wave, zero duplicate model passes)
        println!("[Eval Wave 1] Evaluating Noul suites concurrently...");
        let (d0_legacy, d0_struct, d1_bag, d2_mini, d3_mdeb, d4_multi, d5_full) =
            std::thread::scope(|sc| {
                let a = sc.spawn(|| {
                    evaluate_noul_suite(
                        None,
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        true,
                    )
                });
                let b = sc.spawn(|| {
                    evaluate_noul_suite(
                        None,
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let c = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m_d1),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let d = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m_d2),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let e = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m_d3),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let f = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m_d4),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let g = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m96_s11),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                (
                    a.join().unwrap(),
                    b.join().unwrap(),
                    c.join().unwrap(),
                    d.join().unwrap(),
                    e.join().unwrap(),
                    f.join().unwrap(),
                    g.join().unwrap(),
                )
            });

        let (ns_48, ns_64, ns_128, ns_192, ns_bag48, ns_bag64, ns_bag128) =
            std::thread::scope(|sc| {
                let a = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m48),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let b = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m64),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let c = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m128),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let d = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m192),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let e = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m_bag48),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let f = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m_bag64),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                let g = sc.spawn(|| {
                    evaluate_noul_suite(
                        Some(&m_bag128),
                        &v87_json.rows,
                        &v93_rows,
                        &assin_val,
                        &kit_eval,
                        false,
                    )
                });
                (
                    a.join().unwrap(),
                    b.join().unwrap(),
                    c.join().unwrap(),
                    d.join().unwrap(),
                    e.join().unwrap(),
                    f.join().unwrap(),
                    g.join().unwrap(),
                )
            });

        let (ns_s23, ns_s37, ns_s51, ns_s71) = std::thread::scope(|sc| {
            let a = sc.spawn(|| {
                evaluate_noul_suite(
                    Some(&m96_s23),
                    &v87_json.rows,
                    &v93_rows,
                    &assin_val,
                    &kit_eval,
                    false,
                )
            });
            let b = sc.spawn(|| {
                evaluate_noul_suite(
                    Some(&m96_s37),
                    &v87_json.rows,
                    &v93_rows,
                    &assin_val,
                    &kit_eval,
                    false,
                )
            });
            let c = sc.spawn(|| {
                evaluate_noul_suite(
                    Some(&m96_s51),
                    &v87_json.rows,
                    &v93_rows,
                    &assin_val,
                    &kit_eval,
                    false,
                )
            });
            let d = sc.spawn(|| {
                evaluate_noul_suite(
                    Some(&m96_s71),
                    &v87_json.rows,
                    &v93_rows,
                    &assin_val,
                    &kit_eval,
                    false,
                )
            });
            (
                a.join().unwrap(),
                b.join().unwrap(),
                c.join().unwrap(),
                d.join().unwrap(),
            )
        });

        std::fs::write(
            "data/audit/v9/v9.3-distillation-ablation.json",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "D0_legacy_noul_evidence": d0_legacy,
                "D0_structural_v93_only": d0_struct,
                "D1_bag_of_units": d1_bag,
                "D2_single_teacher_minilmv2": d2_mini,
                "D3_single_teacher_mdeberta": d3_mdeb,
                "D4_multi_teacher_fused": d4_multi,
                "D5_full_calibrated_v93": d5_full,
            }))
            .unwrap(),
        )
        .expect("write distillation-ablation");

        // 2. Choice suites concurrently in two bounded 6-way waves (zero duplicate passes!)
        println!(
            "[Eval Wave 2] Evaluating Choice suites T0..T6 + Pareto + 5 seeds concurrently..."
        );
        let (c_r0, c_t0, c_t1, c_t2, c_t3, c_t4) = std::thread::scope(|sc| {
            let a = sc.spawn(|| {
                eval_choice_suite_all(
                    true,
                    None,
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let b = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&v92_c9),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let c = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m_t1),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let d = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m_t2),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let e = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m_t3),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let f = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m_t4),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            (
                a.join().unwrap(),
                b.join().unwrap(),
                c.join().unwrap(),
                d.join().unwrap(),
                e.join().unwrap(),
                f.join().unwrap(),
            )
        });
        let (c_t5, c_t6, cs_48, cs_64, cs_128, cs_192) = std::thread::scope(|sc| {
            let a = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m_t5),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let b = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m96_s11),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let c = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m48),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let d = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m64),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let e = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m128),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let f = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m192),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            (
                a.join().unwrap(),
                b.join().unwrap(),
                c.join().unwrap(),
                d.join().unwrap(),
                e.join().unwrap(),
                f.join().unwrap(),
            )
        });
        let (cs_s23, cs_s37, cs_s51, cs_s71) = std::thread::scope(|sc| {
            let a = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m96_s23),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let b = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m96_s37),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let c = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m96_s51),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            let d = sc.spawn(|| {
                eval_choice_suite_all(
                    false,
                    Some(&m96_s71),
                    &dev_views,
                    &nn_en_id,
                    &nn_en_miss,
                    &nn_pt_id,
                    &nn_pt_miss,
                )
            });
            (
                a.join().unwrap(),
                b.join().unwrap(),
                c.join().unwrap(),
                d.join().unwrap(),
            )
        });

        let mut pareto_rows = Vec::new();
        for (tag, seq_m, ns, cs, bag_pack) in [
            ("dim48", &m48, &ns_48, &cs_48, Some((&m_bag48, &ns_bag48))),
            ("dim64", &m64, &ns_64, &cs_64, Some((&m_bag64, &ns_bag64))),
            ("dim96", &m96_s11, &d5_full, &c_t6, Some((&m_d1, &d1_bag))),
            (
                "dim128",
                &m128,
                &ns_128,
                &cs_128,
                Some((&m_bag128, &ns_bag128)),
            ),
            ("dim192", &m192, &ns_192, &cs_192, None),
        ] {
            let bag_eval = bag_pack.map(|(bm, bns)| {
                json!({
                    "weight_ram_mib": bm.weight_ram_bytes() as f64 / (1024.0 * 1024.0),
                    "v93_4state_acc": bns["v9_3_reasoning_eval_78"]["balanced_4state_acc"]["rate"],
                    "v93_3way_acc": bns["v9_3_reasoning_eval_78"]["relation_3way_acc"]["rate"],
                    "assin2_3way": bns["assin2_clean_490"]["binary_entailed_vs_non_3way"]["rate"],
                })
            });
            pareto_rows.push(json!({
                "tier": tag,
                "dim": seq_m.spec.dim,
                "weight_ram_bytes": seq_m.weight_ram_bytes(),
                "weight_ram_mib": seq_m.weight_ram_bytes() as f64 / (1024.0 * 1024.0),
                "section_mib": seq_m.to_section_bytes().map(|s| s.len() as f64 / (1024.0 * 1024.0)).unwrap_or(0.0),
                "noul_4state_acc": ns["v9_3_reasoning_eval_78"]["balanced_4state_acc"]["rate"],
                "noul_3way_acc": ns["v9_3_reasoning_eval_78"]["relation_3way_acc"]["rate"],
                "assin2_3way": ns["assin2_clean_490"]["binary_entailed_vs_non_3way"]["rate"],
                "b77_cr": cr_of(cs, "banking77"),
                "clinc_cr": cr_of(cs, "clinc150"),
                "legacy_en_cr": cr_of(cs, "legacy_en"),
                "assin2_choice_cr": cr_of(cs, "assin2"),
                "assin2_choice_mfar": far_of(cs, "assin2"),
                "bag_of_units_matched": bag_eval,
            }));
        }
        std::fs::write(
            "data/audit/v9/v9.3-pareto-scale.json",
            serde_json::to_string_pretty(&json!({ "schema": 1, "pareto": pareto_rows })).unwrap(),
        )
        .expect("write pareto");

        std::fs::write(
            "data/audit/v9/v9.3-task-routing.json",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "T0_v92_c9": c_t0,
                "T1_openworld_head": c_t1,
                "T2_lexical_trust_router": c_t2,
                "T3_prop_entail_rerank": c_t3,
                "T4_joint_uncalibrated": c_t4,
                "T5_joint_oof_calibrated": c_t5,
                "T6_full_v93": c_t6,
            }))
            .unwrap(),
        )
        .expect("write task-routing");

        // 4. 5-Seed Evaluation [11, 23, 37, 51, 71]
        let mut s_b77_cr = Vec::new();
        let mut s_clinc_cr = Vec::new();
        let mut s_leg_en = Vec::new();
        let mut s_leg_pt = Vec::new();
        let mut s_assin_cr = Vec::new();
        let mut s_assin_far = Vec::new();
        let mut s_noul_4st = Vec::new();
        let mut s_assin_noul = Vec::new();
        for (cs, ns) in [
            (&c_t6, &d5_full),
            (&cs_s23, &ns_s23),
            (&cs_s37, &ns_s37),
            (&cs_s51, &ns_s51),
            (&cs_s71, &ns_s71),
        ] {
            s_b77_cr.push(cr_of(cs, "banking77"));
            s_clinc_cr.push(cr_of(cs, "clinc150"));
            s_leg_en.push(cr_of(cs, "legacy_en"));
            s_leg_pt.push(cr_of(cs, "legacy_pt-BR"));
            s_assin_cr.push(cr_of(cs, "assin2"));
            s_assin_far.push(far_of(cs, "assin2"));
            s_noul_4st.push(
                ns["v9_3_reasoning_eval_78"]["balanced_4state_acc"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            s_assin_noul.push(
                ns["assin2_clean_490"]["binary_entailed_vs_non_3way"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
        }

        let multiseed = json!({
            "schema": 1,
            "seeds": [11, 23, 37, 51, 71],
            "noul_v93_4state_acc": mean_std_val(&s_noul_4st),
            "noul_assin2_3way": mean_std_val(&s_assin_noul),
            "choice_banking77_cr": mean_std_val(&s_b77_cr),
            "choice_clinc150_cr": mean_std_val(&s_clinc_cr),
            "choice_legacy_en_cr": mean_std_val(&s_leg_en),
            "choice_legacy_pt_cr": mean_std_val(&s_leg_pt),
            "choice_assin2_cr": mean_std_val(&s_assin_cr),
            "choice_assin2_mfar": mean_std_val(&s_assin_far),
        });
        std::fs::write(
            "data/audit/v9/v9.3-multiseed.json",
            serde_json::to_string_pretty(&multiseed).unwrap(),
        )
        .unwrap();

        let matrix = json!({
            "schema": 1,
            "R0_lexical": c_r0,
            "T0_v92_c9_dim96": c_t0,
            "R3_v93_dim48": cs_48,
            "R4_v93_dim64": cs_64,
            "R6_v93_selected_dim96_s11": c_t6,
            "R7_v93_dim128": cs_128,
        });
        std::fs::write(
            "data/audit/v9/v9.3-choice-matrix.json",
            serde_json::to_string_pretty(&matrix).unwrap(),
        )
        .unwrap();

        // 5. Evaluate Honest §28 (Noul) & §29 (Choice) Promotion Gates
        let _ = predict_relation_with_model(&m96_s11, "test", "test");
        let noul_bal_4st = d5_full["v9_3_reasoning_eval_78"]["balanced_4state_acc"]["rate"]
            .as_f64()
            .unwrap_or(0.0);
        let noul_f1 = d5_full["v9_3_reasoning_eval_78"]["macro_f1"]
            .as_f64()
            .unwrap_or(0.0);
        let noul_assin3 = d5_full["assin2_clean_490"]["binary_entailed_vs_non_3way"]["rate"]
            .as_f64()
            .unwrap_or(0.0);
        let noul_v87 = d5_full["v8_7_controlled_33"]["agreement"]["rate"]
            .as_f64()
            .unwrap_or(0.0);
        let bag_4st = d1_bag["v9_3_reasoning_eval_78"]["balanced_4state_acc"]["rate"]
            .as_f64()
            .unwrap_or(0.0);
        let conf_rec = d5_full["v9_3_reasoning_eval_78"]["per_state"]["CONFLICTING_EVIDENCE"]
            ["recall"]
            .as_f64()
            .unwrap_or(0.0);

        let b77_cr = cr_of(&c_t6, "banking77");
        let clinc_cr = cr_of(&c_t6, "clinc150");
        let leg_en_cr = cr_of(&c_t6, "legacy_en");
        let leg_pt_cr = cr_of(&c_t6, "legacy_pt-BR");
        let assin_cr = cr_of(&c_t6, "assin2");
        let assin_far = far_of(&c_t6, "assin2");
        let b77_far = far_of(&c_t6, "banking77");
        let clinc_far = far_of(&c_t6, "clinc150");

        let noul_gates = json!({
            "v87_preserved_ge_100": noul_v87 >= 0.99,
            "v93_4state_ge_75": noul_bal_4st >= 0.75,
            "v93_macro_f1_ge_70": noul_f1 >= 0.70,
            "conflicting_evidence_recall_ge_70": conf_rec >= 0.70,
            "assin2_3way_ge_75": noul_assin3 >= 0.75,
            "seq_beats_bag_of_units": noul_bal_4st > bag_4st,
        });
        let choice_gates = json!({
            "banking77_cr_ge_52": b77_cr >= 0.52,
            "clinc150_cr_ge_55": clinc_cr >= 0.55,
            "assin2_cr_ge_75": assin_cr >= 0.75,
            "assin2_mfar_le_15": assin_far <= 0.15,
            "openworld_mfar_le_12": b77_far <= 0.12 && clinc_far <= 0.12,
            "legacy_en_cr_ge_50": leg_en_cr >= 0.50,
            "legacy_pt_cr_ge_36": leg_pt_cr >= 0.36,
            "order_and_id_invariant": c_t6["invariants"]["order_invariant"].as_bool().unwrap_or(false)
                && c_t6["invariants"]["identifier_invariant"].as_bool().unwrap_or(false),
        });
        let all_noul_ok = noul_gates
            .as_object()
            .unwrap()
            .values()
            .all(|v| v.as_bool().unwrap_or(false));
        let all_choice_ok = choice_gates
            .as_object()
            .unwrap()
            .values()
            .all(|v| v.as_bool().unwrap_or(false));
        let verdict = json!({
            "schema": 1,
            "candidate": "v93_dim96_seed11",
            "noul_metrics": { "v87": noul_v87, "v93_4state": noul_bal_4st, "macro_f1": noul_f1, "assin2_3way": noul_assin3, "bag_4state": bag_4st, "conflicting_recall": conf_rec },
            "choice_metrics": { "b77_cr": b77_cr, "b77_far": b77_far, "clinc_cr": clinc_cr, "clinc_far": clinc_far, "assin_cr": assin_cr, "assin_far": assin_far, "legacy_en_cr": leg_en_cr, "legacy_pt_cr": leg_pt_cr },
            "noul_gates": noul_gates,
            "choice_gates": choice_gates,
            "noul_promotion_passed": all_noul_ok,
            "choice_promotion_passed": all_choice_ok,
            "overall_default_promotion": all_noul_ok && all_choice_ok,
            "total_elapsed_s": t0.elapsed().as_secs_f64(),
        });
        std::fs::write(
            "data/audit/v9/v9.3-promotion-verdict.json",
            serde_json::to_string_pretty(&verdict).unwrap(),
        )
        .unwrap();
        std::fs::write(
            "data/audit/v9/v9.3-calibration-audit.json",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "noul_cal": d5_full["v9_3_reasoning_eval_78"]["calibration"],
                "assin2_noul_cal": d5_full["assin2_clean_490"]["calibration"],
                "choice_per_split_cal": {
                    "banking77": c_t6["splits"]["banking77"]["calibration"],
                    "clinc150": c_t6["splits"]["clinc150"]["calibration"],
                    "assin2": c_t6["splits"]["assin2"]["calibration"],
                    "legacy_en": c_t6["splits"]["legacy_en"]["calibration"],
                    "legacy_pt_br": c_t6["splits"]["legacy_pt-BR"]["calibration"],
                },
            }))
            .unwrap(),
        )
        .unwrap();
        std::fs::write(
            "data/audit/v9/v9.3-failure-analysis.json",
            serde_json::to_string_pretty(&json!({
                "schema": 1,
                "noul_sample_failures": d5_full["v9_3_reasoning_eval_78"]["sample_failures"],
                "banking77_sample_errors": c_t6["splits"]["banking77"]["sample_high_conf_errors"],
                "assin2_sample_errors": c_t6["splits"]["assin2"]["sample_high_conf_errors"],
                "legacy_en_sample_errors": c_t6["splits"]["legacy_en"]["sample_high_conf_errors"],
            }))
            .unwrap(),
        )
        .unwrap();

        println!(
            "=== V9.3 EVAL COMPLETE in {:.2}s ===",
            t0.elapsed().as_secs_f64()
        );
        println!(
            "NOUL  | V8.7={:.1}% | V9.3_4st={:.1}% (Bag={:.1}%) MacroF1={:.1}% | ASSIN2_3way={:.1}% | Kit={:.1}%/{:.1}%",
            noul_v87 * 100.0,
            noul_bal_4st * 100.0,
            bag_4st * 100.0,
            noul_f1 * 100.0,
            noul_assin3 * 100.0,
            d5_full["kit_jev_cal_val"]["coverage"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            d5_full["kit_jev_cal_val"]["decided_acc"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
        );
        println!(
            "CHOICE| B77_CR={:.1}% (mFAR={:.1}%) | CLINC_CR={:.1}% (mFAR={:.1}%) | ASSIN2_CR={:.1}% (mFAR={:.1}%) | LegEN={:.1}% LegPT={:.1}%",
            b77_cr * 100.0, b77_far * 100.0, clinc_cr * 100.0, clinc_far * 100.0, assin_cr * 100.0, assin_far * 100.0, leg_en_cr * 100.0, leg_pt_cr * 100.0
        );
        println!("VERDICT | NoulGate={all_noul_ok} ChoiceGate={all_choice_ok}");
    }
}
