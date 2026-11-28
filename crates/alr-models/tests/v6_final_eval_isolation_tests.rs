//! V6 P0 tests for read-only frozen submission evaluation and isolation (§5).

use alr_models::calibration::Calibrator;
use alr_models::classifiers::{LinearTrainConfig, SparseFeatureConfig, SparseLinearClassifier};
use alr_models::external_datasets::sealed_final_eval::FinalEvalHandle;
use alr_models::external_datasets::{
    sha256_file, Assin2Entailment, Assin2Pair, DatasetFileSpec, DatasetManifest, IntentExample,
};
use alr_models::frozen_candidate::{
    evaluate_submission_manifest, FrozenCalibratorArtifact, FrozenCandidateSpec,
    FrozenModelArtifact, FrozenSubmissionManifest, SUBMISSION_MANIFEST_SCHEMA,
};
use alr_models::noul_router::NoulBinaryDomainClassifier;
use std::collections::BTreeMap;
use std::path::PathBuf;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("alr-v6-fin-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_manifest(dir: &std::path::Path, id: &str, task: &str) -> DatasetManifest {
    let manifest = DatasetManifest {
        schema: 1,
        dataset_id: id.into(),
        original_author: "synthetic-test".into(),
        source_url: "https://example.invalid".into(),
        revision: "0123456789abcdef0123456789abcdef01234567".into(),
        license: "CC-BY-4.0".into(),
        attribution: "test".into(),
        language: "en".into(),
        task: task.into(),
        files: vec![DatasetFileSpec {
            path: "final_test.jsonl".into(),
            url: "https://example.invalid/final.jsonl".into(),
            sha256: "a".repeat(64),
            bytes: 12,
        }],
        partitions: vec!["final_test".into()],
        sample_counts: BTreeMap::new(),
        label_mapping: BTreeMap::new(),
        provenance: "synthetic test fixture".into(),
        known_contamination_risks: vec![],
    };
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    manifest
}

fn write_jsonl<T: serde::Serialize>(path: &std::path::Path, rows: &[T]) {
    let mut s = String::new();
    for r in rows {
        s.push_str(&serde_json::to_string(r).unwrap());
        s.push('\n');
    }
    std::fs::write(path, s).unwrap();
}

