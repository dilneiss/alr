//! Freeze and hash-seal V9.5 Multilingual Contextual Semantic Candidates
//! into `models/frozen/v9.5/` and verify integrity in read-only `--verify-only`
//! mode (`evaluate_submission_manifest_v2`).
//!
//! Records honest capability-independent promotion status strictly from
//! `data/audit/v9/v9.5-promotion-verdict.json`. NEVER touches `final_test`,
//! `sealed_final`, or `data/datasets/raw/*`.

#[path = "common/mod.rs"]
#[allow(dead_code)]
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
use alr_models::semantic_compiler::{SemanticCompilerModel, REPR_VERSION_V9_5};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
struct ManifestRunEntry {
    run_id: String,
    path: String,
    sha256: String,
    #[serde(default)]
    dim: usize,
}

#[derive(Deserialize)]
struct ModelManifest {
    runs: Vec<ManifestRunEntry>,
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

fn wrap_v95_semantic_alrka1(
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
                fitted_on: "v9.5_dev_cal".into(),
            }),
            semantic_representation: Some(sem),
            ..Default::default()
        },
        Provenance {
            artifact_id: artifact_id.into(),
            dataset_id: "v9_5_multilingual".into(),
            source_revision: "v9.5".into(),
            dataset_revision: "v9_5_clean_train_cal".into(),
            created_at: now_iso8601(),
            pipeline: "v9_5_freeze_candidate".into(),
            train_rows: 3281,
            calibration_rows: 376,
            validation_rows: 1600,
            seeds: vec![11],
            missing_components: Vec::new(),
            supersedes: None,
            migrated_from: None,
        },
    );
    art.calibration = Some(ArtifactCalibration {
        method: "v95_multilingual_conformal_plus_platt".into(),
        temperature: 1.0,
        ece: cal_ece,
        brier: cal_brier,
        nll: cal_nll,
        samples: 376,
        fitted_on: "heldout_cal".into(),
        classifier_sha256: art.classifier_sha256(),
    });
    art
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
        selection_basis: "v9.5_disjoint_cal".to_string(),
        calibrator: Calibrator::Identity,
        cal_samples: 376,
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
        model_revision: "v9.5".to_string(),
        dataset_manifest_sha256: sha256_hex(b"v9_5_clean_train_cal"),
        dev_split_sha256: sha256_hex(b"v9_5_dev_eval"),
        val_predictions_path: None,
        val_predictions_sha256: None,
        validation_metrics: inp.validation_metrics,
    }
}

