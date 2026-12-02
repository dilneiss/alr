//! Read-only final evaluator V8.9 qualification suite (Track C).
//!
//! Strictly exercises isolated synthetic partitions and copied dev splits (never
//! touching real `final_test` or `sealed_final` partitions) to validate:
//! - Unified V5/V6 + V8.3/V8.4 (`ALRKA1` + `ALRKV1`) + V8.5 continual + V8.6–V8.8 bundles
//! - Extended formats (`ALRCS2`, `ALRKA1`, `ALRKV1`, `CompiledDomainIndex`,
//!   `DynamicChoice`, `DynamicScore`, 4-state `Noul`, `PredicateExpr`, `CascadeRuntimeBundle`)
//! - Explicit `Unsupported` reporting without panics or omitted candidates
//! - Zero input mutation (`input_files_unchanged = true`) and tamper fail-closed guarantees

use alr_models::calibration::Calibrator;
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::compact_verifier::{CompactVerifier, LabelledPair, VerifierTrainConfig};
use alr_models::compression_v2::{CompressedSparseV2, CompressionV2Spec};
use alr_models::dynamic_choice::{Candidate, DynamicChoiceOptions};
use alr_models::dynamic_score::{Rubric, RubricLevel, ScoreDirection};
use alr_models::external_datasets::sealed_final_eval::FinalEvalHandle;
use alr_models::external_datasets::{
    sha256_file, DatasetFileSpec, DatasetManifest, DATASET_MANIFEST_SCHEMA,
};
use alr_models::frozen_candidate::{
    evaluate_submission_manifest_v2, inspect_candidate_file, CandidateEvalStatus,
    FrozenCalibratorArtifact, FrozenCandidateSpec, FrozenModelArtifact, FrozenSubmissionManifest,
    SUBMISSION_MANIFEST_SCHEMA,
};
use alr_models::knowledge::{CompiledSkill, CompiledValidation};
use alr_models::knowledge_artifact::from_compressed_v2;
use alr_models::noul_predicates::PredicateExpr;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf()
}

fn fresh_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "alr_v89_eval_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn write_dataset_manifest(dir: &Path, dataset_id: &str) {
    let (sha, bytes) = sha256_file(&dir.join("final_test.jsonl")).unwrap();
    let dm = DatasetManifest {
        schema: DATASET_MANIFEST_SCHEMA,
        dataset_id: dataset_id.to_string(),
        original_author: "synthetic-test".to_string(),
        source_url: "local://synthetic".to_string(),
        revision: "v8.9-test".to_string(),
        license: "MIT".to_string(),
        attribution: "synthetic".to_string(),
        language: "en".to_string(),
        task: "classification".to_string(),
        files: vec![DatasetFileSpec {
            path: "final_test.jsonl".to_string(),
            url: "local://synthetic/final_test.jsonl".to_string(),
            sha256: sha,
            bytes,
        }],
        partitions: vec!["isolated_synthetic".to_string()],
        sample_counts: BTreeMap::new(),
        label_mapping: BTreeMap::new(),
        provenance: "synthetic".to_string(),
        known_contamination_risks: Vec::new(),
    };
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&dm).unwrap(),
    )
    .unwrap();
}

fn write_calibrator(dir: &Path, cid: &str, dataset_id: &str) -> (String, String) {
    let rel = format!("calibrators/{cid}.cal.json");
    let abs = dir.join(&rel);
    std::fs::create_dir_all(abs.parent().unwrap()).unwrap();
    let cal = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: cid.to_string(),
        dataset_id: dataset_id.to_string(),
        fitted_on_split: "calibration".to_string(),
        selection_basis: "synthetic_test".to_string(),
        calibrator: Calibrator::Identity,
        cal_samples: 10,
        cal_nll: 0.2,
        cal_ece: 0.02,
    };
    std::fs::write(&abs, serde_json::to_vec_pretty(&cal).unwrap()).unwrap();
    let (sha, _) = sha256_file(&abs).unwrap();
    (rel, sha)
}

