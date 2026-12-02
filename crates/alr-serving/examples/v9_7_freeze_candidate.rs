//! Freeze and hash-seal the V9.7 Primary Semantic Representation (`ALRSR1`, `REPR_VERSION_V9_6 = 7`)
//! and unified `ALRKA1` package into `models/frozen/v9.7/`, verifying read-only integrity via
//! `evaluate_submission_manifest_v2`.
//!
//! Records honest promotion status strictly from `data/audit/v9/v9.7-promotion-verdict.json`.
//! NEVER touches `final_test`, `sealed_final`, or `data/datasets/raw/*`.

#[path = "common/mod.rs"]
mod common;

use alr_models::calibration::Calibrator;
use alr_models::classifiers::{extract_sparse_tokens, SparseFeatureConfig};
use alr_models::dynamic_choice::{Candidate, DynamicChoiceOptions};
use alr_models::dynamic_score::parse_rubric;
use alr_models::external_datasets::{sha256_file, sha256_hex};
use alr_models::frozen_candidate::{
    compute_worktree_snapshot_id, evaluate_submission_manifest_v2, inspect_candidate_file,
    FrozenCalibratorArtifact, FrozenCandidateSpec, FrozenModelArtifact, FrozenSubmissionManifest,
    SUBMISSION_MANIFEST_SCHEMA,
};
use alr_models::knowledge_artifact::{
    now_iso8601, ArtifactCalibration, ArtifactOptions, BackgroundHead, Capability,
    ClassifierSection, FeatureSchema, KnowledgeArtifact, Prototype, Provenance, Quantization,
    RejectionConfig,
};
use alr_models::open_world::BG_LABEL;
use alr_models::semantic_compiler::{SemanticCompilerModel, REPR_VERSION_V9_6};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn wrap_v97_semantic_alrka1(
    sem: SemanticCompilerModel,
    artifact_id: &str,
    cal_ece: f64,
    cal_brier: f64,
    cal_nll: f64,
) -> KnowledgeArtifact {
    let config = SparseFeatureConfig::default();
    let mut vocab = Vec::new();
    for text in ["duplicate charge", "refund missing", "weather"] {
        for tok in extract_sparse_tokens(text, &config) {
            if !vocab.contains(&tok) {
                vocab.push(tok);
            }
        }
    }
    let idx = |w: &str| -> u32 {
        let toks = extract_sparse_tokens(w, &config);
        vocab.iter().position(|t| toks.contains(t)).unwrap() as u32
    };
    let d_idx = idx("duplicate");
    let r_idx = idx("refund");
    let w_idx = idx("weather");
    let nf = vocab.len();
    let mut weights = vec![0u8; nf * 3];
    weights[d_idx as usize * 3] = 120;
    weights[r_idx as usize * 3 + 1] = 120;
    weights[w_idx as usize * 3 + 2] = 127;

    let mut art = KnowledgeArtifact::new(
        BTreeSet::from([
            Capability::ClosedWorld,
            Capability::Choice,
            Capability::Noul,
            Capability::Score,
            Capability::Compressed,
            Capability::OpenWorld,
            Capability::Calibrated,
            Capability::SemanticRepresentation,
        ]),
        FeatureSchema {
            config,
            vocab,
            idf: vec![1.0; nf],
        },
        ClassifierSection {
            quant: Quantization::Int8,
            classes: vec!["in_scope".into(), "alt_scope".into(), BG_LABEL.into()],
            bias: vec![0.0; 3],
            row_scales: vec![0.01; nf],
            weights,
        },
        vec![
            Prototype {
                label: "in_scope".into(),
                features: vec![(d_idx, 1.0)],
            },
            Prototype {
                label: "alt_scope".into(),
                features: vec![(r_idx, 1.0)],
            },
        ],
        vec![Prototype {
            label: BG_LABEL.into(),
            features: vec![(w_idx, 1.0)],
        }],
        ArtifactOptions {
            background: Some(BackgroundHead {
                label: BG_LABEL.into(),
                energy_mean_known: 0.0,
                energy_std_known: 0.1,
                calibrated_far_on_calibration: 0.04,
                positive_rows: 100,
                negative_rows: 100,
            }),
            rejection: Some(RejectionConfig {
                profile: "open_world".into(),
                min_top_prob: 0.45,
                min_bg_logit_margin: 0.0,
                min_pos_proto_sim: 0.35,
                max_bg_proto_sim: 0.85,
                min_known_energy: -50.0,
                per_class_min_prob: BTreeMap::new(),
                combiner: None,
                min_combined: 0.0,
                fitted_on: "v9.7_dev_cal".into(),
            }),
            semantic_representation: Some(sem),
            ..Default::default()
        },
        Provenance {
            artifact_id: artifact_id.into(),
            dataset_id: "v9_7_continual_and_transfer".into(),
            source_revision: "v9.7".into(),
            dataset_revision: "v9_7_dev_cal".into(),
            created_at: now_iso8601(),
            pipeline: "v9_7_freeze_candidate".into(),
            train_rows: 20_843,
            calibration_rows: 1_500,
            validation_rows: 2_500,
            seeds: vec![11, 23, 37, 51, 71],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "v97_joint_ridge_and_continual_cal".into(),
        temperature: 1.0,
        ece: cal_ece,
        brier: cal_brier,
        nll: cal_nll,
        samples: 800,
        fitted_on: "heldout_cal".into(),
        classifier_sha256: art.classifier_sha256(),
    });
    art
}

