//! ALR V9.2 Comprehensive Training, Calibration-Locking, Scientific Ablation & Evaluation Runner.
//!
//! Stages:
//!   cargo run -p alr-serving --offline --release --example v9_2_benchmark -- --stage fit_and_lock
//!   cargo run -p alr-serving --offline --release --example v9_2_benchmark -- --stage eval_locked
//!
//! Strictly enforces train / head-fit / held-out-cal / dev-eval / untouched-eval isolation.
//! Never accesses `final_test`, `sealed_final`, or `data/datasets/raw/`.

#[path = "common/v9_data.rs"]
mod v9_data;

use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::intent_representation::fold_text;
use alr_models::knowledge_artifact::{
    sha256_hex, ArtifactOptions, Capability, ClassifierSection, FeatureSchema, KnowledgeArtifact,
    Prototype, Provenance, Quantization,
};
use alr_models::semantic_compiler::{
    ContrastiveGroup, DenseTeacherTarget, RepresentationFlavor, SemanticCompilerModel,
    SemanticTrainConfig, REPR_VERSION_V9_1, REPR_VERSION_V9_2,
};
use alr_models::semantic_v91::train_semantic_model_v91;
use alr_models::semantic_v92::{
    compute_calibration_metrics, evaluate_v92_with_details, fit_compact_reranker_v92,
    fit_factorized_heads_staged_v92, fit_router_v92, train_semantic_model_v92,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use v9_data::{
    collect_calibration_eval_views, collect_dev_eval_views, collect_staged_calibration_pools,
    rate_obj, read_json, read_jsonl, summarize_split_with_ranking, AssinRow, DescPair, IntentRow,
    NamedCand, NaturalSplits, SuiteMeta, SuiteRow,
};

#[derive(Debug, Deserialize)]
struct TeacherInit128 {
    pca_dim: usize,
    balanced_pca_explained_var: f64,
    vocab: Vec<String>,
    vocab_vecs_128: Vec<f32>,
}

#[derive(Debug, Deserialize)]
struct NliRow {
    entailment: f64,
    #[allow(dead_code)]
    neutral: f64,
    contradiction: f64,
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
struct V92SelectionLock {
    schema: u32,
    selected_candidate: String,
    selected_alrsr1_path: String,
    selected_alrsr1_sha256: String,
    selected_alrka_path: String,
    selected_alrka_sha256: String,
    selected_dim: usize,
    seed: u64,
    target_oos_far: f64,
    locked_app_threshold: f64,
    locked_corr_threshold: f64,
    locked_joint_threshold: f64,
    locked_min_margin: f64,
    heldout_app_ece: f64,
    heldout_corr_ece: f64,
    heldout_joint_ece: f64,
    heldout_joint_brier: f64,
    heldout_joint_nll: f64,
    cal_summary: BTreeMap<String, Value>,
    locked_at: String,
}

fn now_iso8601() -> String {
    let s = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("unix:{s}")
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

fn build_alrka1_v92(sem: SemanticCompilerModel, id_tag: &str) -> KnowledgeArtifact {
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
    let seed = sem.spec.provenance.seed;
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
            dataset_id: "v9_2_bilingual".to_string(),
            source_revision: "v9.2".to_string(),
            dataset_revision: "v9.2_clean".to_string(),
            created_at: now_iso8601(),
            pipeline: "v9_2_semantic_choice".to_string(),
            train_rows: 0,
            calibration_rows: 0,
            validation_rows: 0,
            seeds: vec![seed],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    )
}

struct V92CorpusBundle {
    groups: Vec<ContrastiveGroup>,
    stats: Value,
}

fn build_v92_training_corpus(
    splits: &NaturalSplits,
    bank_descs: &BTreeMap<String, DescPair>,
    clinc_descs: &BTreeMap<String, DescPair>,
    sup: &TrainSupervision,
) -> V92CorpusBundle {
    let mut groups = Vec::new();
    let mut b77_id_cnt = 0usize;
    let mut clinc_id_cnt = 0usize;
    let mut clinc_oos_cnt = 0usize;

    // 1. Banking77 train intents (expanded negative pool 14 candidates + E5 listwise KL)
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
        if *cnt >= 115 {
            continue;
        }
        *cnt += 1;
        b77_id_cnt += 1;
        let use_alt = (*cnt).is_multiple_of(3);
        let desc_of = |lbl: &str| -> String {
            let d = &bank_descs[lbl];
            if use_alt {
                d.paraphrase.clone()
            } else {
                d.primary.clone()
            }
        };

        let pos_i = sup
            .b77_train_intents
            .iter()
            .position(|l| l == &r.label)
            .unwrap_or(0);
        let mut neg_indices = Vec::new();
        let sims_opt = sup.b77_train_e5_sims.get(&r.id);
        if let Some(sims) = sims_opt {
            let mut order: Vec<(usize, f32)> = (0..sup.b77_train_intents.len())
                .filter(|&i| i != pos_i)
                .map(|i| (i, sims[i]))
                .collect();
            order.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, _) in order.into_iter().take(10) {
                neg_indices.push(i);
            }
            for step in [9usize, 19, 31] {
                let d_i = (pos_i + step + *cnt) % sup.b77_train_intents.len();
                if d_i != pos_i && !neg_indices.contains(&d_i) {
                    neg_indices.push(d_i);
                }
            }
        } else {
            for step in 1..=12 {
                neg_indices.push((pos_i + step * 3) % sup.b77_train_intents.len());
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
        let soft_p = (!raw_s.is_empty()).then(|| softmax_slice(&raw_s, 0.09));
        groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: soft_p,
        });
        if row_idx.is_multiple_of(5) && cands.len() > 5 {
            groups.push(ContrastiveGroup {
                query: r.text,
                candidate_descriptions: cands[1..].to_vec(),
                positive_index: None,
                teacher_probs: None,
            });
        }
    }

    // 2. CLINC150 train intents (expanded negative pool 14 candidates + E5 listwise KL)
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
            clinc_oos_cnt += 1;
            let offset = (oos_n * 7) % sup.clinc_train_intents.len();
            let negs: Vec<String> = (0..10)
                .map(|k| {
                    clinc_descs
                        [&sup.clinc_train_intents[(offset + k * 9) % sup.clinc_train_intents.len()]]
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
        let cnt = c_counts.entry(r.label.clone()).or_default();
        if *cnt >= 80 {
            continue;
        }
        *cnt += 1;
        clinc_id_cnt += 1;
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
            for (i, _) in order.into_iter().take(10) {
                neg_indices.push(i);
            }
            for step in [17usize, 37, 61] {
                let d_i = (pos_i + step + *cnt) % sup.clinc_train_intents.len();
                if d_i != pos_i && !neg_indices.contains(&d_i) {
                    neg_indices.push(d_i);
                }
            }
        } else {
            for step in [1usize, 3, 11, 19, 29, 41, 53, 67, 73, 83] {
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
        let soft_p = (!raw_s.is_empty()).then(|| softmax_slice(&raw_s, 0.09));
        groups.push(ContrastiveGroup {
            query: r.text.clone(),
            candidate_descriptions: cands.clone(),
            positive_index: Some(0),
            teacher_probs: soft_p,
        });
        if row_idx.is_multiple_of(5) && cands.len() > 5 {
            groups.push(ContrastiveGroup {
                query: r.text,
                candidate_descriptions: cands[1..].to_vec(),
                positive_index: None,
                teacher_probs: None,
            });
        }
    }

    // 3. ASSIN2 train ONLY, strictly excluding validation AND calibration premise/hypothesis overlaps!
    let mut assin_deny = BTreeSet::new();
    for path in [
        "data/datasets/dev_export/assin2/validation.jsonl",
        "data/datasets/dev_export/assin2/calibration.jsonl",
    ] {
        for r in read_jsonl::<AssinRow>(path) {
            assin_deny.insert(fold_text(r.premise.trim()));
            assin_deny.insert(fold_text(r.hypothesis.trim()));
        }
    }
    let assin_raw = read_jsonl::<AssinRow>("data/datasets/dev_export/assin2/train.jsonl");
    let assin_total = assin_raw.len();
    let assin_clean: Vec<AssinRow> = assin_raw
        .into_iter()
        .filter(|r| {
            !assin_deny.contains(&fold_text(r.premise.trim()))
                && !assin_deny.contains(&fold_text(r.hypothesis.trim()))
        })
        .collect();
    let assin_clean_cnt = assin_clean.len();
    let ent_rows: Vec<&AssinRow> = assin_clean
        .iter()
        .filter(|r| r.entailment == "entailment")
        .collect();
    let none_rows: Vec<&AssinRow> = assin_clean
        .iter()
        .filter(|r| r.entailment != "entailment")
        .collect();
    for (idx, r) in ent_rows.iter().enumerate() {
        let mut cands = vec![r.hypothesis.clone()];
        for k in 1..=5 {
            cands.push(
                none_rows[(idx * 7 + k * 13) % none_rows.len()]
                    .hypothesis
                    .clone(),
            );
        }
        let nli_w = sup
            .nli_pair_scores
            .get(&r.id)
            .map(|n| (n.entailment - n.contradiction).clamp(0.15, 0.95) as f32)
            .unwrap_or(0.65);
        groups.push(ContrastiveGroup {
            query: r.premise.clone(),
            candidate_descriptions: cands,
            positive_index: Some(0),
            teacher_probs: Some(vec![nli_w, 0.07, 0.07, 0.07, 0.07, 0.07]),
        });
    }
    for (neg_i, r) in none_rows.iter().take(650).enumerate() {
        let mut neg_cands = vec![r.hypothesis.clone()];
        for k in 1..=4 {
            neg_cands.push(
                none_rows[(neg_i * 11 + k * 19) % none_rows.len()]
                    .hypothesis
                    .clone(),
            );
        }
        groups.push(ContrastiveGroup {
            query: r.premise.clone(),
            candidate_descriptions: neg_cands,
            positive_index: None,
            teacher_probs: None,
        });
    }

    // 4. V9.0 + V9.1 + V9.2 controlled bilingual train splits ONLY.
    let mut bi_tr_cnt = 0usize;
    for (suite_p, meta_p) in [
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
        let rows: Vec<SuiteRow> = read_jsonl(suite_p);
        let meta: SuiteMeta = read_json(meta_p);
        let fams: Vec<String> = meta.train_families.keys().cloned().collect();
        for r in rows.iter().filter(|r| r.split == "train") {
            bi_tr_cnt += 1;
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
            let tp_same = sup.nli_pair_scores.get(&r.id).map(|n| {
                let mut p = vec![0.02f32; c_same.len()];
                p[0] = (0.62 + 0.32 * (n.entailment - n.contradiction).max(0.0)) as f32;
                let s: f32 = p.iter().sum();
                for x in &mut p {
                    *x /= s;
                }
                p
            });
            groups.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: c_same,
                positive_index: Some(0),
                teacher_probs: tp_same,
            });
            groups.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: c_alt,
                positive_index: Some(0),
                teacher_probs: None,
            });
            groups.push(ContrastiveGroup {
                query: r.text.clone(),
                candidate_descriptions: c_cross,
                positive_index: Some(0),
                teacher_probs: None,
            });
        }
    }

    V92CorpusBundle {
        stats: json!({
            "total_groups": groups.len(),
            "banking77_id_rows": b77_id_cnt,
            "clinc150_id_rows": clinc_id_cnt,
            "clinc150_oos_rows": clinc_oos_cnt,
            "assin2_train_total": assin_total,
            "assin2_train_clean_used": assin_clean_cnt,
            "assin2_train_excluded_overlap": assin_total.saturating_sub(assin_clean_cnt),
            "bilingual_train_rows": bi_tr_cnt,
        }),
        groups,
    }
}

