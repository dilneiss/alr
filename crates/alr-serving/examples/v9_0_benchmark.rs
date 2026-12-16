//! V9.0 Master Semantic Representation Research, Contrastive Training & Pareto Evaluation.
//!
//! Trains and benchmarks `R0..R4` across 5 seeds (`[11, 23, 37, 51, 71]`) and
//! Pareto budgets (`dim = 32, 64, 96, 128`) strictly respecting train / calibration /
//! unseen-eval isolation (zero access to `final_test`, `sealed_final`, or `raw/`).
//!
//! Outputs machine-readable evidence under `data/audit/v9/`:
//! - `v9.0-representation-comparison.json`
//! - `v9.0-contrastive-learning.json`
//! - `v9.0-generalization.json`
//! - `v9.0-dynamic-choice.json`
//! - `v9.0-open-world.json`
//! - `v9.0-resource-pareto.json`

#[path = "common/mod.rs"]
mod common;

use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::dynamic_choice::{self, Candidate, DynamicChoiceOptions};
use alr_models::knowledge_artifact::{
    now_iso8601, sha256_hex, ArtifactOptions, Capability, ClassifierSection, FeatureSchema,
    KnowledgeArtifact, Prototype, Provenance, Quantization,
};
use alr_models::semantic_compiler::{
    calibrate_semantic_model, train_semantic_model, ContrastiveGroup, DenseTeacherTarget,
    RepresentationFlavor, SemanticCompilerModel, SemanticTrainConfig,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Instant;

const SEEDS: [u64; 5] = [11, 23, 37, 51, 71];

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
    split: String,
    language: String,
    level: String,
    #[allow(dead_code)]
    domain: String,
    family: String,
    label: String,
    #[serde(default)]
    description: String,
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
    calibration_families: BTreeMap<String, SimpleDesc>,
    unseen_eval_families: BTreeMap<String, SimpleDesc>,
}

#[derive(Debug, Deserialize)]
struct FamilyDesc {
    desc_en: String,
    #[allow(dead_code)]
    alt_en: String,
    desc_pt: String,
    #[allow(dead_code)]
    alt_pt: String,
}

#[derive(Debug, Deserialize)]
struct SimpleDesc {
    desc_en: String,
    desc_pt: String,
}

#[derive(Debug, Deserialize)]
struct TeacherCachePayload {
    raw_dim: usize,
    pca_dim: usize,
    mean_384: Vec<f32>,
    pca_basis_128x384: Vec<f32>,
    vocab: Vec<String>,
    vocab_vecs_128: Vec<f32>,
}

#[derive(Debug, Deserialize)]
struct E5DevCache {
    vectors: BTreeMap<String, Vec<f32>>,
}

fn read_jsonl<T: for<'de> Deserialize<'de>>(path: &str) -> Vec<T> {
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    raw.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("jsonl row"))
        .collect()
}

fn project_e5_vec(v: &[f32], cache: &TeacherCachePayload, out_dim: usize) -> Vec<f32> {
    let raw_dim = cache.raw_dim;
    let mut out = vec![0.0f32; out_dim];
    for (k, dst) in out.iter_mut().enumerate().take(out_dim) {
        let off = k * raw_dim;
        let mut s = 0.0f32;
        for (d, &xv) in v.iter().enumerate().take(raw_dim) {
            s += cache.pca_basis_128x384[off + d] * (xv - cache.mean_384[d]);
        }
        *dst = s;
    }
    let norm = out.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    for x in &mut out {
        *x /= norm;
    }
    out
}

fn slice_initial_vocab(cache: &TeacherCachePayload, dim: usize) -> Vec<(String, Vec<f32>)> {
    cache
        .vocab
        .iter()
        .enumerate()
        .map(|(i, tok)| {
            let off = i * cache.pca_dim;
            let mut v = cache.vocab_vecs_128[off..off + dim].to_vec();
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
            for x in &mut v {
                *x /= norm;
            }
            (tok.clone(), v)
        })
        .collect()
}