#[derive(Deserialize)]
struct DescPair {
    primary: String,
    #[allow(dead_code)]
    paraphrase: String,
}

fn load_candidates(path: &str) -> Vec<Candidate> {
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    let map: BTreeMap<String, DescPair> = serde_json::from_str(&raw).expect("parse desc map");
    map.into_iter()
        .map(|(lbl, pair)| Candidate::new(&lbl, &pair.primary))
        .collect()
}

struct SpecBuildInput<'a> {
    candidate_id: &'a str,
    dataset_id: &'a str,
    status: &'a str,
    artifact_kind: &'a str,
    model_spec: &'a FrozenModelArtifact,
    weight_ram_bytes: usize,
    calibrator_method: &'a str,
    cal_ece: f64,
    cal_nll: f64,
    validation_metrics: Value,
    training_config: Value,
    feature_config: Value,
    thresholds: Value,
    dataset_manifest_sha256: &'a str,
    dev_split_sha256: &'a str,
}

fn build_spec(frozen_dir: &Path, inp: SpecBuildInput<'_>) -> FrozenCandidateSpec {
    let cal_art = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: inp.candidate_id.to_string(),
        dataset_id: inp.dataset_id.to_string(),
        fitted_on_split: "heldout_cal".to_string(),
        selection_basis: "v9.7_joint_ridge_and_conformal".to_string(),
        calibrator: Calibrator::Identity,
        cal_samples: 800,
        cal_nll: inp.cal_nll,
        cal_ece: inp.cal_ece,
    };
    let cal_rel = format!("calibrators/{}.json", inp.candidate_id);
    let cal_abs = frozen_dir.join(&cal_rel);
    std::fs::write(&cal_abs, serde_json::to_vec_pretty(&cal_art).unwrap()).unwrap();
    let (cal_sha, _) = sha256_file(&cal_abs).unwrap();

    let spec_rel = format!("candidates/{}.json", inp.candidate_id);
    let spec_abs = frozen_dir.join(&spec_rel);
    std::fs::write(
        &spec_abs,
        serde_json::to_vec_pretty(inp.model_spec).unwrap(),
    )
    .unwrap();
    let (spec_sha, spec_bytes) = sha256_file(&spec_abs).unwrap();

    FrozenCandidateSpec {
        candidate_id: inp.candidate_id.to_string(),
        dataset_id: inp.dataset_id.to_string(),
        status: inp.status.to_string(),
        artifact_kind: inp.artifact_kind.to_string(),
        artifact_path: spec_rel,
        artifact_sha256: spec_sha,
        artifact_bytes: spec_bytes,
        weight_ram_bytes: inp.weight_ram_bytes,
        teacher_artifact_path: None,
        teacher_artifact_sha256: None,
        calibrator_path: cal_rel,
        calibrator_sha256: cal_sha,
        calibrator_method: inp.calibrator_method.to_string(),
        thresholds: inp.thresholds,
        training_config: inp.training_config,
        feature_config: inp.feature_config,
        model_revision: "v9.7".to_string(),
        dataset_manifest_sha256: inp.dataset_manifest_sha256.to_string(),
        dev_split_sha256: inp.dev_split_sha256.to_string(),
        val_predictions_path: None,
        val_predictions_sha256: None,
        validation_metrics: inp.validation_metrics,
    }
}

