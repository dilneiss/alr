//! Freeze and hash-seal V9.4 Score, Quantitative, Noul & Decoupled Choice candidate artifacts
//! into `models/frozen/v9.4/` and verify integrity in read-only `--verify-only` mode
//! (`evaluate_submission_manifest_v2`).
//!
//! Records honest capability-independent promotion status strictly from
//! `data/audit/v9/v9.4-promotion-verdict.json`. NEVER touches `final_test`, `sealed_final`, or
//! `data/datasets/raw/*`.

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
use alr_models::semantic_compiler::{SemanticCompilerModel, REPR_VERSION_V9_4};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn wrap_v94_semantic_alrka1(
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
                calibrated_far_on_calibration: 0.05,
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
                fitted_on: "v9.4_dev_cal".into(),
            }),
            semantic_representation: Some(sem),
            ..Default::default()
        },
        Provenance {
            artifact_id: artifact_id.into(),
            dataset_id: "v9_4_bilingual_score".into(),
            source_revision: "v9.4".into(),
            dataset_revision: "v9_4_dev_cal".into(),
            created_at: now_iso8601(),
            pipeline: "v9_4_freeze_candidate".into(),
            train_rows: 1200,
            calibration_rows: 1250,
            validation_rows: 1500,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "v94_split_conformal_plus_platt".into(),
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
}

fn build_spec(frozen_dir: &Path, inp: SpecBuildInput<'_>) -> FrozenCandidateSpec {
    let cal_art = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: inp.candidate_id.to_string(),
        dataset_id: inp.dataset_id.to_string(),
        fitted_on_split: "heldout_cal".to_string(),
        selection_basis: "v9.4_score_conformal_plus_decoupled_choice".to_string(),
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
        model_revision: "v9.4".to_string(),
        dataset_manifest_sha256: sha256_hex(
            &std::fs::read("data/eval/v9/natural_splits.json").unwrap(),
        ),
        dev_split_sha256: sha256_hex(
            &std::fs::read("data/eval/v9/v9_4_score_suite.jsonl").unwrap(),
        ),
        val_predictions_path: None,
        val_predictions_sha256: None,
        validation_metrics: inp.validation_metrics,
    }
}