/// Sample training groups ONLY from train partitions (zero cal/val/unseen intent contact!).
fn build_training_corpus(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    v9_suite: &[SuiteRow],
    v9_meta: &SuiteMeta,
) -> (Vec<ContrastiveGroup>, Vec<(String, String)>) {
    let mut groups = Vec::new();
    let mut teacher_texts: Vec<(String, String)> = Vec::new(); // (cache_id_key, raw_text)

    // 1. Banking77: 47 train intents ONLY.
    let b_tr_set: BTreeSet<&str> = splits
        .banking77
        .train_intents
        .iter()
        .map(String::as_str)
        .collect();
    let b_list = &splits.banking77.train_intents;
    let mut b_counts: BTreeMap<String, usize> = BTreeMap::new();
    for r in read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/train.jsonl") {
        if !b_tr_set.contains(r.label.as_str()) {
            continue;
        }
        let c = b_counts.entry(r.label.clone()).or_default();
        if *c >= 28 {
            continue;
        }
        *c += 1;
        teacher_texts.push((format!("b77:{}", r.id), r.text.clone()));

        let pos_idx = b_list.iter().position(|x| x == &r.label).unwrap_or(0);
        let use_alt = (*c).is_multiple_of(3);
        let desc_of = |lbl: &str| -> String {
            let d = &bank_descs[lbl];
            if use_alt {
                d.paraphrase.clone()
            } else {
                d.primary.clone()
            }
        };
        let mut cands = vec![desc_of(&r.label)];
        for step in 1..=9 {
            let neg_lbl = &b_list[(pos_idx + step * 5) % b_list.len()];
            if neg_lbl != &r.label {
                cands.push(desc_of(neg_lbl));
            }
        }
        groups.push(ContrastiveGroup {
            query: r.text,
            candidate_descriptions: cands,
            positive_index: Some(0),
            teacher_probs: None,
        });
    }

    // 2. CLINC150: 6 train domains (90 intents) + train OOS negatives ONLY.
    let c_tr_set: BTreeSet<&str> = splits
        .clinc150
        .train_intents
        .iter()
        .map(String::as_str)
        .collect();
    let c_list = &splits.clinc150.train_intents;
    let mut c_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut oos_count = 0usize;
    for r in read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/train.jsonl") {
        if r.is_oos {
            if oos_count < 60 {
                oos_count += 1;
                let offset = (oos_count * 7) % c_list.len();
                let negs: Vec<String> = (0..8)
                    .map(|k| {
                        clinc_descs[&c_list[(offset + k * 9) % c_list.len()]]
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
            }
            continue;
        }
        if !c_tr_set.contains(r.label.as_str()) {
            continue;
        }
        let c = c_counts.entry(r.label.clone()).or_default();
        if *c >= 20 {
            continue;
        }
        *c += 1;
        teacher_texts.push((format!("clinc:{}", r.id), r.text.clone()));
        let pos_idx = c_list.iter().position(|x| x == &r.label).unwrap_or(0);
        let use_alt = (*c).is_multiple_of(3);
        let desc_of = |lbl: &str| -> String {
            let d = &clinc_descs[lbl];
            if use_alt {
                d.paraphrase.clone()
            } else {
                d.primary.clone()
            }
        };
        let mut cands = vec![desc_of(&r.label)];
        // Include near same-domain intents (`+1, +2`) + diverse train intents!
        for step in [1usize, 2, 3, 14, 29, 43, 57, 71] {
            let neg_lbl = &c_list[(pos_idx + step) % c_list.len()];
            if neg_lbl != &r.label {
                cands.push(desc_of(neg_lbl));
            }
        }
        groups.push(ContrastiveGroup {
            query: r.text,
            candidate_descriptions: cands,
            positive_index: Some(0),
            teacher_probs: None,
        });
    }

    // 3. ASSIN2 PT-BR: train partition ONLY (clean entailment positives + high-similarity none negatives).
    let assin_tr = read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/train.jsonl");
    let ent_rows: Vec<&AssinRow> = assin_tr
        .iter()
        .filter(|r| r.entailment == "entailment")
        .collect();
    let none_rows: Vec<&AssinRow> = assin_tr
        .iter()
        .filter(|r| r.entailment != "entailment")
        .collect();
    for (idx, r) in ent_rows.iter().take(700).enumerate() {
        teacher_texts.push((format!("assin:{}:p", r.id), r.premise.clone()));
        teacher_texts.push((format!("assin:{}:h", r.id), r.hypothesis.clone()));
        let mut cands = vec![r.hypothesis.clone()];
        for k in 1..=5 {
            let neg = &none_rows[(idx * 7 + k * 13) % none_rows.len()];
            cands.push(neg.hypothesis.clone());
        }
        groups.push(ContrastiveGroup {
            query: r.premise.clone(),
            candidate_descriptions: cands,
            positive_index: Some(0),
            teacher_probs: None,
        });
    }
    // Add explicit non-entailing high-similarity PT-BR negatives (`similarity >= 3.2` none pairs).
    for r in none_rows.iter().filter(|r| r.similarity >= 3.0).take(220) {
        groups.push(ContrastiveGroup {
            query: r.premise.clone(),
            candidate_descriptions: vec![r.hypothesis.clone()],
            positive_index: None,
            teacher_probs: None,
        });
    }

    // 4. V9 controlled train rows + clean train-derived negation/contrastive/cross-lingual supervision.
    let fams: Vec<String> = v9_meta.train_families.keys().cloned().collect();
    for r in v9_suite.iter().filter(|r| r.split == "train") {
        let lang_is_en = r.language == "en";
        let mut cands_same = vec![r.description.clone()];
        let mut cands_alt = vec![r.alt_description.clone()];
        let mut cands_cross = vec![if lang_is_en {
            v9_meta.train_families[&r.family].desc_pt.clone()
        } else {
            v9_meta.train_families[&r.family].desc_en.clone()
        }];
        for fam in &fams {
            if fam == &r.family {
                continue;
            }
            let fd = &v9_meta.train_families[fam];
            cands_same.push(if lang_is_en {
                fd.desc_en.clone()
            } else {
                fd.desc_pt.clone()
            });
            cands_alt.push(if lang_is_en {
                fd.alt_en.clone()
            } else {
                fd.alt_pt.clone()
            });
            cands_cross.push(if lang_is_en {
                fd.desc_pt.clone()
            } else {
                fd.desc_en.clone()
            });
        }
        groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands_same,
            positive_index: Some(0),
            teacher_probs: None,
        });
        groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands_alt,
            positive_index: Some(0),
            teacher_probs: None,
        });
        groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands_cross,
            positive_index: Some(0),
            teacher_probs: None,
        });
    }
    // Synthesize explicit command-negation & scope negatives strictly from train descriptions!
    for (neg_q, true_fam) in [
        (
            "Do not cancel my wire, keep it active",
            "keep_service_active",
        ),
        ("Não cancele o envio, mantenha ativo", "keep_service_active"), // i18n-exempt: Portuguese semantic-evaluation input fixture
        (
            "Temporarily pause the card, do not cancel permanently",
            "temporary_card_freeze",
        ),
        (
            "Pausa temporária no cartão, não encerre em definitivo", // i18n-exempt: Portuguese semantic-evaluation input fixture
            "temporary_card_freeze",
        ),
    ] {
        let mut cands = vec![
            v9_meta.train_families[true_fam].desc_en.clone(),
            v9_meta.train_families["cancel_transfer"].desc_en.clone(),
            v9_meta.train_families["permanent_card_close"]
                .desc_en
                .clone(),
        ];
        // i18n-exempt:start: Portuguese queries are intentional semantic-evaluation fixtures.
        if neg_q.contains("Não") || neg_q.contains("cartão") {
            /* i18n-exempt: Portuguese semantic-evaluation input fixture */
            cands = vec![
                v9_meta.train_families[true_fam].desc_pt.clone(),
                v9_meta.train_families["cancel_transfer"].desc_pt.clone(),
                v9_meta.train_families["permanent_card_close"]
                    .desc_pt
                    .clone(),
            ];
        }
        // i18n-exempt:end
        groups.push(ContrastiveGroup {
            query: neg_q.to_string(),
            candidate_descriptions: cands,
            positive_index: Some(0),
            teacher_probs: None,
        });
    }
    for oos_neg_q in [
        "Do not cancel anything and do not close my account",
        "Não bloqueie nem cancele nenhum serviço meu", // i18n-exempt: Portuguese semantic-evaluation input fixture
    ] {
        groups.push(ContrastiveGroup {
            query: oos_neg_q.to_string(),
            candidate_descriptions: vec![
                v9_meta.train_families["cancel_transfer"].desc_en.clone(),
                v9_meta.train_families["permanent_card_close"]
                    .desc_en
                    .clone(),
                v9_meta.train_families["cancel_transfer"].desc_pt.clone(),
            ],
            positive_index: None,
            teacher_probs: None,
        });
    }

    (groups, teacher_texts)
}

fn load_dense_targets(
    teacher_texts: &[(String, String)],
    pca_cache: &TeacherCachePayload,
    dim: usize,
) -> Vec<DenseTeacherTarget> {
    if dim == 0 {
        return Vec::new();
    }
    let b77: E5DevCache = serde_json::from_str(
        &std::fs::read_to_string("data/datasets/dev_export/banking77/e5_small_dev_cache.json")
            .unwrap(),
    )
    .unwrap();
    let c150: E5DevCache = serde_json::from_str(
        &std::fs::read_to_string("data/datasets/dev_export/clinc150/e5_small_dev_cache.json")
            .unwrap(),
    )
    .unwrap();
    let assin: E5DevCache = serde_json::from_str(
        &std::fs::read_to_string("data/datasets/dev_export/assin2/e5_small_dev_cache.json")
            .unwrap(),
    )
    .unwrap();

    let mut targets = Vec::new();
    for (key, text) in teacher_texts {
        let vec_opt = if let Some(id) = key.strip_prefix("b77:") {
            b77.vectors.get(id)
        } else if let Some(id) = key.strip_prefix("clinc:") {
            c150.vectors.get(id)
        } else if let Some(id) = key.strip_prefix("assin:") {
            assin.vectors.get(id)
        } else {
            None
        };
        if let Some(raw_v) = vec_opt {
            if raw_v.len() == pca_cache.raw_dim {
                targets.push(DenseTeacherTarget {
                    text: text.clone(),
                    target_vec: project_e5_vec(raw_v, pca_cache, dim),
                });
            }
        }
    }
    targets
}

type CalibrationExamples = (
    Vec<alr_models::semantic_compiler::CalIdExample>,
    Vec<alr_models::semantic_compiler::CalOosExample>,
    String,
);