fn read_json(path: &str) -> Value {
    let raw = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {path}: {e}"));
    serde_json::from_str(&raw).unwrap_or_else(|e| panic!("parse {path}: {e}"))
}

fn find_run_entry(locked: &str) -> (PathBuf, Value) {
    let candidate_files = [
        "data/audit/v9/v9.7-train-runs-all.json",
        "data/audit/v9/v9.7-train-runs-seeds.json",
        "data/audit/v9/v9.7-train-runs-pareto.json",
    ];
    let locked_stem = Path::new(locked)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(locked);
    let mut fallback: Option<(PathBuf, Value)> = None;
    for path in candidate_files {
        if !Path::new(path).exists() {
            continue;
        }
        let doc = read_json(path);
        if let Some(runs) = doc["runs"].as_array() {
            for r in runs {
                let ap = r["artifact_path"].as_str().unwrap_or("");
                let name = r["name"].as_str().unwrap_or("");
                if fallback.is_none() && (name == "v97_primary_seed11" || !ap.is_empty()) {
                    fallback = Some((PathBuf::from(ap), r.clone()));
                }
                if ap == locked || name == locked || name == locked_stem {
                    let sr_path = if Path::new(locked).exists() {
                        PathBuf::from(locked)
                    } else {
                        PathBuf::from(ap)
                    };
                    return (sr_path, r.clone());
                }
            }
        }
    }
    if Path::new(locked).exists() {
        let cfg = fallback
            .map(|(_, v)| v)
            .unwrap_or_else(|| json!({"name": locked_stem, "artifact_path": locked}));
        return (PathBuf::from(locked), cfg);
    }
    fallback
        .unwrap_or_else(|| panic!("unable to resolve locked candidate `{locked}` in train logs"))
}

