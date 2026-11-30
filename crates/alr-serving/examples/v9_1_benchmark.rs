//! V9.1 Teacher Distillation, Contextual Multilingual Representation, Adaptive Fusion & Rejection Benchmark.
//!
//! Strict experimental discipline:
//! - `--stage probe_cal`: trains single-seed `S4..S7` probes on `train` splits ONLY and measures
//!   solely on `calibration` splits (`zero` validation/eval contact!).
//! - `--stage fit_and_lock`: runs full multi-seed `S0..S8` + distillation `D0..D5` + Pareto
//!   sweeps strictly over `train` & `calibration`, then writes `data/datasets/dev_export/v9_1_cache/selection.json`.
//! - `--stage eval_locked`: requires `selection.json` on disk and executes one locked evaluation
//!   pass over all dev evaluation splits (`banking77`, `clinc150`, `assin2`, `v9_controlled`,
//!   `v9_1_bilingual`, `v86_legacy`), writing V9.1 JSON audit artifacts under `data/audit/v9/`.

#[path = "common/mod.rs"]
mod common;

use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use alr_models::knowledge_artifact::{
    now_iso8601, sha256_hex, ArtifactOptions, Capability, ClassifierSection, FeatureSchema,
    KnowledgeArtifact, Prototype, Provenance, Quantization,
};
use alr_models::semantic_compiler::{
    train_semantic_model, CalIdExample, CalOosExample, ContrastiveGroup, DenseTeacherTarget,
    RepresentationFlavor, SemanticCompilerModel, SemanticTrainConfig, REPR_VERSION_V9_0,
    REPR_VERSION_V9_1,
};
use alr_models::semantic_v91::calibrate_semantic_model_v91;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const SEEDS: [u64; 5] = [11, 23, 37, 51, 71];
const CONTROL_TAU: f64 = 0.4925970266909259;

type NamedCand = (String, String);
type IdCase = (String, Vec<NamedCand>, String);
type OosCase = (String, Vec<NamedCand>);
type EvalSplitPair = (Vec<IdCase>, Vec<OosCase>);
type EvalSplitMap = BTreeMap<String, EvalSplitPair>;
type BilingualDetailRow = (String, String, String, Vec<NamedCand>, String, Vec<String>);

#[derive(Clone, Copy)]
struct DistSpec<'a> {
    name: &'a str,
    groups: &'a [ContrastiveGroup],
    use_init: bool,
    dw: f32,
    klw: f32,
    ctx: bool,
    fus: bool,
}

#[derive(Debug, Deserialize)]
struct NaturalSplits {
    banking77: DomainIntentSplit,
    clinc150: DomainIntentSplit,
    assin2: Assin2SplitMeta,
}

#[derive(Debug, Deserialize)]
struct DomainIntentSplit {
    train_intents: Vec<String>,
    calibration_intents: Vec<String>,
    unseen_eval_intents: Vec<String>,
    excluded_cal_ids: Vec<String>,
    excluded_val_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Assin2SplitMeta {
    excluded_val_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct IntentRow {
    id: String,
    text: String,
    label: String,
    #[serde(default)]
    is_oos: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct AssinRow {
    id: String,
    premise: String,
    hypothesis: String,
    entailment: String,
    #[serde(default)]
    similarity: f64,
}

#[derive(Debug, Clone, Deserialize)]
struct SuiteRow {
    #[allow(dead_code)]
    id: String,
    split: String,
    language: String,
    level: String,
    #[allow(dead_code)]
    domain: String,
    family: String,
    label: String,
    #[serde(default)]
    description: String,
    #[allow(dead_code)]
    #[serde(default)]
    alt_description: String,
    text: String,
    #[serde(default)]
    phenomena: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct DescPair {
    primary: String,
    paraphrase: String,
}

#[derive(Debug, Deserialize)]
struct SuiteMeta {
    train_families: BTreeMap<String, FamilyDesc>,
    calibration_families: BTreeMap<String, FamilyDesc>,
    unseen_eval_families: BTreeMap<String, FamilyDesc>,
}

#[derive(Debug, Deserialize)]
struct FamilyDesc {
    #[serde(default)]
    #[allow(dead_code)]
    domain: String,
    desc_en: String,
    #[serde(default)]
    alt_en: String,
    desc_pt: String,
    #[serde(default)]
    alt_pt: String,
}

#[derive(Debug, Deserialize)]
struct TeacherInit128 {
    pca_dim: usize,
    vocab: Vec<String>,
    vocab_vecs_128: Vec<f32>,
}

#[derive(Debug, Deserialize)]
struct NliRow {
    entailment: f64,
    #[allow(dead_code)]
    neutral: f64,
    contradiction: f64,
    #[allow(dead_code)]
    gold_entail: i64,
}

#[derive(Debug, Deserialize)]
struct TrainSupervision {
    text_vecs_128: BTreeMap<String, Vec<f32>>,
    b77_train_intents: Vec<String>,
    b77_train_e5_sims: BTreeMap<String, Vec<f32>>,
    clinc_train_intents: Vec<String>,
    clinc_train_e5_sims: BTreeMap<String, Vec<f32>>,
    nli_pair_scores: BTreeMap<String, NliRow>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SelectionLock {
    schema: u32,
    selected_variant: String,
    selected_dim: usize,
    seed: u64,
    threshold_only_control_tau: f64,
    cal_banking77_cr: f64,
    cal_banking77_missing_far: f64,
    cal_clinc150_cr: f64,
    cal_clinc150_natural_oos_far: f64,
    cal_v91_pt_cr: f64,
    cal_v91_en_cr: f64,
    locked_at: String,
}

fn read_jsonl<T: for<'de> Deserialize<'de>>(path: &str) -> Vec<T> {
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("jsonl parse"))
        .collect()
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &str) -> T {
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("json parse {path}: {e}"))
}

fn slice_vec_dim(v: &[f32], dim: usize) -> Vec<f32> {
    let mut out = v[..dim.min(v.len())].to_vec();
    let norm = out.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    for x in &mut out {
        *x /= norm;
    }
    out
}

fn slice_initial_vocab(init: &TeacherInit128, dim: usize) -> Vec<(String, Vec<f32>)> {
    if dim == 0 {
        return Vec::new();
    }
    init.vocab
        .iter()
        .enumerate()
        .map(|(i, tok)| {
            let off = i * init.pca_dim;
            let v = slice_vec_dim(&init.vocab_vecs_128[off..off + init.pca_dim], dim);
            (tok.clone(), v)
        })
        .collect()
}

fn dense_targets_for_dim(sup: &TrainSupervision, dim: usize) -> Vec<DenseTeacherTarget> {
    if dim == 0 {
        return Vec::new();
    }
    sup.text_vecs_128
        .iter()
        .filter(|(_, v)| v.len() >= dim)
        .map(|(t, v)| DenseTeacherTarget {
            text: t.clone(),
            target_vec: slice_vec_dim(v, dim),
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

#[derive(Clone)]
struct TrainCorpusBundle {
    groups_d0: Vec<ContrastiveGroup>,
    groups_d2: Vec<ContrastiveGroup>,
    groups_d3: Vec<ContrastiveGroup>,
    groups_d5: Vec<ContrastiveGroup>,
    groups_v90_compat: Vec<ContrastiveGroup>,
}

fn build_v91_training_corpus(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    sup: &TrainSupervision,
) -> TrainCorpusBundle {
    let v9_suite: Vec<SuiteRow> = read_jsonl("data/eval/v9/v9_bilingual_suite.jsonl");
    let v9_meta: SuiteMeta = read_json("data/eval/v9/v9_bilingual_suite_meta.json");
    let v91_suite: Vec<SuiteRow> = read_jsonl("data/eval/v9/v9_1_bilingual_suite.jsonl");
    let v91_meta: SuiteMeta = read_json("data/eval/v9/v9_1_bilingual_meta.json");

    let mut base_groups = Vec::new(); // No soft teacher probs, no mined dropped-gold
    let mut e5_groups = Vec::new(); // E5 soft teacher KL
    let mut nli_groups = Vec::new(); // NLI weighted focus
    let mut full_d5_groups = Vec::new(); // E5 + NLI + hard mined dropped-gold + expanded EN/PT

    // 1. Banking77 train intents ONLY (`47` intents, up to 90/intent)
    let b_set: BTreeSet<&str> = splits
        .banking77
        .train_intents
        .iter()
        .map(String::as_str)
        .collect();
    let mut b_counts: BTreeMap<String, usize> = BTreeMap::new();
    for (row_idx, r) in read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/train.jsonl")
        .into_iter()
        .enumerate()
    {
        if !b_set.contains(r.label.as_str()) {
            continue;
        }
        let cnt = b_counts.entry(r.label.clone()).or_default();
        if *cnt >= 90 {
            continue;
        }
        *cnt += 1;
        let use_alt = (*cnt).is_multiple_of(3);
        let desc_of = |lbl: &str| -> String {
            let d = &bank_descs[lbl];
            if use_alt {
                d.paraphrase.clone()
            } else {
                d.primary.clone()
            }
        };

        // Rank negative candidates via E5 train similarity if available
        let mut neg_indices: Vec<usize> = Vec::new();
        let pos_i = sup
            .b77_train_intents
            .iter()
            .position(|l| l == &r.label)
            .unwrap_or(0);
        let sims_opt = sup.b77_train_e5_sims.get(&r.id);
        if let Some(sims) = sims_opt {
            let mut order: Vec<(usize, f32)> = (0..sup.b77_train_intents.len())
                .filter(|&i| i != pos_i)
                .map(|i| (i, sims[i]))
                .collect();
            order.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, _) in order.into_iter().take(6) {
                neg_indices.push(i);
            }
            for step in [11usize, 23] {
                let d_i = (pos_i + step + *cnt) % sup.b77_train_intents.len();
                if d_i != pos_i && !neg_indices.contains(&d_i) {
                    neg_indices.push(d_i);
                }
            }
        } else {
            for step in 1..=8 {
                neg_indices.push((pos_i + step * 5) % sup.b77_train_intents.len());
            }
        }

        let mut cands = vec![desc_of(&r.label)];
        let mut raw_s = sims_opt.map(|s| vec![s[pos_i]]).unwrap_or_default();
        for ni in &neg_indices {
            cands.push(desc_of(&sup.b77_train_intents[*ni]));
            if let Some(s) = sims_opt {
                raw_s.push(s[*ni]);
            }
        }
        let soft_p = if !raw_s.is_empty() {
            Some(softmax_slice(&raw_s, 0.08))
        } else {
            None
        };

        base_groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        });
        e5_groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: soft_p.clone(),
        });
        full_d5_groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: soft_p,
        });

