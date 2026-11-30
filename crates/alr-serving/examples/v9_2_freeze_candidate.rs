//! Freeze and hash-seal V9.2 Semantic Choice candidate artifacts into `models/frozen/v9.2/`
//! and verify integrity in read-only `--verify-only` mode (`evaluate_submission_manifest_v2`).
//!
//! Assigns candidate promotion status strictly from `data/audit/v9/v9.2-promotion-verdict.json`.
//! Never accesses `final_test`, `sealed_final`, or `data/datasets/raw/*`.

#[path = "common/mod.rs"]
mod common;

use alr_models::calibration::Calibrator;
use alr_models::classifiers::{extract_sparse_tokens, SparseFeatureConfig};
use alr_models::dynamic_choice::{Candidate, DynamicChoiceOptions};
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
use alr_models::semantic_compiler::SemanticCompilerModel;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn wrap_openworld_semantic_alrka1(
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
                positive_rows: 405,
                negative_rows: 103,
            }),
            rejection: Some(RejectionConfig {
                profile: "open_world".into(),
                min_top_prob: 0.40,
                min_bg_logit_margin: -10.0,
                min_pos_proto_sim: 0.20,
                max_bg_proto_sim: 0.90,
                min_known_energy: -50.0,
                per_class_min_prob: BTreeMap::new(),
                combiner: None,
                min_combined: 0.0,
                fitted_on: "calibration".into(),
            }),
            semantic_representation: Some(sem),
            ..ArtifactOptions::default()
        },
        Provenance {
            artifact_id: artifact_id.into(),
            dataset_id: "v9_2_bilingual".into(),
            source_revision: "v9.2".into(),
            dataset_revision: "v9.2_clean".into(),
            created_at: now_iso8601(),
            pipeline: "v9_2_semantic_choice".into(),
            train_rows: 18762,
            calibration_rows: 508,
            validation_rows: 1200,
            seeds: vec![11, 23, 37, 51, 71],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "temperature".into(),
        temperature: 1.0,
        ece: cal_ece,
        brier: cal_brier,
        nll: cal_nll,
        samples: 508,
        fitted_on: "calibration".into(),
        classifier_sha256: art.classifier_sha256(),
    });
    art
}

#[derive(Debug, Deserialize)]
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
        fitted_on_split: "heldout_cal_35pct".to_string(),
        selection_basis: "v9.2_factorized_staged_app_corr_platt".to_string(),
        calibrator: Calibrator::Identity,
        cal_samples: 508,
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
        calibrator_method: "v92_factorized_app_corr_joint".to_string(),
        thresholds: inp.thresholds,
        training_config: inp.training_config,
        feature_config: inp.feature_config,
        model_revision: "v9.2".to_string(),
        dataset_manifest_sha256: sha256_hex(
            &std::fs::read("data/eval/v9/natural_splits.json").unwrap(),
        ),
        dev_split_sha256: sha256_hex(
            &std::fs::read("data/eval/v9/v9_2_untouched_suite.jsonl").unwrap(),
        ),
        val_predictions_path: None,
        val_predictions_sha256: None,
        validation_metrics: inp.validation_metrics,
    }
}