fn train_and_calibrate_v92(
    groups: &[ContrastiveGroup],
    init: Option<&[(String, Vec<f32>)]>,
    dense: &[DenseTeacherTarget],
    cfg: SemanticTrainConfig,
    pools: &v9_data::StagedCalibrationPools,
    target_oos_far: f64,
    diag_ctx_v91: bool,
) -> SemanticCompilerModel {
    let mut model = if diag_ctx_v91 {
        train_semantic_model_v91(groups, init, dense, &cfg).expect("train diag ctx encoder")
    } else {
        train_semantic_model_v92(groups, init, dense, &cfg).expect("train V9.2 encoder")
    };
    model.spec.repr_version = REPR_VERSION_V9_2;
    fit_compact_reranker_v92(&mut model, &pools.fit_id, &pools.fit_oos, 5).expect("fit reranker");
    fit_router_v92(&mut model, &pools.fit_id).expect("fit router");
    fit_factorized_heads_staged_v92(
        &mut model,
        &pools.fit_id,
        &pools.fit_oos,
        &pools.cal_id,
        &pools.cal_oos,
        target_oos_far,
        "h5_factorized_rerank_router",
        true,
    )
    .expect("fit factorized heads");
    model
}

fn save_candidate(cache_dir: &Path, name: &str, m: &SemanticCompilerModel) -> (String, String) {
    let path = cache_dir.join(format!("{name}.alrsr1"));
    let bytes = m.to_bytes().expect("encode alrsr1");
    let sha = sha256_hex(&bytes);
    std::fs::write(&path, bytes).expect("write alrsr1");
    (path.to_string_lossy().replace('\\', "/"), sha)
}

fn load_candidate(cache_dir: &Path, name: &str) -> SemanticCompilerModel {
    let raw = std::fs::read(cache_dir.join(format!("{name}.alrsr1"))).expect("read cached alrsr1");
    SemanticCompilerModel::from_bytes(&raw).expect("decode cached alrsr1")
}

fn compute_cal_score_and_summary(
    m: &SemanticCompilerModel,
    cal_views: &BTreeMap<String, (Vec<v9_data::IdCase>, Vec<v9_data::OosCase>)>,
) -> (f64, BTreeMap<String, Value>) {
    let mut sum = BTreeMap::new();
    let mut total_cr = 0.0f64;
    let mut far_sum = 0.0f64;
    let mut cnt = 0usize;
    for (k, (ids, miss)) in cal_views {
        let s = summarize_split_with_ranking(k, Some(m), ids, miss);
        let cr = s["correct_resolution"]["rate"].as_f64().unwrap_or(0.0);
        let far = s["missing_far"]["rate"].as_f64().unwrap_or(0.0);
        total_cr += cr;
        far_sum += far;
        cnt += 1;
        sum.insert(k.clone(), s);
    }
    let avg_cr = total_cr / (cnt.max(1) as f64);
    let avg_far = far_sum / (cnt.max(1) as f64);
    let ece = m
        .spec
        .factorized_heads
        .as_ref()
        .map(|f| f.cal_joint_ece)
        .unwrap_or(0.0);
    let obj = avg_cr - 0.8 * avg_far - 0.3 * ece;
    (obj, sum)
}

fn measure_oov_rate(m: &SemanticCompilerModel, texts: &[String]) -> (usize, usize, f64) {
    let vocab_set: BTreeSet<&str> = m.spec.vocab.iter().map(String::as_str).collect();
    let mut tot = 0usize;
    let mut oov = 0usize;
    for t in texts {
        let ext = alr_models::semantic_compiler::extract_text_features_v92(t);
        for u in &ext.raw_units {
            tot += 1;
            if !vocab_set.contains(u.token.as_str()) && !vocab_set.contains(u.stem.as_str()) {
                oov += 1;
            }
        }
    }
    (oov, tot, (oov as f64) / (tot.max(1) as f64))
}