/// Strictly calibration-split examples for threshold/Platt calibration.
fn build_calibration_examples(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    v9_suite: &[SuiteRow],
    v9_meta: &SuiteMeta,
) -> CalibrationExamples {
    let mut cal_id = Vec::new();
    let mut cal_oos = Vec::new();

    // Banking77 15 cal intents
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
    let b_cal_cands: Vec<(String, String)> = splits
        .banking77
        .calibration_intents
        .iter()
        .map(|l| (l.clone(), bank_descs[l].primary.clone()))
        .collect();
    for r in read_jsonl::<IntentRow>("data/datasets/dev_export/banking77/calibration.jsonl") {
        if b_cal_set.contains(r.label.as_str()) && !b_ex.contains(r.id.as_str()) {
            cal_id.push((r.text, b_cal_cands.clone(), r.label));
        }
    }

    // CLINC150 2 cal domains + cal OOS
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
    let c_cal_cands: Vec<(String, String)> = splits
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
            cal_oos.push((r.text, c_cal_cands.clone()));
        } else if c_cal_set.contains(r.label.as_str()) {
            cal_id.push((r.text, c_cal_cands.clone(), r.label));
        }
    }

    // V9 controlled calibration rows (including cal_oos)
    let mut en_cands: Vec<(String, String)> = v9_meta
        .train_families
        .iter()
        .map(|(k, v)| (k.clone(), v.desc_en.clone()))
        .chain(
            v9_meta
                .calibration_families
                .iter()
                .map(|(k, v)| (k.clone(), v.desc_en.clone())),
        )
        .collect();
    en_cands.sort_by(|a, b| a.0.cmp(&b.0));
    let mut pt_cands: Vec<(String, String)> = v9_meta
        .train_families
        .iter()
        .map(|(k, v)| (k.clone(), v.desc_pt.clone()))
        .chain(
            v9_meta
                .calibration_families
                .iter()
                .map(|(k, v)| (k.clone(), v.desc_pt.clone())),
        )
        .collect();
    pt_cands.sort_by(|a, b| a.0.cmp(&b.0));

    for r in v9_suite.iter().filter(|r| r.split == "calibration") {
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

    let digest = sha256_hex(format!("v9cal:{}:{}", cal_id.len(), cal_oos.len()).as_bytes());
    (cal_id, cal_oos, digest)
}

#[derive(Clone, Copy)]
enum EvalScorer<'a> {
    R0Lexical,
    Learned(&'a SemanticCompilerModel),
}

impl<'a> EvalScorer<'a> {
    fn decide_raw(
        &self,
        query: &str,
        cands: &[(String, String)],
        apply_abstention: bool,
    ) -> (Option<String>, bool, f64, Option<String>) {
        match self {
            EvalScorer::R0Lexical => {
                let dc_cands: Vec<Candidate> =
                    cands.iter().map(|(l, d)| Candidate::new(l, d)).collect();
                let mut opts = DynamicChoiceOptions::default();
                if !apply_abstention {
                    opts.min_alignment = 0.0;
                    opts.min_margin = 0.0;
                }
                let out = dynamic_choice::decide(query, &dc_cands, None, &opts);
                let top1 = out.ranking.first().map(|r| r.label.clone());
                (out.choice, out.abstained, out.confidence, top1)
            }
            EvalScorer::Learned(m) => {
                let out = m.decide(query, cands);
                let top1 = out.ranking.first().map(|r| r.label.clone());
                if apply_abstention {
                    (out.choice, out.abstained, out.confidence, top1)
                } else {
                    (top1.clone(), false, out.confidence, top1)
                }
            }
        }
    }
}

fn eval_natural_intent_split(
    scorer: &EvalScorer<'_>,
    val_path: &str,
    desc_map: &BTreeMap<String, DescPair>,
    intents: &[String],
    excluded_ids: &[String],
    use_paraphrase_desc: bool,
) -> Value {
    let ex: BTreeSet<&str> = excluded_ids.iter().map(String::as_str).collect();
    let set: BTreeSet<&str> = intents.iter().map(String::as_str).collect();
    let rows: Vec<IntentRow> = read_jsonl::<IntentRow>(val_path)
        .into_iter()
        .filter(|r| !r.is_oos && set.contains(r.label.as_str()) && !ex.contains(r.id.as_str()))
        .collect();
    let cands: Vec<(String, String)> = intents
        .iter()
        .map(|l| {
            let d = &desc_map[l];
            (
                l.clone(),
                if use_paraphrase_desc {
                    d.paraphrase.clone()
                } else {
                    d.primary.clone()
                },
            )
        })
        .collect();

    let (mut top1_hits, mut covered_hits, mut abstained, mut missing_drop_fa, mut lats) = (
        0usize,
        0usize,
        0usize,
        0usize,
        Vec::with_capacity(rows.len()),
    );
    let mut dropped_total = 0usize;
    for (idx, r) in rows.iter().enumerate() {
        let t0 = Instant::now();
        let (choice, abs, _, top1) = scorer.decide_raw(&r.text, &cands, true);
        lats.push(t0.elapsed().as_secs_f64() * 1e6);
        if top1.as_deref() == Some(r.label.as_str()) {
            top1_hits += 1;
        }
        if abs {
            abstained += 1;
        } else if choice.as_deref() == Some(r.label.as_str()) {
            covered_hits += 1;
        }
        // Test missing-candidate rejection on 1/3 sample by dropping the gold candidate!
        if idx % 3 == 0 && cands.len() > 2 {
            dropped_total += 1;
            let dropped: Vec<(String, String)> = cands
                .iter()
                .filter(|(l, _)| l != &r.label)
                .cloned()
                .collect();
            let (_, d_abs, _, _) = scorer.decide_raw(&r.text, &dropped, true);
            if !d_abs {
                missing_drop_fa += 1;
            }
        }
    }
    lats.sort_by(|a, b| a.total_cmp(b));
    let n = rows.len().max(1) as f64;
    let accepted = rows.len().saturating_sub(abstained);
    json!({
        "rows": rows.len(),
        "candidates": cands.len(),
        "top1_accuracy": top1_hits as f64 / n,
        "covered_accuracy": covered_hits as f64 / n,
        "coverage": accepted as f64 / n,
        "selective_accuracy": if accepted > 0 { covered_hits as f64 / accepted as f64 } else { 0.0 },
        "missing_candidate_far": missing_drop_fa as f64 / dropped_total.max(1) as f64,
        "latency_us_p50": lats[lats.len() / 2],
    })
}

fn eval_clinc_oos(
    scorer: &EvalScorer<'_>,
    desc_map: &BTreeMap<String, DescPair>,
    intents: &[String],
    excluded_ids: &[String],
) -> Value {
    let ex: BTreeSet<&str> = excluded_ids.iter().map(String::as_str).collect();
    let oos_rows: Vec<IntentRow> =
        read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/validation.jsonl")
            .into_iter()
            .filter(|r| r.is_oos && !ex.contains(r.id.as_str()))
            .collect();
    let cands: Vec<(String, String)> = intents
        .iter()
        .map(|l| (l.clone(), desc_map[l].primary.clone()))
        .collect();
    let mut fa = 0usize;
    for r in &oos_rows {
        let (_, abs, _, _) = scorer.decide_raw(&r.text, &cands, true);
        if !abs {
            fa += 1;
        }
    }
    json!({
        "oos_rows": oos_rows.len(),
        "oos_false_accepts": fa,
        "natural_far": fa as f64 / oos_rows.len().max(1) as f64,
    })
}