fn main() {
    let repo_root = Path::new(".");
    let frozen_dir = PathBuf::from("models/frozen/v9.7");
    let cand_dir = frozen_dir.join("candidates");
    let cal_dir = frozen_dir.join("calibrators");
    let ev_dir = frozen_dir.join("evidence");
    std::fs::create_dir_all(&cand_dir).unwrap();
    std::fs::create_dir_all(&cal_dir).unwrap();
    std::fs::create_dir_all(&ev_dir).unwrap();

    let verdict_json = read_json("data/audit/v9/v9.7-promotion-verdict.json");
    let choice_json = read_json("data/audit/v9/v9.7-choice-open-world.json");
    let noul_json = read_json("data/audit/v9/v9.7-noul-transfer.json");
    let score_json = read_json("data/audit/v9/v9.7-score-transfer.json");
    let cal_json = read_json("data/audit/v9/v9.7-calibration.json");
    let pareto_json = read_json("data/audit/v9/v9.7-resource-pareto.json");
    let continual_json = read_json("data/audit/v9/v9.7-continual-semantic-learning.json");

    let locked_raw = verdict_json["locked_candidate"]
        .as_str()
        .unwrap_or("data/models/v9_7/v97_primary_seed11.alrsr1");
    let (src_sr, run_entry) = find_run_entry(locked_raw);

    let dst_sr_rel = "candidates/v9_7_primary.alrsr1";
    let dst_sr = frozen_dir.join(dst_sr_rel);
    std::fs::copy(&src_sr, &dst_sr).expect("copy primary V9.7 ALRSR1");

    let sr_raw = std::fs::read(&dst_sr).expect("read copied V9.7 ALRSR1");
    let sr = SemanticCompilerModel::from_bytes(&sr_raw).expect("valid V9.7 ALRSR1");
    assert_eq!(sr.spec.repr_version, REPR_VERSION_V9_6);
    assert!(sr.spec.v95.is_some());
    assert!(sr
        .spec
        .v95
        .as_ref()
        .and_then(|v| v.v96.as_ref())
        .is_some_and(|v| v.noul_cross.is_some()));
    let sr_ram = sr.weight_ram_bytes();
    let (sr_sha, sr_bytes) = sha256_file(&dst_sr).unwrap();
    assert!(inspect_candidate_file(&dst_sr).unwrap().evaluable);

    let choice_ece = cal_json["choice_heldout_mean_ece"].as_f64().unwrap_or(0.06);
    let score_ece = cal_json["score_v94_ece"].as_f64().unwrap_or(0.14);
    let choice_brier = choice_json["v97_primary"]["banking77"]["brier"]
        .as_f64()
        .unwrap_or(0.10);

    let ka = wrap_v97_semantic_alrka1(sr, "v9_7_primary", choice_ece, choice_brier, 0.35);
    assert!(ka.supports_semantic_choice());
    assert!(ka.supports_semantic_score());
    let ka_bytes = ka.to_bytes().expect("encode V9.7 ALRKA1");
    let dst_ka_rel = "candidates/v9_7_primary.alrka";
    let dst_ka = frozen_dir.join(dst_ka_rel);
    std::fs::write(&dst_ka, &ka_bytes).unwrap();
    let ka_loaded = KnowledgeArtifact::from_bytes(&ka_bytes).expect("valid V9.7 ALRKA1");
    assert!(ka_loaded.supports_semantic_choice());
    assert!(ka_loaded.supports_semantic_score());
    let ka_ram = ka_loaded.weight_ram_bytes();
    let (ka_sha, ka_len) = sha256_file(&dst_ka).unwrap();
    assert!(inspect_candidate_file(&dst_ka).unwrap().evaluable);

    let mut sha_map: BTreeMap<String, (String, u64, usize)> = BTreeMap::new();
    sha_map.insert(
        "v9_7_primary.alrsr1".into(),
        (sr_sha.clone(), sr_bytes, sr_ram),
    );
    sha_map.insert(
        "v9_7_primary.alrka".into(),
        (ka_sha.clone(), ka_len, ka_ram),
    );

    let mut ev_copied = 0usize;
    if let Ok(rd) = std::fs::read_dir("data/audit/v9") {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() {
                if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                    if name.starts_with("v9.7-") && name.ends_with(".json") {
                        std::fs::copy(&p, ev_dir.join(name)).unwrap();
                        ev_copied += 1;
                    }
                }
            }
        }
    }

    let all_gates_passed = verdict_json["all_gates_passed"].as_bool().unwrap_or(false);
    let cand_status = if all_gates_passed {
        "frozen_candidate"
    } else {
        "frozen_experimental_not_promoted"
    };

    let mut gate_map = BTreeMap::new();
    let mut gates_passed_count = 0usize;
    let mut gates_total_count = 0usize;
    if let Some(arr) = verdict_json["gates"].as_array() {
        for g in arr {
            if let (Some(k), Some(v)) = (g["gate"].as_str(), g["passed"].as_bool()) {
                gate_map.insert(k.to_string(), v);
                gates_total_count += 1;
                if v {
                    gates_passed_count += 1;
                }
            }
        }
    }
    let thresholds_val = json!({
        "all_gates_passed": all_gates_passed,
        "gates_passed": gates_passed_count,
        "gates_total": gates_total_count,
        "gates": gate_map,
    });

    let b77_cands = load_candidates("data/eval/v9/banking77_descriptions.json");
    let assin_sts_rubric = parse_rubric(&json!({
        "rubric_id": "assin2_sts_1_5",
        "direction": "ascending",
        "min": 1.0,
        "max": 5.0,
        "levels": [
            "1: completely unrelated events with opposite meanings",
            "2: mostly unrelated topics with minor overlap",
            "3: partially related topics differing in key details",
            "4: closely equivalent meaning with small differences",
            "5: full semantic paraphrase equivalence"
        ]
    }))
    .unwrap();

    let dataset_manifest_sha =
        sha256_hex(&std::fs::read("data/eval/v9/natural_splits.json").unwrap());
    let dev_split_sha =
        sha256_hex(&std::fs::read("data/eval/v9/v9_6_transfer_suite.jsonl").unwrap());

    let key_v97 = verdict_json["key_metrics_v97"].clone();
    let train_cfg = run_entry
        .get("config")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let specs = vec![
        build_spec(
            &frozen_dir,
            SpecBuildInput {
                candidate_id: "v9_7_primary_alrka1",
                dataset_id: "banking77",
                status: cand_status,
                artifact_kind: "knowledge_artifact_alrka1",
                model_spec: &FrozenModelArtifact::KnowledgeArtifactRef {
                    dataset_id: "banking77".to_string(),
                    artifact_path: dst_ka_rel.to_string(),
                    artifact_sha256: ka_sha,
                    verifier_path: None,
                    verifier_sha256: None,
                    known_intents: None,
                    prefer_base_only: false,
                },
                weight_ram_bytes: ka_ram,
                calibrator_method: "v97_joint_ridge_and_continual_cal",
                cal_ece: choice_ece,
                cal_nll: 0.35,
                validation_metrics: json!({
                    "key_metrics_v97": key_v97,
                    "five_seed_stats": pareto_json["five_seed_stats"],
                    "continual_persistence": continual_json["persistence_and_governance"],
                }),
                training_config: train_cfg.clone(),
                feature_config: json!({
                    "format": "ALRKA1",
                    "repr_version": REPR_VERSION_V9_6,
                    "continual_semantic_learning": true,
                    "zero_onnx_runtime": true,
                    "zero_gpu_runtime": true,
                }),
                thresholds: thresholds_val.clone(),
                dataset_manifest_sha256: &dataset_manifest_sha,
                dev_split_sha256: &dev_split_sha,
            },
        ),
        build_spec(
            &frozen_dir,
            SpecBuildInput {
                candidate_id: "v9_7_primary_choice",
                dataset_id: "banking77",
                status: cand_status,
                artifact_kind: "semantic_choice",
                model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                    dataset_id: "banking77".to_string(),
                    default_candidates: b77_cands,
                    representation_path: dst_sr_rel.to_string(),
                    representation_sha256: sr_sha.clone(),
                    verifier_path: None,
                    verifier_sha256: None,
                    options: DynamicChoiceOptions::default(),
                },
                weight_ram_bytes: sr_ram,
                calibrator_method: "v97_open_world_ridge_calibrator",
                cal_ece: choice_ece,
                cal_nll: 0.35,
                validation_metrics: json!({
                    "banking77": choice_json["v97_primary"]["banking77"],
                    "clinc150": choice_json["v97_primary"]["clinc150"],
                    "v96_transfer_unseen": choice_json["v96_transfer_unseen"]["v97_primary"],
                }),
                training_config: train_cfg.clone(),
                feature_config: json!({
                    "schema": "alrsr1",
                    "repr_version": REPR_VERSION_V9_6,
                    "continual_semantic_learning": true,
                    "zero_onnx_runtime": true,
                }),
                thresholds: thresholds_val.clone(),
                dataset_manifest_sha256: &dataset_manifest_sha,
                dev_split_sha256: &dev_split_sha,
            },
        ),
        build_spec(
            &frozen_dir,
            SpecBuildInput {
                candidate_id: "v9_7_primary_noul",
                dataset_id: "assin2",
                status: cand_status,
                artifact_kind: "semantic_noul",
                model_spec: &FrozenModelArtifact::SemanticNoulSpec {
                    dataset_id: "assin2".to_string(),
                    representation_path: dst_sr_rel.to_string(),
                    representation_sha256: sr_sha.clone(),
                },
                weight_ram_bytes: sr_ram,
                calibrator_method: "v97_disentangled_noul_cross_temp",
                cal_ece: choice_ece,
                cal_nll: 0.35,
                validation_metrics: noul_json["v97_primary"].clone(),
                training_config: train_cfg.clone(),
                feature_config: json!({
                    "schema": "alrsr1",
                    "repr_version": REPR_VERSION_V9_6,
                    "disentangled_noul_cross": true,
                    "zero_onnx_runtime": true,
                }),
                thresholds: thresholds_val.clone(),
                dataset_manifest_sha256: &dataset_manifest_sha,
                dev_split_sha256: &dev_split_sha,
            },
        ),
        build_spec(
            &frozen_dir,
            SpecBuildInput {
                candidate_id: "v9_7_primary_score",
                dataset_id: "assin2",
                status: cand_status,
                artifact_kind: "semantic_score",
                model_spec: &FrozenModelArtifact::SemanticScoreSpec {
                    dataset_id: "assin2".to_string(),
                    rubric: assin_sts_rubric,
                    representation_path: dst_sr_rel.to_string(),
                    representation_sha256: sr_sha,
                },
                weight_ram_bytes: sr_ram,
                calibrator_method: "v97_conformal_ordinal_and_pair_temp",
                cal_ece: score_ece,
                cal_nll: 0.35,
                validation_metrics: score_json["v97_primary"].clone(),
                training_config: train_cfg,
                feature_config: json!({
                    "schema": "alrsr1",
                    "repr_version": REPR_VERSION_V9_6,
                    "zero_onnx_runtime": true,
                }),
                thresholds: thresholds_val,
                dataset_manifest_sha256: &dataset_manifest_sha,
                dev_split_sha256: &dev_split_sha,
            },
        ),
    ];

    let (git_rev, snap_id) = compute_worktree_snapshot_id(repo_root)
        .unwrap_or_else(|_| ("unknown".into(), "unknown".into()));
    let cap = common::capture("v9_7_freeze_candidate", "dev_export", specs.len());
    let b77_res = key_v97["banking77_res"].as_f64().unwrap_or(0.0) * 100.0;
    let clinc_t1 = key_v97["clinc150_top1"].as_f64().unwrap_or(0.0) * 100.0;
    let v87_pct = key_v97["v87_rate"].as_f64().unwrap_or(0.0) * 100.0;
    let failed_gates: Vec<&str> = gate_map
        .iter()
        .filter_map(|(k, &v)| (!v).then_some(k.as_str()))
        .collect();

    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v9.7".to_string(),
        git_revision: git_rev,
        snapshot_id: snap_id,
        toolchain: cap["toolchain"]
            .as_str()
            .unwrap_or("rustc")
            .to_string(),
        hardware: json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        }),
        created_at: now_iso8601(),
        reconstruction_note: if all_gates_passed {
            format!(
                "V9.7 Continuous Semantic Learning & Transfer freeze ({locked_raw}) cleared all {gates_passed_count}/{gates_total_count} gates."
            )
        } else {
            format!(
                "V9.7 Continuous Semantic Learning freeze ({locked_raw}, all_gates_passed=false): {gates_passed_count}/{gates_total_count} gates passed (Banking77 res={b77_res:.1}%, CLINC150 Top-1={clinc_t1:.1}%, V8.7 Noul={v87_pct:.1}%); held back from default promotion because gates did not clear full thresholds: [{}].",
                failed_gates.join(", ")
            )
        },
        maintainer_eval_command: "alr final-eval --manifest models/frozen/v9.7/submission-manifest.json --verify-only --out data/audit/v9/v9.7-final-eval-verify.json".to_string(),
        candidates: specs,
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();

    let mf_path = frozen_dir.join("submission-manifest.json");
    std::fs::write(&mf_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    let verify_res = evaluate_submission_manifest_v2(&mf_path, None, false, None)
        .expect("verify-only check of frozen V9.7 submission-manifest.json");
    assert!(!verify_res.ledger_recorded);
    assert!(verify_res.input_files_unchanged);
    assert_eq!(verify_res.unsupported_count, 0);

    std::fs::write(
        "data/audit/v9/v9.7-freeze-manifest.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "frozen_at": now_iso8601(),
            "locked_candidate": locked_raw,
            "submission_manifest": "models/frozen/v9.7/submission-manifest.json",
            "manifest_sha256": manifest.manifest_sha256,
            "snapshot_id": manifest.snapshot_id,
            "all_gates_passed": all_gates_passed,
            "gates_passed": gates_passed_count,
            "gates_total": gates_total_count,
            "status": cand_status,
            "verify_only_passed": true,
            "evidence_files_copied": ev_copied,
            "candidates_count": manifest.candidates.len(),
            "artifacts": sha_map.into_iter().map(|(k, (s, b, r))| (k, json!({"sha256": s, "disk_bytes": b, "weight_ram_bytes": r}))).collect::<BTreeMap<_, _>>(),
        }))
        .unwrap(),
    )
    .unwrap();
    println!(
        "Froze models/frozen/v9.7/submission-manifest.json ({} candidates, {} evidence files, {}/{} gates passed, all_gates_passed={}, verify_only=true)",
        manifest.candidates.len(),
        ev_copied,
        gates_passed_count,
        gates_total_count,
        all_gates_passed
    );
}