fn evaluate_pool_scaling(
    model: Option<&SemanticCompilerModel>,
    id_cases: &[v9_data::IdCase],
) -> Vec<Value> {
    let mut out = Vec::new();
    for k_lim in [2usize, 5, 15, 30, 75, 150] {
        let (mut top1, mut ok, mut acc, mut total) = (0usize, 0usize, 0usize, 0usize);
        let mut lats = Vec::new();
        for (idx, (q, base_cands, gold)) in id_cases.iter().take(120).enumerate() {
            let mut sub: Vec<NamedCand> = Vec::with_capacity(k_lim);
            if let Some(pos) = base_cands.iter().find(|(l, _)| l == gold) {
                sub.push(pos.clone());
            } else {
                continue;
            }
            for ci in 0..(k_lim - 1) {
                let c = &base_cands[(idx * 7 + ci) % base_cands.len()];
                let lbl = format!("cand_{ci}_{}", c.0);
                if c.0 != *gold {
                    sub.push((c.0.clone(), c.1.clone()));
                } else {
                    sub.push((
                        lbl,
                        format!("unrelated auxiliary option {ci} reference text"),
                    ));
                }
            }
            sub.truncate(k_lim);
            let t0 = Instant::now();
            let (ch, abs, _, _, ranking, _) = v9_data::rank_candidates_only(model, q, &sub);
            lats.push(t0.elapsed().as_secs_f64() * 1e6);
            total += 1;
            if ranking.first().map(String::as_str) == Some(gold.as_str()) {
                top1 += 1;
            }
            if !abs {
                acc += 1;
                if ch.as_deref() == Some(gold.as_str()) {
                    ok += 1;
                }
            }
        }
        lats.sort_by(|a, b| a.total_cmp(b));
        out.push(json!({
            "k": k_lim,
            "cases": total,
            "top1": rate_obj(top1, total),
            "coverage": rate_obj(acc, total),
            "selective_accuracy": rate_obj(ok, acc),
            "correct_resolution": rate_obj(ok, total),
            "latency_us_p50": lats.get(lats.len() / 2).copied().unwrap_or(0.0),
        }));
    }
    out
}

fn paired_routing_transitions(
    base_m: &SemanticCompilerModel,
    routed_m: &SemanticCompilerModel,
    id_cases: &[v9_data::IdCase],
) -> Value {
    let mut to_correct = 0usize;
    let mut to_incorrect = 0usize;
    let mut to_abstained = 0usize;
    let mut same_correct = 0usize;
    let mut route_changed_choice = 0usize;
    for (q, cands, gold) in id_cases {
        let b = base_m.decide(q, cands);
        let r = routed_m.decide(q, cands);
        let b_ok = b.choice.as_deref() == Some(gold.as_str());
        let r_ok = r.choice.as_deref() == Some(gold.as_str());
        if b.choice != r.choice {
            route_changed_choice += 1;
        }
        if b_ok && r_ok {
            same_correct += 1;
        } else if !b_ok && r_ok {
            to_correct += 1;
        } else if r.abstained && !b.abstained {
            to_abstained += 1;
        } else if !r.abstained && !r_ok && (b_ok || b.abstained) {
            to_incorrect += 1;
        }
    }
    json!({
        "cases": id_cases.len(),
        "changed_decision": route_changed_choice,
        "stayed_correct": same_correct,
        "transition_to_correct": to_correct,
        "transition_to_incorrect": to_incorrect,
        "transition_to_abstained": to_abstained,
        "net_correct_gain": (to_correct as isize) - (to_incorrect as isize),
    })
}