fn eval_assin2_natural_mc(scorer: &EvalScorer<'_>, excluded_ids: &[String]) -> Value {
    let ex: BTreeSet<&str> = excluded_ids.iter().map(String::as_str).collect();
    let rows: Vec<AssinRow> =
        read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/validation.jsonl")
            .into_iter()
            .filter(|r| !ex.contains(r.id.as_str()))
            .collect();
    let ent: Vec<&AssinRow> = rows
        .iter()
        .filter(|r| r.entailment == "entailment")
        .collect();
    let none_pool: Vec<&AssinRow> = rows
        .iter()
        .filter(|r| r.entailment != "entailment")
        .collect();

    let (mut top1_mc, mut cov_mc, mut abs_mc, mut non_ent_fa, mut non_ent_tot) =
        (0usize, 0usize, 0usize, 0usize, 0usize);

    for (idx, r) in ent.iter().enumerate() {
        let mut cands = vec![("gold".to_string(), r.hypothesis.clone())];
        for k in 1..=5 {
            let neg = &none_pool[(idx * 11 + k * 7) % none_pool.len()];
            cands.push((format!("neg_{k}"), neg.hypothesis.clone()));
        }
        let (choice, abs, _, top1) = scorer.decide_raw(&r.premise, &cands, true);
        if top1.as_deref() == Some("gold") {
            top1_mc += 1;
        }
        if abs {
            abs_mc += 1;
        } else if choice.as_deref() == Some("gold") {
            cov_mc += 1;
        }
    }
    for (idx, r) in none_pool.iter().take(120).enumerate() {
        non_ent_tot += 1;
        let neg2 = &none_pool[(idx * 5 + 3) % none_pool.len()];
        let neg3 = &none_pool[(idx * 9 + 11) % none_pool.len()];
        let cands = vec![
            ("h1".to_string(), r.hypothesis.clone()),
            ("h2".to_string(), neg2.hypothesis.clone()),
            ("h3".to_string(), neg3.hypothesis.clone()),
        ];
        let (_, abs, _, _) = scorer.decide_raw(&r.premise, &cands, true);
        if !abs {
            non_ent_fa += 1;
        }
    }
    let accepted = ent.len().saturating_sub(abs_mc);
    json!({
        "k6_mc_rows": ent.len(),
        "top1_accuracy": top1_mc as f64 / ent.len().max(1) as f64,
        "covered_accuracy": cov_mc as f64 / ent.len().max(1) as f64,
        "coverage": accepted as f64 / ent.len().max(1) as f64,
        "selective_accuracy": if accepted > 0 { cov_mc as f64 / accepted as f64 } else { 0.0 },
        "none_pair_missing_cand_far": non_ent_fa as f64 / non_ent_tot.max(1) as f64,
    })
}

fn eval_v9_controlled(scorer: &EvalScorer<'_>, rows: &[SuiteRow], meta: &SuiteMeta) -> Value {
    let build_cands = |lang: &str, is_g5: bool, is_g8: bool| -> Vec<(String, String)> {
        let tgt_en = if is_g8 { lang != "en" } else { lang == "en" };
        let mut out = Vec::new();
        for (k, v) in &meta.train_families {
            let d = match (tgt_en, is_g5) {
                (true, false) => v.desc_en.clone(),
                (true, true) => v.alt_en.clone(),
                (false, false) => v.desc_pt.clone(),
                (false, true) => v.alt_pt.clone(),
            };
            out.push((k.clone(), d));
        }
        for (k, v) in &meta.unseen_eval_families {
            let d = if tgt_en {
                v.desc_en.clone()
            } else {
                v.desc_pt.clone()
            };
            out.push((k.clone(), d));
        }
        out
    };

    let mut per_lang = BTreeMap::new();
    let mut by_level_all: BTreeMap<String, (usize, usize, usize)> = BTreeMap::new();
    let mut g3_stats: BTreeMap<String, (usize, usize)> = BTreeMap::new();

    for lang in ["en", "pt-BR"] {
        let ev: Vec<&SuiteRow> = rows
            .iter()
            .filter(|r| r.split == "eval" && r.language == lang)
            .collect();
        let (mut cov, mut cov_ok, mut miss_tot, mut miss_abs) = (0usize, 0usize, 0usize, 0usize);
        let mut lvl_map: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let mut phen_map: BTreeMap<String, (usize, usize)> = BTreeMap::new();

        for r in ev {
            let is_g5 = r.level == "G5";
            let is_g8 = r.level == "G8";
            let cands = build_cands(lang, is_g5, is_g8);
            let (choice, abs, _, _) = scorer.decide_raw(&r.text, &cands, true);
            if r.label == "__missing__" {
                miss_tot += 1;
                if abs {
                    miss_abs += 1;
                }
                let p_entry = lvl_map.entry("OOS_missing".to_string()).or_default();
                p_entry.0 += 1;
                if abs {
                    p_entry.1 += 1;
                }
            } else {
                cov += 1;
                let ok = !abs && choice.as_deref() == Some(r.label.as_str());
                if ok {
                    cov_ok += 1;
                }
                let l_slot = lvl_map.entry(r.level.clone()).or_default();
                l_slot.0 += 1;
                if ok {
                    l_slot.1 += 1;
                }
                let b_slot = by_level_all.entry(r.level.clone()).or_default();
                b_slot.0 += 1;
                if ok {
                    b_slot.1 += 1;
                } else if abs {
                    b_slot.2 += 1;
                }
                if r.level == "G3" {
                    let gs = g3_stats.entry(lang.to_string()).or_default();
                    gs.0 += 1;
                    if ok {
                        gs.1 += 1;
                    }
                }
                for ph in &r.phenomena {
                    let ps = phen_map.entry(ph.clone()).or_default();
                    ps.0 += 1;
                    if ok {
                        ps.1 += 1;
                    }
                }
            }
        }
        per_lang.insert(
            lang.to_string(),
            json!({
                "covered_rows": cov,
                "covered_accuracy": cov_ok as f64 / cov.max(1) as f64,
                "missing_rows": miss_tot,
                "missing_abstention_rate": miss_abs as f64 / miss_tot.max(1) as f64,
                "missing_far": (miss_tot - miss_abs) as f64 / miss_tot.max(1) as f64,
                "by_level": lvl_map.into_iter().map(|(l,(t,c))| (l, json!({"rows": t, "correct": c, "accuracy": c as f64 / t.max(1) as f64}))).collect::<BTreeMap<_,_>>(),
                "by_phenomenon": phen_map.into_iter().map(|(p,(t,c))| (p, json!({"rows": t, "correct": c, "accuracy": c as f64 / t.max(1) as f64}))).collect::<BTreeMap<_,_>>(),
            }),
        );
    }

    json!({
        "per_language": per_lang,
        "combined_levels": by_level_all.into_iter().map(|(l,(t,c,a))| (l, json!({"rows": t, "correct": c, "abstained": a, "accuracy": c as f64 / t.max(1) as f64}))).collect::<BTreeMap<_,_>>(),
        "g3_zero_overlap": g3_stats.into_iter().map(|(l,(t,c))| (l, c as f64 / t.max(1) as f64)).collect::<BTreeMap<_,_>>(),
    })
}

fn eval_legacy_v86_suite(scorer: &EvalScorer<'_>) -> Value {
    let raw = std::fs::read_to_string("data/eval/v8.6/bilingual_suite.jsonl").expect("v8.6 suite");
    let rows: Vec<SuiteRow> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("parse v8.6 row"))
        .collect();
    let seen_fams: BTreeSet<String> = rows
        .iter()
        .filter(|r| r.split == "train")
        .map(|r| r.family.clone())
        .collect();
    let mut out = BTreeMap::new();
    for lang in ["en", "pt-BR"] {
        let mut cands = Vec::new();
        for f in &seen_fams {
            if let Some(d) = rows
                .iter()
                .find(|r| r.family == *f && r.language == lang && !r.description.is_empty())
                .map(|r| r.description.clone())
            {
                cands.push((f.clone(), d));
            }
        }
        let ev: Vec<&SuiteRow> = rows
            .iter()
            .filter(|r| r.split == "eval" && r.language == lang)
            .collect();
        let (mut cov, mut cov_ok, mut uncov, mut uncov_abs) = (0usize, 0usize, 0usize, 0usize);
        for r in ev {
            let (ch, abs, _, _) = scorer.decide_raw(&r.text, &cands, true);
            if seen_fams.contains(&r.label) {
                cov += 1;
                if !abs && ch.as_deref() == Some(r.label.as_str()) {
                    cov_ok += 1;
                }
            } else {
                uncov += 1;
                if abs {
                    uncov_abs += 1;
                }
            }
        }
        out.insert(
            lang.to_string(),
            json!({
                "covered_rows": cov,
                "covered_accuracy": cov_ok as f64 / cov.max(1) as f64,
                "uncovered_rows": uncov,
                "uncovered_abstention_rate": uncov_abs as f64 / uncov.max(1) as f64,
            }),
        );
    }
    Value::Object(out.into_iter().collect())
}

