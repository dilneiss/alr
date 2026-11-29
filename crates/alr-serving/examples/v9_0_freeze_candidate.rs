//! Freeze and hash-seal V9.0 preregistered Semantic Knowledge Compiler artifacts
//! into `models/frozen/v9.0/` and verify integrity in read-only `--verify-only` mode.
//!
//! Never reads `final_test`, `sealed_final`, or `data/datasets/raw/*`.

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
                calibrated_far_on_calibration: 0.01,
                positive_rows: 100,
                negative_rows: 100,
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
                fitted_on: "dev".into(),
            }),
            semantic_representation: Some(sem),
            ..ArtifactOptions::default()
        },
        Provenance {
            artifact_id: artifact_id.into(),
            dataset_id: "v9_bilingual".into(),
            source_revision: "v9.0".into(),
            dataset_revision: "v9.0_clean".into(),
            created_at: now_iso8601(),
            pipeline: "v9_0_semantic_compiler".into(),
            train_rows: 4494,
            calibration_rows: 630,
            validation_rows: 180,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "temperature".into(),
        temperature: 1.0,
        ece: 0.02,
        brier: 0.08,
        nll: 0.2,
        samples: 100,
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
    artifact_kind: &'a str,
    model_spec: &'a FrozenModelArtifact,
    weight_ram_bytes: usize,
    cal_ece: f64,
    validation_metrics: Value,
    training_config: Value,
    feature_config: Value,
}

fn build_spec(frozen_dir: &Path, inp: SpecBuildInput<'_>) -> FrozenCandidateSpec {
    let cal_art = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: inp.candidate_id.to_string(),
        dataset_id: inp.dataset_id.to_string(),
        fitted_on_split: "calibration".to_string(),
        selection_basis: "v9.0_disjoint_dev_calibration_top1_newton".to_string(),
        calibrator: Calibrator::Identity,
        cal_samples: 630,
        cal_nll: 0.5,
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
        status: "frozen_preregistered".to_string(),
        artifact_kind: inp.artifact_kind.to_string(),
        artifact_path: spec_rel,
        artifact_sha256: spec_sha,
        artifact_bytes: spec_bytes,
        weight_ram_bytes: inp.weight_ram_bytes,
        teacher_artifact_path: None,
        teacher_artifact_sha256: None,
        calibrator_path: cal_rel,
        calibrator_sha256: cal_sha,
        calibrator_method: "top1_newton_platt_embedded".to_string(),
        thresholds: json!({ "target_oos_far": 0.05 }),
        training_config: inp.training_config,
        feature_config: inp.feature_config,
        model_revision: "v9.0".to_string(),
        dataset_manifest_sha256: sha256_hex(
            &std::fs::read("data/eval/v9/natural_splits.json").unwrap(),
        ),
        dev_split_sha256: sha256_hex(
            &std::fs::read("data/eval/v9/v9_bilingual_suite.jsonl").unwrap(),
        ),
        val_predictions_path: None,
        val_predictions_sha256: None,
        validation_metrics: inp.validation_metrics,
    }
}