fn main() {
    let t0 = Instant::now();
    let args: Vec<String> = std::env::args().collect();
    let stage = args
        .windows(2)
        .find(|w| w[0] == "--stage")
        .map(|w| w[1].as_str())
        .unwrap_or("fit_and_lock");
    assert!(
        matches!(stage, "fit_and_lock" | "recalibrate_cached" | "eval_locked"),
        "expected --stage fit_and_lock | recalibrate_cached | eval_locked"
    );

    let splits: NaturalSplits = read_json("data/eval/v9/natural_splits.json");
    let bank_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/banking77_descriptions.json");
    let clinc_descs: BTreeMap<String, DescPair> =
        read_json("data/eval/v9/clinc150_descriptions.json");

    let cache_dir = Path::new("data/datasets/dev_export/v9_2_cache");
    std::fs::create_dir_all(cache_dir).expect("mkdir v9_2_cache");
    std::fs::create_dir_all("data/audit/v9").expect("mkdir audit/v9");

    let init128: TeacherInit128 =
        read_json("data/datasets/dev_export/v9_2_cache/v9_2_teacher_init_128.json");
    let sup: TrainSupervision =
        read_json("data/datasets/dev_export/v9_2_cache/v9_2_train_supervision.json");
    let pools = collect_staged_calibration_pools(&splits, &bank_descs, &clinc_descs, true);
    let target_oos_far = 0.06f64;

    if stage == "fit_and_lock" || stage == "recalibrate_cached" {
        let corpus = build_v92_training_corpus(&splits, &bank_descs, &clinc_descs, &sup);
        println!(
            "V9.2 clean train corpus: {} groups; staged cal pools: fit_id={}, fit_oos={}, cal_id={}, cal_oos={}",
            corpus.groups.len(),
            pools.fit_id.len(),
            pools.fit_oos.len(),
            pools.cal_id.len(),
            pools.cal_oos.len()
        );

        let recalibrate_only = |mut m: SemanticCompilerModel| -> SemanticCompilerModel {
            m.spec.repr_version = REPR_VERSION_V9_2;
            m.spec.reranker = None;
            m.spec.router = None;
            m.spec.factorized_heads = None;
            fit_compact_reranker_v92(&mut m, &pools.fit_id, &pools.fit_oos, 5)
                .expect("refit reranker");
            fit_router_v92(&mut m, &pools.fit_id).expect("refit router");
            fit_factorized_heads_staged_v92(
                &mut m,
                &pools.fit_id,
                &pools.fit_oos,
                &pools.cal_id,
                &pools.cal_oos,
                target_oos_far,
                "h5_factorized_rerank_router",
                true,
            )
            .expect("refit factorized heads");
            m
        };

        let (
            m96_s11,
            m96_s23,
            m96_s37,
            m96_s51,
            m96_s71,
            m96_noctx,
            m96_diag,
            m32_s11,
            m64_s11,
            m128_s11,
        ) = if stage == "recalibrate_cached" {
            println!("Recalibrating cached V9.2 encoders (staged fit/cal only)...");
            std::thread::scope(|sc| {
                let t1 = sc
                    .spawn(|| recalibrate_only(load_candidate(cache_dir, "v9_2_c9_dim96_seed11")));
                let t2 = sc
                    .spawn(|| recalibrate_only(load_candidate(cache_dir, "v9_2_c9_dim96_seed23")));
                let t3 = sc
                    .spawn(|| recalibrate_only(load_candidate(cache_dir, "v9_2_c9_dim96_seed37")));
                let t4 = sc
                    .spawn(|| recalibrate_only(load_candidate(cache_dir, "v9_2_c9_dim96_seed51")));
                let t5 = sc
                    .spawn(|| recalibrate_only(load_candidate(cache_dir, "v9_2_c9_dim96_seed71")));
                let t6 = sc.spawn(|| {
                    recalibrate_only(load_candidate(cache_dir, "v9_2_c5_noctx_dim96_seed11"))
                });
                let t7 = sc.spawn(|| {
                    recalibrate_only(load_candidate(cache_dir, "v9_2_diagctx_dim96_seed11"))
                });
                let t8 = sc.spawn(|| {
                    recalibrate_only(load_candidate(cache_dir, "v9_2_pareto_dim32_seed11"))
                });
                let t9 = sc
                    .spawn(|| recalibrate_only(load_candidate(cache_dir, "v9_2_c7_dim64_seed11")));
                let t10 = sc.spawn(|| {
                    recalibrate_only(load_candidate(cache_dir, "v9_2_pareto_dim128_seed11"))
                });
                (
                    t1.join().unwrap(),
                    t2.join().unwrap(),
                    t3.join().unwrap(),
                    t4.join().unwrap(),
                    t5.join().unwrap(),
                    t6.join().unwrap(),
                    t7.join().unwrap(),
                    t8.join().unwrap(),
                    t9.join().unwrap(),
                    t10.join().unwrap(),
                )
            })
        } else {
            let init32 = slice_initial_vocab(&init128, 32);
            let dt32 = dense_targets_for_dim(&sup, 32);
            let init64 = slice_initial_vocab(&init128, 64);
            let dt64 = dense_targets_for_dim(&sup, 64);
            let init96 = slice_initial_vocab(&init128, 96);
            let dt96 = dense_targets_for_dim(&sup, 96);
            let init128_v = slice_initial_vocab(&init128, 128);
            let dt128 = dense_targets_for_dim(&sup, 128);

            let mk_cfg =
                |dim: usize, seed: u64, ctx: bool, repr_ver: u32, tag: &str| SemanticTrainConfig {
                    flavor: RepresentationFlavor::DistilledContextualV91,
                    dim,
                    subword_buckets: 12_288,
                    max_vocab: 56_000,
                    seed,
                    epochs: 9,
                    learning_rate: 0.016,
                    weight_decay: 1e-4,
                    temperature: 0.12,
                    distill_weight: 0.38,
                    oos_loss_weight: 0.65,
                    train_embeddings: true,
                    train_projections: true,
                    trained_on: format!("v9_2_clean_{tag}"),
                    teacher_id: "e5-small+minilmv2-l6-mnli".to_string(),
                    repr_version: repr_ver,
                    enable_contextual: ctx,
                    enable_fusion: true,
                    teacher_kl_weight: 0.50,
                };

            // Wave 1: Primary C9 seeds & contextual ablations (in parallel)
            println!("Training Wave 1: primary C9 seeds [11, 23, 37] + no-ctx + diag-ctx...");
            let (m96_s11, m96_s23, m96_s37, m96_noctx, m96_diag) = std::thread::scope(|sc| {
                let t1 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init96),
                        &dt96,
                        mk_cfg(96, 11, true, REPR_VERSION_V9_2, "c9"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                let t2 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init96),
                        &dt96,
                        mk_cfg(96, 23, true, REPR_VERSION_V9_2, "c9"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                let t3 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init96),
                        &dt96,
                        mk_cfg(96, 37, true, REPR_VERSION_V9_2, "c9"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                let t4 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init96),
                        &dt96,
                        mk_cfg(96, 11, false, REPR_VERSION_V9_2, "c5_noctx"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                let t5 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init96),
                        &dt96,
                        mk_cfg(96, 11, true, REPR_VERSION_V9_1, "diagctx"),
                        &pools,
                        target_oos_far,
                        true,
                    )
                });
                (
                    t1.join().unwrap(),
                    t2.join().unwrap(),
                    t3.join().unwrap(),
                    t4.join().unwrap(),
                    t5.join().unwrap(),
                )
            });

            // Wave 2: Additional C9 seeds [51, 71] + Pareto dims [32, 64, 128] (in parallel)
            println!("Training Wave 2: seeds [51, 71] + Pareto dims [32, 64, 128]...");
            let (m96_s51, m96_s71, m32_s11, m64_s11, m128_s11) = std::thread::scope(|sc| {
                let t1 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init96),
                        &dt96,
                        mk_cfg(96, 51, true, REPR_VERSION_V9_2, "c9"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                let t2 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init96),
                        &dt96,
                        mk_cfg(96, 71, true, REPR_VERSION_V9_2, "c9"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                let t3 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init32),
                        &dt32,
                        mk_cfg(32, 11, true, REPR_VERSION_V9_2, "dim32"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                let t4 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init64),
                        &dt64,
                        mk_cfg(64, 11, true, REPR_VERSION_V9_2, "dim64"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                let t5 = sc.spawn(|| {
                    train_and_calibrate_v92(
                        &corpus.groups,
                        Some(&init128_v),
                        &dt128,
                        mk_cfg(128, 11, true, REPR_VERSION_V9_2, "dim128"),
                        &pools,
                        target_oos_far,
                        false,
                    )
                });
                (
                    t1.join().unwrap(),
                    t2.join().unwrap(),
                    t3.join().unwrap(),
                    t4.join().unwrap(),
                    t5.join().unwrap(),
                )
            });
            (
                m96_s11, m96_s23, m96_s37, m96_s51, m96_s71, m96_noctx, m96_diag, m32_s11, m64_s11,
                m128_s11,
            )
        };

        save_candidate(cache_dir, "v9_2_c9_dim96_seed11", &m96_s11);
        save_candidate(cache_dir, "v9_2_c9_dim96_seed23", &m96_s23);
        save_candidate(cache_dir, "v9_2_c9_dim96_seed37", &m96_s37);
        save_candidate(cache_dir, "v9_2_c9_dim96_seed51", &m96_s51);
        save_candidate(cache_dir, "v9_2_c9_dim96_seed71", &m96_s71);
        save_candidate(cache_dir, "v9_2_c5_noctx_dim96_seed11", &m96_noctx);
        save_candidate(cache_dir, "v9_2_diagctx_dim96_seed11", &m96_diag);
        save_candidate(cache_dir, "v9_2_pareto_dim32_seed11", &m32_s11);
        save_candidate(cache_dir, "v9_2_c7_dim64_seed11", &m64_s11);
        save_candidate(cache_dir, "v9_2_pareto_dim128_seed11", &m128_s11);

        // Build C3 (S7 + App only), C4 (S7 + App + Corr), C6 (C9 no rerank), C8 (C9 no router) cleanly on cal!
        let s7_bytes = std::fs::read("models/frozen/v9.1/candidates/v9_1_s7_dim64.alrsr1").unwrap();
        let s7_base = SemanticCompilerModel::from_bytes(&s7_bytes).unwrap();
        let mut m_c3 = s7_base.clone();
        m_c3.spec.repr_version = REPR_VERSION_V9_2;
        fit_factorized_heads_staged_v92(
            &mut m_c3,
            &pools.fit_id,
            &pools.fit_oos,
            &pools.cal_id,
            &pools.cal_oos,
            target_oos_far,
            "h1_app_only",
            true,
        )
        .unwrap();
        save_candidate(cache_dir, "v9_2_c3_s7_apponly", &m_c3);

        let mut m_c4 = s7_base;
        m_c4.spec.repr_version = REPR_VERSION_V9_2;
        fit_factorized_heads_staged_v92(
            &mut m_c4,
            &pools.fit_id,
            &pools.fit_oos,
            &pools.cal_id,
            &pools.cal_oos,
            target_oos_far,
            "h3_factorized",
            true,
        )
        .unwrap();
        save_candidate(cache_dir, "v9_2_c4_s7_factorized", &m_c4);

        let mut m_c6 = m96_s11.clone();
        m_c6.spec.reranker = None;
        m_c6.spec.router = None;
        fit_factorized_heads_staged_v92(
            &mut m_c6,
            &pools.fit_id,
            &pools.fit_oos,
            &pools.cal_id,
            &pools.cal_oos,
            target_oos_far,
            "h3_factorized",
            true,
        )
        .unwrap();
        save_candidate(cache_dir, "v9_2_c6_dim96_norerank", &m_c6);

        let mut m_c8 = m96_s11.clone();
        m_c8.spec.router = None;
        fit_factorized_heads_staged_v92(
            &mut m_c8,
            &pools.fit_id,
            &pools.fit_oos,
            &pools.cal_id,
            &pools.cal_oos,
            target_oos_far,
            "h4_factorized_rerank",
            true,
        )
        .unwrap();
        save_candidate(cache_dir, "v9_2_c8_dim96_norouter", &m_c8);

        // Pre-train K=2, 3, 10 reranker ablations for reranking report
        for rk_k in [2usize, 3, 10] {
            let mut mr = m96_s11.clone();
            mr.spec.router = None;
            fit_compact_reranker_v92(&mut mr, &pools.fit_id, &pools.fit_oos, rk_k).unwrap();
            fit_router_v92(&mut mr, &pools.fit_id).unwrap();
            fit_factorized_heads_staged_v92(
                &mut mr,
                &pools.fit_id,
                &pools.fit_oos,
                &pools.cal_id,
                &pools.cal_oos,
                target_oos_far,
                "h5_factorized_rerank_router",
                true,
            )
            .unwrap();
            save_candidate(cache_dir, &format!("v9_2_c9_dim96_rk{rk_k}"), &mr);
        }

        // Compare Pareto candidate dimensions strictly on CAL before locking!
        let cal_views = collect_calibration_eval_views(&splits, &bank_descs, &clinc_descs);
        let (_, sum64) = compute_cal_score_and_summary(&m64_s11, &cal_views);
        let (sc96, sum96) = compute_cal_score_and_summary(&m96_s11, &cal_views);
        let (sc128, sum128) = compute_cal_score_and_summary(&m128_s11, &cal_views);
        let (win_name, win_m, win_dim, win_cal_sum) = if sc128 > sc96 + 0.015 {
            (
                "v9_2_pareto_dim128_seed11",
                m128_s11.clone(),
                128usize,
                sum128,
            )
        } else {
            ("v9_2_c9_dim96_seed11", m96_s11.clone(), 96usize, sum96)
        };
        let _ = sum64;
        let (win_sr_path, win_sr_sha) = save_candidate(cache_dir, "v9_2_winner", &win_m);
        let win_ka = build_alrka1_v92(win_m.clone(), &format!("v9-2-{win_name}"));
        let win_ka_bytes = win_ka.to_bytes().expect("encode winner alrka");
        let win_ka_sha = sha256_hex(&win_ka_bytes);
        let win_ka_path = cache_dir.join("v9_2_winner.alrka");
        std::fs::write(&win_ka_path, win_ka_bytes).expect("write winner alrka");

        let fh = win_m.spec.factorized_heads.as_ref().unwrap();
        let lock = V92SelectionLock {
            schema: 1,
            selected_candidate: win_name.to_string(),
            selected_alrsr1_path: win_sr_path,
            selected_alrsr1_sha256: win_sr_sha,
            selected_alrka_path: win_ka_path.to_string_lossy().replace('\\', "/"),
            selected_alrka_sha256: win_ka_sha,
            selected_dim: win_dim,
            seed: win_m.spec.provenance.seed,
            target_oos_far,
            locked_app_threshold: fh.app_threshold,
            locked_corr_threshold: fh.corr_threshold,
            locked_joint_threshold: fh.joint_threshold,
            locked_min_margin: fh.min_sem_margin,
            heldout_app_ece: fh.cal_app_ece,
            heldout_corr_ece: fh.cal_corr_ece,
            heldout_joint_ece: fh.cal_joint_ece,
            heldout_joint_brier: fh.cal_joint_brier,
            heldout_joint_nll: fh.cal_joint_nll,
            cal_summary: win_cal_sum,
            locked_at: now_iso8601(),
        };
        std::fs::write(
            cache_dir.join("selection.json"),
            serde_json::to_string_pretty(&lock).unwrap(),
        )
        .unwrap();

        let teach_prov: Value =
            read_json("data/datasets/dev_export/v9_2_cache/leakage_provenance.json");
        let leak_audit = json!({
            "schema_version": 1,
            "train_corpus_stats": corpus.stats,
            "teacher_extraction_provenance": teach_prov,
            "staged_cal_pools": {
                "fit_id": pools.fit_id.len(),
                "fit_oos": pools.fit_oos.len(),
                "cal_id": pools.cal_id.len(),
                "cal_oos": pools.cal_oos.len(),
                "assin2_cal_total": pools.assin2_cal_total,
                "assin2_cal_clean_used": pools.assin2_cal_clean,
                "assin2_cal_excluded_val_overlap": pools.assin2_cal_excluded_overlap,
            },
            "eval_splits_accessed_in_fit": false,
            "final_test_or_sealed_accessed": false,
        });
        std::fs::write(
            "data/audit/v9/v9.2-leakage-audit.json",
            serde_json::to_string_pretty(&leak_audit).unwrap(),
        )
        .unwrap();

        println!(
            "LOCKED selection.json -> {win_name} (dim={win_dim}, sha={:.16}, app_th={:.2}, corr_th={:.2}, joint_th={:.2}, cal_joint_ece={:.4}) in {:.1}s",
            lock.selected_alrsr1_sha256, lock.locked_app_threshold, lock.locked_corr_threshold, lock.locked_joint_threshold, lock.heldout_joint_ece, t0.elapsed().as_secs_f64()
        );
        return;
    }

    // =========================================================================
    // STAGE 2: eval_locked (strictly read-only loading & verification)
    // =========================================================================
    let lock: V92SelectionLock = read_json("data/datasets/dev_export/v9_2_cache/selection.json");
    let win_raw = std::fs::read(&lock.selected_alrsr1_path).expect("read locked winner");
    assert_eq!(
        sha256_hex(&win_raw),
        lock.selected_alrsr1_sha256,
        "locked winner sha mismatch"
    );
    let win_m = SemanticCompilerModel::from_bytes(&win_raw).expect("decode locked winner");

    let c1_raw = std::fs::read("models/frozen/v9.0/candidates/v9_r4_dim64.alrsr1").unwrap();
    let c1_m = SemanticCompilerModel::from_bytes(&c1_raw).unwrap();
    let c2_raw = std::fs::read("models/frozen/v9.1/candidates/v9_1_s7_dim64.alrsr1").unwrap();
    let c2_m = SemanticCompilerModel::from_bytes(&c2_raw).unwrap();

    let c3_m = load_candidate(cache_dir, "v9_2_c3_s7_apponly");
    let c4_m = load_candidate(cache_dir, "v9_2_c4_s7_factorized");
    let c5_m = load_candidate(cache_dir, "v9_2_c5_noctx_dim96_seed11");
    let m_diag = load_candidate(cache_dir, "v9_2_diagctx_dim96_seed11");
    let c6_m = load_candidate(cache_dir, "v9_2_c6_dim96_norerank");
    let c7_m = load_candidate(cache_dir, "v9_2_c7_dim64_seed11");
    let c8_m = load_candidate(cache_dir, "v9_2_c8_dim96_norouter");
    let c9_s11 = load_candidate(cache_dir, "v9_2_c9_dim96_seed11");
    let c9_s23 = load_candidate(cache_dir, "v9_2_c9_dim96_seed23");
    let c9_s37 = load_candidate(cache_dir, "v9_2_c9_dim96_seed37");
    let c9_s51 = load_candidate(cache_dir, "v9_2_c9_dim96_seed51");
    let c9_s71 = load_candidate(cache_dir, "v9_2_c9_dim96_seed71");
    let m_dim32 = load_candidate(cache_dir, "v9_2_pareto_dim32_seed11");
    let m_dim128 = load_candidate(cache_dir, "v9_2_pareto_dim128_seed11");
    let rk2 = load_candidate(cache_dir, "v9_2_c9_dim96_rk2");
    let rk3 = load_candidate(cache_dir, "v9_2_c9_dim96_rk3");
    let rk10 = load_candidate(cache_dir, "v9_2_c9_dim96_rk10");

    let (views, detailed_bi, assin_miss_rows) =
        collect_dev_eval_views(&splits, &bank_descs, &clinc_descs);
    let eval_splits = [
        "banking77",
        "banking77_paraphrase",
        "clinc150",
        "clinc150_paraphrase",
        "clinc150_natural_oos",
        "assin2",
        "legacy_en",
        "legacy_pt-BR",
        "v9_controlled_en",
        "v9_controlled_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
        "v91_bilingual_en_dropped",
        "v91_bilingual_pt-BR_dropped",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
        "v92_untouched_en_dropped",
        "v92_untouched_pt-BR_dropped",
    ];

    let eval_model = |label: &str, m_opt: Option<&SemanticCompilerModel>| -> Value {
        let mut sp_map = serde_json::Map::new();
        for sp in eval_splits {
            if let Some((ids, miss)) = views.get(sp) {
                sp_map.insert(
                    sp.to_string(),
                    summarize_split_with_ranking(sp, m_opt, ids, miss),
                );
            }
        }
        println!(
            "[{label}] B77 CR={:.2}% Top1={:.2}% Cov={:.2}% Sel={:.2}% mFAR={:.2}% | CLINC CR={:.2}% Top1={:.2}% OOS_FAR={:.2}% | ASSIN2 mFAR={:.2}% | V91_PT CR={:.2}% | V92_EN CR={:.2}% PT CR={:.2}%",
            sp_map["banking77"]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["banking77"]["top1"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["banking77"]["coverage"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["banking77"]["selective_accuracy"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["banking77"]["missing_far"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["clinc150"]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["clinc150"]["top1"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["clinc150_natural_oos"]["missing_far"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["assin2"]["missing_far"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["v91_bilingual_pt-BR"]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["v92_untouched_en"]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
            sp_map["v92_untouched_pt-BR"]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0) * 100.0,
        );
        json!({ "system": label, "splits": Value::Object(sp_map) })
    };

    // 1. C0..C9 Unified Comparison Matrix
    let matrix = vec![
        eval_model("C0_R0_lexical", None),
        eval_model("C1_V9.0_R4_dim64_frozen", Some(&c1_m)),
        eval_model("C2_V9.1_S7_dim64_frozen", Some(&c2_m)),
        eval_model("C3_V9.1_enc_app_only", Some(&c3_m)),
        eval_model("C4_V9.1_enc_factorized_app_corr", Some(&c4_m)),
        eval_model("C5_V9.2_dim96_no_contextual", Some(&c5_m)),
        eval_model("C6_V9.2_dim96_no_reranker", Some(&c6_m)),
        eval_model("C7_V9.2_dim64_matched_resources", Some(&c7_m)),
        eval_model("C8_V9.2_dim96_no_router", Some(&c8_m)),
        eval_model("C9_V9.2_full_locked", Some(&win_m)),
    ];

    // 2. Multi-seed Stability for C9 (5 seeds: 11, 23, 37, 51, 71)
    let seed_evals = [
        eval_model("seed_11", Some(&c9_s11)),
        eval_model("seed_23", Some(&c9_s23)),
        eval_model("seed_37", Some(&c9_s37)),
        eval_model("seed_51", Some(&c9_s51)),
        eval_model("seed_71", Some(&c9_s71)),
    ];
    let seed_stats = |sp: &str, metric: &str| -> Value {
        let vals: Vec<f64> = seed_evals
            .iter()
            .filter_map(|e| e["splits"][sp][metric]["rate"].as_f64())
            .collect();
        let mean = vals.iter().sum::<f64>() / (vals.len().max(1) as f64);
        let var = vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (vals.len().max(1) as f64);
        json!({ "values": vals, "mean": mean, "std": var.sqrt() })
    };

    // 3. Contextual Representation Comparison (`no_ctx` vs `diag_ctx` vs `asymmetric_matrix_ctx`)
    let ctx_diag_res = eval_model("diag_ctx_dim96", Some(&m_diag));
    let ctx_report = json!({
        "schema_version": 1,
        "comparisons": [
            matrix[5].clone(),
            ctx_diag_res,
            matrix[9].clone(),
        ],
    });
    std::fs::write(
        "data/audit/v9/v9.2-contextual-representation.json",
        serde_json::to_string_pretty(&ctx_report).unwrap(),
    )
    .unwrap();

    // 4. Reranking K=none, 2, 3, 5, 10 Report
    let rerank_report = json!({
        "schema_version": 1,
        "none": matrix[6].clone(),
        "top_k_2": eval_model("rerank_top_2", Some(&rk2)),
        "top_k_3": eval_model("rerank_top_3", Some(&rk3)),
        "top_k_5_default": matrix[9].clone(),
        "top_k_10": eval_model("rerank_top_10", Some(&rk10)),
    });
    std::fs::write(
        "data/audit/v9/v9.2-reranking.json",
        serde_json::to_string_pretty(&rerank_report).unwrap(),
    )
    .unwrap();

    // 5. Routing Report + Paired Transitions (C8 vs C9)
    let mut transitions = BTreeMap::new();
    for sp in [
        "banking77",
        "banking77_paraphrase",
        "clinc150",
        "legacy_en",
        "legacy_pt-BR",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ] {
        if let Some((ids, _)) = views.get(sp) {
            transitions.insert(
                sp.to_string(),
                paired_routing_transitions(&c8_m, &win_m, ids),
            );
        }
    }
    let route_report = json!({
        "schema_version": 1,
        "no_router_C8": matrix[8].clone(),
        "with_router_C9": matrix[9].clone(),
        "paired_transitions": transitions,
    });
    std::fs::write(
        "data/audit/v9/v9.2-routing.json",
        serde_json::to_string_pretty(&route_report).unwrap(),
    )
    .unwrap();

    // 6. Legacy Retention Report
    let leg_report = json!({
        "schema_version": 1,
        "C0_R0": { "legacy_en": matrix[0]["splits"]["legacy_en"], "legacy_pt-BR": matrix[0]["splits"]["legacy_pt-BR"] },
        "C1_V9.0": { "legacy_en": matrix[1]["splits"]["legacy_en"], "legacy_pt-BR": matrix[1]["splits"]["legacy_pt-BR"] },
        "C2_V9.1": { "legacy_en": matrix[2]["splits"]["legacy_en"], "legacy_pt-BR": matrix[2]["splits"]["legacy_pt-BR"] },
        "C8_V9.2_norouter": { "legacy_en": matrix[8]["splits"]["legacy_en"], "legacy_pt-BR": matrix[8]["splits"]["legacy_pt-BR"] },
        "C9_V9.2": { "legacy_en": matrix[9]["splits"]["legacy_en"], "legacy_pt-BR": matrix[9]["splits"]["legacy_pt-BR"] },
    });
    std::fs::write(
        "data/audit/v9/v9.2-legacy-retention.json",
        serde_json::to_string_pretty(&leg_report).unwrap(),
    )
    .unwrap();

    // 7. Portuguese Quality & OOV Reduction Report
    let v91_en_texts: Vec<String> = detailed_bi
        .iter()
        .filter(|r| r.0 == "en")
        .map(|r| r.2.clone())
        .collect();
    let v91_pt_texts: Vec<String> = detailed_bi
        .iter()
        .filter(|r| r.0 == "pt-BR")
        .map(|r| r.2.clone())
        .collect();
    let v92_en_texts: Vec<String> = detailed_bi
        .iter()
        .filter(|r| r.0 == "v92_en")
        .map(|r| r.2.clone())
        .collect();
    let v92_pt_texts: Vec<String> = detailed_bi
        .iter()
        .filter(|r| r.0 == "v92_pt-BR")
        .map(|r| r.2.clone())
        .collect();
    let (v91_en_oov_old, v91_en_tot_old, v91_en_rate_old) = measure_oov_rate(&c2_m, &v91_en_texts);
    let (v91_pt_oov_old, v91_pt_tot_old, v91_pt_rate_old) = measure_oov_rate(&c2_m, &v91_pt_texts);
    let (v91_en_oov_new, v91_en_tot_new, v91_en_rate_new) = measure_oov_rate(&win_m, &v91_en_texts);
    let (v91_pt_oov_new, v91_pt_tot_new, v91_pt_rate_new) = measure_oov_rate(&win_m, &v91_pt_texts);
    let (v92_pt_oov_new, v92_pt_tot_new, v92_pt_rate_new) = measure_oov_rate(&win_m, &v92_pt_texts);
    let mut g_breakdown = BTreeMap::<String, [usize; 3]>::new();
    for (lang, lvl, q, cands, gold, _) in &detailed_bi {
        if lang != "pt-BR" && lang != "v92_pt-BR" {
            continue;
        }
        let key = format!("{lang}:{lvl}");
        let entry = g_breakdown.entry(key).or_insert([0, 0, 0]);
        entry[0] += 1;
        let out = win_m.decide(q, cands);
        if gold == "__missing__" {
            if out.abstained {
                entry[1] += 1;
            }
        } else {
            if !out.abstained {
                entry[2] += 1;
                if out.choice.as_deref() == Some(gold.as_str()) {
                    entry[1] += 1;
                }
            }
        }
    }
    let pt_report = json!({
        "schema_version": 1,
        "oov_comparison": {
            "v91_s7_en": { "oov": v91_en_oov_old, "tokens": v91_en_tot_old, "rate": v91_en_rate_old },
            "v91_s7_pt": { "oov": v91_pt_oov_old, "tokens": v91_pt_tot_old, "rate": v91_pt_rate_old },
            "v92_winner_v91_en": { "oov": v91_en_oov_new, "tokens": v91_en_tot_new, "rate": v91_en_rate_new },
            "v92_winner_v91_pt": { "oov": v91_pt_oov_new, "tokens": v91_pt_tot_new, "rate": v91_pt_rate_new },
            "v92_winner_untouched_en": measure_oov_rate(&win_m, &v92_en_texts).2,
            "v92_winner_untouched_pt": { "oov": v92_pt_oov_new, "tokens": v92_pt_tot_new, "rate": v92_pt_rate_new },
        },
        "pt_level_breakdown": g_breakdown.into_iter().map(|(k, v)| (k, json!({"total": v[0], "resolved_correctly_or_safe_miss": v[1], "accepted": v[2]}))).collect::<BTreeMap<_, _>>(),
        "v91_bilingual_pt": matrix[9]["splits"]["v91_bilingual_pt-BR"],
        "v92_untouched_pt": matrix[9]["splits"]["v92_untouched_pt-BR"],
        "legacy_pt": matrix[9]["splits"]["legacy_pt-BR"],
    });
    std::fs::write(
        "data/audit/v9/v9.2-portuguese-quality.json",
        serde_json::to_string_pretty(&pt_report).unwrap(),
    )
    .unwrap();

    // 8. Missing Candidate Breakdown (including ASSIN2 contradiction vs role swap diagnostics)
    let mut assin_false_accepts = 0usize;
    let mut assin_reason_hist: BTreeMap<String, usize> = BTreeMap::new();
    for (i, r) in assin_miss_rows.iter().enumerate() {
        let cands = vec![
            ("h1".to_string(), r.hypothesis.clone()),
            (
                "h2".to_string(),
                assin_miss_rows[(i * 5 + 3) % assin_miss_rows.len()]
                    .hypothesis
                    .clone(),
            ),
            (
                "h3".to_string(),
                assin_miss_rows[(i * 9 + 11) % assin_miss_rows.len()]
                    .hypothesis
                    .clone(),
            ),
        ];
        let o = win_m.decide(&r.premise, &cands);
        if !o.abstained {
            assin_false_accepts += 1;
        }
        *assin_reason_hist.entry(o.reason).or_default() += 1;
    }
    let miss_report = json!({
        "schema_version": 1,
        "assin2_missing_eval_total": assin_miss_rows.len(),
        "assin2_false_accepts": assin_false_accepts,
        "assin2_missing_far": rate_obj(assin_false_accepts, assin_miss_rows.len()),
        "assin2_reason_histogram": assin_reason_hist,
        "clinc150_natural_oos_far": matrix[9]["splits"]["clinc150_natural_oos"]["missing_far"],
        "banking77_dropped_far": matrix[9]["splits"]["banking77"]["missing_far"],
        "v91_pt_dropped_far": matrix[9]["splits"]["v91_bilingual_pt-BR_dropped"]["missing_far"],
        "v92_untouched_en_dropped_far": matrix[9]["splits"]["v92_untouched_en_dropped"]["missing_far"],
        "v92_untouched_pt_dropped_far": matrix[9]["splits"]["v92_untouched_pt-BR_dropped"]["missing_far"],
    });
    std::fs::write(
        "data/audit/v9/v9.2-missing-candidate.json",
        serde_json::to_string_pretty(&miss_report).unwrap(),
    )
    .unwrap();

    // 9. Calibration Reliability + Held-out & Eval ECE/Brier/NLL + Risk-Coverage + Parity check
    let mut eval_probs = Vec::new();
    let mut eval_ys = Vec::new();
    let mut eval_reasons: BTreeMap<String, usize> = BTreeMap::new();
    let mut parity_mismatches = 0usize;
    for sp in [
        "banking77",
        "clinc150",
        "assin2",
        "v91_bilingual_en",
        "v91_bilingual_pt-BR",
        "v92_untouched_en",
        "v92_untouched_pt-BR",
    ] {
        if let Some((ids, miss)) = views.get(sp) {
            for (q, cands, gold) in ids {
                let d1 = win_m.decide(q, cands);
                let d2 = evaluate_v92_with_details(&win_m, q, cands).outcome;
                if d1.choice != d2.choice
                    || (d1.confidence - d2.confidence).abs() > 1e-12
                    || d1.reason != d2.reason
                {
                    parity_mismatches += 1;
                }
                *eval_reasons.entry(d1.reason).or_default() += 1;
                eval_probs.push(d1.confidence);
                let top_ok = d1.ranking.first().is_some_and(|c| c.label == *gold);
                eval_ys.push(if top_ok { 1.0 } else { 0.0 });
            }
            for (q, cands) in miss {
                let d1 = win_m.decide(q, cands);
                *eval_reasons.entry(d1.reason).or_default() += 1;
                eval_probs.push(d1.confidence);
                eval_ys.push(0.0);
            }
        }
    }
    let (eval_ece, eval_brier, eval_nll) = compute_calibration_metrics(&eval_probs, &eval_ys);
    let mut paired_rc: Vec<(f64, f64)> = eval_probs
        .iter()
        .copied()
        .zip(eval_ys.iter().copied())
        .collect();
    paired_rc.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut rc_curve = Vec::new();
    for cov_target in [1.0f64, 0.9, 0.8, 0.7, 0.6, 0.5, 0.4] {
        let take_n = ((paired_rc.len() as f64) * cov_target).round().max(1.0) as usize;
        let sl = &paired_rc[..take_n.min(paired_rc.len())];
        let acc = sl.iter().map(|(_, y)| *y).sum::<f64>() / (sl.len() as f64);
        rc_curve.push(json!({ "target_coverage": cov_target, "n": sl.len(), "accuracy": acc }));
    }
    let cal_report = json!({
        "schema_version": 1,
        "runtime_parity_mismatches": parity_mismatches,
        "heldout_cal": {
            "app_ece": lock.heldout_app_ece,
            "corr_ece": lock.heldout_corr_ece,
            "joint_ece": lock.heldout_joint_ece,
            "joint_brier": lock.heldout_joint_brier,
            "joint_nll": lock.heldout_joint_nll,
        },
        "locked_eval_overall": {
            "samples": eval_probs.len(),
            "ece": eval_ece,
            "brier": eval_brier,
            "nll": eval_nll,
        },
        "risk_coverage_curve": rc_curve,
        "eval_reason_histogram": eval_reasons,
    });
    std::fs::write(
        "data/audit/v9/v9.2-calibration.json",
        serde_json::to_string_pretty(&cal_report).unwrap(),
    )
    .unwrap();

    // 10. Teacher Distillation & Multi-Seed Report
    let teacher_eval: Value =
        read_json("data/datasets/dev_export/v9_2_cache/teacher_eval_summary.json");
    let distill_report = json!({
        "schema_version": 1,
        "balanced_pca_explained_var": init128.balanced_pca_explained_var,
        "vocab_size": win_m.spec.vocab.len(),
        "external_teacher_reference": teacher_eval,
        "v91_dim64_vs_v92_dim64_C7": {
            "v91_frozen": matrix[2].clone(),
            "v92_dim64": matrix[7].clone(),
        },
        "multi_seed_c9_dim96": {
            "seeds": [11, 23, 37, 51, 71],
            "banking77_cr": seed_stats("banking77", "correct_resolution"),
            "banking77_top1": seed_stats("banking77", "top1"),
            "clinc150_cr": seed_stats("clinc150", "correct_resolution"),
            "clinc150_top1": seed_stats("clinc150", "top1"),
            "v91_pt_cr": seed_stats("v91_bilingual_pt-BR", "correct_resolution"),
            "v92_en_cr": seed_stats("v92_untouched_en", "correct_resolution"),
            "v92_pt_cr": seed_stats("v92_untouched_pt-BR", "correct_resolution"),
        },
    });
    std::fs::write(
        "data/audit/v9/v9.2-teacher-distillation.json",
        serde_json::to_string_pretty(&distill_report).unwrap(),
    )
    .unwrap();

    // 11. Resource Pareto Sweep (`dim = 32, 64, 96, 128` + V9.0 + V9.1)
    let measure_pareto = |tag: &str, m: &SemanticCompilerModel| -> Value {
        let sr_bytes = m.to_bytes().map(|b| b.len()).unwrap_or(0);
        let ka_bytes = build_alrka1_v92(m.clone(), tag)
            .to_bytes()
            .map(|b| b.len())
            .unwrap_or(0);
        let b77 = summarize_split_with_ranking(
            "banking77",
            Some(m),
            &views["banking77"].0,
            &views["banking77"].1,
        );
        let cl = summarize_split_with_ranking(
            "clinc150",
            Some(m),
            &views["clinc150"].0,
            &views["clinc150"].1,
        );
        let v92pt = summarize_split_with_ranking(
            "v92_untouched_pt-BR",
            Some(m),
            &views["v92_untouched_pt-BR"].0,
            &views["v92_untouched_pt-BR"].1,
        );
        json!({
            "model": tag,
            "dim": m.spec.dim,
            "vocab_size": m.spec.vocab.len(),
            "weight_ram_bytes": m.weight_ram_bytes(),
            "alrsr1_bytes": sr_bytes,
            "alrka_bytes": ka_bytes,
            "banking77": b77,
            "clinc150": cl,
            "v92_untouched_pt": v92pt,
        })
    };
    let pareto_report = json!({
        "schema_version": 1,
        "candidates": [
            measure_pareto("V9.0_R4_dim64", &c1_m),
            measure_pareto("V9.1_S7_dim64", &c2_m),
            measure_pareto("V9.2_dim32", &m_dim32),
            measure_pareto("V9.2_dim64", &c7_m),
            measure_pareto("V9.2_dim96", &c9_s11),
            measure_pareto("V9.2_dim128", &m_dim128),
        ],
    });
    std::fs::write(
        "data/audit/v9/v9.2-resource-pareto.json",
        serde_json::to_string_pretty(&pareto_report).unwrap(),
    )
    .unwrap();

    // 12. Open-World + Pool Size Scaling Report
    let open_world = json!({
        "schema_version": 1,
        "locked_selection": lock,
        "matrix_C0_to_C9": matrix,
        "pool_size_scaling_banking77": evaluate_pool_scaling(Some(&win_m), &views["banking77"].0),
    });
    std::fs::write(
        "data/audit/v9/v9.2-open-world.json",
        serde_json::to_string_pretty(&open_world).unwrap(),
    )
    .unwrap();

    // 13. Preregistered §30 Production Promotion Gate Check
    let c9 = &open_world["matrix_C0_to_C9"][9]["splits"];
    let c0 = &open_world["matrix_C0_to_C9"][0]["splits"];
    let r = |sp: &str, m: &str| c9[sp][m]["rate"].as_f64().unwrap_or(0.0);
    let r0_cr = |sp: &str| c0[sp]["correct_resolution"]["rate"].as_f64().unwrap_or(0.0);
    let gates = json!({
        "schema_version": 1,
        "candidate": lock.selected_candidate,
        "criteria": {
            "banking77_cr_ge_0_45": r("banking77", "correct_resolution") >= 0.45,
            "banking77_sel_acc_ge_0_80": r("banking77", "selective_accuracy") >= 0.80,
            "banking77_missing_far_le_0_08": r("banking77", "missing_far") <= 0.08,
            "banking77_para_cr_ge_0_35": r("banking77_paraphrase", "correct_resolution") >= 0.35,
            "clinc150_cr_ge_0_45": r("clinc150", "correct_resolution") >= 0.45,
            "clinc150_sel_acc_ge_0_80": r("clinc150", "selective_accuracy") >= 0.80,
            "clinc150_natural_oos_far_le_0_06": r("clinc150_natural_oos", "missing_far") <= 0.06,
            "assin2_cr_ge_0_85": r("assin2", "correct_resolution") >= 0.85,
            "assin2_missing_far_le_0_12": r("assin2", "missing_far") <= 0.12,
            "legacy_en_ge_r0_minus_0_03": r("legacy_en", "correct_resolution") >= r0_cr("legacy_en") - 0.03,
            "legacy_pt_ge_r0_minus_0_03": r("legacy_pt-BR", "correct_resolution") >= r0_cr("legacy_pt-BR") - 0.03,
            "v91_pt_cr_ge_0_48": r("v91_bilingual_pt-BR", "correct_resolution") >= 0.48,
            "v92_untouched_en_cr_ge_0_65": r("v92_untouched_en", "correct_resolution") >= 0.65,
            "v92_untouched_pt_cr_ge_0_55": r("v92_untouched_pt-BR", "correct_resolution") >= 0.55,
            "v92_untouched_missing_far_le_0_10": (r("v92_untouched_en", "missing_far") <= 0.10) && (r("v92_untouched_pt-BR", "missing_far") <= 0.10),
            "heldout_joint_ece_le_0_07": lock.heldout_joint_ece <= 0.07,
            "runtime_parity_mismatches_zero": parity_mismatches == 0,
        },
        "measured_values": {
            "b77_cr": r("banking77", "correct_resolution"),
            "b77_sel": r("banking77", "selective_accuracy"),
            "b77_mfar": r("banking77", "missing_far"),
            "b77_para_cr": r("banking77_paraphrase", "correct_resolution"),
            "clinc_cr": r("clinc150", "correct_resolution"),
            "clinc_sel": r("clinc150", "selective_accuracy"),
            "clinc_oos_far": r("clinc150_natural_oos", "missing_far"),
            "assin2_cr": r("assin2", "correct_resolution"),
            "assin2_mfar": r("assin2", "missing_far"),
            "legacy_en_cr": r("legacy_en", "correct_resolution"),
            "legacy_en_r0": r0_cr("legacy_en"),
            "legacy_pt_cr": r("legacy_pt-BR", "correct_resolution"),
            "legacy_pt_r0": r0_cr("legacy_pt-BR"),
            "v91_pt_cr": r("v91_bilingual_pt-BR", "correct_resolution"),
            "v92_en_cr": r("v92_untouched_en", "correct_resolution"),
            "v92_pt_cr": r("v92_untouched_pt-BR", "correct_resolution"),
            "v92_en_mfar": r("v92_untouched_en", "missing_far"),
            "v92_pt_mfar": r("v92_untouched_pt-BR", "missing_far"),
            "heldout_joint_ece": lock.heldout_joint_ece,
        },
        "verdict": "computed_below",
    });
    let mut final_gates = gates;
    let all_pass = final_gates["criteria"]
        .as_object()
        .unwrap()
        .values()
        .all(|v| v.as_bool() == Some(true));
    final_gates["verdict"] = json!(if all_pass {
        "PROMOTED_PRODUCTION"
    } else {
        "REJECTED_RETAIN_PREVIOUS_PRODUCTION"
    });
    std::fs::write(
        "data/audit/v9/v9.2-promotion-verdict.json",
        serde_json::to_string_pretty(&final_gates).unwrap(),
    )
    .unwrap();

    println!(
        "V9.2 eval_locked complete in {:.1}s -> verdict={}",
        t0.elapsed().as_secs_f64(),
        final_gates["verdict"]
    );
}