#[test]
fn frozen_evaluator_scores_intent_with_oos_and_assin2_and_enforces_single_shot_and_sha() {
    let root = temp_dir("end2end");
    let sealed_root = root.join("sealed_isolated");
    let sub_dir = root.join("submission");
    std::fs::create_dir_all(sub_dir.join("artifacts")).unwrap();
    std::fs::create_dir_all(sub_dir.join("calibrators")).unwrap();

    // 1. Write synthetic intent final set (with OOS items) + synthetic ASSIN 2 final set.
    write_manifest(&sealed_root.join("toy_intent"), "toy_intent", "intent");
    let intent_rows = vec![
        IntentExample {
            id: "f1".into(),
            text: "cancel my pending transfer now".into(),
            label: "cancel_transfer".into(),
            domain: Some("banking".into()),
            is_oos: false,
        },
        IntentExample {
            id: "f2".into(),
            text: "card charge happened twice on statement".into(),
            label: "duplicate_charge".into(),
            domain: Some("banking".into()),
            is_oos: false,
        },
        IntentExample {
            id: "f3".into(),
            text: "what is the distance from earth to mars".into(),
            label: "oos".into(),
            domain: Some("oos".into()),
            is_oos: true,
        },
    ];
    write_jsonl(
        &sealed_root.join("toy_intent").join("final_test.jsonl"),
        &intent_rows,
    );

    write_manifest(&sealed_root.join("assin2"), "assin2", "entailment");
    let assin_rows = vec![
        Assin2Pair {
            id: "a1".into(),
            premise: "O cliente pagou a fatura duas vezes no mesmo dia".into(),
            hypothesis: "Houve pagamento duplicado da fatura".into(),
            entailment: Assin2Entailment::Entailment,
            similarity: 4.5,
        },
        Assin2Pair {
            id: "a2".into(),
            premise: "O cachorro dorme na sala".into(),
            hypothesis: "O gato dirige um caminhao".into(),
            entailment: Assin2Entailment::None,
            similarity: 1.0,
        },
    ];
    write_jsonl(
        &sealed_root.join("assin2").join("final_test.jsonl"),
        &assin_rows,
    );

    // 2. Train frozen candidates ONLY on synthetic train examples (never touching sealed_root).
    let cfg = LinearTrainConfig {
        c_reg: 4.0,
        epochs: 30,
        learning_rate: 0.15,
        batch_size: 4,
        seed: 7,
    };
    let intent_clf = SparseLinearClassifier::fit(
        &[
            "cancel bank transfer immediately",
            "abort pending transfer",
            "charged twice duplicate charge",
            "double charge on card statement",
        ],
        &[
            "cancel_transfer",
            "cancel_transfer",
            "duplicate_charge",
            "duplicate_charge",
        ],
        SparseFeatureConfig::word_and_char_student(),
        &cfg,
    );
    let intent_art = FrozenModelArtifact::SparseLinear {
        dataset_id: "toy_intent".into(),
        feature_label: "word_and_char_student".into(),
        oos_threshold: Some(0.60),
        classifier: intent_clf.clone(),
    };
    let art_rel = "artifacts/toy_intent.artifact.json".to_string();
    std::fs::write(
        sub_dir.join(&art_rel),
        serde_json::to_vec(&intent_art).unwrap(),
    )
    .unwrap();
    let (art_sha, art_bytes) = sha256_file(&sub_dir.join(&art_rel)).unwrap();

    let cal_intent = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: "toy_intent_cand".into(),
        dataset_id: "toy_intent".into(),
        fitted_on_split: "calibration".into(),
        selection_basis: "test".into(),
        calibrator: Calibrator::Temperature { t: 1.1 },
        cal_samples: 10,
        cal_nll: 0.2,
        cal_ece: 0.05,
    };
    let cal_rel = "calibrators/toy_intent.cal.json".to_string();
    std::fs::write(
        sub_dir.join(&cal_rel),
        serde_json::to_vec_pretty(&cal_intent).unwrap(),
    )
    .unwrap();
    let (cal_sha, _) = sha256_file(&sub_dir.join(&cal_rel)).unwrap();

    let noul_clf = NoulBinaryDomainClassifier::fit(
        &[
            (
                "O cliente pagou a fatura duas vezes",
                "Pagamento duplicado da fatura",
                None,
                true,
            ),
            (
                "O cliente cancelou o cartao ontem",
                "Fatura paga em duplicidade",
                None,
                false,
            ),
        ],
        0.5,
        7,
    );
    let assin_art = FrozenModelArtifact::NoulBinarySparse {
        dataset_id: "assin2".into(),
        cutoff: 0.5,
        classifier: noul_clf.clone(),
    };
    let assin_rel = "artifacts/assin2.artifact.json".to_string();
    std::fs::write(
        sub_dir.join(&assin_rel),
        serde_json::to_vec(&assin_art).unwrap(),
    )
    .unwrap();
    let (assin_sha, assin_bytes) = sha256_file(&sub_dir.join(&assin_rel)).unwrap();

    let cal_assin = FrozenCalibratorArtifact {
        schema: 1,
        candidate_id: "assin2_cand".into(),
        dataset_id: "assin2".into(),
        fitted_on_split: "calibration".into(),
        selection_basis: "test".into(),
        calibrator: Calibrator::Identity,
        cal_samples: 10,
        cal_nll: 0.2,
        cal_ece: 0.05,
    };
    let cal_assin_rel = "calibrators/assin2.cal.json".to_string();
    std::fs::write(
        sub_dir.join(&cal_assin_rel),
        serde_json::to_vec_pretty(&cal_assin).unwrap(),
    )
    .unwrap();
    let (cal_assin_sha, _) = sha256_file(&sub_dir.join(&cal_assin_rel)).unwrap();

    let mut manifest = FrozenSubmissionManifest {
        schema: SUBMISSION_MANIFEST_SCHEMA,
        round: "v6_test".into(),
        git_revision: "test".into(),
        snapshot_id: "test".into(),
        toolchain: "rustc".into(),
        hardware: serde_json::json!({"cpu": "test"}),
        created_at: "2026-11-28T00:00:00Z".into(),
        reconstruction_note: "synthetic test".into(),
        maintainer_eval_command: "alr final-eval".into(),
        candidates: vec![
            FrozenCandidateSpec {
                candidate_id: "toy_intent_cand".into(),
                dataset_id: "toy_intent".into(),
                status: "frozen".into(),
                artifact_kind: "sparse_linear".into(),
                artifact_path: art_rel,
                artifact_sha256: art_sha,
                artifact_bytes: art_bytes,
                weight_ram_bytes: intent_clf.weight_bytes(),
                teacher_artifact_path: None,
                teacher_artifact_sha256: None,
                calibrator_path: cal_rel,
                calibrator_sha256: cal_sha,
                calibrator_method: "temperature".into(),
                thresholds: serde_json::json!({"oos_threshold": 0.60}),
                training_config: serde_json::json!({}),
                feature_config: serde_json::json!({}),
                model_revision: "v6-test".into(),
                dataset_manifest_sha256: "0".repeat(64),
                dev_split_sha256: "0".repeat(64),
                val_predictions_path: None,
                val_predictions_sha256: None,
                validation_metrics: serde_json::json!({}),
            },
            FrozenCandidateSpec {
                candidate_id: "assin2_cand".into(),
                dataset_id: "assin2".into(),
                status: "frozen".into(),
                artifact_kind: "noul_binary_sparse".into(),
                artifact_path: assin_rel,
                artifact_sha256: assin_sha,
                artifact_bytes: assin_bytes,
                weight_ram_bytes: noul_clf.classifier.weight_bytes(),
                teacher_artifact_path: None,
                teacher_artifact_sha256: None,
                calibrator_path: cal_assin_rel,
                calibrator_sha256: cal_assin_sha,
                calibrator_method: "identity".into(),
                thresholds: serde_json::json!({"cutoff": 0.5}),
                training_config: serde_json::json!({}),
                feature_config: serde_json::json!({}),
                model_revision: "v6-test".into(),
                dataset_manifest_sha256: "0".repeat(64),
                dev_split_sha256: "0".repeat(64),
                val_predictions_path: None,
                val_predictions_sha256: None,
                validation_metrics: serde_json::json!({}),
            },
        ],
        manifest_sha256: String::new(),
    };
    manifest.finalize_hash();
    let manifest_path = sub_dir.join("submission-manifest.json");
    std::fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();

    // 3. First read-only final evaluation succeeds and records ledger.
    let handle = FinalEvalHandle::open(&sealed_root).unwrap();
    let reports = evaluate_submission_manifest(&manifest_path, &handle, false, None).unwrap();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].population_total, 3);
    assert_eq!(reports[0].in_scope_total, 2);
    assert_eq!(reports[0].ood_total, 1);
    assert!(reports[0].selective_accuracy > 0.99);
    assert_eq!(reports[0].encoder_calls, 0);
    assert_eq!(reports[1].dataset_id, "assin2");
    assert_eq!(reports[1].population_total, 2);
    assert!(reports[1].roc_auc.is_some());

    // 4. Single-shot ledger refuses a repeat run without allow_rerun=true.
    let second = evaluate_submission_manifest(&manifest_path, &handle, false, None);
    assert!(second.is_err());

    // 5. Explicit allow_rerun=true succeeds.
    let rerun = evaluate_submission_manifest(&manifest_path, &handle, true, None).unwrap();
    assert_eq!(rerun.len(), 2);

    // 6. Tampering the frozen artifact breaks SHA verification BEFORE final_test scoring runs.
    let tampered_art = sub_dir.join("artifacts/toy_intent.artifact.json");
    let mut bad_bytes = std::fs::read(&tampered_art).unwrap();
    bad_bytes.extend_from_slice(b" ");
    std::fs::write(&tampered_art, bad_bytes).unwrap();
    assert!(evaluate_submission_manifest(&manifest_path, &handle, true, None).is_err());

    let _ = std::fs::remove_dir_all(&root);
}