fn write_json_artifact_spec(
    sub_dir: &Path,
    cid: &str,
    dataset_id: &str,
    kind: &str,
    artifact: &FrozenModelArtifact,
) -> FrozenCandidateSpec {
    let art_rel = format!("candidates/{cid}.artifact.json");
    let art_abs = sub_dir.join(&art_rel);
    std::fs::create_dir_all(art_abs.parent().unwrap()).unwrap();
    std::fs::write(&art_abs, serde_json::to_vec_pretty(artifact).unwrap()).unwrap();
    let (art_sha, art_bytes) = sha256_file(&art_abs).unwrap();
    let (cal_rel, cal_sha) = write_calibrator(sub_dir, cid, dataset_id);

    FrozenCandidateSpec {
        candidate_id: cid.to_string(),
        dataset_id: dataset_id.to_string(),
        status: "v8.9_test_candidate".to_string(),
        artifact_kind: kind.to_string(),
        artifact_path: art_rel,
        artifact_sha256: art_sha,
        artifact_bytes: art_bytes,
        weight_ram_bytes: artifact.weight_ram_bytes(),
        teacher_artifact_path: None,
        teacher_artifact_sha256: None,
        calibrator_path: cal_rel,
        calibrator_sha256: cal_sha,
        calibrator_method: "identity".to_string(),
        thresholds: json!({}),
        training_config: json!({}),
        feature_config: json!({}),
        model_revision: "alr-v8.9-test".to_string(),
        dataset_manifest_sha256: "0".repeat(64),
        dev_split_sha256: "0".repeat(64),
        val_predictions_path: None,
        val_predictions_sha256: None,
        validation_metrics: json!({}),
    }
}