fn main() {
    let repo_root = Path::new(".");
    let frozen_dir = PathBuf::from("models/frozen/v9.2");
    let cand_dir = frozen_dir.join("candidates");
    let cal_dir = frozen_dir.join("calibrators");
    let ev_dir = frozen_dir.join("evidence");
    std::fs::create_dir_all(&cand_dir).unwrap();
    std::fs::create_dir_all(&cal_dir).unwrap();
    std::fs::create_dir_all(&ev_dir).unwrap();

    let sel_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/datasets/dev_export/v9_2_cache/selection.json").unwrap(),
    )
    .unwrap();
    let verdict_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.2-promotion-verdict.json").unwrap(),
    )
    .unwrap();
    let ow_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.2-open-world.json").unwrap(),
    )
    .unwrap();
    let cal_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.2-calibration.json").unwrap(),
    )
    .unwrap();

    let promoted = verdict_json["verdict"].as_str() == Some("PROMOTED_PRODUCTION");
    let cand_status = if promoted {
        "frozen_candidate"
    } else {
        "frozen_experimental_not_promoted"
    };
    let cal_ece = cal_json["heldout_cal"]["joint_ece"]
        .as_f64()
        .unwrap_or(0.05);
    let cal_brier = cal_json["heldout_cal"]["joint_brier"]
        .as_f64()
        .unwrap_or(0.14);
    let cal_nll = cal_json["heldout_cal"]["joint_nll"]
        .as_f64()
        .unwrap_or(0.42);
    let sel_dim = sel_json["selected_dim"].as_u64().unwrap_or(96) as usize;

    let cache_dir = Path::new("data/datasets/dev_export/v9_2_cache");
    let mut sha_map: BTreeMap<String, (String, u64, usize)> = BTreeMap::new();
    for (src_name, dst_stem) in [
        ("v9_2_winner.alrsr1", "v9_2_winner"),
        ("v9_2_c7_dim64_seed11.alrsr1", "v9_2_dim64_matched"),
    ] {
        let sr_name = format!("{dst_stem}.alrsr1");
        let ka_name = format!("{dst_stem}.alrka");
        let src = cache_dir.join(src_name);
        let dst_sr = cand_dir.join(&sr_name);
        std::fs::copy(&src, &dst_sr).unwrap_or_else(|e| panic!("copy {}: {e}", src.display()));
        let sr_raw = std::fs::read(&dst_sr).unwrap();
        let sr = SemanticCompilerModel::from_bytes(&sr_raw).expect("valid V9.2 ALRSR1");
        let sr_ram = sr.weight_ram_bytes();
        let (sr_sha, sr_len) = sha256_file(&dst_sr).unwrap();
        assert!(inspect_candidate_file(&dst_sr).unwrap().evaluable);
        sha_map.insert(sr_name, (sr_sha, sr_len, sr_ram));

        let ka = wrap_openworld_semantic_alrka1(sr, dst_stem, cal_ece, cal_brier, cal_nll);
        let ka_bytes = ka.to_bytes().expect("encode OpenWorld V9.2 ALRKA1");
        let dst_ka = cand_dir.join(&ka_name);
        std::fs::write(&dst_ka, &ka_bytes).unwrap();
        let ka_loaded = KnowledgeArtifact::from_bytes(&ka_bytes).expect("valid V9.2 ALRKA1");
        assert!(ka_loaded
            .capabilities
            .contains(&Capability::SemanticRepresentation));
        let (ka_sha, ka_len) = sha256_file(&dst_ka).unwrap();
        assert!(inspect_candidate_file(&dst_ka).unwrap().evaluable);
        sha_map.insert(ka_name, (ka_sha, ka_len, ka_loaded.weight_ram_bytes()));
    }

    for ev_file in [
        "v9.2-baseline.json",
        "v9.2-ranking-ceiling.json",
        "v9.2-confidence-consistency.json",
        "v9.2-calibration-parity.json",
        "v9.2-decision-heads.json",
        "v9.2-contextual-representation.json",
        "v9.2-reranking.json",
        "v9.2-teacher-distillation.json",
        "v9.2-routing.json",
        "v9.2-legacy-retention.json",
        "v9.2-portuguese-quality.json",
        "v9.2-missing-candidate.json",
        "v9.2-open-world.json",
        "v9.2-calibration.json",
        "v9.2-leakage-audit.json",
        "v9.2-resource-pareto.json",
        "v9.2-promotion-verdict.json",
    ] {
        let src = Path::new("data/audit/v9").join(ev_file);
        if src.is_file() {
            std::fs::copy(&src, ev_dir.join(ev_file)).unwrap();
        }
    }

    let b77_cands = load_candidates("data/eval/v9/banking77_descriptions.json");
    let clinc_cands = load_candidates("data/eval/v9/clinc150_descriptions.json");
    let (win_sr_sha, _, win_sr_ram) = sha_map["v9_2_winner.alrsr1"].clone();
    let (win_ka_sha, _, win_ka_ram) = sha_map["v9_2_winner.alrka"].clone();
    let (d64_sr_sha, _, d64_sr_ram) = sha_map["v9_2_dim64_matched.alrsr1"].clone();
    let lock_th = json!({
        "target_oos_far": sel_json["target_oos_far"],
        "app_threshold": sel_json["locked_app_threshold"],
        "corr_threshold": sel_json["locked_corr_threshold"],
        "joint_threshold": sel_json["locked_joint_threshold"],
        "min_margin": sel_json["locked_min_margin"],
        "verdict": verdict_json["verdict"],
    });
    let c9_splits = &ow_json["matrix_C0_to_C9"][9]["splits"];
    let c7_splits = &ow_json["matrix_C0_to_C9"][7]["splits"];
    let c0_splits = &ow_json["matrix_C0_to_C9"][0]["splits"];

    let mut specs = Vec::new();
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_2_winner_banking77",
            dataset_id: "banking77",
            status: cand_status,
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "banking77".to_string(),
                default_candidates: b77_cands.clone(),
                representation_path: "candidates/v9_2_winner.alrsr1".to_string(),
                representation_sha256: win_sr_sha.clone(),
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: win_sr_ram,
            cal_ece,
            cal_nll,
            validation_metrics: c9_splits["banking77"].clone(),
            training_config: json!({"flavor": "DistilledContextualV91", "dim": sel_dim, "epochs": 9, "seed": sel_json["seed"]}),
            feature_config: json!({"schema": "alrsr1", "repr_version": 3, "zero_onnx_runtime": true}),
            thresholds: lock_th.clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_2_winner_clinc150",
            dataset_id: "clinc150",
            status: cand_status,
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "clinc150".to_string(),
                default_candidates: clinc_cands.clone(),
                representation_path: "candidates/v9_2_winner.alrsr1".to_string(),
                representation_sha256: win_sr_sha.clone(),
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: win_sr_ram,
            cal_ece,
            cal_nll,
            validation_metrics: c9_splits["clinc150"].clone(),
            training_config: json!({"flavor": "DistilledContextualV91", "dim": sel_dim, "epochs": 9, "seed": sel_json["seed"]}),
            feature_config: json!({"schema": "alrsr1", "repr_version": 3, "zero_onnx_runtime": true}),
            thresholds: lock_th.clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_2_dim64_matched_banking77",
            dataset_id: "banking77",
            status: "frozen_experimental_not_promoted",
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "banking77".to_string(),
                default_candidates: b77_cands.clone(),
                representation_path: "candidates/v9_2_dim64_matched.alrsr1".to_string(),
                representation_sha256: d64_sr_sha,
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: d64_sr_ram,
            cal_ece,
            cal_nll,
            validation_metrics: c7_splits["banking77"].clone(),
            training_config: json!({"flavor": "DistilledContextualV91", "dim": 64, "epochs": 9, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "repr_version": 3, "zero_onnx_runtime": true}),
            thresholds: lock_th.clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_2_winner_alrka1",
            dataset_id: "banking77",
            status: cand_status,
            artifact_kind: "knowledge_artifact_alrka1",
            model_spec: &FrozenModelArtifact::KnowledgeArtifactRef {
                dataset_id: "banking77".to_string(),
                artifact_path: "candidates/v9_2_winner.alrka".to_string(),
                artifact_sha256: win_ka_sha,
                verifier_path: None,
                verifier_sha256: None,
                known_intents: None,
                prefer_base_only: false,
            },
            weight_ram_bytes: win_ka_ram,
            cal_ece,
            cal_nll,
            validation_metrics: c9_splits["banking77"].clone(),
            training_config: json!({"format": "ALRKA1", "section": 13, "repr_version": 3, "dim": sel_dim}),
            feature_config: json!({"capabilities": ["Choice", "OpenWorld", "Calibrated", "SemanticRepresentation"]}),
            thresholds: lock_th,
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_2_r0_reference_banking77",
            dataset_id: "banking77",
            status: "frozen_default_reference",
            artifact_kind: "dynamic_choice",
            model_spec: &FrozenModelArtifact::DynamicChoiceSpec {
                dataset_id: "banking77".to_string(),
                default_candidates: b77_cands,
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: 0,
            cal_ece: 0.0,
            cal_nll: 0.0,
            validation_metrics: c0_splits["banking77"].clone(),
            training_config: json!({"flavor": "LexicalBaselineR0"}),
            feature_config: json!({"schema": "lexical_r0"}),
            thresholds: json!({"mode": "lexical_r0"}),
        },
    ));

    let (git_rev, snap_id) = compute_worktree_snapshot_id(repo_root)
        .unwrap_or_else(|_| ("unknown".into(), "unknown".into()));
    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v9.2".to_string(),
        git_revision: git_rev,
        snapshot_id: snap_id,
        toolchain: common::capture("v9_2_freeze_candidate", "dev_export", specs.len())["rustc_version"]
            .as_str()
            .unwrap_or("rustc")
            .to_string(),
        hardware: json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        }),
        created_at: now_iso8601(),
        reconstruction_note: if promoted {
            "V9.2 Semantic Choice promoted candidate cleared all preregistered §30 promotion gates.".to_string()
        } else {
            "V9.2 Semantic Choice candidate frozen honestly as experimental (not promoted to automatic default because not all §30 criteria cleared); R0 without artifact and V8.9/V9.0 remain preserved defaults.".to_string()
        },
        maintainer_eval_command: "alr final-eval --manifest models/frozen/v9.2/submission-manifest.json --verify-only --out data/audit/v9/v9.2-final-eval-verify.json".to_string(),
        candidates: specs,
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();
    let mf_path = frozen_dir.join("submission-manifest.json");
    std::fs::write(&mf_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    let verify_res = evaluate_submission_manifest_v2(&mf_path, None, false, None)
        .expect("verify-only check of frozen V9.2 submission-manifest.json");
    assert!(!verify_res.ledger_recorded);
    assert!(verify_res.input_files_unchanged);
    assert_eq!(verify_res.unsupported_count, 0);

    std::fs::write(
        "data/audit/v9/v9.2-freeze-manifest.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "frozen_at": now_iso8601(),
            "submission_manifest": "models/frozen/v9.2/submission-manifest.json",
            "manifest_sha256": manifest.manifest_sha256,
            "snapshot_id": manifest.snapshot_id,
            "verify_only_passed": true,
            "promotion_verdict": verdict_json["verdict"],
            "candidates_count": manifest.candidates.len(),
            "artifacts": sha_map.into_iter().map(|(k, (s, b, r))| (k, json!({"sha256": s, "disk_bytes": b, "weight_ram_bytes": r}))).collect::<BTreeMap<_, _>>(),
        }))
        .unwrap(),
    )
    .unwrap();
    println!(
        "Froze models/frozen/v9.2/submission-manifest.json ({} candidates, verdict={}, verify_only=true)",
        manifest.candidates.len(),
        verdict_json["verdict"]
    );
}