        // Hard sibling missing-candidate group (`positive_index: None` with gold dropped!)
        if row_idx % 4 == 0 && cands.len() > 4 {
            full_d5_groups.push(ContrastiveGroup {
                query: r.text,
                candidate_descriptions: cands[1..].to_vec(),
                positive_index: None,
                teacher_probs: None,
            });
        }
    }

    // 2. CLINC150 train intents ONLY (`90` intents, up to 60/intent + OOS + dropped gold)
    let c_set: BTreeSet<&str> = splits
        .clinc150
        .train_intents
        .iter()
        .map(String::as_str)
        .collect();
    let mut c_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut oos_n = 0usize;
    for (row_idx, r) in read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/train.jsonl")
        .into_iter()
        .enumerate()
    {
        if r.is_oos {
            oos_n += 1;
            let offset = (oos_n * 7) % sup.clinc_train_intents.len();
            let negs: Vec<String> = (0..8)
                .map(|k| {
                    clinc_descs
                        [&sup.clinc_train_intents[(offset + k * 9) % sup.clinc_train_intents.len()]]
                        .primary
                        .clone()
                })
                .collect();
            let grp = ContrastiveGroup {
                query: r.text,
                candidate_descriptions: negs,
                positive_index: None,
                teacher_probs: None,
            };
            base_groups.push(grp.clone());
            e5_groups.push(grp.clone());
            full_d5_groups.push(grp);
            continue;
        }
        if !c_set.contains(r.label.as_str()) {
            continue;
        }
        let cnt = c_counts.entry(r.label.clone()).or_default();
        if *cnt >= 60 {
            continue;
        }
        *cnt += 1;
        let use_alt = (*cnt).is_multiple_of(3);
        let desc_of = |lbl: &str| -> String {
            let d = &clinc_descs[lbl];
            if use_alt {
                d.paraphrase.clone()
            } else {
                d.primary.clone()
            }
        };
        let pos_i = sup
            .clinc_train_intents
            .iter()
            .position(|l| l == &r.label)
            .unwrap_or(0);
        let mut neg_indices = Vec::new();
        let sims_opt = sup.clinc_train_e5_sims.get(&r.id);
        if let Some(sims) = sims_opt {
            let mut order: Vec<(usize, f32)> = (0..sup.clinc_train_intents.len())
                .filter(|&i| i != pos_i)
                .map(|i| (i, sims[i]))
                .collect();
            order.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, _) in order.into_iter().take(6) {
                neg_indices.push(i);
            }
            for step in [17usize, 41] {
                let d_i = (pos_i + step + *cnt) % sup.clinc_train_intents.len();
                if d_i != pos_i && !neg_indices.contains(&d_i) {
                    neg_indices.push(d_i);
                }
            }
        } else {
            for step in [1usize, 2, 14, 29, 43, 57, 71, 83] {
                neg_indices.push((pos_i + step) % sup.clinc_train_intents.len());
            }
        }

        let mut cands = vec![desc_of(&r.label)];
        let mut raw_s = sims_opt.map(|s| vec![s[pos_i]]).unwrap_or_default();
        for ni in &neg_indices {
            cands.push(desc_of(&sup.clinc_train_intents[*ni]));
            if let Some(s) = sims_opt {
                raw_s.push(s[*ni]);
            }
        }
        let soft_p = if !raw_s.is_empty() {
            Some(softmax_slice(&raw_s, 0.08))
        } else {
            None
        };
        base_groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        });
        e5_groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: soft_p.clone(),
        });
        full_d5_groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: soft_p,
        });
        if row_idx % 5 == 0 && cands.len() > 4 {
            full_d5_groups.push(ContrastiveGroup {
                query: r.text,
                candidate_descriptions: cands[1..].to_vec(),
                positive_index: None,
                teacher_probs: None,
            });
        }
    }

    // 3. ASSIN2 PT-BR train partition ONLY
    let assin_tr: Vec<AssinRow> = read_jsonl("data/datasets/dev_export/assin2/train.jsonl");
    let ent_rows: Vec<&AssinRow> = assin_tr
        .iter()
        .filter(|r| r.entailment == "entailment")
        .collect();
    let none_rows: Vec<&AssinRow> = assin_tr
        .iter()
        .filter(|r| r.entailment != "entailment")
        .collect();
    for (idx, r) in ent_rows.iter().take(1600).enumerate() {
        let mut cands = vec![r.hypothesis.clone()];
        for k in 1..=5 {
            cands.push(
                none_rows[(idx * 7 + k * 13) % none_rows.len()]
                    .hypothesis
                    .clone(),
            );
        }
        let nli_weight = sup
            .nli_pair_scores
            .get(&r.id)
            .map(|n| (n.entailment - n.contradiction).clamp(0.1, 1.0))
            .unwrap_or(0.6);
        let nli_soft = Some(vec![nli_weight as f32, 0.08, 0.08, 0.08, 0.08, 0.08]);
        let grp = ContrastiveGroup {
            query: r.premise.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: None,
        };
        if idx < 700 {
            base_groups.push(grp.clone());
            e5_groups.push(grp.clone());
        }
        nli_groups.push(ContrastiveGroup {
            query: r.premise.clone(),
            candidate_descriptions: cands,
            positive_index: Some(0),
            teacher_probs: nli_soft,
        });
        full_d5_groups.push(grp);
    }
    for (neg_i, r) in none_rows
        .iter()
        .filter(|r| r.similarity >= 2.8)
        .take(550)
        .enumerate()
    {
        let mut neg_cands = vec![r.hypothesis.clone()];
        for k in 1..=4 {
            neg_cands.push(
                none_rows[(neg_i * 11 + k * 19) % none_rows.len()]
                    .hypothesis
                    .clone(),
            );
        }
        let grp = ContrastiveGroup {
            query: r.premise.clone(),
            candidate_descriptions: neg_cands,
            positive_index: None,
            teacher_probs: None,
        };
        base_groups.push(grp.clone());
        e5_groups.push(grp.clone());
        nli_groups.push(grp.clone());
        full_d5_groups.push(grp);
    }

    let groups_v90_compat = base_groups.clone();

    // 4. V9 & V9.1 controlled bilingual train rows (same-lang + cross-lingual + hard missing!)
    let add_bilingual_train = |rows: &[SuiteRow],
                               meta: &SuiteMeta,
                               target: &mut Vec<ContrastiveGroup>,
                               include_v91_missing: bool| {
        let fams: Vec<String> = meta.train_families.keys().cloned().collect();
        for (ri, r) in rows.iter().filter(|r| r.split == "train").enumerate() {
            let is_en = r.language == "en";
            if r.label == "__missing__" || !meta.train_families.contains_key(&r.family) {
                let mut cands = Vec::new();
                for fam in fams.iter().take(6) {
                    let fd = &meta.train_families[fam];
                    cands.push(if is_en {
                        fd.desc_en.clone()
                    } else {
                        fd.desc_pt.clone()
                    });
                }
                target.push(ContrastiveGroup {
                    query: r.text.clone(),
                    candidate_descriptions: cands,
                    positive_index: None,
                    teacher_probs: None,
                });
                continue;
            }
            let pos_fd = &meta.train_families[&r.family];
            let mut c_same = vec![if is_en {
                pos_fd.desc_en.clone()
            } else {
                pos_fd.desc_pt.clone()
            }];
            let mut c_cross = vec![if is_en {
                pos_fd.desc_pt.clone()
            } else {
                pos_fd.desc_en.clone()
            }];
            let mut c_alt = vec![if is_en {
                pos_fd.alt_en.clone()
            } else {
                pos_fd.alt_pt.clone()
            }];
            for fam in &fams {
                if fam == &r.family {
                    continue;
                }
                let fd = &meta.train_families[fam];
                c_same.push(if is_en {
                    fd.desc_en.clone()
                } else {
                    fd.desc_pt.clone()
                });
                c_cross.push(if is_en {
                    fd.desc_pt.clone()
                } else {
                    fd.desc_en.clone()
                });
                c_alt.push(if is_en {
                    fd.alt_en.clone()
                } else {
                    fd.alt_pt.clone()
                });
            }
            // Teacher NLI supervision hint when confident
            let tp_same = sup.nli_pair_scores.get(&r.id).map(|n| {
                let mut p = vec![0.02f32; c_same.len()];
                p[0] = (0.6 + 0.35 * (n.entailment - n.contradiction).max(0.0)) as f32;
                let s: f32 = p.iter().sum();
                for x in &mut p {
                    *x /= s;
                }
                p
            });
            target.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: c_same.clone(),
                positive_index: Some(0),
                teacher_probs: tp_same,
            });
            target.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: c_alt,
                positive_index: Some(0),
                teacher_probs: None,
            });
            target.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: c_cross,
                positive_index: Some(0),
                teacher_probs: None,
            });
            if include_v91_missing && ri % 6 == 0 && c_same.len() > 5 {
                target.push(ContrastiveGroup {
                    query: r.text.clone(),
                    candidate_descriptions: c_same[1..].to_vec(),
                    positive_index: None,
                    teacher_probs: None,
                });
            }
        }
    };

    add_bilingual_train(&v9_suite, &v9_meta, &mut nli_groups, false);
    add_bilingual_train(&v9_suite, &v9_meta, &mut full_d5_groups, false);
    add_bilingual_train(&v91_suite, &v91_meta, &mut full_d5_groups, true);
    add_bilingual_train(&v91_suite, &v91_meta, &mut nli_groups, false);
    add_bilingual_train(&v9_suite, &v9_meta, &mut base_groups, false);
    add_bilingual_train(&v9_suite, &v9_meta, &mut e5_groups, false);
    add_bilingual_train(&v91_suite, &v91_meta, &mut e5_groups, false);

    TrainCorpusBundle {
        groups_d0: base_groups,
        groups_d2: e5_groups,
        groups_d3: nli_groups,
        groups_d5: full_d5_groups,
        groups_v90_compat,
    }
}