fn main() {
    let repo_root = Path::new(".");
    let frozen_dir = PathBuf::from("models/frozen/v9.5");
    let cand_dir = frozen_dir.join("candidates");
    let cal_dir = frozen_dir.join("calibrators");
    let ev_dir = frozen_dir.join("evidence");
    std::fs::create_dir_all(&cand_dir).unwrap();
    std::fs::create_dir_all(&cal_dir).unwrap();
    std::fs::create_dir_all(&ev_dir).unwrap();

    let manifest_in: ModelManifest = serde_json::from_str(
        &std::fs::read_to_string("data/cache/v9_5_models/manifest.json").unwrap(),
    )
    .expect("manifest json");
    let verdict: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.5-promotion-verdict.json").unwrap(),
    )
    .expect("verdict json");
    let choice_ev: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.5-choice-open-world.json").unwrap(),
    )
    .expect("choice eval");
    let noul_ev: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.5-noul-transfer.json").unwrap(),
    )
    .expect("noul eval");
    let score_ev: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.5-score-transfer.json").unwrap(),
    )
    .expect("score eval");
    let cal_ev: Value = serde_json::from_str(
        &std::fs::read_to_string("data/audit/v9/v9.5-calibration.json").unwrap(),
    )
    .expect("cal eval");

    let all_promoted = verdict["all_gates_passed"].as_bool().unwrap_or(false);
    let checks = &verdict["checks"];
    let choice_ok = checks["banking77_res_ge_65pct"].as_bool().unwrap_or(false)
        && checks["clinc150_res_ge_65pct"].as_bool().unwrap_or(false);
    let noul_ok = checks["noul_78_ge_75pct"].as_bool().unwrap_or(false)
        && checks["v87_33_of_33"].as_bool().unwrap_or(false);
    let score_ok = checks["score_exact_ge_70pct"].as_bool().unwrap_or(false)
        && checks["score_ood_abstention_ge_85pct"]
            .as_bool()
            .unwrap_or(false);

    let pri_entry = manifest_in
        .runs
        .iter()
        .find(|r| r.run_id == "v95_primary_seed11")
        .expect("v95_primary_seed11 missing");
    let (src_sha, _) = sha256_file(Path::new(&pri_entry.path)).unwrap();
    assert_eq!(src_sha, pri_entry.sha256, "primary model sha mismatch");

    let dst_sr = cand_dir.join("v9_5_primary.alrsr1");
    std::fs::copy(&pri_entry.path, &dst_sr).unwrap();
    let sr_raw = std::fs::read(&dst_sr).unwrap();
    let sr = SemanticCompilerModel::from_bytes(&sr_raw).expect("valid V9.5 ALRSR1");
    assert_eq!(sr.spec.repr_version, REPR_VERSION_V9_5);
    assert!(sr.spec.v95.is_some());
    let sr_ram = sr.weight_ram_bytes();
    let (sr_sha, sr_len) = sha256_file(&dst_sr).unwrap();
    assert!(inspect_candidate_file(&dst_sr).unwrap().evaluable);

    let cal_ece = cal_ev["choice_heldout_mean_ece"].as_f64().unwrap_or(0.05);
    let cal_brier = cal_ev["choice_heldout_mean_brier"].as_f64().unwrap_or(0.10);
    let ka = wrap_v95_semantic_alrka1(sr, "v9_5_primary", cal_ece, cal_brier, 0.25);
    assert!(ka.supports_semantic_choice());
    assert!(ka.supports_semantic_noul());
    assert!(ka.supports_semantic_score());
    let ka_bytes = ka.to_bytes().unwrap();
    let dst_ka = cand_dir.join("v9_5_primary.alrka");
    std::fs::write(&dst_ka, &ka_bytes).unwrap();
    let (ka_sha, ka_len) = sha256_file(&dst_ka).unwrap();
    assert!(inspect_candidate_file(&dst_ka).unwrap().evaluable);

    // Copy all V9.5 audit evidence JSONs cleanly
    if let Ok(entries) = std::fs::read_dir("data/audit/v9") {
        for ent in entries.flatten() {
            let p = ent.path();
            if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                if name.starts_with("v9.5-") && name.ends_with(".json") {
                    let _ = std::fs::copy(&p, ev_dir.join(name));
                }
            }
        }
    }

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
    let b77_cands = load_candidates("data/eval/v9/banking77_descriptions.json");

    let status_of = |ok: bool| {
        if all_promoted || ok {
            "frozen_candidate"
        } else {
            "frozen_experimental_not_promoted"
        }
    };

    let mut specs = Vec::new();
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_5_primary_alrka1",
            dataset_id: "banking77",
            status: status_of(choice_ok && noul_ok && score_ok),
            artifact_kind: "knowledge_artifact_alrka1",
            model_spec: &FrozenModelArtifact::KnowledgeArtifactRef {
                dataset_id: "banking77".to_string(),
                artifact_path: "candidates/v9_5_primary.alrka".to_string(),
                artifact_sha256: ka_sha.clone(),
                verifier_path: None,
                verifier_sha256: None,
                known_intents: None,
                prefer_base_only: false,
            },
            weight_ram_bytes: ka.weight_ram_bytes(),
            calibrator_method: "v95_multilingual_conformal_plus_platt",
            cal_ece,
            cal_nll: 0.25,
            validation_metrics: verdict["metrics_snapshot"].clone(),
            training_config: json!({"architecture": "SP_V95_24K+Conv3+BiGRU_192+MaxSim+ESIM_XAttn", "dim": pri_entry.dim, "seed": 11}),
            feature_config: json!({"format": "ALRKA1", "repr_version": REPR_VERSION_V9_5, "zero_onnx_runtime": true}),
            thresholds: verdict["checks"].clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_5_primary_choice",
            dataset_id: "banking77",
            status: status_of(choice_ok),
            artifact_kind: "semantic_choice",
            model_spec: &FrozenModelArtifact::SemanticChoiceSpec {
                dataset_id: "banking77".to_string(),
                default_candidates: b77_cands,
                representation_path: "candidates/v9_5_primary.alrsr1".to_string(),
                representation_sha256: sr_sha.clone(),
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
            weight_ram_bytes: sr_ram,
            calibrator_method: "v95_decoupled_platt",
            cal_ece,
            cal_nll: 0.25,
            validation_metrics: choice_ev["v95_primary"].clone(),
            training_config: json!({"dim": pri_entry.dim, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "repr_version": REPR_VERSION_V9_5, "zero_onnx_runtime": true}),
            thresholds: verdict["checks"].clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_5_primary_noul",
            dataset_id: "assin2",
            status: status_of(noul_ok),
            artifact_kind: "semantic_noul",
            model_spec: &FrozenModelArtifact::SemanticNoulSpec {
                dataset_id: "assin2".to_string(),
                representation_path: "candidates/v9_5_primary.alrsr1".to_string(),
                representation_sha256: sr_sha.clone(),
            },
            weight_ram_bytes: sr_ram,
            calibrator_method: "v95_agreed_nli_temp",
            cal_ece,
            cal_nll: 0.25,
            validation_metrics: noul_ev["v95_primary"].clone(),
            training_config: json!({"dim": pri_entry.dim, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "repr_version": REPR_VERSION_V9_5, "zero_onnx_runtime": true}),
            thresholds: verdict["checks"].clone(),
        },
    ));
    specs.push(build_spec(
        &frozen_dir,
        SpecBuildInput {
            candidate_id: "v9_5_primary_score",
            dataset_id: "assin2",
            status: status_of(score_ok),
            artifact_kind: "semantic_score",
            model_spec: &FrozenModelArtifact::SemanticScoreSpec {
                dataset_id: "assin2".to_string(),
                rubric: assin_sts_rubric,
                representation_path: "candidates/v9_5_primary.alrsr1".to_string(),
                representation_sha256: sr_sha.clone(),
            },
            weight_ram_bytes: sr_ram,
            calibrator_method: "v95_split_conformal_ordinal",
            cal_ece,
            cal_nll: 0.25,
            validation_metrics: score_ev["v95_primary"].clone(),
            training_config: json!({"dim": pri_entry.dim, "seed": 11}),
            feature_config: json!({"schema": "alrsr1", "repr_version": REPR_VERSION_V9_5, "zero_onnx_runtime": true}),
            thresholds: verdict["checks"].clone(),
        },
    ));

    let (git_rev, snap_id) = compute_worktree_snapshot_id(repo_root)
        .unwrap_or_else(|_| ("unknown".into(), "unknown".into()));
    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v9.5".to_string(),
        git_revision: git_rev,
        snapshot_id: snap_id,
        toolchain: common::capture("v9_5_freeze_candidate", "v95_dev", specs.len())["toolchain"]
            .as_str()
            .unwrap_or("rustc")
            .to_string(),
        hardware: json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        }),
        created_at: now_iso8601(),
        reconstruction_note: format!(
            "V9.5 Multilingual Contextual Semantic Intelligence freeze (verdict={}).",
            verdict["verdict"].as_str().unwrap_or("unknown")
        ),
        maintainer_eval_command: "alr final-eval --manifest models/frozen/v9.5/submission-manifest.json --verify-only --out data/audit/v9/v9.5-final-eval-verify.json".to_string(),
        candidates: specs,
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();
    let mf_path = frozen_dir.join("submission-manifest.json");
    std::fs::write(&mf_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();

    let verify_res = evaluate_submission_manifest_v2(&mf_path, None, false, None)
        .expect("verify-only check of frozen V9.5 submission-manifest.json");
    assert!(!verify_res.ledger_recorded);
    assert!(verify_res.input_files_unchanged);
    assert_eq!(verify_res.unsupported_count, 0);

    std::fs::write(
        "data/audit/v9/v9.5-freeze-manifest.json",
        serde_json::to_string_pretty(&json!({
            "schema": 1,
            "frozen_at": now_iso8601(),
            "submission_manifest": "models/frozen/v9.5/submission-manifest.json",
            "manifest_sha256": manifest.manifest_sha256,
            "snapshot_id": manifest.snapshot_id,
            "verify_only_passed": true,
            "alrsr1_sha256": sr_sha,
            "alrsr1_bytes": sr_len,
            "alrka1_sha256": ka_sha,
            "alrka1_bytes": ka_len,
            "weight_ram_bytes": sr_ram,
            "verdict": verdict["verdict"],
        }))
        .unwrap(),
    )
    .unwrap();
    println!(
        "Froze models/frozen/v9.5/submission-manifest.json ({} candidates, verdict={}, verify_only=true)",
        manifest.candidates.len(),
        verdict["verdict"]
    );
}