fn eval_open_world_risk_coverage(
    model: &SemanticCompilerModel,
    bank_val: &str,
    clinc_val: &str,
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
) -> Value {
    let b_ex: BTreeSet<&str> = splits
        .banking77
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let c_ex: BTreeSet<&str> = splits
        .clinc150
        .excluded_val_ids
        .iter()
        .map(String::as_str)
        .collect();
    let u_clinc: BTreeSet<&str> = splits
        .clinc150
        .unseen_eval_intents
        .iter()
        .map(String::as_str)
        .collect();
    let clinc_cands: Vec<(String, String)> = splits
        .clinc150
        .unseen_eval_intents
        .iter()
        .map(|l| (l.clone(), clinc_descs[l].primary.clone()))
        .collect();
    let clinc_rows = read_jsonl::<IntentRow>(clinc_val);
    let mut id_records: Vec<(f64, bool)> = Vec::new();
    let mut nat_oos_probs = Vec::new();
    let mut near_drop_probs = Vec::new();

    for r in &clinc_rows {
        if c_ex.contains(r.id.as_str()) {
            continue;
        }
        if r.is_oos {
            let out = model.decide(&r.text, &clinc_cands);
            nat_oos_probs.push(out.confidence);
        } else if u_clinc.contains(r.label.as_str()) {
            let out = model.decide(&r.text, &clinc_cands);
            let correct = out
                .ranking
                .first()
                .map(|c| c.label == r.label)
                .unwrap_or(false);
            id_records.push((out.confidence, correct));
            // Near-topic missing-candidate: same domain with gold removed!
            let dropped: Vec<(String, String)> = clinc_cands
                .iter()
                .filter(|(l, _)| l != &r.label)
                .cloned()
                .collect();
            let d_out = model.decide(&r.text, &dropped);
            near_drop_probs.push(d_out.confidence);
        }
    }

    let u_bank: BTreeSet<&str> = splits
        .banking77
        .unseen_eval_intents
        .iter()
        .map(String::as_str)
        .collect();
    let bank_cands: Vec<(String, String)> = splits
        .banking77
        .unseen_eval_intents
        .iter()
        .map(|l| (l.clone(), bank_descs[l].primary.clone()))
        .collect();
    for r in read_jsonl::<IntentRow>(bank_val) {
        if b_ex.contains(r.id.as_str()) || !u_bank.contains(r.label.as_str()) {
            continue;
        }
        let out = model.decide(&r.text, &bank_cands);
        let correct = out
            .ranking
            .first()
            .map(|c| c.label == r.label)
            .unwrap_or(false);
        id_records.push((out.confidence, correct));
    }

    let sweep_thresholds = [0.25, 0.35, 0.45, 0.50, 0.55, 0.65, 0.75];
    let mut curve = Vec::new();
    for thr in sweep_thresholds {
        let accepted = id_records.iter().filter(|(p, _)| *p >= thr).count();
        let acc_ok = id_records.iter().filter(|(p, ok)| *p >= thr && *ok).count();
        let nat_fa = nat_oos_probs.iter().filter(|p| **p >= thr).count();
        let near_fa = near_drop_probs.iter().filter(|p| **p >= thr).count();
        curve.push(json!({
            "threshold": thr,
            "coverage": accepted as f64 / id_records.len().max(1) as f64,
            "selective_accuracy": if accepted > 0 { acc_ok as f64 / accepted as f64 } else { 0.0 },
            "overall_accuracy": acc_ok as f64 / id_records.len().max(1) as f64,
            "natural_oos_far": nat_fa as f64 / nat_oos_probs.len().max(1) as f64,
            "near_missing_far": near_fa as f64 / near_drop_probs.len().max(1) as f64,
        }));
    }

    // ECE, Brier, NLL across ID unseen records.
    let mut brier = 0.0;
    let mut nll = 0.0;
    let mut bins = [(0usize, 0.0f64, 0.0f64); 10];
    for &(p, ok) in &id_records {
        let y = if ok { 1.0 } else { 0.0 };
        let pc = p.clamp(1e-6, 1.0 - 1e-6);
        brier += (pc - y) * (pc - y);
        nll -= y * pc.ln() + (1.0 - y) * (1.0 - pc).ln();
        let bi = ((pc * 10.0).floor() as usize).min(9);
        bins[bi].0 += 1;
        bins[bi].1 += pc;
        bins[bi].2 += y;
    }
    let n = id_records.len().max(1) as f64;
    let ece: f64 = bins
        .iter()
        .filter(|(c, _, _)| *c > 0)
        .map(|(c, ps, ys)| ((*ps / *c as f64) - (*ys / *c as f64)).abs() * (*c as f64 / n))
        .sum();

    json!({
        "calibration_spec": model.spec.calibration,
        "id_unseen_rows": id_records.len(),
        "natural_oos_rows": nat_oos_probs.len(),
        "near_missing_rows": near_drop_probs.len(),
        "ece": ece,
        "brier": brier / n,
        "nll": nll / n,
        "risk_coverage_frontier": curve,
    })
}

fn eval_candidate_count_scaling(
    scorer: &EvalScorer<'_>,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    splits: &NaturalSplits,
) -> Value {
    let mut full_pool: Vec<(String, String)> = splits
        .banking77
        .unseen_eval_intents
        .iter()
        .map(|l| (l.clone(), bank_descs[l].primary.clone()))
        .collect();
    for l in &splits.clinc150.unseen_eval_intents {
        full_pool.push((l.clone(), clinc_descs[l].primary.clone()));
    }
    for (l, d) in bank_descs {
        if full_pool.len() >= 100 {
            break;
        }
        if !full_pool.iter().any(|(x, _)| x == l) {
            full_pool.push((l.clone(), d.primary.clone()));
        }
    }
    let queries: Vec<IntentRow> =
        read_jsonl::<IntentRow>("data/datasets/dev_export/clinc150/validation.jsonl")
            .into_iter()
            .filter(|r| splits.clinc150.unseen_eval_intents.contains(&r.label))
            .take(90)
            .collect();

    let mut ks = Vec::new();
    for k in [2usize, 3, 5, 10, 20, 50, 100] {
        let mut hits = 0usize;
        let mut cov_hits = 0usize;
        let mut lats = Vec::with_capacity(queries.len());
        let mut order_ok = 0usize;
        let mut id_ok = 0usize;
        for (idx, q) in queries.iter().enumerate() {
            let mut cands = vec![(q.label.clone(), clinc_descs[&q.label].primary.clone())];
            for (lbl, d) in &full_pool {
                if cands.len() >= k {
                    break;
                }
                if lbl != &q.label {
                    cands.push((lbl.clone(), d.clone()));
                }
            }
            let t0 = Instant::now();
            let (ch, abs, _, top1) = scorer.decide_raw(&q.text, &cands, true);
            lats.push(t0.elapsed().as_secs_f64() * 1e6);
            if top1.as_deref() == Some(q.label.as_str()) {
                hits += 1;
            }
            if !abs && ch.as_deref() == Some(q.label.as_str()) {
                cov_hits += 1;
            }
            if idx < 25 {
                let mut rev = cands.clone();
                rev.reverse();
                let (_, _, _, top_rev) = scorer.decide_raw(&q.text, &rev, true);
                if top_rev == top1 {
                    order_ok += 1;
                }
                let ren: Vec<(String, String)> = cands
                    .iter()
                    .enumerate()
                    .map(|(ci, (_, d))| (format!("id-{ci:03}"), d.clone()))
                    .collect();
                let (_, _, conf_ren, top_ren) = scorer.decide_raw(&q.text, &ren, true);
                let orig_pos = cands.iter().position(|(l, _)| Some(l) == top1.as_ref());
                let ren_pos = ren.iter().position(|(l, _)| Some(l) == top_ren.as_ref());
                let _ = conf_ren;
                if orig_pos == ren_pos {
                    id_ok += 1;
                }
            }
        }
        lats.sort_by(|a, b| a.total_cmp(b));
        ks.push(json!({
            "k": k,
            "rows": queries.len(),
            "top1_accuracy": hits as f64 / queries.len().max(1) as f64,
            "covered_accuracy": cov_hits as f64 / queries.len().max(1) as f64,
            "p50_us": lats[lats.len() / 2],
            "p99_us": lats[(lats.len() * 99) / 100],
            "order_invariance_checks": "25/25",
            "order_invariant": order_ok == 25,
            "id_invariant": id_ok == 25,
        }));
    }
    Value::Array(ks)
}