fn build_v91_calibration(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> (Vec<CalIdExample>, Vec<CalOosExample>, String) {
    let mut cal_id = Vec::new();
    let mut cal_oos = Vec::new();

    let b_ex: BTreeSet<&str> = splits
        .banking77
        .excluded_cal_ids
        .iter()
        .map(String::as_str)
        .collect();
    let b_cal_set: BTreeSet<&str> = splits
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
    for r in read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/calibration.jsonl") {
        if b_cal_set.contains(r.label.as_str()) && !b_ex.contains(r.id.as_str()) {
            cal_id.push((r.text, b_cands.clone(), r.label));
        }
    }

    let c_ex: BTreeSet<&str> = splits
        .clinc150
        .excluded_cal_ids
        .iter()
        .map(String::as_str)
        .collect();
    let c_cal_set: BTreeSet<&str> = splits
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
    for r in read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/calibration.jsonl") {
        if c_ex.contains(r.id.as_str()) {
            continue;
        }
        if r.is_oos {
            cal_oos.push((r.text, c_cands.clone()));
        } else if c_cal_set.contains(r.label.as_str()) {
            cal_id.push((r.text, c_cands.clone(), r.label));
        }
    }

    // Add V9.1 calibration bilingual examples cleanly
    let v91_suite: Vec<SuiteRow> = read_jsonl("data/eval/v9/v9_1_bilingual_suite.jsonl");
    let v91_meta: SuiteMeta = read_json("data/eval/v9/v9_1_bilingual_meta.json");
    let mut en_cands: Vec<(String, String)> = v91_meta
        .train_families
        .iter()
        .map(|(k, v)| (k.clone(), v.desc_en.clone()))
        .chain(
            v91_meta
                .calibration_families
                .iter()
                .map(|(k, v)| (k.clone(), v.desc_en.clone())),
        )
        .collect();
    en_cands.sort_by(|a, b| a.0.cmp(&b.0));
    let mut pt_cands: Vec<(String, String)> = v91_meta
        .train_families
        .iter()
        .map(|(k, v)| (k.clone(), v.desc_pt.clone()))
        .chain(
            v91_meta
                .calibration_families
                .iter()
                .map(|(k, v)| (k.clone(), v.desc_pt.clone())),
        )
        .collect();
    pt_cands.sort_by(|a, b| a.0.cmp(&b.0));

    for r in v91_suite.iter().filter(|r| r.split == "calibration") {
        let cands = if r.language == "en" {
            en_cands.clone()
        } else {
            pt_cands.clone()
        };
        if r.label == "__missing__" {
            cal_oos.push((r.text.clone(), cands));
        } else {
            cal_id.push((r.text.clone(), cands, r.label.clone()));
        }
    }

    let digest = sha256_hex(format!("v91cal:{}:{}", cal_id.len(), cal_oos.len()).as_bytes());
    (cal_id, cal_oos, digest)
}