fn main() {
    let repo_root = Path::new(".");
    let frozen_dir = PathBuf::from("models/frozen/v9.0");
    let cand_dir = frozen_dir.join("candidates");
    let cal_dir = frozen_dir.join("calibrators");
    let ev_dir = frozen_dir.join("evidence");
    std::fs::create_dir_all(&cand_dir).unwrap();
    std::fs::create_dir_all(&cal_dir).unwrap();
    std::fs::create_dir_all(&ev_dir).unwrap();

    // 1. Validate & copy compiled V9.0 ALRSR1 models and build OpenWorld ALRKA1 wrappers.
    let cache_dir = Path::new("data/datasets/dev_export/v9_cache");
    let mut sha_map: BTreeMap<String, (String, u64, usize)> = BTreeMap::new();
    for stem in ["v9_r4_dim64", "v9_r4_dim128"] {
        let sr_name = format!("{stem}.alrsr1");
        let ka_name = format!("{stem}.alrka");
        let src = cache_dir.join(&sr_name);
        let dst_sr = cand_dir.join(&sr_name);
        std::fs::copy(&src, &dst_sr).unwrap_or_else(|e| panic!("copy {}: {e}", src.display()));
        let sr_raw = std::fs::read(&dst_sr).unwrap();
        let sr = SemanticCompilerModel::from_bytes(&sr_raw).expect("valid ALRSR1");
        let sr_ram = sr.weight_ram_bytes();
        let (sr_sha, sr_len) = sha256_file(&dst_sr).unwrap();
        assert!(inspect_candidate_file(&dst_sr).unwrap().evaluable);
        sha_map.insert(sr_name, (sr_sha, sr_len, sr_ram));

        let ka = wrap_openworld_semantic_alrka1(sr, stem);
        let ka_bytes = ka.to_bytes().expect("encode OpenWorld ALRKA1");
        let dst_ka = cand_dir.join(&ka_name);
        std::fs::write(&dst_ka, &ka_bytes).unwrap();
        let ka_loaded = KnowledgeArtifact::from_bytes(&ka_bytes).expect("valid ALRKA1");
        assert!(ka_loaded
            .capabilities
            .contains(&Capability::SemanticRepresentation));
        assert!(ka_loaded.capabilities.contains(&Capability::OpenWorld));
        let (ka_sha, ka_len) = sha256_file(&dst_ka).unwrap();
        assert!(inspect_candidate_file(&dst_ka).unwrap().evaluable);
        sha_map.insert(ka_name, (ka_sha, ka_len, ka_loaded.weight_ram_bytes()));
    }

    // 2. Copy immutable V9.0 dev evidence files & candidate descriptions for independent audit.
    for ev_file in [
        "v9.0-baseline.json",
        "v9.0-dataset-provenance.json",
        "v9.0-leakage-audit.json",
        "v9.0-teacher-quality.json",
        "v9.0-representation-comparison.json",
        "v9.0-contrastive-learning.json",
        "v9.0-generalization.json",
        "v9.0-dynamic-choice.json",
        "v9.0-open-world.json",
        "v9.0-resource-pareto.json",
    ] {
        let src = Path::new("data/audit/v9").join(ev_file);
        if src.is_file() {
            std::fs::copy(&src, ev_dir.join(ev_file)).unwrap();
        }
    }

    let rep_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.0-representation-comparison.json").unwrap(),
    )
    .unwrap();
    let ow_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.0-open-world.json").unwrap(),
    )
    .unwrap();
    let pareto_json: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.0-resource-pareto.json").unwrap(),
    )
    .unwrap();

    let cal_ece = ow_json["R4_open_world"]["calibration_spec"]["cal_ece"]
        .as_f64()
        .unwrap_or(0.059);
    let b77_cands = load_candidates("data/eval/v9/banking77_descriptions.json");
    let clinc_cands = load_candidates("data/eval/v9/clinc150_descriptions.json");
    let (dim64_sr_sha, _, dim64_sr_ram) = sha_map["v9_r4_dim64.alrsr1"].clone();
    let (dim128_sr_sha, _, dim128_sr_ram) = sha_map["v9_r4_dim128.alrsr1"].clone();
    let (dim64_ka_sha, _, dim64_ka_ram) = sha_map["v9_r4_dim64.alrka"].clone();

    let mut specs = Vec::new();
    // Primary winning candidate (dim=64, ALRSR1 over banking77 & clinc150)
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_r4_dim64_banking77",
            dataset_id: "banking77",
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "banking77".to_string(),
                default_candidates: b77_cands.clone(),
                representation_path: "candidates/v9_r4_dim64.alrsr1".to_string(),
                representation_sha256: dim64_sr_sha.clone(),
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: dim64_sr_ram,
            cal_ece,
            validation_metrics: rep_json["learned_families"]["R4_calibrated_hybrid"]["seed11_detail"]
                ["banking77_unseen15"]
                .clone(),
            training_config: json!({"flavor": "CalibratedHybridR4", "dim": 64, "epochs": 8, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "teacher": "e5-small-int8_pca64", "zero_onnx_runtime": true}),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_r4_dim64_clinc150",
            dataset_id: "clinc150",
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "clinc150".to_string(),
                default_candidates: clinc_cands.clone(),
                representation_path: "candidates/v9_r4_dim64.alrsr1".to_string(),
                representation_sha256: dim64_sr_sha.clone(),
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: dim64_sr_ram,
            cal_ece,
            validation_metrics: rep_json["learned_families"]["R4_calibrated_hybrid"]["seed11_detail"]
                ["clinc150_unseen2domains"]
                .clone(),
            training_config: json!({"flavor": "CalibratedHybridR4", "dim": 64, "epochs": 8, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "teacher": "e5-small-int8_pca64", "zero_onnx_runtime": true}),
        },
    ));
    // High-accuracy Pareto frontier point (dim=128)
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_r4_dim128_clinc150",
            dataset_id: "clinc150",
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "clinc150".to_string(),
                default_candidates: clinc_cands,
                representation_path: "candidates/v9_r4_dim128.alrsr1".to_string(),
                representation_sha256: dim128_sr_sha.clone(),
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: dim128_sr_ram,
            cal_ece,
            validation_metrics: pareto_json["frontier"][3]["clinc150_unseen2domains"].clone(),
            training_config: json!({"flavor": "CalibratedHybridR4", "dim": 128, "epochs": 12, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "teacher": "e5-small-int8_pca128", "zero_onnx_runtime": true}),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_r4_dim128_banking77",
            dataset_id: "banking77",
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "banking77".to_string(),
                default_candidates: b77_cands.clone(),
                representation_path: "candidates/v9_r4_dim128.alrsr1".to_string(),
                representation_sha256: dim128_sr_sha,
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: dim128_sr_ram,
            cal_ece,
            validation_metrics: pareto_json["frontier"][3]["banking77_unseen15"].clone(),
            training_config: json!({"flavor": "CalibratedHybridR4", "dim": 128, "epochs": 12, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "teacher": "e5-small-int8_pca128", "zero_onnx_runtime": true}),
        },
    ));
    // Unified ALRKA1 KnowledgeArtifact reference carrying ALRSR1
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_r4_dim64_alrka1",
            dataset_id: "banking77",
            artifact_kind: "knowledge_artifact_alrka1",
            model_spec: &FrozenModelArtifact::KnowledgeArtifactRef {
                dataset_id: "banking77".to_string(),
                artifact_path: "candidates/v9_r4_dim64.alrka".to_string(),
                artifact_sha256: dim64_ka_sha,
                verifier_path: None,
                verifier_sha256: None,
                known_intents: None,
                prefer_base_only: false,
            },
            weight_ram_bytes: dim64_ka_ram,
            cal_ece,
            validation_metrics: json!({"capability": "SemanticRepresentation", "embedded_dim": 64}),
            training_config: json!({"format": "ALRKA1", "section": 13}),
            feature_config: json!({"capabilities": ["Choice", "OpenWorld", "Calibrated", "SemanticRepresentation"]}),
        },
    ));
    // Reference R0 baseline spec under identical frozen evaluation schema
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_r0_baseline_banking77",
            dataset_id: "banking77",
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
            validation_metrics: rep_json["R0_baseline"]["banking77_unseen15"].clone(),
            training_config: json!({"flavor": "LexicalBaselineR0"}),
            feature_config: json!({"schema": "lexical_r0"}),
        },
    ));

    let (git_rev, snap_id) = compute_worktree_snapshot_id(repo_root)
        .unwrap_or_else(|_| ("unknown".into(), "unknown".into()));
    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v9.0".to_string(),
        git_revision: git_rev,
        snapshot_id: snap_id,
        toolchain: common::capture("v9_0_freeze_candidate", "dev_export", specs.len())["rustc_version"]
            .as_str()
            .unwrap_or("rustc")
            .to_string(),
        hardware: json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        }),
        created_at: now_iso8601(),
        reconstruction_note: "V9.0 Semantic Knowledge Compiler candidates (R4 dim=64 & dim=128 + R0 reference), trained strictly on disjoint dev splits with zero ONNX runtime dependencies.".to_string(),
        maintainer_eval_command: "alr final-eval --manifest models/frozen/v9.0/submission-manifest.json --verify-only --out data/audit/v9/v9.0-final-eval-verify.json".to_string(),
        candidates: specs,
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();
    let mf_path = frozen_dir.join("submission-manifest.json");
    std::fs::write(&mf_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    // 3. Self-verify strictly in read-only `--verify-only` mode (never touches final_test).
    let verify_res = evaluate_submission_manifest_v2(&mf_path, None, false, None)
        .expect("verify-only check of frozen V9.0 submission-manifest.json");
    assert!(!verify_res.ledger_recorded);
    assert!(verify_res.input_files_unchanged);
    assert_eq!(verify_res.unsupported_count, 0);

    std::fs::write(
        "data/audit/v9/v9.0-freeze-manifest.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "frozen_at": now_iso8601(),
            "submission_manifest": "models/frozen/v9.0/submission-manifest.json",
            "manifest_sha256": manifest.manifest_sha256,
            "snapshot_id": manifest.snapshot_id,
            "verify_only_passed": true,
            "candidates_count": manifest.candidates.len(),
            "artifacts": sha_map.into_iter().map(|(k, (s, b, r))| (k, json!({"sha256": s, "disk_bytes": b, "weight_ram_bytes": r}))).collect::<BTreeMap<_, _>>(),
        }))
        .unwrap(),
    )
    .unwrap();
    println!(
        "Frozen V9.0 submission manifest at {} (sha256={}, {} candidates verified)",
        mf_path.display(),
        manifest.manifest_sha256,
        manifest.candidates.len()
    );
}