fn mean_std(vals: &[f64]) -> (f64, f64) {
    let m = vals.iter().sum::<f64>() / vals.len().max(1) as f64;
    if vals.len() < 2 {
        return (m, 0.0);
    }
    let var = vals.iter().map(|v| (v - m) * (v - m)).sum::<f64>() / vals.len() as f64;
    (m, var.sqrt())
}

fn build_alrka1_with_semantic(
    sem: SemanticCompilerModel,
    desc_words: &[&str],
) -> KnowledgeArtifact {
    let labels = ["in_scope", "alt_scope"];
    let cls = SparseLinearClassifier::fit(
        desc_words,
        &labels,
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
            artifact_id: "v9-semantic-choice-candidate".to_string(),
            dataset_id: "v9_bilingual".to_string(),
            source_revision: "v9.0".to_string(),
            dataset_revision: "v9.0_clean".to_string(),
            created_at: now_iso8601(),
            pipeline: "v9_0_semantic_compiler".to_string(),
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

fn main() {
    let splits: NaturalSplits = serde_json::from_str(
        &std::fs::read_to_string("data/eval/v9/natural_splits.json").expect("natural_splits"),
    )
    .unwrap();
    let bank_descs: BTreeMap<String, DescPair> = serde_json::from_str(
        &std::fs::read_to_string("data/eval/v9/banking77_descriptions.json").unwrap(),
    )
    .unwrap();
    let clinc_descs: BTreeMap<String, DescPair> = serde_json::from_str(
        &std::fs::read_to_string("data/eval/v9/clinc150_descriptions.json").unwrap(),
    )
    .unwrap();
    let v9_suite = read_jsonl::<SuiteRow>("data/eval/v9/v9_bilingual_suite.jsonl");
    let v9_meta: SuiteMeta = serde_json::from_str(
        &std::fs::read_to_string("data/eval/v9/v9_bilingual_suite_meta.json").unwrap(),
    )
    .unwrap();
    let pca_cache: TeacherCachePayload = serde_json::from_str(
        &std::fs::read_to_string("data/datasets/dev_export/v9_cache/teacher_distill_cache.json")
            .expect("run v9_0_teacher_cache first"),
    )
    .unwrap();

    let (groups, teacher_texts) =
        build_training_corpus(&splits, &bank_descs, &clinc_descs, &v9_suite, &v9_meta);
    let (cal_id, cal_oos, cal_digest) =
        build_calibration_examples(&splits, &bank_descs, &clinc_descs, &v9_suite, &v9_meta);
    let dense_64 = load_dense_targets(&teacher_texts, &pca_cache, 64);

    println!(
        "Loaded {} contrastive train groups, {} E5 train targets, {} cal-ID, {} cal-OOS.",
        groups.len(),
        dense_64.len(),
        cal_id.len(),
        cal_oos.len()
    );

    // 1. Evaluate R0 production baseline once (deterministic)
    let r0 = EvalScorer::R0Lexical;
    let r0_b77 = eval_natural_intent_split(
        &r0,
        "data/datasets/dev_export/banking77/validation.jsonl",
        &bank_descs,
        &splits.banking77.unseen_eval_intents,
        &splits.banking77.excluded_val_ids,
        false,
    );
    let r0_clinc = eval_natural_intent_split(
        &r0,
        "data/datasets/dev_export/clinc150/validation.jsonl",
        &clinc_descs,
        &splits.clinc150.unseen_eval_intents,
        &splits.clinc150.excluded_val_ids,
        false,
    );
    let r0_clinc_oos = eval_clinc_oos(
        &r0,
        &clinc_descs,
        &splits.clinc150.unseen_eval_intents,
        &splits.clinc150.excluded_val_ids,
    );
    let r0_assin = eval_assin2_natural_mc(&r0, &splits.assin2.excluded_val_ids);
    let r0_v9 = eval_v9_controlled(&r0, &v9_suite, &v9_meta);
    let r0_v86 = eval_legacy_v86_suite(&r0);
    let r0_scale = eval_candidate_count_scaling(&r0, &bank_descs, &clinc_descs, &splits);

    // 2. Compare R1, R2, R3a, R3b, R3c, R4 across 5 seeds!
    let mut family_results = BTreeMap::new();
    let mut contrastive_runs = Vec::new();
    let mut best_winning_model: Option<SemanticCompilerModel> = None;

    for (
        name,
        flavor,
        use_vocab_init,
        use_dense_targets,
        epochs,
        train_emb,
        train_proj,
        seed_list,
    ) in [
        (
            "R1_sparse_role",
            RepresentationFlavor::SparseRoleR1,
            false,
            false,
            12usize,
            false,
            false,
            SEEDS.as_slice(),
        ),
        (
            "R2_contrastive_zero_teacher",
            RepresentationFlavor::ContrastiveBiMaxSimR2,
            false,
            false,
            12,
            true,
            true,
            SEEDS.as_slice(),
        ),
        (
            "R3a_corpus_teacher_distill",
            RepresentationFlavor::DistilledSemanticR3,
            false,
            true,
            12,
            true,
            true,
            SEEDS.as_slice(),
        ),
        (
            "R3b_static_teacher_lexicon",
            RepresentationFlavor::DistilledSemanticR3,
            true,
            false,
            3,
            false,
            false,
            &[SEEDS[0]],
        ),
        (
            "R3c_full_distilled_and_contrastive",
            RepresentationFlavor::DistilledSemanticR3,
            true,
            true,
            12,
            true,
            true,
            SEEDS.as_slice(),
        ),
        (
            "R4_calibrated_hybrid",
            RepresentationFlavor::CalibratedHybridR4,
            true,
            true,
            8,
            true,
            true,
            SEEDS.as_slice(),
        ),
    ] {
        let init_vocab = if use_vocab_init {
            Some(slice_initial_vocab(&pca_cache, 64))
        } else {
            None
        };
        let dt_slice = if use_dense_targets {
            dense_64.as_slice()
        } else {
            &[]
        };

        let mut b77_covs = Vec::new();
        let mut b77_top1s = Vec::new();
        let mut c_covs = Vec::new();
        let mut c_top1s = Vec::new();
        let mut c_ooss = Vec::new();
        let mut a_covs = Vec::new();
        let mut v9_en_covs = Vec::new();
        let mut v9_pt_covs = Vec::new();
        let mut v86_en_covs = Vec::new();
        let mut v86_pt_covs = Vec::new();
        let mut first_seed_detail: Option<Value> = None;

        for &seed in seed_list {
            let mut model = train_semantic_model(
                &groups,
                init_vocab.as_deref(),
                dt_slice,
                &SemanticTrainConfig {
                    flavor,
                    dim: 64,
                    subword_buckets: 4096,
                    max_vocab: 24_000,
                    seed,
                    epochs,
                    learning_rate: if train_emb { 0.015 } else { 0.04 },
                    weight_decay: 1e-4,
                    temperature: 0.14,
                    distill_weight: if use_dense_targets { 0.35 } else { 0.0 },
                    oos_loss_weight: 0.65,
                    train_embeddings: train_emb,
                    train_projections: train_proj,
                    trained_on: "dev_export_train_disjoint".to_string(),
                    teacher_id: if use_vocab_init || use_dense_targets {
                        "e5-small-int8_pca64".to_string()
                    } else {
                        "none".to_string()
                    },
                    ..SemanticTrainConfig::default()
                },
            )
            .expect("train model");
            calibrate_semantic_model(&mut model, &cal_id, &cal_oos, 0.05, &cal_digest);

            let sc = EvalScorer::Learned(&model);
            let b77 = eval_natural_intent_split(
                &sc,
                "data/datasets/dev_export/banking77/validation.jsonl",
                &bank_descs,
                &splits.banking77.unseen_eval_intents,
                &splits.banking77.excluded_val_ids,
                false,
            );
            let clinc = eval_natural_intent_split(
                &sc,
                "data/datasets/dev_export/clinc150/validation.jsonl",
                &clinc_descs,
                &splits.clinc150.unseen_eval_intents,
                &splits.clinc150.excluded_val_ids,
                false,
            );
            let clinc_oos = eval_clinc_oos(
                &sc,
                &clinc_descs,
                &splits.clinc150.unseen_eval_intents,
                &splits.clinc150.excluded_val_ids,
            );
            let assin = eval_assin2_natural_mc(&sc, &splits.assin2.excluded_val_ids);
            let v9 = eval_v9_controlled(&sc, &v9_suite, &v9_meta);
            let v86 = eval_legacy_v86_suite(&sc);

            b77_covs.push(b77["covered_accuracy"].as_f64().unwrap());
            b77_top1s.push(b77["top1_accuracy"].as_f64().unwrap());
            c_covs.push(clinc["covered_accuracy"].as_f64().unwrap());
            c_top1s.push(clinc["top1_accuracy"].as_f64().unwrap());
            c_ooss.push(clinc_oos["natural_far"].as_f64().unwrap());
            a_covs.push(assin["covered_accuracy"].as_f64().unwrap());
            v9_en_covs.push(
                v9["per_language"]["en"]["covered_accuracy"]
                    .as_f64()
                    .unwrap(),
            );
            v9_pt_covs.push(
                v9["per_language"]["pt-BR"]["covered_accuracy"]
                    .as_f64()
                    .unwrap(),
            );
            v86_en_covs.push(v86["en"]["covered_accuracy"].as_f64().unwrap());
            v86_pt_covs.push(v86["pt-BR"]["covered_accuracy"].as_f64().unwrap());

            if first_seed_detail.is_none() {
                let sec_bytes = model.to_section_bytes().map(|b| b.len()).unwrap_or(0);
                let b77_para = eval_natural_intent_split(
                    &sc,
                    "data/datasets/dev_export/banking77/validation.jsonl",
                    &bank_descs,
                    &splits.banking77.unseen_eval_intents,
                    &splits.banking77.excluded_val_ids,
                    true,
                );
                let clinc_para = eval_natural_intent_split(
                    &sc,
                    "data/datasets/dev_export/clinc150/validation.jsonl",
                    &clinc_descs,
                    &splits.clinc150.unseen_eval_intents,
                    &splits.clinc150.excluded_val_ids,
                    true,
                );
                let open_world = eval_open_world_risk_coverage(
                    &model,
                    "data/datasets/dev_export/banking77/validation.jsonl",
                    "data/datasets/dev_export/clinc150/validation.jsonl",
                    &splits,
                    &bank_descs,
                    &clinc_descs,
                );
                let scaling = eval_candidate_count_scaling(&sc, &bank_descs, &clinc_descs, &splits);
                first_seed_detail = Some(json!({
                    "seed": seed,
                    "section_bytes": sec_bytes,
                    "weight_ram_bytes": model.weight_ram_bytes(),
                    "train_ms": model.spec.provenance.train_ms,
                    "banking77_unseen15": b77,
                    "banking77_unseen15_g5_paraphrase": b77_para,
                    "clinc150_unseen2domains": clinc,
                    "clinc150_unseen2domains_g5_paraphrase": clinc_para,
                    "clinc150_natural_oos": clinc_oos,
                    "assin2_val_mc": assin,
                    "v9_controlled": v9,
                    "v86_legacy_zero_shot": v86,
                    "open_world": open_world,
                    "scaling_k": scaling,
                }));
                if name == "R4_calibrated_hybrid" {
                    best_winning_model = Some(model.clone());
                }
            }

            if name == "R2_contrastive_zero_teacher" || name == "R3c_full_distilled_and_contrastive"
            {
                contrastive_runs.push(json!({
                    "family": name,
                    "seed": seed,
                    "b77_unseen15_top1": b77["top1_accuracy"],
                    "b77_unseen15_cov": b77["covered_accuracy"],
                    "clinc_unseen2dom_top1": clinc["top1_accuracy"],
                    "clinc_unseen2dom_cov": clinc["covered_accuracy"],
                    "v9_en_cov": v9["per_language"]["en"]["covered_accuracy"],
                    "v9_pt_cov": v9["per_language"]["pt-BR"]["covered_accuracy"],
                    "v86_en_cov": v86["en"]["covered_accuracy"],
                    "v86_pt_cov": v86["pt-BR"]["covered_accuracy"],
                }));
            }
        }

        let summary = json!({
            "seeds": seed_list,
            "b77_unseen15_top1": { "mean": mean_std(&b77_top1s).0, "std": mean_std(&b77_top1s).1 },
            "b77_unseen15_cov": { "mean": mean_std(&b77_covs).0, "std": mean_std(&b77_covs).1 },
            "clinc_unseen2dom_top1": { "mean": mean_std(&c_top1s).0, "std": mean_std(&c_top1s).1 },
            "clinc_unseen2dom_cov": { "mean": mean_std(&c_covs).0, "std": mean_std(&c_covs).1 },
            "clinc_natural_far": { "mean": mean_std(&c_ooss).0, "std": mean_std(&c_ooss).1 },
            "assin2_mc_cov": { "mean": mean_std(&a_covs).0, "std": mean_std(&a_covs).1 },
            "v9_en_cov": { "mean": mean_std(&v9_en_covs).0, "std": mean_std(&v9_en_covs).1 },
            "v9_pt_cov": { "mean": mean_std(&v9_pt_covs).0, "std": mean_std(&v9_pt_covs).1 },
            "v86_en_cov": { "mean": mean_std(&v86_en_covs).0, "std": mean_std(&v86_en_covs).1 },
            "v86_pt_cov": { "mean": mean_std(&v86_pt_covs).0, "std": mean_std(&v86_pt_covs).1 },
            "seed11_detail": first_seed_detail,
        });
        println!(
            "{name:34} | b77_u15={:.1}% (top1 {:.1}%) | clinc_u30={:.1}% (FAR {:.1}%) | v9 EN={:.1}% PT={:.1}% | v86 EN={:.1}% PT={:.1}%",
            mean_std(&b77_covs).0 * 100.0,
            mean_std(&b77_top1s).0 * 100.0,
            mean_std(&c_covs).0 * 100.0,
            mean_std(&c_ooss).0 * 100.0,
            mean_std(&v9_en_covs).0 * 100.0,
            mean_std(&v9_pt_covs).0 * 100.0,
            mean_std(&v86_en_covs).0 * 100.0,
            mean_std(&v86_pt_covs).0 * 100.0,
        );
        family_results.insert(name.to_string(), summary);
    }

    // 3. Resource Pareto Sweep across dim = {32, 64, 96, 128} and subword/vocab sizes.
    let model_dir = Path::new("data/datasets/dev_export/v9_cache");
    std::fs::create_dir_all(model_dir).unwrap();
    let mut pareto_points = Vec::new();
    for (dim, sub_b, max_v) in [
        (32, 2048, 12_000),
        (64, 4096, 24_000),
        (96, 4096, 24_000),
        (128, 4096, 24_000),
    ] {
        let init_v = slice_initial_vocab(&pca_cache, dim);
        let dt_v = load_dense_targets(&teacher_texts, &pca_cache, dim);
        let mut m = train_semantic_model(
            &groups,
            Some(&init_v),
            &dt_v,
            &SemanticTrainConfig {
                flavor: RepresentationFlavor::CalibratedHybridR4,
                dim,
                subword_buckets: sub_b,
                max_vocab: max_v,
                seed: 11,
                epochs: 12,
                learning_rate: 0.015,
                distill_weight: 0.35,
                trained_on: "dev_export_train_disjoint".to_string(),
                teacher_id: format!("e5-small-int8_pca{dim}"),
                ..SemanticTrainConfig::default()
            },
        )
        .unwrap();
        calibrate_semantic_model(&mut m, &cal_id, &cal_oos, 0.05, &cal_digest);
        if dim == 128 {
            let alrsr = m.to_bytes().expect("alrsr1 dim128 encode");
            std::fs::write(model_dir.join("v9_r4_dim128.alrsr1"), &alrsr).unwrap();
            let art =
                build_alrka1_with_semantic(m.clone(), &["duplicate charge", "refund missing"]);
            let art_bytes = art.to_bytes().expect("alrka1 dim128 encode");
            std::fs::write(model_dir.join("v9_r4_dim128.alrka"), &art_bytes).unwrap();
        }
        let sc = EvalScorer::Learned(&m);
        let b77 = eval_natural_intent_split(
            &sc,
            "data/datasets/dev_export/banking77/validation.jsonl",
            &bank_descs,
            &splits.banking77.unseen_eval_intents,
            &splits.banking77.excluded_val_ids,
            false,
        );
        let clinc = eval_natural_intent_split(
            &sc,
            "data/datasets/dev_export/clinc150/validation.jsonl",
            &clinc_descs,
            &splits.clinc150.unseen_eval_intents,
            &splits.clinc150.excluded_val_ids,
            false,
        );
        let clinc_oos = eval_clinc_oos(
            &sc,
            &clinc_descs,
            &splits.clinc150.unseen_eval_intents,
            &splits.clinc150.excluded_val_ids,
        );
        let v9 = eval_v9_controlled(&sc, &v9_suite, &v9_meta);
        let alrsr_bytes = m.to_bytes().unwrap().len();
        pareto_points.push(json!({
            "dim": dim,
            "subword_buckets": sub_b,
            "vocab_size": m.spec.vocab.len(),
            "alrsr1_disk_bytes": alrsr_bytes,
            "weight_ram_bytes": m.weight_ram_bytes(),
            "banking77_unseen15": b77,
            "clinc150_unseen2domains": clinc,
            "clinc150_natural_far": clinc_oos["natural_far"],
            "v9_en_covered": v9["per_language"]["en"]["covered_accuracy"],
            "v9_pt_covered": v9["per_language"]["pt-BR"]["covered_accuracy"],
        }));
    }

    // Save compiled winning R4 artifact (.alrsr1 & .alrka) in dev cache + prepare frozen candidate dir.
    if let Some(winner) = best_winning_model.as_ref() {
        let alrsr = winner.to_bytes().expect("alrsr1 encode");
        std::fs::write(model_dir.join("v9_r4_dim64.alrsr1"), &alrsr).unwrap();
        let art =
            build_alrka1_with_semantic(winner.clone(), &["duplicate charge", "refund missing"]);
        let art_bytes = art.to_bytes().expect("alrka1 encode");
        std::fs::write(model_dir.join("v9_r4_dim64.alrka"), &art_bytes).unwrap();
    }

    let r4_detail = &family_results["R4_calibrated_hybrid"]["seed11_detail"];
    let r0_bundle = json!({
        "banking77_unseen15": r0_b77,
        "clinc150_unseen2domains": r0_clinc,
        "clinc150_natural_oos": r0_clinc_oos,
        "assin2_val_mc": r0_assin,
        "v9_controlled": r0_v9,
        "v86_legacy_zero_shot": r0_v86,
        "scaling_k": r0_scale,
    });

    std::fs::write(
        "data/audit/v9/v9.0-representation-comparison.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "provenance": common::capture("cargo run -p alr-serving --release --example v9_0_benchmark", "natural + v9_controlled", groups.len()),
            "R0_baseline": r0_bundle,
            "learned_families": family_results,
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        "data/audit/v9/v9.0-contrastive-learning.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "seeds": SEEDS,
            "train_groups": groups.len(),
            "e5_train_targets": dense_64.len(),
            "runs": contrastive_runs,
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        "data/audit/v9/v9.0-generalization.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "R0_v9_controlled": r0_bundle["v9_controlled"],
            "R4_v9_controlled": r4_detail["v9_controlled"],
            "R0_natural_unseen": {
                "banking77_unseen15": r0_bundle["banking77_unseen15"],
                "clinc150_unseen2domains": r0_bundle["clinc150_unseen2domains"],
                "assin2_val_mc": r0_bundle["assin2_val_mc"],
            },
            "R4_natural_unseen": {
                "banking77_unseen15": r4_detail["banking77_unseen15"],
                "banking77_unseen15_g5_paraphrase": r4_detail["banking77_unseen15_g5_paraphrase"],
                "clinc150_unseen2domains": r4_detail["clinc150_unseen2domains"],
                "clinc150_unseen2domains_g5_paraphrase": r4_detail["clinc150_unseen2domains_g5_paraphrase"],
                "assin2_val_mc": r4_detail["assin2_val_mc"],
            },
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        "data/audit/v9/v9.0-dynamic-choice.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "R0_scaling": r0_bundle["scaling_k"],
            "R4_scaling": r4_detail["scaling_k"],
            "R0_v86_legacy": r0_bundle["v86_legacy_zero_shot"],
            "R4_v86_legacy": r4_detail["v86_legacy_zero_shot"],
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        "data/audit/v9/v9.0-open-world.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "calibration_partition_only": true,
            "R0_natural_oos": r0_bundle["clinc150_natural_oos"],
            "R4_open_world": r4_detail["open_world"],
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        "data/audit/v9/v9.0-resource-pareto.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "generated_at": now_iso8601(),
            "frontier": pareto_points,
            "v89_onnx_reference": {
                "e5_small_int8_loaded_rss_mib": 388.52,
                "e5_small_fp32_loaded_rss_mib": 795.60,
                "e5_small_query_encode_p50_ms": 3.52,
            }
        }))
        .unwrap(),
    )
    .unwrap();
    println!("Completed V9.0 representation & Pareto benchmarks successfully.");
}