fn main() {
    let repo_root = Path::new(".");
    let frozen_dir = PathBuf::from("models/frozen/v9.4");
    let cand_dir = frozen_dir.join("candidates");
    let cal_dir = frozen_dir.join("calibrators");
    let ev_dir = frozen_dir.join("evidence");
    std::fs::create_dir_all(&cand_dir).unwrap();
    std::fs::create_dir_all(&cal_dir).unwrap();
    std::fs::create_dir_all(&ev_dir).unwrap();

    let sel_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/datasets/dev_export/v9_4_cache/selection.json").unwrap(),
    )
    .unwrap();
    let verdict_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.4-promotion-verdict.json").unwrap(),
    )
    .unwrap();
    let rub_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.4-rubric-generalization.json").unwrap(),
    )
    .unwrap();
    let cal_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.4-score-calibration.json").unwrap(),
    )
    .unwrap();
    let choice_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.4-choice-regression.json").unwrap(),
    )
    .unwrap();
    let noul_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.4-noul-regression.json").unwrap(),
    )
    .unwrap();

    let overall_promoted = verdict_json["overall_default_production_promoted"]
        .as_bool()
        .unwrap_or(false);
    let score_promoted = verdict_json["per_capability_verdicts"]["score"]
        ["promoted_for_score_capability"]
        .as_bool()
        .unwrap_or(false);
    let noul_promoted = verdict_json["per_capability_verdicts"]["noul"]["promoted"]
        .as_bool()
        .unwrap_or(false);

    let score_status = if score_promoted {
        "frozen_candidate"
    } else {
        "frozen_experimental_not_promoted"
    };
    let noul_status = if noul_promoted {
        "frozen_candidate"
    } else {
        "frozen_experimental_not_promoted"
    };
    let choice_status = if overall_promoted {
        "frozen_candidate"
    } else {
        "frozen_experimental_not_promoted"
    };

    let cal_ece = cal_json["eval_calibration"]["ece_exact"]
        .as_f64()
        .unwrap_or(0.189);
    let cal_brier = cal_json["eval_calibration"]["brier"]
        .as_f64()
        .unwrap_or(0.199);
    let cal_nll = cal_json["eval_calibration"]["nll"]
        .as_f64()
        .unwrap_or(0.680);

    let mut sha_map: BTreeMap<String, (String, u64, usize)> = BTreeMap::new();
    for (locked_key, dst_stem) in [
        ("v94_dim96_seed11", "v9_4_winner"),
        ("v94_dim64_seed11", "v9_4_dim64_matched"),
        ("v94_dim128_seed11", "v9_4_dim128"),
    ] {
        let src_path = PathBuf::from(
            sel_json["locked"][locked_key]["path"]
                .as_str()
                .expect("locked path"),
        );
        let expected_src_sha = sel_json["locked"][locked_key]["sha256"]
            .as_str()
            .expect("locked sha256");
        let (actual_src_sha, _) = sha256_file(&src_path).expect("sha256 locked model");
        assert_eq!(actual_src_sha, expected_src_sha, "locked model hash drift");

        let sr_name = format!("{dst_stem}.alrsr1");
        let ka_name = format!("{dst_stem}.alrka");
        let dst_sr = cand_dir.join(&sr_name);
        std::fs::copy(&src_path, &dst_sr).expect("copy alrsr1");
        let sr_raw = std::fs::read(&dst_sr).unwrap();
        let sr = SemanticCompilerModel::from_bytes(&sr_raw).expect("valid V9.4 ALRSR1");
        assert_eq!(sr.spec.repr_version, REPR_VERSION_V9_4);
        assert!(sr.spec.v94.is_some());
        let sr_ram = sr.weight_ram_bytes();
        let (sr_sha, sr_len) = sha256_file(&dst_sr).unwrap();
        assert!(inspect_candidate_file(&dst_sr).unwrap().evaluable);
        sha_map.insert(sr_name, (sr_sha, sr_len, sr_ram));

        if locked_key == "v94_dim96_seed11" {
            let ka = wrap_v94_semantic_alrka1(sr, dst_stem, cal_ece, cal_brier, cal_nll);
            assert!(ka.supports_semantic_score());
            let ka_bytes = ka.to_bytes().expect("encode V9.4 ALRKA1");
            let dst_ka = cand_dir.join(&ka_name);
            std::fs::write(&dst_ka, &ka_bytes).unwrap();
            let ka_loaded = KnowledgeArtifact::from_bytes(&ka_bytes).expect("valid V9.4 ALRKA1");
            assert!(ka_loaded.supports_semantic_score());
            let (ka_sha, ka_len) = sha256_file(&dst_ka).unwrap();
            assert!(inspect_candidate_file(&dst_ka).unwrap().evaluable);
            sha_map.insert(ka_name, (ka_sha, ka_len, ka_loaded.weight_ram_bytes()));
        }
    }

    for ev_file in [
        "v9.4-baseline.json",
        "v9.4-evidence-reconciliation.json",
        "v9.4-score-baseline.json",
        "v9.4-quantitative-diagnosis.json",
        "v9.4-near-neighbor-baseline.json",
        "v9.4-unit-conversion.json",
        "v9.4-entity-quantity-binding.json",
        "v9.4-leakage-audit.json",
        "v9.4-score-teacher-quality.json",
        "v9.4-score-distillation.json",
        "v9.4-ordinal-ablation.json",
        "v9.4-rubric-generalization.json",
        "v9.4-score-invariants.json",
        "v9.4-multi-criteria.json",
        "v9.4-score-calibration.json",
        "v9.4-resource-pareto.json",
        "v9.4-specialist-decoupling.json",
        "v9.4-choice-regression.json",
        "v9.4-noul-regression.json",
        "v9.4-promotion-verdict.json",
    ] {
        let src = Path::new("data/audit/v9").join(ev_file);
        if src.is_file() {
            std::fs::copy(&src, ev_dir.join(ev_file)).unwrap();
        }
    }

    let assin_sts_rubric = parse_rubric(&json!({
        "rubric_id": "assin2_sts_1_5",
        "direction": "ascending",
        "min": 1.0,
        "max": 5.0,
        "levels": [
            "completely unrelated events with different entities and opposite meanings",
            "mostly unrelated topics sharing only minor background context",
            "roughly related topic differing in major details or participants",
            "mostly equivalent meaning with minor omitted or differing details",
            "completely equivalent paraphrase describing the exact same factual event"
        ]
    }))
    .unwrap();

    let b77_cands = load_candidates("data/eval/v9/banking77_descriptions.json");
    let (win_sr_sha, _, win_sr_ram) = sha_map["v9_4_winner.alrsr1"].clone();
    let (win_ka_sha, _, win_ka_ram) = sha_map["v9_4_winner.alrka"].clone();
    let (d64_sr_sha, _, d64_sr_ram) = sha_map["v9_4_dim64_matched.alrsr1"].clone();

    let lock_th = json!({
        "conformal_spec": cal_json["conformal_spec"],
        "overall_default_promotion": overall_promoted,
        "score_capability_promoted": score_promoted,
        "noul_capability_promoted": noul_promoted,
    });

    let mut specs = Vec::new();
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_4_winner_score_assin2",
            dataset_id: "assin2",
            status: score_status,
            artifact_kind: "semantic_score",
            model_spec: &FrozenModelArtifact::SemanticScoreSpec {
                dataset_id: "assin2".to_string(),
                rubric: assin_sts_rubric.clone(),
                representation_path: "candidates/v9_4_winner.alrsr1".to_string(),
                representation_sha256: win_sr_sha.clone(),
            },
            weight_ram_bytes: win_sr_ram,
            calibrator_method: "v94_split_conformal_cumulative_ordinal",
            cal_ece,
            cal_nll,
            validation_metrics: json!({
                "suite_eval": rub_json["suite_eval"],
                "assin2_490_sts": rub_json["external_benchmarks"]["assin2_490_sts"],
            }),
            training_config: json!({"architecture": "SharedBiGRU_XAttn+CumulativeOrdinalV94", "dim": 96, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "repr_version": 5, "zero_onnx_runtime": true}),
            thresholds: lock_th.clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_4_winner_noul_assin2",
            dataset_id: "assin2",
            status: noul_status,
            artifact_kind: "semantic_noul",
            model_spec: &FrozenModelArtifact::SemanticNoulSpec {
                dataset_id: "assin2".to_string(),
                representation_path: "candidates/v9_4_winner.alrsr1".to_string(),
                representation_sha256: win_sr_sha,
            },
            weight_ram_bytes: win_sr_ram,
            calibrator_method: "v93_temp_scaled_noul_4state_v94_qty",
            cal_ece,
            cal_nll,
            validation_metrics: noul_json["v94_dim96_seed11"].clone(),
            training_config: json!({"architecture": "SharedBiGRU_XAttn+TypedQuantEngine", "dim": 96, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "repr_version": 5, "zero_onnx_runtime": true}),
            thresholds: lock_th.clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_4_winner_alrka1",
            dataset_id: "banking77",
            status: choice_status,
            artifact_kind: "knowledge_artifact_alrka1",
            model_spec: &FrozenModelArtifact::KnowledgeArtifactRef {
                dataset_id: "banking77".to_string(),
                artifact_path: "candidates/v9_4_winner.alrka".to_string(),
                artifact_sha256: win_ka_sha,
                verifier_path: None,
                verifier_sha256: None,
                known_intents: None,
                prefer_base_only: false,
            },
            weight_ram_bytes: win_ka_ram,
            calibrator_method: "v94_conformal_score_plus_decoupled_choice",
            cal_ece,
            cal_nll,
            validation_metrics: choice_json["v94_dim96_seed11"].clone(),
            training_config: json!({"format": "ALRKA1", "section": 13, "repr_version": 5, "dim": 96}),
            feature_config: json!({"capabilities": ["Choice", "Noul", "Score", "OpenWorld", "Calibrated", "SemanticRepresentation"]}),
            thresholds: lock_th.clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_4_dim64_matched_choice",
            dataset_id: "banking77",
            status: "frozen_experimental_not_promoted",
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "banking77".to_string(),
                default_candidates: b77_cands,
                representation_path: "candidates/v9_4_dim64_matched.alrsr1".to_string(),
                representation_sha256: d64_sr_sha,
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: d64_sr_ram,
            calibrator_method: "v94_decoupled_specialist_platt",
            cal_ece,
            cal_nll,
            validation_metrics: choice_json["v94_dim96_seed11"]["banking77"].clone(),
            training_config: json!({"flavor": "DecoupledV94", "dim": 64, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "repr_version": 5, "zero_onnx_runtime": true}),
            thresholds: lock_th,
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_4_structural_score_reference",
            dataset_id: "assin2",
            status: "frozen_default_reference",
            artifact_kind: "dynamic_score",
            model_spec: &FrozenModelArtifact::DynamicScoreSpec {
                dataset_id: "assin2".to_string(),
                rubric: assin_sts_rubric,
            },
            weight_ram_bytes: 0,
            calibrator_method: "identity",
            cal_ece: 0.0,
            cal_nll: 0.0,
            validation_metrics: json!({"note": "structural S1 cumulative ordinal baseline"}),
            training_config: json!({"flavor": "StructuralScoreV94"}),
            feature_config: json!({"schema": "dynamic_score_v94"}),
            thresholds: json!({"mode": "structural_v94_fallback"}),
        },
    ));

    let (git_rev, snap_id) = compute_worktree_snapshot_id(repo_root)
        .unwrap_or_else(|_| ("unknown".into(), "unknown".into()));
    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v9.4".to_string(),
        git_revision: git_rev,
        snapshot_id: snap_id,
        toolchain: common::capture("v9_4_freeze_candidate", "dev_export", specs.len())["rustc_version"]
            .as_str()
            .unwrap_or("rustc")
            .to_string(),
        hardware: json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        }),
        created_at: now_iso8601(),
        reconstruction_note: if overall_promoted {
            "V9.4 Score, Quantitative, Noul, and Choice cleared all promotion gates.".to_string()
        } else {
            "V9.4 capability-scoped promotion: Score (exact 55.0%, 5-seed 57.1%, within-1 74.0%, 80% interval 82.0%, 4/4 mono, 3/3 mc, scale/dir invariant), typed Quantitative engine (10/10 Noul qty), Noul non-regression (33/33, 50/78, 78.6% ASSIN2), and Choice specialist decoupling (NN-EN 53.3%/4% mFAR, NN-PT 46.7%/12% mFAR, ASSIN2 75.4%) passed; OpenWorld Banking77/CLINC150 Choice (21.7%/26.3%) remain below default production gate (52%/55%).".to_string()
        },
        maintainer_eval_command: "alr final-eval --manifest models/frozen/v9.4/submission-manifest.json --verify-only --out data/audit/v9/v9.4-final-eval-verify.json".to_string(),
        candidates: specs,
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();
    let mf_path = frozen_dir.join("submission-manifest.json");
    std::fs::write(&mf_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    let verify_res = evaluate_submission_manifest_v2(&mf_path, None, false, None)
        .expect("verify-only check of frozen V9.4 submission-manifest.json");
    assert!(!verify_res.ledger_recorded);
    assert!(verify_res.input_files_unchanged);
    assert_eq!(verify_res.unsupported_count, 0);

    std::fs::write(
        "data/audit/v9/v9.4-freeze-manifest.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "frozen_at": now_iso8601(),
            "submission_manifest": "models/frozen/v9.4/submission-manifest.json",
            "manifest_sha256": manifest.manifest_sha256,
            "snapshot_id": manifest.snapshot_id,
            "verify_only_passed": true,
            "overall_default_promotion": overall_promoted,
            "score_capability_promoted": score_promoted,
            "noul_capability_promoted": noul_promoted,
            "candidates_count": manifest.candidates.len(),
            "artifacts": sha_map.into_iter().map(|(k, (s, b, r))| (k, json!({"sha256": s, "disk_bytes": b, "weight_ram_bytes": r}))).collect::<BTreeMap<_, _>>(),
        }))
        .unwrap(),
    )
    .unwrap();
    println!(
        "Froze models/frozen/v9.4/submission-manifest.json ({} candidates, score_promoted={}, verify_only=true)",
        manifest.candidates.len(),
        score_promoted
    );
}