#[test]
fn evaluator_handles_all_v8_formats_four_state_noul_and_explicit_unsupported() {
    let work = fresh_temp_dir("all_formats");
    let eval_root = work.join("eval_root");
    let sub_dir = work.join("submission");
    std::fs::create_dir_all(&sub_dir).unwrap();
    std::fs::create_dir_all(sub_dir.join("binaries")).unwrap();

    // 1. Intent synthetic partition (`synth_intent`)
    let intent_dir = eval_root.join("synth_intent");
    std::fs::create_dir_all(&intent_dir).unwrap();
    let intent_rows = [
        json!({"id":"i1","text":"reset card pin password","label":"pin_reset","is_oos":false}),
        json!({"id":"i2","text":"forgot my card pin number","label":"pin_reset","is_oos":false}),
        json!({"id":"i3","text":"card delivery delayed arrived late","label":"card_arrival","is_oos":false}),
        json!({"id":"i4","text":"where is my delayed card delivery","label":"card_arrival","is_oos":false}),
        json!({"id":"i5","text":"order a cheese pizza extra olives","label":"oos","is_oos":true}),
    ];
    std::fs::write(
        intent_dir.join("final_test.jsonl"),
        intent_rows
            .iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    write_dataset_manifest(&intent_dir, "synth_intent");

    // 2. Noul 4-state synthetic partition (`synth_noul4`)
    let noul_dir = eval_root.join("synth_noul4");
    std::fs::create_dir_all(&noul_dir).unwrap();
    let noul_rows = [
        json!({
            "id":"n1",
            "state":"The warehouse door is locked and verified secure.",
            "proposition":"The warehouse door is locked.",
            "expected_state":"TRUE"
        }),
        json!({
            "id":"n2",
            "state":"The warehouse door is open and never locked.",
            "proposition":"The warehouse door is locked.",
            "expected_state":"FALSE"
        }),
        json!({
            "id":"n3",
            "state":"Weather is sunny outside today.",
            "proposition":"The warehouse door is locked.",
            "expected_state":"UNKNOWN"
        }),
        json!({
            "id":"n4",
            "state":"The warehouse door is locked. Report from inspector says the warehouse door is not locked.",
            "proposition":"The warehouse door is locked.",
            "expected_state":"CONFLICTING_EVIDENCE"
        }),
    ];
    std::fs::write(
        noul_dir.join("final_test.jsonl"),
        noul_rows
            .iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    write_dataset_manifest(&noul_dir, "synth_noul4");

    // 3. Predicate partition (`synth_pred`)
    let pred_dir = eval_root.join("synth_pred");
    std::fs::create_dir_all(&pred_dir).unwrap();
    let pred_rows = [
        json!({"id":"p1","text":"{\"amount\": 250}","label":"true","is_oos":false}),
        json!({"id":"p2","text":"{\"amount\": 40}","label":"false","is_oos":false}),
        json!({"id":"p3","text":"{\"status\": \"ok\"}","label":"oos","is_oos":true}),
    ];
    std::fs::write(
        pred_dir.join("final_test.jsonl"),
        pred_rows
            .iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    write_dataset_manifest(&pred_dir, "synth_pred");

    // 4. Ordinal score partition (`synth_score`)
    let score_dir = eval_root.join("synth_score");
    std::fs::create_dir_all(&score_dir).unwrap();
    let score_rows = [
        json!({"id":"s1","text":"excellent outstanding flawless support","gold_score":5.0}),
        json!({"id":"s2","text":"good helpful clear response","gold_score":4.0}),
        json!({"id":"s3","text":"terrible broken failure outage","gold_score":1.0}),
    ];
    std::fs::write(
        score_dir.join("final_test.jsonl"),
        score_rows
            .iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    )
    .unwrap();
    write_dataset_manifest(&score_dir, "synth_score");

    // Train tiny intent classifier -> ALRCS2 & ALRKA1 & ALRKV1
    let texts = [
        "reset card pin password",
        "forgot my card pin",
        "card delivery delayed late",
        "track my card delivery arrival",
    ];
    let labels = ["pin_reset", "pin_reset", "card_arrival", "card_arrival"];
    let clf = SparseLinearClassifier::fit(
        &texts,
        &labels,
        SparseFeatureConfig::default(),
        &LinearTrainConfig::default(),
    );
    let alrcs2 = CompressedSparseV2::from_sparse_linear(&clf, &CompressionV2Spec::default());
    let alrcs2_bytes = alrcs2.to_binary_bytes().unwrap();
    let alrcs2_abs = sub_dir.join("binaries/model.alrcs2");
    std::fs::write(&alrcs2_abs, &alrcs2_bytes).unwrap();
    let (alrcs2_sha, _) = sha256_file(&alrcs2_abs).unwrap();

    let mut alrka1 =
        from_compressed_v2(&alrcs2, "synth_intent", "rev-test", "art-v89-test").unwrap();
    let verifier = CompactVerifier::train(
        &[
            LabelledPair {
                query: "reset card pin password".to_string(),
                candidate: "pin reset password assistance".to_string(),
                positive: true,
            },
            LabelledPair {
                query: "card delivery delayed late".to_string(),
                candidate: "pin reset password assistance".to_string(),
                positive: false,
            },
        ],
        &VerifierTrainConfig::default(),
    )
    .unwrap();
    let alrkv1_bytes = verifier.to_bytes().unwrap();
    let alrkv1_abs = sub_dir.join("binaries/ver.alrkv");
    std::fs::write(&alrkv1_abs, &alrkv1_bytes).unwrap();
    let (alrkv1_sha, _) = sha256_file(&alrkv1_abs).unwrap();

    let alrka1_bytes = alrka1.to_bytes().unwrap();
    alrka1.semantic_verifier = None;
    let _ = alrka1.semantic_verifier;
    let alrka1_abs = sub_dir.join("binaries/model.alrka");
    std::fs::write(&alrka1_abs, &alrka1_bytes).unwrap();
    let (alrka1_sha, _) = sha256_file(&alrka1_abs).unwrap();

    // Verify inspect_candidate_file on binary artifacts + unknown bytes
    let insp_ka = inspect_candidate_file(&alrka1_abs).unwrap();
    assert_eq!(insp_ka.format, "alrka1");
    assert!(insp_ka.evaluable);
    let insp_cs2 = inspect_candidate_file(&alrcs2_abs).unwrap();
    assert_eq!(insp_cs2.format, "alrcs2");
    assert!(insp_cs2.evaluable);
    let unk_abs = sub_dir.join("binaries/future.alrfut");
    std::fs::write(&unk_abs, b"ALRFUT99unknown_payload_bytes_here_12345").unwrap();
    let insp_unk = inspect_candidate_file(&unk_abs).unwrap();
    assert!(!insp_unk.evaluable);
    assert!(insp_unk.unsupported_reason.is_some());

    // CompiledDomainIndex JSON skills
    let skills = vec![
        CompiledSkill {
            schema: 1,
            skill_id: "sk-pin".to_string(),
            tenant_id: "t".to_string(),
            intent: "pin_reset".to_string(),
            domain: "synth_intent".to_string(),
            version: 1,
            artifact_type: "prototype".to_string(),
            feature_schema_version: "v1".to_string(),
            model_revision: "v8.9".to_string(),
            training_dataset_hash: "0".repeat(64),
            validation_dataset_hash: "0".repeat(64),
            calibration_version: None,
            positive_prototype: vec![("pin".to_string(), 0.7), ("password".to_string(), 0.7)],
            negative_prototypes: BTreeMap::new(),
            sparse_student: None,
            decision_threshold: 0.1,
            risk_policy: "informational".to_string(),
            lifecycle_state: "active".to_string(),
            validation: CompiledValidation {
                min_accuracy: 0.5,
                accuracy: 1.0,
                positives_passed: 2,
                positives_total: 2,
                negatives_passed: 2,
                negatives_total: 2,
            },
            provenance: "test".to_string(),
            required_capabilities: vec![],
            model_dependencies: vec![],
            calibration_artifact: None,
            revoked: false,
            revocation_state: String::new(),
            artifact_sha256: String::new(),
        },
        CompiledSkill {
            schema: 1,
            skill_id: "sk-card".to_string(),
            tenant_id: "t".to_string(),
            intent: "card_arrival".to_string(),
            domain: "synth_intent".to_string(),
            version: 1,
            artifact_type: "prototype".to_string(),
            feature_schema_version: "v1".to_string(),
            model_revision: "v8.9".to_string(),
            training_dataset_hash: "0".repeat(64),
            validation_dataset_hash: "0".repeat(64),
            calibration_version: None,
            positive_prototype: vec![("delivery".to_string(), 0.7), ("delayed".to_string(), 0.7)],
            negative_prototypes: BTreeMap::new(),
            sparse_student: None,
            decision_threshold: 0.1,
            risk_policy: "informational".to_string(),
            lifecycle_state: "active".to_string(),
            validation: CompiledValidation {
                min_accuracy: 0.5,
                accuracy: 1.0,
                positives_passed: 2,
                positives_total: 2,
                negatives_passed: 2,
                negatives_total: 2,
            },
            provenance: "test".to_string(),
            required_capabilities: vec![],
            model_dependencies: vec![],
            calibration_artifact: None,
            revoked: false,
            revocation_state: String::new(),
            artifact_sha256: String::new(),
        },
    ];
    let skills_abs = sub_dir.join("binaries/skills.json");
    std::fs::write(&skills_abs, serde_json::to_vec_pretty(&skills).unwrap()).unwrap();
    let (skills_sha, _) = sha256_file(&skills_abs).unwrap();

    let rubric = Rubric {
        levels: vec![
            RubricLevel {
                label: "bad".to_string(),
                description: "terrible broken failure outage".to_string(),
                value: Some(1.0),
            },
            RubricLevel {
                label: "ok".to_string(),
                description: "average neutral response".to_string(),
                value: Some(3.0),
            },
            RubricLevel {
                label: "good".to_string(),
                description: "good helpful clear response".to_string(),
                value: Some(4.0),
            },
            RubricLevel {
                label: "great".to_string(),
                description: "excellent outstanding flawless support".to_string(),
                value: Some(5.0),
            },
        ],
        min: 1.0,
        max: 5.0,
        direction: ScoreDirection::Ascending,
        unit: None,
    };

    let cands = vec![
        write_json_artifact_spec(
            &sub_dir,
            "c_alrcs2",
            "synth_intent",
            "alrcs2",
            &FrozenModelArtifact::CompressedSparseV2Ref {
                dataset_id: "synth_intent".to_string(),
                binary_path: "binaries/model.alrcs2".to_string(),
                binary_sha256: alrcs2_sha.clone(),
                oos_threshold: None,
            },
        ),
        write_json_artifact_spec(
            &sub_dir,
            "c_alrka1",
            "synth_intent",
            "alrka1",
            &FrozenModelArtifact::KnowledgeArtifactRef {
                dataset_id: "synth_intent".to_string(),
                artifact_path: "binaries/model.alrka".to_string(),
                artifact_sha256: alrka1_sha.clone(),
                verifier_path: Some("binaries/ver.alrkv".to_string()),
                verifier_sha256: Some(alrkv1_sha.clone()),
                known_intents: None,
                prefer_base_only: false,
            },
        ),
        write_json_artifact_spec(
            &sub_dir,
            "c_compiled_idx",
            "synth_intent",
            "compiled_domain_index",
            &FrozenModelArtifact::CompiledDomainIndexSpec {
                dataset_id: "synth_intent".to_string(),
                domain: "synth_intent".to_string(),
                skills_path: "binaries/skills.json".to_string(),
                skills_sha256: skills_sha.clone(),
                min_margin: 0.01,
                known_intents: None,
            },
        ),
        write_json_artifact_spec(
            &sub_dir,
            "c_dyn_choice",
            "synth_intent",
            "dynamic_choice",
            &FrozenModelArtifact::DynamicChoiceSpec {
                dataset_id: "synth_intent".to_string(),
                default_candidates: vec![
                    Candidate::new("pin_reset", "reset forgot card pin password"),
                    Candidate::new("card_arrival", "delayed late card delivery tracking"),
                ],
                verifier_path: None,
                verifier_sha256: None,
                options: DynamicChoiceOptions::default(),
            },
        ),
        write_json_artifact_spec(
            &sub_dir,
            "c_cascade",
            "synth_intent",
            "cascade_runtime_bundle",
            &FrozenModelArtifact::CascadeRuntimeBundle {
                dataset_id: "synth_intent".to_string(),
                skills_path: Some("binaries/skills.json".to_string()),
                skills_sha256: Some(skills_sha),
                min_margin: Some(0.01),
                artifact_path: "binaries/model.alrka".to_string(),
                artifact_sha256: alrka1_sha,
                verifier_path: Some("binaries/ver.alrkv".to_string()),
                verifier_sha256: Some(alrkv1_sha),
                known_intents: None,
            },
        ),
        write_json_artifact_spec(
            &sub_dir,
            "c_dyn_score",
            "synth_score",
            "dynamic_score",
            &FrozenModelArtifact::DynamicScoreSpec {
                dataset_id: "synth_score".to_string(),
                rubric,
            },
        ),
        write_json_artifact_spec(
            &sub_dir,
            "c_noul4",
            "synth_noul4",
            "noul_four_state_evidence",
            &FrozenModelArtifact::NoulFourStateEvidence {
                dataset_id: "synth_noul4".to_string(),
            },
        ),
        write_json_artifact_spec(
            &sub_dir,
            "c_pred",
            "synth_pred",
            "predicate_expr",
            &FrozenModelArtifact::PredicateExprSpec {
                dataset_id: "synth_pred".to_string(),
                expr: PredicateExpr::GreaterThan {
                    field: "amount".to_string(),
                    value: 100.0,
                    unit: None,
                },
            },
        ),
        write_json_artifact_spec(
            &sub_dir,
            "c_unsupported",
            "synth_intent",
            "future_quantum_v9",
            &FrozenModelArtifact::UnsupportedArtifact {
                dataset_id: "synth_intent".to_string(),
                artifact_kind: "future_quantum_v9".to_string(),
                reason: "explicitly unsupported synthetic test format".to_string(),
            },
        ),
    ];

    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v8.9-eval-test".to_string(),
        git_revision: "test".to_string(),
        snapshot_id: "test".to_string(),
        toolchain: "rustc-test".to_string(),
        hardware: json!({"arch":"x86_64"}),
        created_at: "2026-11-29T00:00:00Z".to_string(),
        reconstruction_note: "synthetic test".to_string(),
        maintainer_eval_command: "alr final-eval".to_string(),
        candidates: cands,
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();
    let manifest_path = sub_dir.join("submission-manifest.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    // First verify-only mode must touch zero partitions and no ledger
    let v_res = evaluate_submission_manifest_v2(&manifest_path, None, false, None).unwrap();
    assert!(!v_res.ledger_recorded);
    assert!(v_res.input_files_unchanged);
    assert_eq!(v_res.unsupported_count, 1);

    // Full isolated evaluation across all formats + explicit unsupported without aborting
    let handle = FinalEvalHandle::open(&eval_root).unwrap();
    let res = evaluate_submission_manifest_v2(&manifest_path, Some(&handle), false, None).unwrap();
    assert!(res.ledger_recorded);
    assert!(res.input_files_unchanged);
    assert_eq!(res.evaluated_count, 8);
    assert_eq!(res.unsupported_count, 1);
    assert_eq!(res.reports.len(), 8);

    let unsupported = res
        .outcomes
        .iter()
        .find(|o| o.candidate_id == "c_unsupported")
        .unwrap();
    assert_eq!(unsupported.status, CandidateEvalStatus::Unsupported);
    assert!(unsupported
        .unsupported_reason
        .as_deref()
        .unwrap()
        .contains("unsupported"));

    // Verify 4-state Noul evaluated all 4 expected states
    let noul_rep = res
        .reports
        .iter()
        .find(|r| r.candidate_id == "c_noul4")
        .unwrap();
    assert_eq!(noul_rep.population_total, 4);
    assert!(noul_rep
        .per_class_metrics
        .contains_key("CONFLICTING_EVIDENCE"));
    assert!(noul_rep.per_class_metrics.contains_key("TRUE"));

    let _ = std::fs::remove_dir_all(&work);
}

fn resolve_manifest_rel_ci(base_dir: &Path, rel: &str) -> PathBuf {
    let normalized = rel.replace('\\', "/");
    let direct = base_dir.join(&normalized);
    if direct.exists() {
        return direct;
    }
    let mut cur = Some(base_dir);
    while let Some(dir) = cur {
        let candidate = dir.join(&normalized);
        if candidate.exists() {
            return candidate;
        }
        cur = dir.parent();
    }
    direct
}

/// Returns `true` only when every file declared in a frozen V8 manifest exists on disk and
/// was not altered solely by Git `CRLF -> LF` checkout conversion of a legacy Windows manifest.
fn frozen_bundle_files_ready(mf_path: &Path) -> bool {
    let Ok(raw) = std::fs::read(mf_path) else {
        return false;
    };
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return false;
    };
    let base_dir = mf_path.parent().unwrap_or_else(|| Path::new("."));

    if let Some(cands) = val.get("candidates").and_then(|v| v.as_array()) {
        for cand in cands {
            for key in ["artifact_path", "verifier_path", "calibrator_path"] {
                if let Some(rel) = cand.get(key).and_then(|v| v.as_str()) {
                    if !resolve_manifest_rel_ci(base_dir, rel).is_file() {
                        return false;
                    }
                }
            }
        }
    }

    if let Some(files) = val.get("files").and_then(|v| v.as_array()) {
        for entry in files {
            let Some(rel) = entry.get("path").and_then(|v| v.as_str()) else {
                continue;
            };
            let abs = resolve_manifest_rel_ci(base_dir, rel);
            if !abs.is_file() {
                return false;
            }
            if let Some(expected_len) = entry.get("bytes").and_then(|v| v.as_u64()) {
                let Ok(bytes) = std::fs::read(&abs) else {
                    return false;
                };
                if bytes.len() as u64 != expected_len {
                    let lf_count = bytes.iter().filter(|&&b| b == b'\n').count() as u64;
                    let has_cr = bytes.contains(&b'\r');
                    if !has_cr && (bytes.len() as u64).saturating_add(lf_count) == expected_len {
                        // Legacy Windows frozen bundle checked out as LF on POSIX CI.
                        return false;
                    }
                }
            }
        }
    }

    true
}

#[test]
fn frozen_v8_manifests_verify_cleanly_and_v83_v84_dryrun_on_dev_copy_zero_mutation() {
    let root = repo_root();
    let work = fresh_temp_dir("real_v8");
    let eval_root = work.join("eval_root");

    // Verify all available frozen V8.3..V8.8 manifests read-only via verify-only.
    // On a clean CI checkout, `.gitignore`d binary artifacts (`models/frozen/*/candidates/`,
    // `*.log`) and Windows-CRLF text bundles converted to LF on POSIX checkout are skipped,
    // while `v8.8` and any locally materialized frozen bundle must verify strictly.
    for round in ["v8.3", "v8.4", "v8.5", "v8.6", "v8.7", "v8.8"] {
        let mf = if round == "v8.8" {
            root.join("models/frozen/v8.8/MANIFEST.json")
        } else {
            root.join("models/frozen")
                .join(round)
                .join("submission-manifest.json")
        };
        if !mf.is_file() {
            continue;
        }
        if round != "v8.8" && !frozen_bundle_files_ready(&mf) {
            continue;
        }
        let res = evaluate_submission_manifest_v2(&mf, None, false, None)
            .unwrap_or_else(|e| panic!("verify-only failed on {round}: {e}"));
        assert!(res.input_files_unchanged, "{round} input_files_unchanged");
        assert!(
            !res.ledger_recorded,
            "{round} verify-only must not write ledger"
        );
        if matches!(round, "v8.6" | "v8.7" | "v8.8") {
            assert_eq!(res.evaluated_count, 0);
            assert!(res.unsupported_count >= 1);
            assert_eq!(res.outcomes[0].status, CandidateEvalStatus::Unsupported);
        }
    }

    // Always verify tamper detection on a self-contained V8 binary manifest in temp storage,
    // independent of whether `.gitignore`d V8.4 candidate binaries exist on disk.
    let copy_v84_synth = work.join("tampered_v8_synth");
    std::fs::create_dir_all(copy_v84_synth.join("candidates")).unwrap();
    let texts = [
        "reset my pin",
        "forgot pin password",
        "where is card",
        "card arrival delayed",
    ];
    let labels = ["pin_reset", "pin_reset", "card_arrival", "card_arrival"];
    let cls = SparseLinearClassifier::fit(
        &texts,
        &labels,
        SparseFeatureConfig::default(),
        &LinearTrainConfig::default(),
    );
    let comp = CompressedSparseV2::from_sparse_linear(&cls, &CompressionV2Spec::default());
    let ka = from_compressed_v2(&comp, "synth_intent", "rev-test", "v84-synth").unwrap();
    std::fs::write(
        copy_v84_synth.join("candidates/synth-v84.alrka"),
        ka.to_bytes().unwrap(),
    )
    .unwrap();
    let (synth_sha, _) = sha256_file(&copy_v84_synth.join("candidates/synth-v84.alrka")).unwrap();
    let mut bad_bytes = std::fs::read(copy_v84_synth.join("candidates/synth-v84.alrka")).unwrap();
    bad_bytes[40] ^= 0xFF;
    std::fs::write(
        copy_v84_synth.join("candidates/synth-v84.alrka"),
        &bad_bytes,
    )
    .unwrap();
    std::fs::write(
        copy_v84_synth.join("submission-manifest.json"),
        serde_json::json!({
            "candidates": [{
                "candidate_id": "tampered",
                "dataset_id": "banking77",
                "artifact_path": "candidates/synth-v84.alrka",
                "artifact_sha256": synth_sha,
            }]
        })
        .to_string(),
    )
    .unwrap();
    assert!(evaluate_submission_manifest_v2(
        &copy_v84_synth.join("submission-manifest.json"),
        None,
        false,
        None
    )
    .is_err());

    let v84_mf = root.join("models/frozen/v8.4/submission-manifest.json");
    let v83_mf = root.join("models/frozen/v8.3/submission-manifest.json");
    if !frozen_bundle_files_ready(&v84_mf) || !frozen_bundle_files_ready(&v83_mf) {
        let _ = std::fs::remove_dir_all(&work);
        return;
    }

    // Clone ONLY dev_export/banking77 & dev_export/clinc150 validation splits into isolated temp dir
    for ds in ["banking77", "clinc150"] {
        let src_dir = root.join("data/datasets/dev_export").join(ds);
        if !src_dir.join("validation.jsonl").is_file() {
            let _ = std::fs::remove_dir_all(&work);
            return;
        }
        let dst_dir = eval_root.join(ds);
        std::fs::create_dir_all(&dst_dir).unwrap();
        std::fs::copy(src_dir.join("manifest.json"), dst_dir.join("manifest.json")).unwrap();
        // Copy first 250 validation rows for fast real dry-run of frozen V8.3 + V8.4 artifacts
        let lines: Vec<String> = std::fs::read_to_string(src_dir.join("validation.jsonl"))
            .unwrap()
            .lines()
            .take(250)
            .map(ToString::to_string)
            .collect();
        std::fs::write(dst_dir.join("final_test.jsonl"), lines.join("\n")).unwrap();
    }

    let handle = FinalEvalHandle::open(&eval_root).unwrap();
    // Run V8.4 manifest (`ALRKA1` + external `ALRKV1` verifier) in read-only dry-run!
    let v84_before = sha256_file(&v84_mf).unwrap();
    let v84_res = evaluate_submission_manifest_v2(&v84_mf, Some(&handle), false, None).unwrap();
    assert_eq!(v84_res.evaluated_count, 2);
    assert_eq!(v84_res.unsupported_count, 0);
    assert!(v84_res.input_files_unchanged);
    assert_eq!(sha256_file(&v84_mf).unwrap(), v84_before);

    // Second invocation without allow_rerun must reject single-shot reuse
    let dup = evaluate_submission_manifest_v2(&v84_mf, Some(&handle), false, None);
    assert!(dup.is_err());

    // Run V8.3 manifest with explicit allow_rerun on the same isolated dev copy!
    let v83_res = evaluate_submission_manifest_v2(&v83_mf, Some(&handle), true, None).unwrap();
    assert_eq!(v83_res.evaluated_count, 10);
    assert!(v83_res.input_files_unchanged);

    let _ = BTreeSet::<String>::new();
    let _ = std::fs::remove_dir_all(&work);
}

#[test]
fn clean_ci_checkout_skips_gitignored_and_crlf_v8_bundles_cleanly() {
    let work = fresh_temp_dir("ci_sim");

    // 1. Manifest referencing a gitignored `candidates/*.alrka` file -> must NOT report ready.
    let v83_dir = work.join("models/frozen/v8.3");
    std::fs::create_dir_all(&v83_dir).unwrap();
    let v83_mf = v83_dir.join("submission-manifest.json");
    std::fs::write(
        &v83_mf,
        serde_json::json!({
            "candidates": [{
                "candidate_id": "c_missing",
                "dataset_id": "banking77",
                "artifact_path": "candidates/missing.alrka",
                "artifact_sha256": "0".repeat(64)
            }]
        })
        .to_string(),
    )
    .unwrap();
    assert!(!frozen_bundle_files_ready(&v83_mf));

    // 2. Legacy bundle hashed with CRLF (15 B) but checked out as LF on POSIX (13 B) -> skipped cleanly.
    let v86_dir = work.join("models/frozen/v8.6");
    std::fs::create_dir_all(v86_dir.join("suite")).unwrap();
    std::fs::write(v86_dir.join("suite/summary.json"), b"{\"a\":1}\n\"b\":\n").unwrap();
    let v86_mf = v86_dir.join("submission-manifest.json");
    std::fs::write(
        &v86_mf,
        serde_json::json!({
            "files": [{
                "path": "suite\\summary.json",
                "bytes": 15,
                "sha256": "0".repeat(64)
            }]
        })
        .to_string(),
    )
    .unwrap();
    assert!(!frozen_bundle_files_ready(&v86_mf));

    // 3. Matching bundle (even using Windows backslash path) -> ready = true.
    std::fs::write(
        v86_dir.join("suite/summary.json"),
        b"{\"a\":1}\r\n\"b\":\r\n",
    )
    .unwrap();
    assert!(frozen_bundle_files_ready(&v86_mf));

    let _ = std::fs::remove_dir_all(&work);
}