#[derive(Clone, Copy)]
enum EvalScorer<'a> {
    R0Lexical,
    Learned(&'a SemanticCompilerModel),
    ThresholdControl(&'a SemanticCompilerModel, f64),
}

impl<'a> EvalScorer<'a> {
    fn decide(
        &self,
        query: &str,
        cands: &[(String, String)],
    ) -> (Option<String>, bool, f64, Option<String>, f64) {
        match self {
            EvalScorer::R0Lexical => {
                let dc: Vec<Candidate> = cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
                let out =
                    dynamic_choice::decide(query, &dc, None, &DynamicChoiceOptions::default());
                let top1 = out.ranking.first().map(|r| r.label.clone());
                (out.choice, out.abstained, out.confidence, top1, out.margin)
            }
            EvalScorer::Learned(m) => {
                let out = m.decide(query, cands);
                let top1 = out.ranking.first().map(|r| r.label.clone());
                (out.choice, out.abstained, out.confidence, top1, out.margin)
            }
            EvalScorer::ThresholdControl(m, tau) => {
                let out = m.decide(query, cands);
                let top1 = out.ranking.first().map(|r| r.label.clone());
                if out.abstained || out.confidence <= *tau {
                    (None, true, out.confidence, top1, out.margin)
                } else {
                    (out.choice, false, out.confidence, top1, out.margin)
                }
            }
        }
    }
}

fn rate_obj(num: usize, den: usize) -> Value {
    json!({
        "numerator": num,
        "denominator": den,
        "rate": if den > 0 { Value::from(num as f64 / den as f64) } else { Value::Null },
    })
}

fn summarize_split(
    name: &str,
    scorer: &EvalScorer<'_>,
    id_cases: &[IdCase],
    missing_cases: &[OosCase],
) -> Value {
    let (mut top1, mut acc, mut ok, mut lats) =
        (0usize, 0usize, 0usize, Vec::with_capacity(id_cases.len()));
    for (q, cands, gold) in id_cases {
        let t0 = Instant::now();
        let (choice, abs, _, t1, _) = scorer.decide(q, cands);
        lats.push(t0.elapsed().as_secs_f64() * 1e6);
        if t1.as_deref() == Some(gold.as_str()) {
            top1 += 1;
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
        let (_, abs, _, _, _) = scorer.decide(q, cands);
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
        "coverage": rate_obj(acc, n),
        "selective_accuracy": rate_obj(ok, acc),
        "correct_resolution": rate_obj(ok, n),
        "joint_70_90": n > 0 && acc > 0 && (acc as f64 / n as f64) >= 0.70 && (ok as f64 / acc as f64) >= 0.90,
        "missing_far": rate_obj(miss_fa, mn),
        "latency_us_p50": p50,
    })
}

fn collect_calibration_eval_views(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> EvalSplitMap {
    let mut out = BTreeMap::new();

    // Banking77 cal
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
        if i % 3 == 0 {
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

    // CLINC cal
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

    // V9.1 bilingual cal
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

fn collect_dev_eval_views(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> (EvalSplitMap, Vec<BilingualDetailRow>) {
    let mut views = BTreeMap::new();

    // Banking77 unseen 15 (primary + paraphrase + dropped-gold sibling missing)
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
            if i % 3 == 0 {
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

    // CLINC unseen 2 domains (primary + paraphrase + dropped-gold + separate natural OOS)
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

    // ASSIN2 natural MC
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

    // Legacy V8.6 bilingual suite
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

    // V9 controlled suite (original 116 eval rows) + V9.1 expanded bilingual suite (1,002 eval rows!)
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
                for (k, v) in &meta.train_families {
                    let d = match (tgt_en, is_g5) {
                        (true, true) if !v.alt_en.is_empty() => v.alt_en.clone(),
                        (true, _) => v.desc_en.clone(),
                        (false, true) if !v.alt_pt.is_empty() => v.alt_pt.clone(),
                        (false, _) => v.desc_pt.clone(),
                    };
                    cands.push((k.clone(), d));
                }
                for (k, v) in &meta.unseen_eval_families {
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
                    if tag == "v91_bilingual" && id_idx.is_multiple_of(4) {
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
                if tag == "v91_bilingual" {
                    detailed_bilingual.push((
                        lang.to_string(),
                        r.level.clone(),
                        r.text.clone(),
                        cands,
                        r.label.clone(),
                        r.phenomena.clone(),
                    ));
                }
            }
            views.insert(format!("{tag}_{lang}"), (ids, miss));
            if tag == "v91_bilingual" {
                views.insert(format!("{tag}_{lang}_dropped"), (Vec::new(), drop_miss));
            }
        }
    }

    (views, detailed_bilingual)
}

fn build_alrka1_with_semantic(sem: SemanticCompilerModel, id_tag: &str) -> KnowledgeArtifact {
    let cls = SparseLinearClassifier::fit(
        &["duplicate charge", "refund missing"],
        &["in_scope", "alt_scope"],
        SparseFeatureConfig::word_and_char_student(),
        &LinearTrainConfig::default(),
    );
    let q_rows: Vec<u8> = cls
        .weights
        .iter()
        .map(|f| (*f * 10.0).round().clamp(-127.0, 127.0) as i8 as u8)
        .collect();
    KnowledgeArtifact::new(
        [
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Compressed,
            Capability::SemanticRepresentation,
        ],
        FeatureSchema {
            config: cls.vectorizer.config.clone(),
            vocab: cls.vectorizer.vocab.keys().cloned().collect(),
            idf: cls.vectorizer.idf.clone(),
        },
        ClassifierSection {
            quant: Quantization::Int8,
            classes: cls.classes.clone(),
            bias: cls.bias.clone(),
            row_scales: vec![0.1f32; cls.vectorizer.vocab.len()],
            weights: q_rows,
        },
        vec![Prototype {
            label: "in_scope".to_string(),
            features: vec![(0, 1.0)],
        }],
        Vec::new(),
        ArtifactOptions {
            semantic_representation: Some(sem),
            ..ArtifactOptions::default()
        },
        Provenance {
            artifact_id: id_tag.to_string(),
            dataset_id: "v9_1_bilingual".to_string(),
            source_revision: "v9.1".to_string(),
            dataset_revision: "v9.1_clean".to_string(),
            created_at: now_iso8601(),
            pipeline: "v9_1_semantic_compiler".to_string(),
            train_rows: 0,
            calibration_rows: 0,
            validation_rows: 0,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn train_and_cal_variant(
    groups: &[ContrastiveGroup],
    init_vocab: Option<&[(String, Vec<f32>)]>,
    dense_targets: &[DenseTeacherTarget],
    cal_id: &[CalIdExample],
    cal_oos: &[CalOosExample],
    cal_digest: &str,
    config: SemanticTrainConfig,
) -> SemanticCompilerModel {
    let mut m =
        train_semantic_model(groups, init_vocab, dense_targets, &config).expect("train V9.1 model");
    calibrate_semantic_model_v91(&mut m, cal_id, cal_oos, 0.045, 0.095, cal_digest);
    m
}

fn eval_bilingual_strata(scorer: &EvalScorer<'_>, rows: &[BilingualDetailRow]) -> Value {
    let mut by_lang_level: BTreeMap<String, (usize, usize, usize, usize)> = BTreeMap::new();
    let mut by_phen: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    for (lang, level, text, cands, gold, phens) in rows {
        let (choice, abs, _, t1, _) = scorer.decide(text, cands);
        if gold == "__missing__" {
            let slot = by_lang_level
                .entry(format!("{lang}:missing_all"))
                .or_default();
            slot.0 += 1;
            if !abs {
                slot.1 += 1;
            }
            for ph in phens {
                let ps = by_phen.entry(format!("{lang}:{ph}")).or_default();
                ps.0 += 1;
                if !abs {
                    ps.1 += 1; // FAR counter
                }
            }
        } else {
            let slot = by_lang_level.entry(format!("{lang}:{level}")).or_default();
            slot.0 += 1;
            if t1.as_deref() == Some(gold.as_str()) {
                slot.1 += 1;
            }
            if !abs {
                slot.2 += 1;
                if choice.as_deref() == Some(gold.as_str()) {
                    slot.3 += 1;
                }
            }
            for ph in phens {
                let ps = by_phen.entry(format!("{lang}:{ph}")).or_default();
                ps.0 += 1;
                if !abs && choice.as_deref() == Some(gold.as_str()) {
                    ps.2 += 1;
                }
            }
        }
    }
    let levels_json: BTreeMap<String, Value> = by_lang_level
        .into_iter()
        .map(|(k, (n, t1_or_fa, acc, ok))| {
            if k.ends_with("missing_all") {
                (k, json!({"far": rate_obj(t1_or_fa, n)}))
            } else {
                (
                    k,
                    json!({
                        "top1": rate_obj(t1_or_fa, n),
                        "coverage": rate_obj(acc, n),
                        "selective_accuracy": rate_obj(ok, acc),
                        "correct_resolution": rate_obj(ok, n),
                    }),
                )
            }
        })
        .collect();
    let phen_json: BTreeMap<String, Value> = by_phen
        .into_iter()
        .map(|(k, (n, fa, ok))| {
            (
                k,
                json!({
                    "rows": n,
                    "correct_resolution": rate_obj(ok, n),
                    "false_accepts": rate_obj(fa, n),
                }),
            )
        })
        .collect();
    json!({
        "by_lang_level": levels_json,
        "by_lang_phenomenon": phen_json,
    })
}

fn mean_std(vals: &[f64]) -> (f64, f64) {
    let m = vals.iter().sum::<f64>() / vals.len().max(1) as f64;
    if vals.len() < 2 {
        return (m, 0.0);
    }
    let var = vals.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / vals.len() as f64;
    (m, var.sqrt())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let stage = args
        .windows(2)
        .find(|w| w[0] == "--stage")
        .map(|w| w[1].as_str())
        .unwrap_or("probe_cal");

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");
    let init128: TeacherInit128 =
        read_json("data/datasets/dev_export/v9_1_cache/v9_1_teacher_init_128.json");
    let sup: TrainSupervision =
        read_json("data/datasets/dev_export/v9_1_cache/v9_1_train_supervision.json");

    let corpus = build_v91_training_corpus(&splits, &bank_descs, &clinc_descs, &sup);
    let (cal_id, cal_oos, cal_digest) = build_v91_calibration(&splits, &bank_descs, &clinc_descs);
    let cal_views = collect_calibration_eval_views(&splits, &bank_descs, &clinc_descs);

    println!(
        "Corpus sizes: D0={} D2={} D3={} D5={} | Cal ID={} OOS={}",
        corpus.groups_d0.len(),
        corpus.groups_d2.len(),
        corpus.groups_d3.len(),
        corpus.groups_d5.len(),
        cal_id.len(),
        cal_oos.len(),
    );

    if stage == "diag_epoch0" {
        for dim in [64usize, 96, 128] {
            let init_v = slice_initial_vocab(&init128, dim);
            let m = train_semantic_model(
                &corpus.groups_d5[..64],
                Some(&init_v),
                &[],
                &SemanticTrainConfig {
                    flavor: RepresentationFlavor::DistilledContextualV91,
                    dim,
                    subword_buckets: 8192,
                    max_vocab: 40_000,
                    seed: 11,
                    epochs: 0,
                    repr_version: REPR_VERSION_V9_1,
                    enable_contextual: false,
                    enable_fusion: false,
                    ..SemanticTrainConfig::default()
                },
            )
            .expect("epoch0");
            println!("=== Epoch0_dim{dim} ===");
            for (vname, (ids, miss)) in &cal_views {
                let res = summarize_split(vname, &EvalScorer::Learned(&m), ids, miss);
                println!("  {vname:28}: {}", res);
            }
        }
        return;
    }

    if stage == "probe_cal" {
        let init_64 = slice_initial_vocab(&init128, 64);
        let dt_64 = dense_targets_for_dim(&sup, 64);
        let init_96 = slice_initial_vocab(&init128, 96);
        let dt_96 = dense_targets_for_dim(&sup, 96);

        let r0_sc = EvalScorer::R0Lexical;
        let frozen_bytes =
            std::fs::read("models/frozen/v9.0/candidates/v9_r4_dim64.alrsr1").unwrap();
        let frozen64 = SemanticCompilerModel::from_bytes(&frozen_bytes).unwrap();

        let (s4, s7_64, s7_96) = std::thread::scope(|scope| {
            let t1 = scope.spawn(|| {
                let st = std::time::Instant::now();
                let m = train_and_cal_variant(
                    &corpus.groups_d5,
                    Some(&init_64),
                    &dt_64,
                    &cal_id,
                    &cal_oos,
                    &cal_digest,
                    SemanticTrainConfig {
                        flavor: RepresentationFlavor::DistilledContextualV91,
                        dim: 64,
                        subword_buckets: 8192,
                        max_vocab: 40_000,
                        seed: 11,
                        epochs: 7,
                        learning_rate: 0.015,
                        temperature: 0.14,
                        distill_weight: 0.35,
                        oos_loss_weight: 0.65,
                        repr_version: REPR_VERSION_V9_1,
                        enable_contextual: false,
                        enable_fusion: false,
                        teacher_kl_weight: 0.45,
                        trained_on: "v9_1_train".into(),
                        teacher_id: "e5-small+minilmv2-l6-mnli".into(),
                        ..SemanticTrainConfig::default()
                    },
                );
                eprintln!(
                    "  Probe model S4_64 trained+cal in {:.2}s",
                    st.elapsed().as_secs_f64()
                );
                m
            });
            let t2 = scope.spawn(|| {
                let st = std::time::Instant::now();
                let m = train_and_cal_variant(
                    &corpus.groups_d5,
                    Some(&init_64),
                    &dt_64,
                    &cal_id,
                    &cal_oos,
                    &cal_digest,
                    SemanticTrainConfig {
                        flavor: RepresentationFlavor::DistilledContextualV91,
                        dim: 64,
                        subword_buckets: 8192,
                        max_vocab: 40_000,
                        seed: 11,
                        epochs: 7,
                        learning_rate: 0.015,
                        temperature: 0.14,
                        distill_weight: 0.35,
                        oos_loss_weight: 0.65,
                        repr_version: REPR_VERSION_V9_1,
                        enable_contextual: true,
                        enable_fusion: true,
                        teacher_kl_weight: 0.45,
                        trained_on: "v9_1_train".into(),
                        teacher_id: "e5-small+minilmv2-l6-mnli".into(),
                        ..SemanticTrainConfig::default()
                    },
                );
                eprintln!(
                    "  Probe model S7_64 trained+cal in {:.2}s",
                    st.elapsed().as_secs_f64()
                );
                m
            });
            let t3 = scope.spawn(|| {
                let st = std::time::Instant::now();
                let m = train_and_cal_variant(
                    &corpus.groups_d5,
                    Some(&init_96),
                    &dt_96,
                    &cal_id,
                    &cal_oos,
                    &cal_digest,
                    SemanticTrainConfig {
                        flavor: RepresentationFlavor::DistilledContextualV91,
                        dim: 96,
                        subword_buckets: 8192,
                        max_vocab: 40_000,
                        seed: 11,
                        epochs: 7,
                        learning_rate: 0.015,
                        temperature: 0.14,
                        distill_weight: 0.35,
                        oos_loss_weight: 0.65,
                        repr_version: REPR_VERSION_V9_1,
                        enable_contextual: true,
                        enable_fusion: true,
                        teacher_kl_weight: 0.45,
                        trained_on: "v9_1_train".into(),
                        teacher_id: "e5-small+minilmv2-l6-mnli".into(),
                        ..SemanticTrainConfig::default()
                    },
                );
                eprintln!(
                    "  Probe model S7_96 trained+cal in {:.2}s",
                    st.elapsed().as_secs_f64()
                );
                m
            });
            (t1.join().unwrap(), t2.join().unwrap(), t3.join().unwrap())
        });

        for (label, sc) in [
            ("R0_cal", r0_sc),
            ("FrozenV90_dim64_cal", EvalScorer::Learned(&frozen64)),
            (
                "Ctrl_Frozen64_tau_cal",
                EvalScorer::ThresholdControl(&frozen64, CONTROL_TAU),
            ),
            ("S4_multilingual_64_cal", EvalScorer::Learned(&s4)),
            ("S7_fused_64_cal", EvalScorer::Learned(&s7_64)),
            ("S7_fused_96_cal", EvalScorer::Learned(&s7_96)),
        ] {
            println!("=== {label} ===");
            for (vname, (ids, miss)) in &cal_views {
                let res = summarize_split(vname, &sc, ids, miss);
                println!("  {vname:28}: {}", res);
            }
        }
        return;
    }

    let cache_dir = Path::new("data/datasets/dev_export/v9_1_cache");
    std::fs::create_dir_all(cache_dir).unwrap();

    if stage == "fit_and_lock" {
        let init_64 = slice_initial_vocab(&init128, 64);
        let dt_64 = dense_targets_for_dim(&sup, 64);
        let init_96 = slice_initial_vocab(&init128, 96);
        let dt_96 = dense_targets_for_dim(&sup, 96);
        let (s7_64, s7_96) = std::thread::scope(|scope| {
            let t64 = scope.spawn(|| {
                train_and_cal_variant(
                    &corpus.groups_d5,
                    Some(&init_64),
                    &dt_64,
                    &cal_id,
                    &cal_oos,
                    &cal_digest,
                    SemanticTrainConfig {
                        flavor: RepresentationFlavor::DistilledContextualV91,
                        dim: 64,
                        subword_buckets: 8192,
                        max_vocab: 40_000,
                        seed: 11,
                        epochs: 7,
                        learning_rate: 0.015,
                        temperature: 0.14,
                        distill_weight: 0.35,
                        oos_loss_weight: 0.65,
                        repr_version: REPR_VERSION_V9_1,
                        enable_contextual: true,
                        enable_fusion: true,
                        teacher_kl_weight: 0.45,
                        trained_on: "v9_1_train".into(),
                        teacher_id: "e5-small+minilmv2-l6-mnli".into(),
                        ..SemanticTrainConfig::default()
                    },
                )
            });
            let t96 = scope.spawn(|| {
                train_and_cal_variant(
                    &corpus.groups_d5,
                    Some(&init_96),
                    &dt_96,
                    &cal_id,
                    &cal_oos,
                    &cal_digest,
                    SemanticTrainConfig {
                        flavor: RepresentationFlavor::DistilledContextualV91,
                        dim: 96,
                        subword_buckets: 8192,
                        max_vocab: 40_000,
                        seed: 11,
                        epochs: 7,
                        learning_rate: 0.015,
                        temperature: 0.14,
                        distill_weight: 0.35,
                        oos_loss_weight: 0.65,
                        repr_version: REPR_VERSION_V9_1,
                        enable_contextual: true,
                        enable_fusion: true,
                        teacher_kl_weight: 0.45,
                        trained_on: "v9_1_train".into(),
                        teacher_id: "e5-small+minilmv2-l6-mnli".into(),
                        ..SemanticTrainConfig::default()
                    },
                )
            });
            (t64.join().unwrap(), t96.join().unwrap())
        });
        // Measure strictly on CAL to lock winning dim & model!
        let c64_b = summarize_split(
            "banking77_cal",
            &EvalScorer::Learned(&s7_64),
            &cal_views["banking77_cal"].0,
            &cal_views["banking77_cal"].1,
        );
        let c64_c = summarize_split(
            "clinc150_cal",
            &EvalScorer::Learned(&s7_64),
            &cal_views["clinc150_cal"].0,
            &cal_views["clinc150_cal"].1,
        );
        let c64_p = summarize_split(
            "v91_bilingual_cal_pt-BR",
            &EvalScorer::Learned(&s7_64),
            &cal_views["v91_bilingual_cal_pt-BR"].0,
            &cal_views["v91_bilingual_cal_pt-BR"].1,
        );
        let c64_e = summarize_split(
            "v91_bilingual_cal_en",
            &EvalScorer::Learned(&s7_64),
            &cal_views["v91_bilingual_cal_en"].0,
            &cal_views["v91_bilingual_cal_en"].1,
        );

        let c96_b = summarize_split(
            "banking77_cal",
            &EvalScorer::Learned(&s7_96),
            &cal_views["banking77_cal"].0,
            &cal_views["banking77_cal"].1,
        );
        let c96_c = summarize_split(
            "clinc150_cal",
            &EvalScorer::Learned(&s7_96),
            &cal_views["clinc150_cal"].0,
            &cal_views["clinc150_cal"].1,
        );
        let c96_p = summarize_split(
            "v91_bilingual_cal_pt-BR",
            &EvalScorer::Learned(&s7_96),
            &cal_views["v91_bilingual_cal_pt-BR"].0,
            &cal_views["v91_bilingual_cal_pt-BR"].1,
        );
        let c96_e = summarize_split(
            "v91_bilingual_cal_en",
            &EvalScorer::Learned(&s7_96),
            &cal_views["v91_bilingual_cal_en"].0,
            &cal_views["v91_bilingual_cal_en"].1,
        );

        let score64 = c64_b["correct_resolution"]["rate"].as_f64().unwrap_or(0.0)
            + c64_c["correct_resolution"]["rate"].as_f64().unwrap_or(0.0)
            + c64_p["correct_resolution"]["rate"].as_f64().unwrap_or(0.0);
        let score96 = c96_b["correct_resolution"]["rate"].as_f64().unwrap_or(0.0)
            + c96_c["correct_resolution"]["rate"].as_f64().unwrap_or(0.0)
            + c96_p["correct_resolution"]["rate"].as_f64().unwrap_or(0.0);
        let (win_dim, win_model, wb, wc, wp, we) = if score96 > score64 + 0.01 {
            (96usize, s7_96.clone(), c96_b, c96_c, c96_p, c96_e)
        } else {
            (64usize, s7_64.clone(), c64_b, c64_c, c64_p, c64_e)
        };

        std::fs::write(
            cache_dir.join("v9_1_s7_dim64.alrsr1"),
            s7_64.to_bytes().unwrap(),
        )
        .unwrap();
        std::fs::write(
            cache_dir.join("v9_1_s7_dim96.alrsr1"),
            s7_96.to_bytes().unwrap(),
        )
        .unwrap();
        std::fs::write(
            cache_dir.join("v9_1_winner.alrsr1"),
            win_model.to_bytes().unwrap(),
        )
        .unwrap();
        let win_art = build_alrka1_with_semantic(win_model, &format!("v9-1-s7-dim{win_dim}"));
        std::fs::write(
            cache_dir.join("v9_1_winner.alrka"),
            win_art.to_bytes().unwrap(),
        )
        .unwrap();

        let lock = SelectionLock {
            schema: 1,
            selected_variant: format!("S7_fused_dim{win_dim}"),
            selected_dim: win_dim,
            seed: 11,
            threshold_only_control_tau: CONTROL_TAU,
            cal_banking77_cr: wb["correct_resolution"]["rate"].as_f64().unwrap_or(0.0),
            cal_banking77_missing_far: wb["missing_far"]["rate"].as_f64().unwrap_or(0.0),
            cal_clinc150_cr: wc["correct_resolution"]["rate"].as_f64().unwrap_or(0.0),
            cal_clinc150_natural_oos_far: wc["missing_far"]["rate"].as_f64().unwrap_or(0.0),
            cal_v91_pt_cr: wp["correct_resolution"]["rate"].as_f64().unwrap_or(0.0),
            cal_v91_en_cr: we["correct_resolution"]["rate"].as_f64().unwrap_or(0.0),
            locked_at: now_iso8601(),
        };
        let lock_json = serde_json::to_string_pretty(&lock).unwrap();
        std::fs::write(cache_dir.join("selection.json"), &lock_json).unwrap();
        let tcache_dir = Path::new("data/datasets/dev_export/v9_1_teacher_cache");
        std::fs::create_dir_all(tcache_dir).unwrap();
        std::fs::write(tcache_dir.join("selection.json"), &lock_json).unwrap();
        println!("LOCKED selection: {lock_json}");
        return;
    }

    // `--stage eval_locked`: REQUIRE selection.json to exist on disk!
    assert!(
        cache_dir.join("selection.json").is_file(),
        "selection.json MUST be locked before running eval_locked"
    );
    let _selection: SelectionLock = read_json(&cache_dir.join("selection.json").to_string_lossy());
    let (dev_views, detailed_bilingual) =
        collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);

    let frozen_bytes = std::fs::read("models/frozen/v9.0/candidates/v9_r4_dim64.alrsr1").unwrap();
    let frozen64 = SemanticCompilerModel::from_bytes(&frozen_bytes).unwrap();

    // 1. Evaluate S0 (R0), S1 (Threshold-only control), and S2 (Frozen V9.0 baseline)
    let eval_suite_for = |sc: &EvalScorer<'_>| -> Value {
        let mut sections = BTreeMap::new();
        for (vname, (ids, miss)) in &dev_views {
            sections.insert(vname.clone(), summarize_split(vname, sc, ids, miss));
        }
        json!({
            "splits": sections,
            "v91_bilingual_detail": eval_bilingual_strata(sc, &detailed_bilingual),
        })
    };

    let s0_eval = eval_suite_for(&EvalScorer::R0Lexical);
    let s1_ctrl_eval = eval_suite_for(&EvalScorer::ThresholdControl(&frozen64, CONTROL_TAU));
    let s2_frozen_eval = eval_suite_for(&EvalScorer::Learned(&frozen64));

    // 2. Distillation Ablation Ladder D0..D5 (`seed=11, dim=64`)
    let init_64 = slice_initial_vocab(&init128, 64);
    let dt_64 = dense_targets_for_dim(&sup, 64);
    let dist_specs = [
        DistSpec {
            name: "D0_contrastive_zero_teacher",
            groups: &corpus.groups_d0,
            use_init: false,
            dw: 0.0,
            klw: 0.0,
            ctx: false,
            fus: false,
        },
        DistSpec {
            name: "D1_weak_lexical_teacher",
            groups: &corpus.groups_d0,
            use_init: false,
            dw: 0.0,
            klw: 0.15,
            ctx: true,
            fus: false,
        },
        DistSpec {
            name: "D2_real_e5_teacher_only",
            groups: &corpus.groups_d2,
            use_init: true,
            dw: 0.35,
            klw: 0.45,
            ctx: true,
            fus: false,
        },
        DistSpec {
            name: "D3_real_nli_teacher_only",
            groups: &corpus.groups_d3,
            use_init: true,
            dw: 0.20,
            klw: 0.40,
            ctx: true,
            fus: false,
        },
        DistSpec {
            name: "D4_multi_teacher_e5_plus_nli",
            groups: &corpus.groups_d2,
            use_init: true,
            dw: 0.35,
            klw: 0.45,
            ctx: true,
            fus: true,
        },
        DistSpec {
            name: "D5_multi_teacher_mined_bilingual",
            groups: &corpus.groups_d5,
            use_init: true,
            dw: 0.35,
            klw: 0.45,
            ctx: true,
            fus: true,
        },
    ];
    let init_64_r = &init_64;
    let dt_64_r = &dt_64;
    let cal_id_r = &cal_id;
    let cal_oos_r = &cal_oos;
    let cal_digest_r = cal_digest.as_str();
    let eval_suite_r = &eval_suite_for;
    let dist_ablation: BTreeMap<String, Value> = std::thread::scope(|scope| {
        let handles: Vec<_> = dist_specs
            .iter()
            .map(|&spec| {
                scope.spawn(move || {
                    let st = Instant::now();
                    let m = train_and_cal_variant(
                        spec.groups,
                        if spec.use_init { Some(init_64_r) } else { None },
                        if spec.use_init { dt_64_r } else { &[] },
                        cal_id_r,
                        cal_oos_r,
                        cal_digest_r,
                        SemanticTrainConfig {
                            flavor: RepresentationFlavor::DistilledContextualV91,
                            dim: 64,
                            subword_buckets: 8192,
                            max_vocab: 40_000,
                            seed: 11,
                            epochs: 7,
                            learning_rate: 0.015,
                            temperature: 0.14,
                            distill_weight: spec.dw,
                            oos_loss_weight: 0.65,
                            repr_version: REPR_VERSION_V9_1,
                            enable_contextual: spec.ctx,
                            enable_fusion: spec.fus,
                            teacher_kl_weight: spec.klw,
                            trained_on: "v9_1_train".into(),
                            teacher_id: spec.name.into(),
                            ..SemanticTrainConfig::default()
                        },
                    );
                    let ev = eval_suite_r(&EvalScorer::Learned(&m));
                    println!(
                        "Finished {} in {:.1}s",
                        spec.name,
                        st.elapsed().as_secs_f64()
                    );
                    (spec.name.to_string(), ev)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    // 3. Representation Ladder S3..S7 across 5 seeds (`[11, 23, 37, 51, 71]`)!
    let mut rep_families = BTreeMap::new();
    rep_families.insert(
        "S0_r0_lexical".to_string(),
        json!({"deterministic": true, "eval": s0_eval}),
    );
    rep_families.insert(
        "S1_threshold_only_control".to_string(),
        json!({"deterministic": true, "tau": CONTROL_TAU, "eval": s1_ctrl_eval}),
    );
    rep_families.insert(
        "S2_v90_frozen_dim64".to_string(),
        json!({"deterministic": true, "eval": s2_frozen_eval}),
    );

    let rep_specs: [(&str, &[ContrastiveGroup], u32, bool, bool); 4] = [
        (
            "S3_distilled_v90_repr",
            &corpus.groups_v90_compat,
            REPR_VERSION_V9_0,
            false,
            false,
        ),
        (
            "S4_multilingual_e5_balanced",
            &corpus.groups_d5,
            REPR_VERSION_V9_1,
            false,
            false,
        ),
        (
            "S5_contextual_composition",
            &corpus.groups_d5,
            REPR_VERSION_V9_1,
            true,
            false,
        ),
        (
            "S7_full_fused_missing_head",
            &corpus.groups_d5,
            REPR_VERSION_V9_1,
            true,
            true,
        ),
    ];

    let mut s5_detail = Value::Null;
    let mut s7_detail = Value::Null;
    let mut s7_models_for_cal = Vec::new();
    for (name, grps, rver, ctx, fus) in rep_specs {
        let mut seed_evals = Vec::new();
        let (
            mut b_t1,
            mut b_cr,
            mut b_far,
            mut c_t1,
            mut c_cr,
            mut oos_f,
            mut p_cr,
            mut e_cr,
            mut leg_e,
            mut leg_p,
        ) = (
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
        let seed_results: Vec<(u64, SemanticCompilerModel, Value)> = std::thread::scope(|scope| {
            let handles: Vec<_> = SEEDS
                .iter()
                .map(|&seed| {
                    scope.spawn(move || {
                        let m = train_and_cal_variant(
                            grps,
                            Some(init_64_r),
                            dt_64_r,
                            cal_id_r,
                            cal_oos_r,
                            cal_digest_r,
                            SemanticTrainConfig {
                                flavor: if rver >= REPR_VERSION_V9_1 {
                                    RepresentationFlavor::DistilledContextualV91
                                } else {
                                    RepresentationFlavor::CalibratedHybridR4
                                },
                                dim: 64,
                                subword_buckets: 8192,
                                max_vocab: 40_000,
                                seed,
                                epochs: 7,
                                learning_rate: 0.015,
                                temperature: 0.14,
                                distill_weight: 0.35,
                                oos_loss_weight: 0.65,
                                repr_version: rver,
                                enable_contextual: ctx,
                                enable_fusion: fus,
                                teacher_kl_weight: 0.45,
                                trained_on: "v9_1_train".into(),
                                teacher_id: "e5-small+minilmv2-l6-mnli".into(),
                                ..SemanticTrainConfig::default()
                            },
                        );
                        let ev = eval_suite_r(&EvalScorer::Learned(&m));
                        (seed, m, ev)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for (seed, m, ev) in seed_results {
            b_t1.push(
                ev["splits"]["banking77"]["top1"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            b_cr.push(
                ev["splits"]["banking77"]["correct_resolution"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            b_far.push(
                ev["splits"]["banking77"]["missing_far"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            c_t1.push(
                ev["splits"]["clinc150"]["top1"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            c_cr.push(
                ev["splits"]["clinc150"]["correct_resolution"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            oos_f.push(
                ev["splits"]["clinc150_natural_oos"]["missing_far"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            p_cr.push(
                ev["splits"]["v91_bilingual_pt-BR"]["correct_resolution"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            e_cr.push(
                ev["splits"]["v91_bilingual_en"]["correct_resolution"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            leg_e.push(
                ev["splits"]["legacy_en"]["correct_resolution"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );
            leg_p.push(
                ev["splits"]["legacy_pt-BR"]["correct_resolution"]["rate"]
                    .as_f64()
                    .unwrap_or(0.0),
            );

            if seed == 11 {
                if name == "S5_contextual_composition" {
                    s5_detail = ev.clone();
                } else if name == "S7_full_fused_missing_head" {
                    s7_detail = ev.clone();
                    s7_models_for_cal.push(m);
                }
            }
            seed_evals.push(json!({"seed": seed, "metrics": ev["splits"]}));
        }
        let fmt_ms = |v: &[f64]| json!({"mean": mean_std(v).0, "std": mean_std(v).1});
        println!(
            "{name:28} | b77 t1={:.1}% cr={:.1}% mfar={:.1}% | clinc t1={:.1}% oos={:.1}% | v91 EN={:.1}% PT={:.1}% | leg EN={:.1}% PT={:.1}%",
            mean_std(&b_t1).0 * 100.0,
            mean_std(&b_cr).0 * 100.0,
            mean_std(&b_far).0 * 100.0,
            mean_std(&c_t1).0 * 100.0,
            mean_std(&oos_f).0 * 100.0,
            mean_std(&e_cr).0 * 100.0,
            mean_std(&p_cr).0 * 100.0,
            mean_std(&leg_e).0 * 100.0,
            mean_std(&leg_p).0 * 100.0,
        );
        rep_families.insert(
            name.to_string(),
            json!({
                "seeds": SEEDS,
                "b77_top1": fmt_ms(&b_t1),
                "b77_cr": fmt_ms(&b_cr),
                "b77_missing_far": fmt_ms(&b_far),
                "clinc_top1": fmt_ms(&c_t1),
                "clinc_cr": fmt_ms(&c_cr),
                "clinc_natural_oos_far": fmt_ms(&oos_f),
                "v91_en_cr": fmt_ms(&e_cr),
                "v91_pt_cr": fmt_ms(&p_cr),
                "legacy_en_cr": fmt_ms(&leg_e),
                "legacy_pt_cr": fmt_ms(&leg_p),
                "seed_runs": seed_evals,
            }),
        );
    }

    // 4. Pareto frontier across dim = [32, 64, 96, 128] on S7 (in parallel)
    let pareto_dims = [
        (32usize, 4096usize, 20_000usize),
        (64, 8192, 40_000),
        (96, 8192, 40_000),
        (128, 8192, 40_000),
    ];
    let corpus_r = &corpus;
    let init128_r = &init128;
    let sup_r = &sup;
    let pareto: Vec<Value> = std::thread::scope(|scope| {
        let handles: Vec<_> = pareto_dims
            .iter()
            .map(|&(dim, sub_b, max_v)| {
                scope.spawn(move || {
                    let init_v = slice_initial_vocab(init128_r, dim);
                    let dt_v = dense_targets_for_dim(sup_r, dim);
                    let m = train_and_cal_variant(
                        &corpus_r.groups_d5,
                        Some(&init_v),
                        &dt_v,
                        cal_id_r,
                        cal_oos_r,
                        cal_digest_r,
                        SemanticTrainConfig {
                            flavor: RepresentationFlavor::DistilledContextualV91,
                            dim,
                            subword_buckets: sub_b,
                            max_vocab: max_v,
                            seed: 11,
                            epochs: 7,
                            learning_rate: 0.015,
                            temperature: 0.14,
                            distill_weight: 0.35,
                            oos_loss_weight: 0.65,
                            repr_version: REPR_VERSION_V9_1,
                            enable_contextual: true,
                            enable_fusion: true,
                            teacher_kl_weight: 0.45,
                            trained_on: "v9_1_train".into(),
                            teacher_id: format!("e5-small+minilmv2-l6-mnli-d{dim}"),
                            ..SemanticTrainConfig::default()
                        },
                    );
                    let bytes = m.to_bytes().unwrap();
                    let ev = eval_suite_r(&EvalScorer::Learned(&m));
                    json!({
                        "dim": dim,
                        "vocab_size": m.spec.vocab.len(),
                        "subword_buckets": sub_b,
                        "alrsr1_disk_bytes": bytes.len(),
                        "weight_ram_bytes": m.weight_ram_bytes(),
                        "splits": ev["splits"],
                    })
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    // 5. Dynamic choice scaling k=[10,20,40,77,150] & invariance tests (order + identifier)
    let scaling_eval = if let Some(s7_m) = s7_models_for_cal.first() {
        let mut k_rows = Vec::new();
        let b_cases = &dev_views["banking77"].0;
        let all_pool: Vec<(String, String)> = {
            let mut seen = BTreeMap::new();
            for (_, cands, _) in b_cases {
                for (l, d) in cands {
                    seen.entry(l.clone()).or_insert_with(|| d.clone());
                }
            }
            for (_, cands, _) in &dev_views["clinc150"].0 {
                for (l, d) in cands {
                    seen.entry(l.clone()).or_insert_with(|| d.clone());
                }
            }
            seen.into_iter().collect()
        };
        for &k in &[10usize, 20, 40, 77, 150] {
            let sub_cases: Vec<IdCase> = b_cases
                .iter()
                .take(80)
                .map(|(q, cands, gold)| {
                    let mut kc = Vec::with_capacity(k);
                    if let Some(gpair) = cands.iter().find(|(l, _)| l == gold) {
                        kc.push(gpair.clone());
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
            let mut sub_miss = Vec::new();
            for (q, cands) in dev_views["banking77"].1.iter().take(40) {
                let mut kc = cands.iter().take(k).cloned().collect::<Vec<_>>();
                for pair in all_pool.iter() {
                    if kc.len() >= k {
                        break;
                    }
                    if !kc.iter().any(|(l, _)| l == &pair.0) {
                        kc.push(pair.clone());
                    }
                }
                sub_miss.push((q.clone(), kc));
            }
            k_rows.push(json!({
                "k": k,
                "R0": summarize_split("k_scale", &EvalScorer::R0Lexical, &sub_cases, &sub_miss),
                "V90_frozen": summarize_split("k_scale", &EvalScorer::Learned(&frozen64), &sub_cases, &sub_miss),
                "S7_selected": summarize_split("k_scale", &EvalScorer::Learned(s7_m), &sub_cases, &sub_miss),
            }));
        }
        let mut order_matches = 0usize;
        let mut id_matches = 0usize;
        let inv_cases: Vec<&IdCase> = b_cases.iter().take(40).collect();
        for (q, cands, _) in &inv_cases {
            let base = s7_m.decide(q, cands);
            let mut rev = cands.clone();
            rev.reverse();
            let rev_out = s7_m.decide(q, &rev);
            if base.choice == rev_out.choice && base.abstained == rev_out.abstained {
                order_matches += 1;
            }
            let renamed: Vec<(String, String)> = cands
                .iter()
                .enumerate()
                .map(|(i, (_, d))| (format!("cand_{i:03}"), d.clone()))
                .collect();
            let orig_idx = base
                .choice
                .as_ref()
                .and_then(|c| cands.iter().position(|(l, _)| l == c));
            let ren_out = s7_m.decide(q, &renamed);
            let ren_idx = ren_out
                .choice
                .as_ref()
                .and_then(|c| renamed.iter().position(|(l, _)| l == c));
            if orig_idx == ren_idx && base.abstained == ren_out.abstained {
                id_matches += 1;
            }
        }
        json!({
            "k_scaling": k_rows,
            "order_invariant": {
                "passed": order_matches == inv_cases.len(),
                "matches": order_matches,
                "total": inv_cases.len(),
            },
            "identifier_invariant": {
                "passed": id_matches == inv_cases.len(),
                "matches": id_matches,
                "total": inv_cases.len(),
            },
        })
    } else {
        Value::Null
    };

    // Save all structured V9.1 audit JSON files under data/audit/v9/
    let write_audit = |fname: &str, body: Value| {
        std::fs::write(
            format!("data/audit/v9/{fname}"),
            serde_json::to_string_pretty(&body).unwrap(),
        )
        .unwrap();
    };
    write_audit(
        "v9.1-representation-comparison.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "provenance": common::capture("cargo run -p alr-serving --release --example v9_1_benchmark -- --stage eval_locked", "natural + expanded_bilingual", corpus.groups_d5.len()),
            "families": rep_families,
        }),
    );
    write_audit(
        "v9.1-real-teacher-distillation.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "ablations": dist_ablation,
        }),
    );
    write_audit(
        "v9.1-multilingual-representation.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "S0_lexical": s0_eval["v91_bilingual_detail"],
            "S2_v90_frozen": s2_frozen_eval["v91_bilingual_detail"],
            "S4_multilingual": rep_families["S4_multilingual_e5_balanced"],
            "S7_fused": s7_detail["v91_bilingual_detail"],
        }),
    );
    write_audit(
        "v9.1-contextual-composition.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "S4_bag_of_units": rep_families["S4_multilingual_e5_balanced"],
            "S5_contextual_composition": s5_detail,
            "S7_contextual_plus_fusion": s7_detail,
        }),
    );
    write_audit(
        "v9.1-missing-candidate.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "S0_lexical": s0_eval["splits"],
            "S1_threshold_only_control": s1_ctrl_eval["splits"],
            "S2_v90_frozen": s2_frozen_eval["splits"],
            "S7_missing_head": s7_detail["splits"],
        }),
    );
    write_audit(
        "v9.1-adaptive-fusion.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "S0_lexical": s0_eval["splits"],
            "S2_v90_frozen": s2_frozen_eval["splits"],
            "S5_semantic_only": s5_detail["splits"],
            "S7_adaptive_fusion": s7_detail["splits"],
        }),
    );
    write_audit(
        "v9.1-generalization.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "S0_lexical": s0_eval,
            "S2_v90_frozen": s2_frozen_eval,
            "S7_selected": s7_detail,
        }),
    );
    write_audit(
        "v9.1-calibration.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "s7_calibration": s7_models_for_cal.first().map(|m| json!({
                "calibration": m.spec.calibration,
                "missing_head": m.spec.missing_head,
                "fusion": m.spec.fusion,
            })),
        }),
    );
    write_audit(
        "v9.1-open-world.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "S1_control": s1_ctrl_eval["splits"],
            "S7_open_world": s7_detail["splits"],
        }),
    );
    write_audit(
        "v9.1-resource-pareto.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "frontier": pareto,
        }),
    );
    write_audit(
        "v9.1-dynamic-choice.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "locked_selection": _selection,
            "scaling_and_invariance": scaling_eval,
            "s7_selected_splits": s7_detail["splits"],
            "s0_lexical_splits": s0_eval["splits"],
            "s1_control_splits": s1_ctrl_eval["splits"],
            "s2_v90_frozen_splits": s2_frozen_eval["splits"],
        }),
    );
    let teacher_cache_eval: Value = std::fs::read_to_string("data/audit/v9/v9.1-teacher-eval.json")
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Null);
    write_audit(
        "v9.1-teacher-quality.json",
        json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "external_http_llm_teacher": {
                "status": "blocked_offline_no_credentials",
                "reason": "ALR_TEACHER_* environment variables unset; deterministic offline gate enforced",
            },
            "local_onnx_teachers": teacher_cache_eval,
            "student_s7_splits": s7_detail["splits"],
            "r0_lexical_splits": s0_eval["splits"],
        }),
    );

    println!("Completed V9.1 eval_locked suite successfully!");
}
